use super::baca::{
    baca_antrean_cetak, baca_daftar_keranjang_held, baca_daftar_pengguna_aktif,
    baca_identitas_perangkat, baca_sesi_view, baca_status_unduh_lokal, hitung_keranjang_terbuka,
};
use super::error::{UiError, peta_error_db, peta_error_penjualan};
use super::tipe::{
    AlertCode, AlertItem, AlertLevel, CartLineView, CartView, CashierView, SyncView, ViewState,
};
use super::{KonteksDalam, VERSI_KONTRAK_UI};
use crate::penjualan::{ErrorPenjualan, InfoKeranjang, StatusKeranjang, baca_keranjang};
use crate::sinkron_naik::baca_status_sinkron_lokal;

pub(super) fn susun_view_state(
    dalam: &KonteksDalam,
    jam: &dyn super::SumberJam,
) -> Result<ViewState, UiError> {
    let sekarang_ms = jam.sekarang_ms();
    let boot_ms = jam.boot_ms().map_err(|_| {
        UiError::dengan_detail(
            super::error::UiErrorCode::DeviceNotReady,
            "jam_monotonik_gagal".to_owned(),
        )
    })?;
    let conn = dalam.db.conn();
    let (store_code, device_code) = baca_identitas_perangkat(conn)?;
    let users = baca_daftar_pengguna_aktif(conn, sekarang_ms, boot_ms)?;
    let cashier = dalam.cashier.as_ref().map(|p| CashierView {
        user_id: p.user_id,
        name: p.name.clone(),
        role: p.role,
        hanya_tutup_shift: p.hanya_tutup_shift,
        boleh_kembali_ke_jual: !p.hanya_tutup_shift,
    });
    let session = baca_sesi_view(conn)?;
    let cart = match dalam.active_cart_id {
        Some(cart_id) => match baca_keranjang(&dalam.db, &cart_id) {
            Ok(info) if info.state == StatusKeranjang::Open => Some(ke_cart_view(info)),
            Ok(_) | Err(ErrorPenjualan::KeranjangTidakDitemukan) => None,
            Err(err) => return Err(peta_error_penjualan(err)),
        },
        None => None,
    };
    let held_carts = baca_daftar_keranjang_held(&dalam.db)?;
    let open_cart_count = hitung_keranjang_terbuka(conn)?;
    let status_sync = baca_status_sinkron_lokal(conn).map_err(peta_error_db)?;
    let print_queue = baca_antrean_cetak(conn)?;
    let online = dalam.connected_sync && status_sync.last_error_code.is_none();

    let mut alerts = Vec::new();
    if !online {
        alerts.push(AlertItem {
            level: AlertLevel::Info,
            code: AlertCode::OfflineMode,
        });
    }
    if status_sync.unsent_count > 0 {
        alerts.push(AlertItem {
            level: AlertLevel::Warning,
            code: AlertCode::UnsentCommands,
        });
    }
    if status_sync.held_status.is_some() {
        alerts.push(AlertItem {
            level: AlertLevel::Critical,
            code: AlertCode::SyncHeld,
        });
    }
    if dalam.has_print_failure {
        alerts.push(AlertItem {
            level: AlertLevel::Warning,
            code: AlertCode::PrintFailed,
        });
    }

    Ok(ViewState {
        versi_kontrak: VERSI_KONTRAK_UI,
        screen: dalam.screen,
        store_code,
        device_code,
        users,
        cashier,
        session,
        last_close: dalam.last_close.clone(),
        cart,
        held_carts,
        price_changes: dalam.last_price_changes.clone(),
        open_cart_count,
        payment: dalam.last_payment.clone(),
        search: dalam.last_search.clone(),
        sync: {
            let st_unduh = baca_status_unduh_lokal(dalam.db.conn())?;
            let err_unduh = st_unduh
                .downlink_last_error_db
                .or_else(|| dalam.downlink_error_memori.clone());
            let downlink_update_required = err_unduh.as_deref() == Some("UPDATE_REQUIRED");
            let tampilan = susun_teks_status_sinkron(InputStatusSinkron {
                online,
                connected: dalam.connected_sync,
                last_sync_at_ms: status_sync.last_sync_at_ms,
                held_status: status_sync.held_status.map(|s| s.ke_str()),
                last_error_code: status_sync.last_error_code.as_deref(),
                device_registered: st_unduh.device_registered,
                initial_sync_done: st_unduh.initial_sync_done,
                downlink_in_progress: dalam.downlink_in_progress,
                downlink_last_at_ms: st_unduh.downlink_last_at_ms,
                downlink_last_error_code: err_unduh.as_deref(),
                downlink_resyncing: st_unduh.downlink_resyncing,
                downlink_update_required,
            });
            SyncView {
                online,
                connected: dalam.connected_sync,
                sent_seq: status_sync.sent_seq,
                durable_seq: status_sync.durable_seq,
                unsent_count: status_sync.unsent_count,
                undurable_count: status_sync.undurable_count,
                last_sync_at_ms: status_sync.last_sync_at_ms,
                held_status: status_sync.held_status.map(|s| s.ke_str().to_owned()),
                last_error_code: status_sync.last_error_code,
                device_registered: st_unduh.device_registered,
                initial_sync_done: st_unduh.initial_sync_done,
                downlink_in_progress: dalam.downlink_in_progress,
                downlink_last_at_ms: st_unduh.downlink_last_at_ms,
                downlink_last_error_code: err_unduh,
                downlink_pages_done: dalam.downlink_pages_done,
                downlink_changes_done: dalam.downlink_changes_done,
                downlink_resyncing: st_unduh.downlink_resyncing,
                downlink_update_required,
                connection_label: tampilan.connection_label,
                connection_positive: tampilan.connection_positive,
                held_message: tampilan.held_message,
                show_connection_error_hint: tampilan.show_connection_error_hint,
                downlink_status_label: tampilan.downlink_status_label,
                downlink_banner_message: tampilan.downlink_banner_message,
            }
        },
        alerts,
        print_queue,
    })
}

/// Menentukan apakah klien sinkronisasi boleh dipasang ke mesin kasir.
/// Mode Latihan tidak pernah tersambung ke server toko.
#[must_use]
pub const fn boleh_pasang_klien_sinkron(
    sedang_mode_latihan: bool,
    device_registered: bool,
) -> bool {
    !sedang_mode_latihan && device_registered
}

struct InputStatusSinkron<'a> {
    online: bool,
    connected: bool,
    last_sync_at_ms: Option<i64>,
    held_status: Option<&'a str>,
    last_error_code: Option<&'a str>,
    device_registered: bool,
    initial_sync_done: bool,
    downlink_in_progress: bool,
    downlink_last_at_ms: Option<i64>,
    downlink_last_error_code: Option<&'a str>,
    downlink_resyncing: bool,
    downlink_update_required: bool,
}

struct TampilanStatusSinkron {
    connection_label: String,
    connection_positive: bool,
    held_message: Option<String>,
    show_connection_error_hint: bool,
    downlink_status_label: String,
    downlink_banner_message: Option<String>,
}

fn susun_teks_status_sinkron(s: InputStatusSinkron<'_>) -> TampilanStatusSinkron {
    let connection_label = if !s.connected {
        "Belum terhubung ke pusat Ata"
    } else if s.held_status.is_some() {
        "Pengiriman ditahan"
    } else if s.last_sync_at_ms.is_none() {
        "Menunggu kirim data pertama"
    } else if s.online {
        "Terhubung"
    } else {
        "Sedang offline"
    }
    .to_owned();

    let connection_positive = s.last_sync_at_ms.is_some() && s.online;

    let held_message = s.held_status.map(|status| {
        match status {
            "DEVICE_REJECTED" => {
                "Perangkat perlu didaftarkan ulang. Data di HP tetap aman dan tidak hilang."
            }
            "UNSUPPORTED_VERSION" => {
                "Aplikasi pusat Ata perlu diperbarui dulu sebelum catatan baru bisa dikirim."
            }
            _ => {
                "Ada catatan yang perlu diperiksa dulu sebelum pengiriman dilanjutkan. Anda tetap bisa berjualan seperti biasa."
            }
        }
        .to_owned()
    });

    let show_connection_error_hint = s.last_error_code.is_some() && s.held_status.is_none();

    let downlink_status_label = if !s.device_registered {
        "Menunggu pendaftaran perangkat"
    } else if s.downlink_update_required {
        "Aplikasi perlu diperbarui agar bisa mengambil data terbaru dari pusat Ata"
    } else if s.downlink_last_error_code == Some("EMPTY_RESYNC_DATA") {
        "Data barang dari pusat Ata kosong. Sementara pakai data lama, silakan hubungi tim Ata."
    } else if s.downlink_resyncing && s.initial_sync_done {
        "Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."
    } else if s.downlink_in_progress {
        "Sedang memperbarui data toko..."
    } else if s.downlink_last_error_code.is_some() {
        "Gagal memperbarui (dicoba lagi otomatis)"
    } else if !s.initial_sync_done {
        "Menyiapkan data toko..."
    } else if s.downlink_last_at_ms.is_some() {
        "Data toko sudah diperbarui"
    } else {
        "Menunggu pembaruan otomatis"
    }
    .to_owned();

    let downlink_banner_message = if s.downlink_update_required {
        Some(
            "Aplikasi perlu diperbarui agar bisa mengambil data terbaru dari pusat Ata. Penjualan tetap tersimpan aman."
                .to_owned(),
        )
    } else if s.downlink_last_error_code == Some("EMPTY_RESYNC_DATA") {
        Some(
            "Data barang dari pusat Ata kosong. Sementara pakai data lama, silakan hubungi tim Ata."
                .to_owned(),
        )
    } else if s.downlink_resyncing && s.initial_sync_done {
        Some(
            "Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."
                .to_owned(),
        )
    } else {
        None
    };

    TampilanStatusSinkron {
        connection_label,
        connection_positive,
        held_message,
        show_connection_error_hint,
        downlink_status_label,
        downlink_banner_message,
    }
}

pub(super) fn ke_cart_view(info: InfoKeranjang) -> CartView {
    let lines: Vec<CartLineView> = info
        .lines
        .into_iter()
        .map(|l| CartLineView {
            line_no: l.line_no,
            product_id: l.product_id,
            name: l.name,
            qty_milli: l.qty_milli,
            unit_price: l.unit_price,
            discount: l.discount,
            gross_amount: l.nilai_kotor,
            line_total: l.total_baris,
        })
        .collect();
    let total_discount = info.ringkasan.total_diskon.nilai();
    let tax = 0;
    let ready_to_pay = !lines.is_empty();
    let has_discount = total_discount > 0;
    let has_tax = tax > 0;
    CartView {
        cart_id: info.cart_id,
        sale_id: info.sale_id,
        revision: info.revision,
        state: info.state,
        lines,
        subtotal: info.ringkasan.subtotal.nilai(),
        discount_line: info.ringkasan.diskon_baris.nilai(),
        discount_cart: info.ringkasan.diskon_keranjang.nilai(),
        total_discount,
        tax,
        total: info.ringkasan.total.nilai(),
        has_discount,
        has_tax,
        has_adjustment: has_discount || has_tax,
        ready_to_pay,
    }
}

#[cfg(test)]
mod tests {
    use super::ke_cart_view;
    use crate::penjualan::{InfoBarisKeranjang, InfoKeranjang, StatusKeranjang};
    use crate::uang::{RingkasanKeranjang, Rupiah};

    #[test]
    fn flag_tampilan_cart_view_kosong_normal_dan_diskon() {
        let kosong = ke_cart_view(InfoKeranjang {
            cart_id: [1; 16],
            sale_id: [2; 16],
            revision: 1,
            state: StatusKeranjang::Open,
            discount: 0,
            lines: Vec::new(),
            ringkasan: RingkasanKeranjang {
                subtotal: Rupiah::NOL,
                diskon_baris: Rupiah::NOL,
                setelah_diskon_baris: Rupiah::NOL,
                diskon_keranjang: Rupiah::NOL,
                total_diskon: Rupiah::NOL,
                total: Rupiah::NOL,
            },
        });
        assert!(!kosong.ready_to_pay);
        assert!(!kosong.has_discount);
        assert!(!kosong.has_tax);
        assert!(!kosong.has_adjustment);

        let dengan_diskon = ke_cart_view(InfoKeranjang {
            cart_id: [1; 16],
            sale_id: [2; 16],
            revision: 2,
            state: StatusKeranjang::Open,
            discount: 500,
            lines: vec![InfoBarisKeranjang {
                line_no: 1,
                product_id: [3; 16],
                name: "Gula Pasir".to_owned(),
                qty_milli: 1_000,
                unit_price: 10_000,
                discount: 0,
                nilai_kotor: 10_000,
                total_baris: 10_000,
                locked_subtotal_rp: None,
                unit_id: None,
                unit_name: None,
                conversion_milli: None,
            }],
            ringkasan: RingkasanKeranjang {
                subtotal: Rupiah::dari_i64(10_000),
                diskon_baris: Rupiah::NOL,
                setelah_diskon_baris: Rupiah::dari_i64(10_000),
                diskon_keranjang: Rupiah::dari_i64(500),
                total_diskon: Rupiah::dari_i64(500),
                total: Rupiah::dari_i64(9_500),
            },
        });
        assert!(dengan_diskon.ready_to_pay);
        assert!(dengan_diskon.has_discount);
        assert!(!dengan_diskon.has_tax);
        assert!(dengan_diskon.has_adjustment);
    }

    fn dasar_sync() -> super::InputStatusSinkron<'static> {
        super::InputStatusSinkron {
            online: true,
            connected: true,
            last_sync_at_ms: Some(1_700_000_000_000),
            held_status: None,
            last_error_code: None,
            device_registered: true,
            initial_sync_done: true,
            downlink_in_progress: false,
            downlink_last_at_ms: Some(1_700_000_000_000),
            downlink_last_error_code: None,
            downlink_resyncing: false,
            downlink_update_required: false,
        }
    }

    #[test]
    fn boleh_pasang_klien_sinkron_empat_kombinasi() {
        assert!(!super::boleh_pasang_klien_sinkron(true, false));
        assert!(!super::boleh_pasang_klien_sinkron(true, true));
        assert!(!super::boleh_pasang_klien_sinkron(false, false));
        assert!(super::boleh_pasang_klien_sinkron(false, true));
    }

    #[test]
    fn teks_koneksi_dan_held_sesuai_urutan_prioritas() {
        // Prioritas 1: !connected mengalahkan held_status, last_sync_at_ms, dan online.
        // Catatan Kotlin origin/main LayarStatusSinkron.kt:140 (connection_positive)
        // dan :164 (show_connection_error_hint) TIDAK memeriksa sync.connected.
        let mut s = dasar_sync();
        s.connected = false;
        s.held_status = Some("DEVICE_REJECTED");
        s.last_error_code = Some("TIMEOUT");
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.connection_label, "Belum terhubung ke pusat Ata");
        assert!(h.connection_positive);
        assert!(!h.show_connection_error_hint);
        assert_eq!(
            h.held_message.as_deref(),
            Some("Perangkat perlu didaftarkan ulang. Data di HP tetap aman dan tidak hilang.")
        );

        // !connected + last_error_code + tanpa held_status -> hint error tetap muncul (sama dengan Kotlin :164).
        let mut s = dasar_sync();
        s.connected = false;
        s.last_error_code = Some("TIMEOUT");
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.connection_label, "Belum terhubung ke pusat Ata");
        assert!(h.connection_positive);
        assert!(h.show_connection_error_hint);
        assert_eq!(h.held_message, None);

        // !connected + online=false + last_sync_at_ms=None.
        let mut s = dasar_sync();
        s.connected = false;
        s.online = false;
        s.last_sync_at_ms = None;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.connection_label, "Belum terhubung ke pusat Ata");
        assert!(!h.connection_positive);
        assert!(!h.show_connection_error_hint);
        assert_eq!(h.held_message, None);

        // Prioritas 2: held_status mengalahkan last_sync_at_ms == None & online.
        let mut s = dasar_sync();
        s.held_status = Some("UNSUPPORTED_VERSION");
        s.last_sync_at_ms = None;
        s.last_error_code = Some("TIMEOUT");
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.connection_label, "Pengiriman ditahan");
        assert!(!h.connection_positive);
        assert!(!h.show_connection_error_hint);
        assert_eq!(
            h.held_message.as_deref(),
            Some("Aplikasi pusat Ata perlu diperbarui dulu sebelum catatan baru bisa dikirim.")
        );

        // held_status ada tetapi last_error_code = None -> show_connection_error_hint = false.
        let mut s = dasar_sync();
        s.held_status = Some("QUARANTINED");
        let h = super::susun_teks_status_sinkron(s);
        assert!(!h.show_connection_error_hint);
        assert_eq!(
            h.held_message.as_deref(),
            Some(
                "Ada catatan yang perlu diperiksa dulu sebelum pengiriman dilanjutkan. Anda tetap bisa berjualan seperti biasa."
            )
        );

        // Prioritas 3: last_sync_at_ms == None mengalahkan online == true.
        let mut s = dasar_sync();
        s.last_sync_at_ms = None;
        s.last_error_code = Some("TIMEOUT");
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.connection_label, "Menunggu kirim data pertama");
        assert!(!h.connection_positive);
        assert!(h.show_connection_error_hint);
        assert_eq!(h.held_message, None);

        // Prioritas 3b: last_sync_at_ms == None mengalahkan online == false ("Sedang offline").
        let mut s = dasar_sync();
        s.last_sync_at_ms = None;
        s.online = false;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.connection_label, "Menunggu kirim data pertama");
        assert!(!h.connection_positive);
        assert!(!h.show_connection_error_hint);
        assert_eq!(h.held_message, None);

        // Prioritas 4 & 5: Terhubung vs Sedang offline.
        let h = super::susun_teks_status_sinkron(dasar_sync());
        assert_eq!(h.connection_label, "Terhubung");
        assert!(h.connection_positive);
        assert!(!h.show_connection_error_hint);
        assert_eq!(h.held_message, None);

        let mut s = dasar_sync();
        s.online = false;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.connection_label, "Sedang offline");
        assert!(!h.connection_positive);
        assert!(!h.show_connection_error_hint);
        assert_eq!(h.held_message, None);
    }

    #[test]
    fn teks_status_unduh_dan_banner_sesuai_urutan_prioritas() {
        // !device_registered
        let mut s = dasar_sync();
        s.device_registered = false;
        s.downlink_update_required = true;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.downlink_status_label, "Menunggu pendaftaran perangkat");
        assert_eq!(
            h.downlink_banner_message.as_deref(),
            Some(
                "Aplikasi perlu diperbarui agar bisa mengambil data terbaru dari pusat Ata. Penjualan tetap tersimpan aman."
            )
        );

        // downlink_update_required mengalahkan EMPTY_RESYNC_DATA & resyncing.
        let mut s = dasar_sync();
        s.downlink_update_required = true;
        s.downlink_last_error_code = Some("EMPTY_RESYNC_DATA");
        s.downlink_resyncing = true;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(
            h.downlink_status_label,
            "Aplikasi perlu diperbarui agar bisa mengambil data terbaru dari pusat Ata"
        );
        assert_eq!(
            h.downlink_banner_message.as_deref(),
            Some(
                "Aplikasi perlu diperbarui agar bisa mengambil data terbaru dari pusat Ata. Penjualan tetap tersimpan aman."
            )
        );

        // EMPTY_RESYNC_DATA mengalahkan resyncing & in_progress.
        let mut s = dasar_sync();
        s.downlink_last_error_code = Some("EMPTY_RESYNC_DATA");
        s.downlink_resyncing = true;
        s.downlink_in_progress = true;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(
            h.downlink_status_label,
            "Data barang dari pusat Ata kosong. Sementara pakai data lama, silakan hubungi tim Ata."
        );
        assert_eq!(
            h.downlink_banner_message.as_deref(),
            Some(
                "Data barang dari pusat Ata kosong. Sementara pakai data lama, silakan hubungi tim Ata."
            )
        );

        // resyncing && initial_sync_done mengalahkan in_progress.
        let mut s = dasar_sync();
        s.downlink_resyncing = true;
        s.downlink_in_progress = true;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(
            h.downlink_status_label,
            "Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."
        );
        assert_eq!(
            h.downlink_banner_message.as_deref(),
            Some("Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah.")
        );

        // resyncing && !initial_sync_done -> jatuh ke "Menyiapkan data toko...", banner None.
        let mut s = dasar_sync();
        s.downlink_resyncing = true;
        s.initial_sync_done = false;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.downlink_status_label, "Menyiapkan data toko...");
        assert_eq!(h.downlink_banner_message, None);

        // downlink_in_progress mengalahkan error lain dan !initial_sync_done.
        let mut s = dasar_sync();
        s.downlink_in_progress = true;
        s.downlink_last_error_code = Some("TIMEOUT");
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.downlink_status_label, "Sedang memperbarui data toko...");
        assert_eq!(h.downlink_banner_message, None);

        let mut s = dasar_sync();
        s.downlink_in_progress = true;
        s.initial_sync_done = false;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.downlink_status_label, "Sedang memperbarui data toko...");
        assert_eq!(h.downlink_banner_message, None);

        // error unduh lain mengalahkan !initial_sync_done dan tidak menampilkan banner resync.
        let mut s = dasar_sync();
        s.downlink_last_error_code = Some("TIMEOUT");
        s.downlink_resyncing = true;
        s.initial_sync_done = false;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(
            h.downlink_status_label,
            "Gagal memperbarui (dicoba lagi otomatis)"
        );
        assert_eq!(h.downlink_banner_message, None);

        // !initial_sync_done
        let mut s = dasar_sync();
        s.initial_sync_done = false;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.downlink_status_label, "Menyiapkan data toko...");
        assert_eq!(h.downlink_banner_message, None);

        // Sudah pernah unduh vs belum pernah unduh.
        let h = super::susun_teks_status_sinkron(dasar_sync());
        assert_eq!(h.downlink_status_label, "Data toko sudah diperbarui");
        assert_eq!(h.downlink_banner_message, None);

        let mut s = dasar_sync();
        s.downlink_last_at_ms = None;
        let h = super::susun_teks_status_sinkron(s);
        assert_eq!(h.downlink_status_label, "Menunggu pembaruan otomatis");
        assert_eq!(h.downlink_banner_message, None);
    }
}
