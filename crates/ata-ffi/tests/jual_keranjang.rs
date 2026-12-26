#![cfg(feature = "dev-seed")]

use std::sync::{Arc, Mutex};

use ata_ffi::{
    FfiAction, FfiMesinKasir, FfiPembuatId, FfiScreen, FfiStatusKeranjang, FfiSumberJam,
    FfiUiErrorCode,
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

fn buka_dan_masuk(path: &std::path::Path, kunci: Vec<u8>) -> Result<Arc<FfiMesinKasir>, String> {
    let jam = Arc::new(JamTes {
        ms: 1_700_000_000_000,
        tanggal: 20_261_225,
    });
    let id_gen = Arc::new(IdTes(Mutex::new(2_000)));
    let mesin = FfiMesinKasir::buka(path.to_string_lossy().into_owned(), kunci, jam, id_gen, 1)
        .map_err(|e| e.to_string())?;
    mesin.isi_data_contoh_dev().map_err(|e| e.to_string())?;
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
    Ok(mesin)
}

#[test]
fn alur_jual_cari_pindai_keranjang_tahan_dan_pulih_setelah_buka_ulang() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ata_jual.db");
    let kunci = vec![7u8; 32];

    let mesin = buka_dan_masuk(&path, kunci.clone()).unwrap();
    let st_sesi = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 150_000,
        })
        .unwrap();
    assert_eq!(st_sesi.screen, FfiScreen::Jual);

    // Cari semua produk contoh (query kosong).
    let st_cari = mesin
        .dispatch(FfiAction::Search {
            query: String::new(),
            page: 0,
        })
        .unwrap();
    assert!(st_cari.search.items.len() >= 4);

    // Pindai barcode contoh pertama 2 kali -> tetap 1 baris dengan qty 2 (2.000 perseribu).
    let _ = mesin
        .dispatch(FfiAction::Scan {
            barcode: "8991001000011".to_owned(),
        })
        .unwrap();
    let st_scan = mesin
        .dispatch(FfiAction::Scan {
            barcode: "8991001000011".to_owned(),
        })
        .unwrap();
    let cart1 = st_scan.cart.unwrap();
    assert_eq!(cart1.state, FfiStatusKeranjang::Open);
    assert_eq!(cart1.lines.len(), 1);
    assert_eq!(cart1.lines[0].qty_milli, 2_000);
    assert_eq!(cart1.total, 5_000);

    // Tambah produk lain dari hasil pencarian (qty 1,5 = 1.500 perseribu).
    let produk_beras = st_cari
        .search
        .items
        .iter()
        .find(|p| p.sku == "BRS-01")
        .unwrap();
    let st_add = mesin
        .dispatch(FfiAction::AddItem {
            product_id: produk_beras.product_id.clone(),
            qty_milli: 1_500,
        })
        .unwrap();
    let cart2 = st_add.cart.unwrap();
    assert_eq!(cart2.lines.len(), 2);
    assert_eq!(cart2.subtotal, 5_000 + 22_500);
    assert_eq!(cart2.total, 27_500);

    // Ubah jumlah baris pertama menjadi 3 (3.000 perseribu).
    let rev_lama = cart2.revision;
    let st_qty = mesin
        .dispatch(FfiAction::SetQty {
            line_no: cart2.lines[0].line_no,
            qty_milli: 3_000,
            revision: rev_lama,
        })
        .unwrap();
    let cart3 = st_qty.cart.unwrap();
    assert_eq!(cart3.lines[0].line_total, 7_500);
    assert_eq!(cart3.total, 30_000);

    // Revisi lama wajib ditolak (StaleCart).
    let err_stale = mesin
        .dispatch(FfiAction::SetQty {
            line_no: cart3.lines[0].line_no,
            qty_milli: 4_000,
            revision: rev_lama,
        })
        .unwrap_err();
    assert_eq!(err_stale.code(), FfiUiErrorCode::StaleCart);

    // Tahan keranjang (HoldCart) -> keranjang aktif kosong, muncul di held_carts.
    let st_hold = mesin
        .dispatch(FfiAction::HoldCart {
            cart_id: cart3.cart_id.clone(),
            revision: cart3.revision,
        })
        .unwrap();
    assert!(st_hold.cart.is_none());
    assert_eq!(st_hold.held_carts.len(), 1);
    assert_eq!(st_hold.held_carts[0].total, 30_000);

    // Lanjutkan keranjang (ResumeCart).
    let held = &st_hold.held_carts[0];
    let st_resume = mesin
        .dispatch(FfiAction::ResumeCart {
            cart_id: held.cart_id.clone(),
            revision: held.revision,
        })
        .unwrap();
    assert!(st_resume.held_carts.is_empty());
    let cart4 = st_resume.cart.unwrap();
    assert_eq!(cart4.total, 30_000);

    // Hapus baris kedua -> total tersisa Rp 7.500.
    let st_hapus = mesin
        .dispatch(FfiAction::RemoveLine {
            line_no: cart4.lines[1].line_no,
            revision: cart4.revision,
        })
        .unwrap();
    let cart5 = st_hapus.cart.unwrap();
    assert_eq!(cart5.lines.len(), 1);
    assert_eq!(cart5.total, 7_500);

    // Simulasi tutup paksa aplikasi: tutup mesin dan buka ulang DB yang sama.
    drop(mesin);
    let mesin2 = buka_dan_masuk(&path, kunci).unwrap();
    let st_pulih = mesin2.state_saat_ini().unwrap();
    assert_eq!(st_pulih.screen, FfiScreen::Jual);
    let cart_pulih = st_pulih.cart.unwrap();
    assert_eq!(cart_pulih.lines.len(), 1);
    assert_eq!(cart_pulih.total, 7_500);

    // Batalkan keranjang (DropCart) -> keranjang aktif kosong.
    let st_drop = mesin2
        .dispatch(FfiAction::DropCart {
            cart_id: cart_pulih.cart_id,
            revision: cart_pulih.revision,
        })
        .unwrap();
    assert!(st_drop.cart.is_none());
    assert!(st_drop.held_carts.is_empty());
}

#[test]
fn kasus_salah_jual_dan_id_rusak_ditolak_dengan_kode_tetap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ata_jual_err.db");
    let mesin = buka_dan_masuk(&path, vec![8u8; 32]).unwrap();
    let _ = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 100_000,
        })
        .unwrap();

    // Barcode kosong -> InvalidInput.
    let err_kosong = mesin
        .dispatch(FfiAction::Scan {
            barcode: "   ".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_kosong.code(), FfiUiErrorCode::InvalidInput);

    // Barcode tidak ada -> ProductNotFound.
    let err_hilang = mesin
        .dispatch(FfiAction::Scan {
            barcode: "0000000000000".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_hilang.code(), FfiUiErrorCode::ProductNotFound);

    // product_id bukan 16 byte -> InvalidInput.
    let err_pid = mesin
        .dispatch(FfiAction::AddItem {
            product_id: vec![1u8; 8],
            qty_milli: 1_000,
        })
        .unwrap_err();
    assert_eq!(err_pid.code(), FfiUiErrorCode::InvalidInput);

    // cart_id bukan 16 byte -> InvalidInput.
    let err_cid = mesin
        .dispatch(FfiAction::HoldCart {
            cart_id: vec![1u8; 4],
            revision: 1,
        })
        .unwrap_err();
    assert_eq!(err_cid.code(), FfiUiErrorCode::InvalidInput);
}
