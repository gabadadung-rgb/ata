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
    sekarang_ms: i64,
) -> Result<ViewState, UiError> {
    let conn = dalam.db.conn();
    let (store_code, device_code) = baca_identitas_perangkat(conn)?;
    let users = baca_daftar_pengguna_aktif(conn, sekarang_ms)?;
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
            }
        },
        alerts,
        print_queue,
    })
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
}
