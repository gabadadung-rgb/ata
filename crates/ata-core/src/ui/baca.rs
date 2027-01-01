use rusqlite::OptionalExtension;

use super::error::{
    UiError, UiErrorCode, peta_error_penjualan, peta_error_sqlite, peta_error_uang,
};
use super::tipe::{
    HasilCariBarcode, HeldCartSummary, PrintJobView, ReceiptLineView, Screen, SearchItemView,
    SearchView, SessionView, StatusCetak, UserSummary,
};
use super::{KonteksDalam, UKURAN_HALAMAN_CARI};
use crate::db::Database;
use crate::penjualan::baca_keranjang;
use crate::perintah::PANJANG_ID;
use crate::sesi::Peran;
use crate::uang::{BarisKeranjang, Diskon, JumlahMilli, Rupiah, hitung_rincian_baris};

pub(super) struct StatusUnduhLokal {
    pub(super) device_registered: bool,
    pub(super) initial_sync_done: bool,
    pub(super) downlink_last_at_ms: Option<i64>,
    pub(super) downlink_last_error_db: Option<String>,
    pub(super) downlink_resyncing: bool,
}

pub(super) fn baca_status_unduh_lokal(
    conn: &rusqlite::Connection,
) -> Result<StatusUnduhLokal, UiError> {
    struct BarisRaw {
        done: i64,
        last_at: Option<i64>,
        err_code: Option<String>,
        sync_cursor: i64,
        epoch_lokal: Option<Vec<u8>>,
        resync_target: Option<Vec<u8>>,
    }
    let baris: Option<BarisRaw> = conn
        .query_row(
            "SELECT initial_sync_done, downlink_last_at_ms, downlink_last_error_code, \
                    sync_cursor, server_restore_epoch, resync_target_epoch \
             FROM device_state WHERE one = 1",
            [],
            |r| {
                Ok(BarisRaw {
                    done: r.get(0)?,
                    last_at: r.get(1)?,
                    err_code: r.get(2)?,
                    sync_cursor: r.get(3)?,
                    epoch_lokal: r.get(4)?,
                    resync_target: r.get(5)?,
                })
            },
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    Ok(match baris {
        Some(b) => StatusUnduhLokal {
            device_registered: true,
            initial_sync_done: b.done != 0,
            downlink_last_at_ms: b.last_at,
            downlink_last_error_db: b.err_code,
            downlink_resyncing: b.resync_target.is_some()
                || (b.sync_cursor > 0 && b.epoch_lokal.is_none()),
        },
        None => StatusUnduhLokal {
            device_registered: false,
            initial_sync_done: false,
            downlink_last_at_ms: None,
            downlink_last_error_db: None,
            downlink_resyncing: false,
        },
    })
}

/// Menyegarkan status `active` kasir yang sedang login dari DB (`ADR-0036` syarat 2).
///
/// - Jika `active == 0` dan ia pemilik shift terbuka: paksa masuk mode `hanya_tutup_shift = true`
///   di `Screen::TutupKasir`.
/// - Jika `active == 0` (atau pengguna tidak ditemukan) dan ia bukan pemilik shift terbuka:
///   langsung logout ke `Screen::Masuk`.
pub(super) fn segarkan_status_kasir_aktif(dalam: &mut KonteksDalam) -> Result<(), UiError> {
    let Some(user_id) = dalam.cashier.as_ref().map(|c| c.user_id) else {
        return Ok(());
    };
    let active: Option<i64> = dalam
        .db
        .conn()
        .query_row(
            "SELECT active FROM app_user WHERE user_id = ?1",
            [&user_id[..]],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;

    if active == Some(1) {
        if let Some(kasir) = dalam.cashier.as_mut() {
            kasir.hanya_tutup_shift = false;
        }
        return Ok(());
    }

    let pemilik_shift: Option<i64> = dalam
        .db
        .conn()
        .query_row(
            "SELECT 1 FROM cash_session WHERE closed_at IS NULL AND cashier_id = ?1 LIMIT 1",
            [&user_id[..]],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;

    if pemilik_shift.is_some() {
        if let Some(kasir) = dalam.cashier.as_mut() {
            kasir.hanya_tutup_shift = true;
        }
        dalam.active_cart_id = None;
        dalam.screen = Screen::TutupKasir;
    } else {
        dalam.cashier = None;
        dalam.active_cart_id = None;
        dalam.last_price_changes.clear();
        dalam.screen = Screen::Masuk;
    }
    Ok(())
}

pub(super) fn hitung_keranjang_terbuka(conn: &rusqlite::Connection) -> Result<u64, UiError> {
    let jumlah: i64 = conn
        .query_row("SELECT COUNT(*) FROM cart WHERE state = 'open'", [], |r| {
            r.get(0)
        })
        .map_err(peta_error_sqlite)?;
    u64::try_from(jumlah).map_err(|_| UiError::kode(UiErrorCode::DbError))
}

pub(super) fn baca_identitas_perangkat(
    conn: &rusqlite::Connection,
) -> Result<(String, String), UiError> {
    let baris: Option<(String, String)> = conn
        .query_row(
            "SELECT store_code, device_code FROM device_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    Ok(baris.unwrap_or_else(|| (String::new(), String::new())))
}

pub(super) fn baca_daftar_pengguna_aktif(
    conn: &rusqlite::Connection,
    sekarang_ms: i64,
    boot_ms: i64,
) -> Result<Vec<UserSummary>, UiError> {
    // ADR-0036 syarat 1: sertakan pengguna active = 0 khusus bila ia pemilik shift terbuka.
    let mut stmt = conn
        .prepare(
            "SELECT u.user_id, u.name, u.role, u.failed_tries, u.locked_until, u.locked_until_boot_ms, u.active
             FROM app_user u
             WHERE u.active = 1
                OR EXISTS (
                     SELECT 1 FROM cash_session cs
                     WHERE cs.closed_at IS NULL AND cs.cashier_id = u.user_id
                   )
             ORDER BY u.name COLLATE NOCASE ASC, u.user_id ASC",
        )
        .map_err(peta_error_sqlite)?;

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })
        .map_err(peta_error_sqlite)?;

    let mut hasil = Vec::new();
    for row in rows {
        let (
            uid_vec,
            name,
            role_str,
            failed_tries,
            locked_until_wall,
            locked_until_boot_ms,
            active,
        ) = row.map_err(peta_error_sqlite)?;
        let user_id = vec_ke_16(&uid_vec)?;
        let role = if active == 0 {
            Peran::dari_str_baku(&role_str).unwrap_or(Peran::Cashier)
        } else {
            Peran::dari_str_baku(&role_str).ok_or_else(|| UiError::kode(UiErrorCode::DbError))?
        };
        let status_kunci = crate::sesi::evaluasi_kunci_pengguna(
            failed_tries,
            locked_until_wall,
            locked_until_boot_ms,
            boot_ms,
        );
        let (is_locked, tampil_locked_until_ms, sisa_menit_kunci) = match status_kunci {
            crate::sesi::StatusKunciEvaluasi::Terbuka => (false, None, None),
            crate::sesi::StatusKunciEvaluasi::Terkunci {
                locked_until_boot_ms: target,
                ..
            } => {
                let sisa_ms = target.saturating_sub(boot_ms);
                let menit = (sisa_ms.saturating_add(59_999) / 60_000).max(1);
                (true, Some(sekarang_ms.saturating_add(sisa_ms)), Some(menit))
            }
        };
        hasil.push(UserSummary {
            user_id,
            name,
            role,
            is_locked,
            locked_until_ms: tampil_locked_until_ms,
            locked_remaining_minutes: sisa_menit_kunci,
        });
    }
    Ok(hasil)
}

/// Menyelaraskan jangkar `locked_until_boot_ms` untuk baris lama atau pasca-restart
/// saat [`super::MesinKasir`] dibuka (jalur `TULIS`).
///
/// Hanya membaca `boot_ms` bila memang ada baris pengguna yang sedang memiliki kolom kunci.
/// Gagal membaca `boot_ms` atau gagal menyimpan ke DB dikembalikan sebagai [`UiError`].
pub(super) fn selaraskan_jangkar_kunci_awal(
    conn: &rusqlite::Connection,
    jam: &dyn super::SumberJam,
) -> Result<(), UiError> {
    let mut baris_kunci = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT user_id, failed_tries, locked_until, locked_until_boot_ms
                 FROM app_user
                 WHERE locked_until IS NOT NULL OR locked_until_boot_ms IS NOT NULL",
            )
            .map_err(peta_error_sqlite)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, Vec<u8>>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(peta_error_sqlite)?;
        for row in rows {
            baris_kunci.push(row.map_err(peta_error_sqlite)?);
        }
    }

    if baris_kunci.is_empty() {
        return Ok(());
    }

    let boot_ms = jam.boot_ms().map_err(|_| {
        UiError::dengan_detail(
            UiErrorCode::DeviceNotReady,
            "jam_monotonik_gagal".to_owned(),
        )
    })?;

    for (uid_vec, failed_tries, locked_until_wall, locked_until_boot_ms) in baris_kunci {
        let user_id = vec_ke_16(&uid_vec)?;
        if let crate::sesi::StatusKunciEvaluasi::Terkunci {
            locked_until_boot_ms: target,
            perlu_simpan: true,
        } = crate::sesi::evaluasi_kunci_pengguna(
            failed_tries,
            locked_until_wall,
            locked_until_boot_ms,
            boot_ms,
        ) {
            crate::sesi::simpan_jangkar_kunci_conn(conn, &user_id, target)
                .map_err(peta_error_sqlite)?;
        }
    }
    Ok(())
}

pub(super) fn ada_sesi_terbuka_conn(conn: &rusqlite::Connection) -> Result<bool, UiError> {
    let ada: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM cash_session WHERE closed_at IS NULL LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    Ok(ada.is_some())
}

pub(super) fn baca_sesi_view(conn: &rusqlite::Connection) -> Result<Option<SessionView>, UiError> {
    let baris: Option<(Vec<u8>, i64, i64)> = conn
        .query_row(
            "SELECT session_id, business_date, opening_cash
             FROM cash_session WHERE closed_at IS NULL LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    let Some((session_vec, business_date_i64, opening_cash)) = baris else {
        return Ok(None);
    };
    let session_id = vec_ke_16(&session_vec)?;
    let business_date =
        u32::try_from(business_date_i64).map_err(|_| UiError::kode(UiErrorCode::DbError))?;

    let total_sale: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(total), 0) FROM sale WHERE session_id = ?1",
            [&session_id[..]],
            |r| r.get(0),
        )
        .map_err(peta_error_sqlite)?;
    let total_kas: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM cash_movement WHERE session_id = ?1",
            [&session_id[..]],
            |r| r.get(0),
        )
        .map_err(peta_error_sqlite)?;
    let expected_cash = opening_cash
        .checked_add(total_sale)
        .and_then(|v| v.checked_add(total_kas))
        .ok_or_else(|| UiError::kode(UiErrorCode::ArithmeticOverflow))?;

    Ok(Some(SessionView {
        session_id,
        business_date,
        opening_cash,
        expected_cash,
    }))
}

pub(super) fn cari_keranjang_terbuka_terbaru(
    conn: &rusqlite::Connection,
) -> Result<Option<[u8; PANJANG_ID]>, UiError> {
    let baris: Option<Vec<u8>> = conn
        .query_row(
            "SELECT cart_id FROM cart WHERE state = 'open' ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    match baris {
        Some(v) => Ok(Some(vec_ke_16(&v)?)),
        None => Ok(None),
    }
}

pub(super) fn baca_daftar_keranjang_held(db: &Database) -> Result<Vec<HeldCartSummary>, UiError> {
    let mut stmt = db
        .conn()
        .prepare("SELECT cart_id FROM cart WHERE state = 'held' ORDER BY rowid ASC")
        .map_err(peta_error_sqlite)?;
    let ids: Vec<Vec<u8>> = stmt
        .query_map([], |r| r.get(0))
        .map_err(peta_error_sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(peta_error_sqlite)?;

    let mut hasil = Vec::with_capacity(ids.len());
    for v in ids {
        let cart_id = vec_ke_16(&v)?;
        let info = baca_keranjang(db, &cart_id).map_err(peta_error_penjualan)?;
        let line_count =
            u32::try_from(info.lines.len()).map_err(|_| UiError::kode(UiErrorCode::DbError))?;
        hasil.push(HeldCartSummary {
            cart_id,
            revision: info.revision,
            line_count,
            total: info.ringkasan.total.nilai(),
        });
    }
    Ok(hasil)
}

pub(super) fn cari_barcode_conn(
    conn: &rusqlite::Connection,
    barcode: &str,
    sekarang_ms: i64,
) -> Result<Option<HasilCariBarcode>, UiError> {
    struct BarisBarcode {
        pid_vec: Vec<u8>,
        sku: String,
        name: String,
        active: i64,
        price: Option<i64>,
    }

    let baris: Option<BarisBarcode> = conn
        .query_row(
            "SELECT p.product_id, p.sku, p.name, p.active,
                    (SELECT pr.amount FROM price pr
                     WHERE pr.product_id = p.product_id
                       AND pr.valid_from <= ?2
                       AND (pr.valid_to IS NULL OR ?2 < pr.valid_to)
                     ORDER BY pr.valid_from DESC
                     LIMIT 1)
             FROM barcode b
             JOIN product p ON p.product_id = b.product_id
             WHERE b.code = ?1",
            (barcode, sekarang_ms),
            |r| {
                Ok(BarisBarcode {
                    pid_vec: r.get(0)?,
                    sku: r.get(1)?,
                    name: r.get(2)?,
                    active: r.get(3)?,
                    price: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(peta_error_sqlite)?;

    let Some(b) = baris else {
        return Ok(None);
    };
    Ok(Some(HasilCariBarcode {
        product_id: vec_ke_16(&b.pid_vec)?,
        sku: b.sku,
        name: b.name,
        active: b.active != 0,
        price: b.price,
    }))
}

pub(super) fn cari_produk_berhalaman(
    conn: &rusqlite::Connection,
    query: &str,
    page: u32,
    sekarang_ms: i64,
) -> Result<SearchView, UiError> {
    let pola = format!("%{}%", query.trim());
    let limit = i64::from(UKURAN_HALAMAN_CARI) + 1;
    let offset = i64::from(page)
        .checked_mul(i64::from(UKURAN_HALAMAN_CARI))
        .ok_or_else(|| UiError::kode(UiErrorCode::ArithmeticOverflow))?;

    let mut stmt = conn
        .prepare(
            "SELECT p.product_id, p.sku, p.name,
                    (SELECT pr.amount FROM price pr
                     WHERE pr.product_id = p.product_id
                       AND pr.valid_from <= ?2
                       AND (pr.valid_to IS NULL OR ?2 < pr.valid_to)
                     ORDER BY pr.valid_from DESC
                     LIMIT 1)
             FROM product p
             WHERE p.active = 1
               AND (p.name LIKE ?1 COLLATE NOCASE OR p.sku LIKE ?1 COLLATE NOCASE)
             ORDER BY p.name COLLATE NOCASE ASC, p.sku ASC
             LIMIT ?3 OFFSET ?4",
        )
        .map_err(peta_error_sqlite)?;

    let rows = stmt
        .query_map((&pola, sekarang_ms, limit, offset), |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<i64>>(3)?,
            ))
        })
        .map_err(peta_error_sqlite)?;

    let mut items = Vec::with_capacity(usize::try_from(limit).unwrap_or(21));
    for row in rows {
        let (pid_vec, sku, name, price) = row.map_err(peta_error_sqlite)?;
        items.push(SearchItemView {
            product_id: vec_ke_16(&pid_vec)?,
            sku,
            name,
            price,
        });
    }

    let batas = usize::try_from(UKURAN_HALAMAN_CARI).unwrap_or(20);
    let has_next = items.len() > batas;
    if has_next {
        items.truncate(batas);
    }

    Ok(SearchView {
        query: query.to_owned(),
        page,
        page_size: UKURAN_HALAMAN_CARI,
        has_next,
        items,
    })
}

pub(super) fn baca_antrean_cetak(
    conn: &rusqlite::Connection,
) -> Result<Vec<PrintJobView>, UiError> {
    let mut stmt = conn
        .prepare(
            "SELECT pj.job_id, pj.sale_id, s.receipt_no, pj.state
             FROM print_job pj
             JOIN sale s ON s.sale_id = pj.sale_id
             WHERE pj.state = 'waiting'
             ORDER BY pj.rowid ASC",
        )
        .map_err(peta_error_sqlite)?;

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(peta_error_sqlite)?;

    let mut hasil = Vec::new();
    for row in rows {
        let (job_vec, sale_vec, receipt_no, state_str) = row.map_err(peta_error_sqlite)?;
        let state = match state_str.as_str() {
            "waiting" => StatusCetak::Waiting,
            "done" => StatusCetak::Done,
            "failed" => StatusCetak::Failed,
            _ => return Err(UiError::kode(UiErrorCode::DbError)),
        };
        hasil.push(PrintJobView {
            job_id: vec_ke_16(&job_vec)?,
            sale_id: vec_ke_16(&sale_vec)?,
            receipt_no,
            state,
        });
    }
    Ok(hasil)
}

pub(super) fn baca_struk_view(
    conn: &rusqlite::Connection,
    sale_id: &[u8; PANJANG_ID],
) -> Result<(i64, Vec<ReceiptLineView>), UiError> {
    let created_at_ms: i64 = conn
        .query_row(
            "SELECT created_at FROM sale WHERE sale_id = ?1 LIMIT 1",
            [&sale_id[..]],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?
        .ok_or_else(|| UiError::kode(UiErrorCode::SaleNotFound))?;

    let mut stmt = conn
        .prepare(
            "SELECT line_no, product_id, name, qty_milli, unit_price, discount, tax,
                    locked_subtotal_rp, unit_name
             FROM sale_line
             WHERE sale_id = ?1
             ORDER BY line_no ASC",
        )
        .map_err(peta_error_sqlite)?;

    let rows = stmt
        .query_map([&sale_id[..]], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, Option<i64>>(7)?,
                r.get::<_, Option<String>>(8)?,
            ))
        })
        .map_err(peta_error_sqlite)?;

    let mut lines = Vec::new();
    for row in rows {
        let (
            line_no,
            pid_vec,
            name,
            qty_milli,
            unit_price,
            discount,
            tax,
            locked_subtotal_rp,
            unit_name,
        ) = row.map_err(peta_error_sqlite)?;
        let rincian = if let Some(locked) = locked_subtotal_rp {
            hitung_rincian_baris(BarisKeranjang {
                jumlah: JumlahMilli::dari_i64(crate::uang::SKALA_MILLI),
                harga_satuan: Rupiah::dari_i64(locked),
                diskon: Diskon::Nominal(Rupiah::dari_i64(discount)),
            })
        } else {
            hitung_rincian_baris(BarisKeranjang {
                jumlah: JumlahMilli::dari_i64(qty_milli),
                harga_satuan: Rupiah::dari_i64(unit_price),
                diskon: Diskon::Nominal(Rupiah::dari_i64(discount)),
            })
        }
        .map_err(peta_error_uang)?;
        let line_total = rincian
            .total_baris
            .nilai()
            .checked_add(tax)
            .ok_or_else(|| UiError::kode(UiErrorCode::ArithmeticOverflow))?;
        lines.push(ReceiptLineView {
            line_no,
            product_id: vec_ke_16(&pid_vec)?,
            name,
            qty_milli,
            unit_price,
            discount,
            has_discount: discount > 0,
            tax,
            line_total,
            unit_name,
        });
    }

    Ok((created_at_ms, lines))
}

pub(super) fn ada_cetak_gagal(conn: &rusqlite::Connection) -> Result<bool, UiError> {
    let ada: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM print_job WHERE state = 'failed' LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    Ok(ada.is_some())
}

pub(super) fn vec_ke_16(slice: &[u8]) -> Result<[u8; PANJANG_ID], UiError> {
    <[u8; PANJANG_ID]>::try_from(slice).map_err(|_| UiError::kode(UiErrorCode::DbError))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{KunciDb, buka_db_memori};

    #[test]
    fn baca_struk_view_menampilkan_total_terkunci_dan_nama_satuan() {
        let db = buka_db_memori(&KunciDb::dari_bytes([0x55; 32])).unwrap();
        let uid = [1u8; 16];
        let sid = [2u8; 16];
        let sale_id = [3u8; 16];
        let pid = [4u8; 16];
        let unit_id = [5u8; 16];
        db.conn()
            .execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash) VALUES (?1, 'Kasir', 'cashier', 'h')",
                [&uid[..]],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO cash_session (session_id, business_date, cashier_id, opened_at, opening_cash)
                 VALUES (?1, 20261230, ?2, 1000, 0)",
                (&sid[..], &uid[..]),
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO sale (sale_id, session_id, device_seq, receipt_no, total, paid, change_due, created_at)
                 VALUES (?1, ?2, 1, 'T-1', 5000, 10000, 5000, 2000)",
                (&sale_id[..], &sid[..]),
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO sale_line
                 (sale_id, line_no, product_id, name, qty_milli, unit_price, discount, tax,
                  locked_subtotal_rp, unit_id, unit_name, conversion_milli)
                 VALUES (?1, 1, ?2, 'Gula Pasir', 278, 18000, 0, 0, 5000, ?3, 'Kg', 1000)",
                (&sale_id[..], &pid[..], &unit_id[..]),
            )
            .unwrap();

        let (_, lines) = baca_struk_view(db.conn(), &sale_id).unwrap();
        assert_eq!(lines.len(), 1);
        // 278 * 18.000 / 1.000 = 5.004, tetapi struk wajib menampilkan total terkunci = 5.000.
        assert_eq!(lines[0].line_total, 5_000);
        assert_eq!(lines[0].unit_name.as_deref(), Some("Kg"));
    }
}
