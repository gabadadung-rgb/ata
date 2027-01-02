use rusqlite::OptionalExtension;

use super::baca::{
    ada_cetak_gagal, ada_sesi_terbuka_conn, baca_struk_view, cari_barcode_conn,
    cari_keranjang_terbuka_terbaru, cari_produk_berhalaman, segarkan_status_kasir_aktif,
};
use super::error::{
    UiError, UiErrorCode, peta_error_penjualan, peta_error_sesi, peta_error_sqlite,
};
use super::tipe::{Action, LastCloseView, PaymentView, PriceChangeView, Screen};
use super::{KonteksDalam, PembuatId, SumberJam};
use crate::penjualan::{
    InputAturDiskonBaris, InputAturDiskonKeranjang, InputBayarTunai, InputBuatKeranjang,
    InputHapusBaris, InputTambahBarang, InputUbahJumlah, InputUbahStatusKeranjang, StatusKeranjang,
    atur_diskon_baris, atur_diskon_keranjang, baca_keranjang, batalkan_keranjang, bayar_tunai,
    buat_keranjang, hapus_baris, lanjutkan_keranjang_segar, tahan_keranjang, tambah_barang,
    ubah_jumlah_baris,
};
use crate::perintah::PANJANG_ID;
use crate::sesi::{
    InputBukaKasir, InputKasGerak, InputTutupKasir, Peran, buka_kasir, catat_kas,
    login_pin_dengan_boot, tutup_kasir,
};
use crate::uang::SKALA_MILLI;

pub(super) fn pastikan_unduhan_awal_selesai(conn: &rusqlite::Connection) -> Result<(), UiError> {
    let done: Option<i64> = conn
        .query_row(
            "SELECT initial_sync_done FROM device_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    if matches!(done, Some(0)) {
        return Err(UiError::dengan_detail(
            UiErrorCode::DeviceNotReady,
            "Menyiapkan data toko...".to_owned(),
        ));
    }
    Ok(())
}

pub(super) fn jalankan_aksi(
    dalam: &mut KonteksDalam,
    action: Action,
    jam: &dyn SumberJam,
    id_gen: &dyn PembuatId,
) -> Result<bool, UiError> {
    if matches!(
        action,
        Action::Login { .. }
            | Action::OpenSession { .. }
            | Action::AddItem { .. }
            | Action::PayCash { .. }
    ) {
        pastikan_unduhan_awal_selesai(dalam.db.conn())?;
    }

    // ADR-0036 syarat 2: segarkan status active kasir sedang login dari DB sebelum aksi.
    if !matches!(action, Action::Login { .. } | Action::Logout) {
        segarkan_status_kasir_aktif(dalam)?;
    }

    if let Some(kasir) = dalam.cashier.as_ref()
        && kasir.hanya_tutup_shift
    {
        let boleh = matches!(
            action,
            Action::CloseSession { .. } | Action::Logout | Action::Navigate(Screen::TutupKasir)
        );
        if !boleh {
            return Err(UiError::kode(UiErrorCode::Unauthorized));
        }
    }

    match action {
        Action::Approve { .. } | Action::SyncNow => {
            Err(UiError::kode(UiErrorCode::FeatureNotAvailable))
        }
        Action::Login { user_id, pin } => {
            let sekarang_ms = super::baca_wall_ms(jam)?;
            let boot_ms = super::baca_boot_ms(jam)?;
            let pengguna =
                login_pin_dengan_boot(&mut dalam.db, &user_id, &pin, sekarang_ms, boot_ms)
                    .map_err(peta_error_sesi)?;
            let terbatas = pengguna.hanya_tutup_shift;
            dalam.cashier = Some(pengguna);
            dalam.last_price_changes.clear();
            dalam.last_payment = None;
            if terbatas {
                dalam.active_cart_id = None;
                dalam.screen = Screen::TutupKasir;
            } else if ada_sesi_terbuka_conn(dalam.db.conn())? {
                dalam.active_cart_id = cari_keranjang_terbuka_terbaru(dalam.db.conn())?;
                dalam.screen = Screen::Jual;
            } else {
                dalam.active_cart_id = None;
                dalam.screen = Screen::BukaKasir;
            }
            Ok(true)
        }
        Action::Logout => {
            dalam.cashier = None;
            dalam.sesi_kelola_barang.kunci();
            dalam.last_price_changes.clear();
            dalam.screen = Screen::Masuk;
            Ok(true)
        }
        Action::Navigate(tujuan) => {
            validasi_navigasi(dalam, tujuan)?;
            if tujuan != Screen::Barang {
                dalam.sesi_kelola_barang.kunci();
            }
            dalam.screen = tujuan;
            Ok(true)
        }
        Action::OpenSession { opening_cash } => {
            let actor_user_id = wajib_login(dalam)?;
            let command_id = super::buat_id_baru(id_gen)?;
            let session_id = super::buat_id_baru(id_gen)?;
            let business_date = super::baca_tanggal_bisnis(jam)?;
            let occurred_at_ms = super::baca_wall_ms(jam)?;
            let hasil = buka_kasir(
                &mut dalam.db,
                &InputBukaKasir {
                    command_id,
                    session_id,
                    actor_user_id,
                    business_date,
                    occurred_at_ms,
                    catalog_version: dalam.catalog_version,
                    opening_cash,
                },
            )
            .map_err(peta_error_sesi)?;
            let _ = hasil;
            dalam.active_cart_id = None;
            dalam.last_price_changes.clear();
            dalam.last_close = None;
            dalam.last_payment = None;
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::Scan { barcode } => {
            let _ = wajib_login(dalam)?;
            let trimmed = barcode.trim();
            if trimmed.is_empty() {
                return Err(UiError::kode(UiErrorCode::InvalidInput));
            }
            let sekarang = super::baca_wall_ms(jam)?;
            let Some(produk) = cari_barcode_conn(dalam.db.conn(), trimmed, sekarang)? else {
                return Err(UiError::kode(UiErrorCode::ProductNotFound));
            };
            if !produk.active {
                return Err(UiError::kode(UiErrorCode::ProductInactive));
            }
            if produk.price.is_none() {
                return Err(UiError::kode(UiErrorCode::PriceNotFound));
            }
            tambah_ke_keranjang_aktif(dalam, produk.product_id, SKALA_MILLI, jam, id_gen)?;
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::Search { query, page } => {
            let _ = wajib_login(dalam)?;
            let sekarang = super::baca_wall_ms(jam)?;
            let hasil = cari_produk_berhalaman(dalam.db.conn(), &query, page, sekarang)?;
            dalam.last_search = hasil;
            Ok(true)
        }
        Action::AddItem {
            product_id,
            qty_milli,
        } => {
            let _ = wajib_login(dalam)?;
            tambah_ke_keranjang_aktif(dalam, product_id, qty_milli, jam, id_gen)?;
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::SetQty {
            line_no,
            qty_milli,
            revision,
        } => {
            let _ = wajib_login(dalam)?;
            let cart_id = wajib_keranjang_aktif(dalam)?;
            ubah_jumlah_baris(
                &mut dalam.db,
                &InputUbahJumlah {
                    cart_id,
                    expected_revision: revision,
                    line_no,
                    qty_milli,
                },
            )
            .map_err(peta_error_penjualan)?;
            Ok(true)
        }
        Action::RemoveLine { line_no, revision } => {
            let _ = wajib_login(dalam)?;
            let cart_id = wajib_keranjang_aktif(dalam)?;
            hapus_baris(
                &mut dalam.db,
                &InputHapusBaris {
                    cart_id,
                    expected_revision: revision,
                    line_no,
                },
            )
            .map_err(peta_error_penjualan)?;
            Ok(true)
        }
        Action::SetLineDiscount {
            line_no,
            discount,
            revision,
        } => {
            let _ = wajib_login(dalam)?;
            let cart_id = wajib_keranjang_aktif(dalam)?;
            atur_diskon_baris(
                &mut dalam.db,
                &InputAturDiskonBaris {
                    cart_id,
                    expected_revision: revision,
                    line_no,
                    diskon: discount,
                },
            )
            .map_err(peta_error_penjualan)?;
            Ok(true)
        }
        Action::SetCartDiscount { discount, revision } => {
            let _ = wajib_login(dalam)?;
            let cart_id = wajib_keranjang_aktif(dalam)?;
            atur_diskon_keranjang(
                &mut dalam.db,
                &InputAturDiskonKeranjang {
                    cart_id,
                    expected_revision: revision,
                    diskon: discount,
                },
            )
            .map_err(peta_error_penjualan)?;
            Ok(true)
        }
        Action::HoldCart { cart_id, revision } => {
            let _ = wajib_login(dalam)?;
            tahan_keranjang(
                &mut dalam.db,
                &InputUbahStatusKeranjang {
                    cart_id,
                    expected_revision: revision,
                },
            )
            .map_err(peta_error_penjualan)?;
            if dalam.active_cart_id == Some(cart_id) {
                dalam.active_cart_id = None;
            }
            dalam.last_price_changes.clear();
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::ResumeCart { cart_id, revision } => {
            let _ = wajib_login(dalam)?;
            let sekarang_ms = super::baca_wall_ms(jam)?;
            let hasil = lanjutkan_keranjang_segar(
                &mut dalam.db,
                &InputUbahStatusKeranjang {
                    cart_id,
                    expected_revision: revision,
                },
                sekarang_ms,
            )
            .map_err(peta_error_penjualan)?;
            dalam.active_cart_id = Some(cart_id);
            dalam.last_price_changes = hasil
                .perubahan_harga
                .into_iter()
                .map(|p| PriceChangeView {
                    product_id: p.product_id,
                    name: p.name,
                    old_price: p.old_price,
                    new_price: p.new_price,
                })
                .collect();
            dalam.last_payment = None;
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::DropCart { cart_id, revision } => {
            let _ = wajib_login(dalam)?;
            batalkan_keranjang(
                &mut dalam.db,
                &InputUbahStatusKeranjang {
                    cart_id,
                    expected_revision: revision,
                },
            )
            .map_err(peta_error_penjualan)?;
            if dalam.active_cart_id == Some(cart_id) {
                dalam.active_cart_id = None;
            }
            dalam.last_price_changes.clear();
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::PayCash {
            cart_id,
            revision,
            paid,
        } => {
            let actor_user_id = wajib_login(dalam)?;
            let command_id = super::buat_id_baru(id_gen)?;
            let payment_id = super::buat_id_baru(id_gen)?;
            let print_job_id = super::buat_id_baru(id_gen)?;
            let occurred_at_ms = super::baca_wall_ms(jam)?;
            let hasil = bayar_tunai(
                &mut dalam.db,
                &InputBayarTunai {
                    command_id,
                    payment_id,
                    print_job_id,
                    cart_id,
                    expected_revision: revision,
                    actor_user_id,
                    occurred_at_ms,
                    catalog_version: dalam.catalog_version,
                    paid,
                },
            )
            .map_err(peta_error_penjualan)?;
            if dalam.active_cart_id == Some(cart_id) {
                dalam.active_cart_id = None;
            }
            dalam.last_price_changes.clear();
            let (created_at_ms, lines) = baca_struk_view(dalam.db.conn(), &hasil.sale_id)?;
            dalam.last_payment = Some(PaymentView {
                sale_id: hasil.sale_id,
                receipt_no: hasil.receipt_no,
                created_at_ms,
                total: hasil.total,
                paid: hasil.paid,
                change_due: hasil.change_due,
                already_paid: hasil.sudah_dibayar,
                lines,
            });
            dalam.screen = Screen::Bayar;
            Ok(true)
        }
        Action::CashMove {
            amount,
            category,
            reason,
        } => {
            let actor_user_id = wajib_login(dalam)?;
            let command_id = super::buat_id_baru(id_gen)?;
            let movement_id = super::buat_id_baru(id_gen)?;
            let occurred_at_ms = super::baca_wall_ms(jam)?;
            let _ = catat_kas(
                &mut dalam.db,
                &InputKasGerak {
                    command_id,
                    movement_id,
                    actor_user_id,
                    occurred_at_ms,
                    catalog_version: dalam.catalog_version,
                    amount,
                    category,
                    reason,
                },
            )
            .map_err(peta_error_sesi)?;
            Ok(true)
        }
        Action::CloseSession {
            counted_cash,
            deposited_cash,
            pin,
        } => {
            let actor_user_id = wajib_login(dalam)?;
            let sekarang_ms = super::baca_wall_ms(jam)?;
            let boot_ms = super::baca_boot_ms(jam)?;
            let command_id = super::buat_id_baru(id_gen)?;
            // Q2: tutup kasir wajib PIN orang yang menutup. login_pin memverifikasi Argon2id,
            // menghormati batas salah/kunci akun berbasis CLOCK_BOOTTIME, serta mengizinkan
            // pemilik shift nonaktif (ADR-0036).
            let _ =
                login_pin_dengan_boot(&mut dalam.db, &actor_user_id, &pin, sekarang_ms, boot_ms)
                    .map_err(peta_error_sesi)?;
            let terbatas = dalam.cashier.as_ref().is_some_and(|c| c.hanya_tutup_shift);
            let hasil = tutup_kasir(
                &mut dalam.db,
                &InputTutupKasir {
                    command_id,
                    actor_user_id,
                    occurred_at_ms: sekarang_ms,
                    catalog_version: dalam.catalog_version,
                    counted_cash,
                    deposited_cash,
                },
            )
            .map_err(peta_error_sesi)?;
            dalam.active_cart_id = None;
            dalam.last_price_changes.clear();
            dalam.last_payment = None;
            let selisih = super::tipe::ringkasan_selisih_kas(hasil.difference);
            dalam.last_close = Some(LastCloseView {
                session_id: hasil.session_id,
                expected_cash: hasil.expected_cash,
                counted_cash: hasil.counted_cash,
                difference: hasil.difference,
                difference_status: selisih.status,
                difference_label: selisih.label,
                difference_text: selisih.teks,
                deposited_cash: hasil.deposited_cash,
            });
            if terbatas {
                dalam.cashier = None;
                dalam.screen = Screen::Masuk;
            } else {
                dalam.screen = Screen::BukaKasir;
            }
            Ok(true)
        }
        Action::DismissLastClose => {
            if dalam.screen == Screen::BukaKasir && dalam.last_close.is_some() {
                dalam.last_close = None;
                Ok(true)
            } else {
                Ok(false)
            }
        }
        Action::Reprint { sale_id } => {
            let _ = wajib_login(dalam)?;
            let ada_sale: Option<i64> = dalam
                .db
                .conn()
                .query_row(
                    "SELECT 1 FROM sale WHERE sale_id = ?1 LIMIT 1",
                    [&sale_id[..]],
                    |r| r.get(0),
                )
                .optional()
                .map_err(peta_error_sqlite)?;
            if ada_sale.is_none() {
                return Err(UiError::kode(UiErrorCode::SaleNotFound));
            }
            let job_id = super::buat_id_baru(id_gen)?;
            dalam
                .db
                .conn()
                .execute(
                    "INSERT INTO print_job (job_id, sale_id, state) VALUES (?1, ?2, 'waiting')",
                    (&job_id[..], &sale_id[..]),
                )
                .map_err(peta_error_sqlite)?;
            Ok(true)
        }
        Action::PrintResult { job_id, success } => {
            let _ = wajib_login(dalam)?;
            let state_baru = if success { "done" } else { "failed" };
            let berubah = dalam
                .db
                .conn()
                .execute(
                    "UPDATE print_job SET state = ?1 WHERE job_id = ?2",
                    (state_baru, &job_id[..]),
                )
                .map_err(peta_error_sqlite)?;
            if berubah == 0 {
                return Err(UiError::kode(UiErrorCode::PrintJobNotFound));
            }
            dalam.has_print_failure = ada_cetak_gagal(dalam.db.conn())?;
            Ok(true)
        }
    }
}

pub(super) fn wajib_login(dalam: &KonteksDalam) -> Result<[u8; PANJANG_ID], UiError> {
    dalam
        .cashier
        .as_ref()
        .map(|p| p.user_id)
        .ok_or_else(|| UiError::kode(UiErrorCode::Unauthorized))
}

pub(super) fn wajib_keranjang_aktif(dalam: &KonteksDalam) -> Result<[u8; PANJANG_ID], UiError> {
    dalam
        .active_cart_id
        .ok_or_else(|| UiError::kode(UiErrorCode::CartNotFound))
}

pub(super) fn validasi_navigasi(dalam: &KonteksDalam, tujuan: Screen) -> Result<(), UiError> {
    if tujuan == Screen::Masuk {
        return Ok(());
    }
    let _ = wajib_login(dalam)?;
    match tujuan {
        Screen::Masuk | Screen::StatusSinkron | Screen::BukaKasir => Ok(()),
        Screen::Barang => {
            let kasir = dalam
                .cashier
                .as_ref()
                .ok_or_else(|| UiError::kode(UiErrorCode::Unauthorized))?;
            if kasir.role != Peran::Owner || kasir.hanya_tutup_shift {
                return Err(UiError::kode(UiErrorCode::Unauthorized));
            }
            Ok(())
        }
        Screen::Jual | Screen::TutupKasir => {
            if !ada_sesi_terbuka_conn(dalam.db.conn())? {
                return Err(UiError::kode(UiErrorCode::NoOpenSession));
            }
            Ok(())
        }
        Screen::Bayar => {
            if !ada_sesi_terbuka_conn(dalam.db.conn())? {
                return Err(UiError::kode(UiErrorCode::NoOpenSession));
            }
            let cart_id = dalam
                .active_cart_id
                .ok_or_else(|| UiError::kode(UiErrorCode::CartEmpty))?;
            let info = baca_keranjang(&dalam.db, &cart_id).map_err(peta_error_penjualan)?;
            if info.lines.is_empty() {
                return Err(UiError::kode(UiErrorCode::CartEmpty));
            }
            Ok(())
        }
    }
}

pub(super) fn tambah_ke_keranjang_aktif(
    dalam: &mut KonteksDalam,
    product_id: [u8; PANJANG_ID],
    qty_milli: i64,
    jam: &dyn SumberJam,
    id_gen: &dyn PembuatId,
) -> Result<(), UiError> {
    let sekarang_ms = super::baca_wall_ms(jam)?;
    let (cart_id, revision) = if let Some(id) = dalam.active_cart_id {
        let info = baca_keranjang(&dalam.db, &id).map_err(peta_error_penjualan)?;
        if info.state == StatusKeranjang::Open {
            (id, info.revision)
        } else {
            let cart_id = super::buat_id_baru(id_gen)?;
            let sale_id = super::buat_id_baru(id_gen)?;
            let baru = buat_keranjang(&mut dalam.db, &InputBuatKeranjang { cart_id, sale_id })
                .map_err(peta_error_penjualan)?;
            dalam.active_cart_id = Some(baru.cart_id);
            (baru.cart_id, baru.revision)
        }
    } else {
        let cart_id = super::buat_id_baru(id_gen)?;
        let sale_id = super::buat_id_baru(id_gen)?;
        let baru = buat_keranjang(&mut dalam.db, &InputBuatKeranjang { cart_id, sale_id })
            .map_err(peta_error_penjualan)?;
        dalam.active_cart_id = Some(baru.cart_id);
        (baru.cart_id, baru.revision)
    };

    tambah_barang(
        &mut dalam.db,
        &InputTambahBarang {
            cart_id,
            expected_revision: revision,
            product_id,
            qty_milli,
            sekarang_ms,
        },
    )
    .map_err(peta_error_penjualan)?;
    dalam.last_payment = None;
    Ok(())
}
