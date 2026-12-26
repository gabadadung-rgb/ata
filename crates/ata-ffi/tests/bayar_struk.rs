#![cfg(feature = "dev-seed")]

use std::sync::{Arc, Mutex};

use ata_ffi::{
    FfiAction, FfiMesinKasir, FfiPembuatId, FfiScreen, FfiStatusCetak, FfiSumberJam, FfiUiErrorCode,
};

struct JamTes {
    ms: i64,
    tanggal: u32,
}

impl FfiSumberJam for JamTes {
    fn sekarang_ms(&self) -> i64 {
        self.ms
    }

    fn tanggal_bisnis(&self) -> u32 {
        self.tanggal
    }
}

struct IdTes(Mutex<u128>);

impl FfiPembuatId for IdTes {
    fn id_baru(&self) -> Vec<u8> {
        let Ok(mut g) = self.0.lock() else {
            return vec![0u8; 16];
        };
        let val = *g;
        *g = g.saturating_add(1);
        val.to_be_bytes().to_vec()
    }
}

fn siapkan_mesin_siap_jual(path: &std::path::Path) -> Result<Arc<FfiMesinKasir>, String> {
    let jam = Arc::new(JamTes {
        ms: 1_700_000_000_000,
        tanggal: 20_261_225,
    });
    let id_gen = Arc::new(IdTes(Mutex::new(5_000)));
    let mesin = FfiMesinKasir::buka(
        path.to_string_lossy().into_owned(),
        vec![9u8; 32],
        jam,
        id_gen,
        1,
    )
    .map_err(|e| e.to_string())?;
    mesin.isi_data_contoh_dev().map_err(|e| e.to_string())?;

    let awal = mesin.state_saat_ini().map_err(|e| e.to_string())?;
    let siti = awal
        .users
        .iter()
        .find(|u| u.name.starts_with("Siti"))
        .ok_or_else(|| "akun Siti tidak ditemukan".to_owned())?;
    let _ = mesin
        .dispatch(FfiAction::Login {
            user_id: siti.user_id.clone(),
            pin: "123456".to_owned(),
        })
        .map_err(|e| e.to_string())?;
    let _ = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 100_000,
        })
        .map_err(|e| e.to_string())?;
    Ok(mesin)
}

#[test]
fn alur_bayar_tunai_struk_dan_ketuk_ganda_satu_struk() {
    let dir = tempfile::tempdir().unwrap();
    let mesin = siapkan_mesin_siap_jual(&dir.path().join("ata_bayar.db")).unwrap();

    // Keranjang kosong tidak boleh masuk layar Bayar.
    let err_kosong = mesin
        .dispatch(FfiAction::Navigate {
            screen: FfiScreen::Bayar,
        })
        .unwrap_err();
    assert_eq!(err_kosong.code(), FfiUiErrorCode::CartEmpty);

    // Pindai Kopi (Rp 2.500) x 2 = Rp 5.000, lalu Minyak Goreng (Rp 18.000) x 1 -> total Rp 23.000.
    let _ = mesin
        .dispatch(FfiAction::Scan {
            barcode: "8991001000011".to_owned(),
        })
        .unwrap();
    let _ = mesin
        .dispatch(FfiAction::Scan {
            barcode: "8991001000011".to_owned(),
        })
        .unwrap();
    let st_jual = mesin
        .dispatch(FfiAction::Scan {
            barcode: "8991001000042".to_owned(),
        })
        .unwrap();
    let cart = st_jual.cart.unwrap();
    assert_eq!(cart.total, 23_000);
    assert_eq!(cart.lines.len(), 2);

    // Pindah ke layar Bayar.
    let st_bayar = mesin
        .dispatch(FfiAction::Navigate {
            screen: FfiScreen::Bayar,
        })
        .unwrap();
    assert_eq!(st_bayar.screen, FfiScreen::Bayar);
    assert!(st_bayar.payment.is_none());

    // Uang kurang wajib ditolak.
    let err_kurang = mesin
        .dispatch(FfiAction::PayCash {
            cart_id: cart.cart_id.clone(),
            revision: cart.revision,
            paid: 20_000,
        })
        .unwrap_err();
    assert_eq!(err_kurang.code(), FfiUiErrorCode::InsufficientPayment);

    // cart_id panjang bukan 16 byte ditolak tanpa panic.
    let err_id = mesin
        .dispatch(FfiAction::PayCash {
            cart_id: vec![1, 2, 3],
            revision: cart.revision,
            paid: 50_000,
        })
        .unwrap_err();
    assert_eq!(err_id.code(), FfiUiErrorCode::InvalidInput);

    // Bayar tunai Rp 50.000 -> kembalian Rp 27.000, rincian struk 2 baris, antrean cetak 1.
    let st_lunas = mesin
        .dispatch(FfiAction::PayCash {
            cart_id: cart.cart_id.clone(),
            revision: cart.revision,
            paid: 50_000,
        })
        .unwrap();
    assert_eq!(st_lunas.screen, FfiScreen::Bayar);
    assert!(st_lunas.cart.is_none());
    let struk1 = st_lunas.payment.unwrap();
    assert_eq!(struk1.total, 23_000);
    assert_eq!(struk1.paid, 50_000);
    assert_eq!(struk1.change_due, 27_000);
    assert!(!struk1.already_paid);
    assert_eq!(struk1.created_at_ms, 1_700_000_000_000);
    assert_eq!(struk1.lines.len(), 2);
    assert_eq!(struk1.lines[0].line_total, 5_000);
    assert_eq!(struk1.lines[1].line_total, 18_000);
    assert_eq!(st_lunas.print_queue.len(), 1);
    assert_eq!(st_lunas.print_queue[0].state, FfiStatusCetak::Waiting);
    assert_eq!(st_lunas.print_queue[0].receipt_no, struk1.receipt_no);

    // Ketuk ganda PayCash untuk cart_id yang sama -> tetap satu struk (idempoten).
    let st_ulang = mesin
        .dispatch(FfiAction::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 50_000,
        })
        .unwrap();
    let struk2 = st_ulang.payment.unwrap();
    assert_eq!(struk2.sale_id, struk1.sale_id);
    assert_eq!(struk2.receipt_no, struk1.receipt_no);
    assert_eq!(struk2.lines, struk1.lines);
    assert!(struk2.already_paid);
    assert_eq!(st_ulang.print_queue.len(), 1);

    // Kembali ke Jual untuk transaksi baru.
    let st_baru = mesin
        .dispatch(FfiAction::Navigate {
            screen: FfiScreen::Jual,
        })
        .unwrap();
    assert_eq!(st_baru.screen, FfiScreen::Jual);
}
