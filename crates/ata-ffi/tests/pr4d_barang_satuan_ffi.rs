#![cfg(feature = "dev-seed")]
//! Tes integrasi UniFFI `4C.1 PR-4d`:
//! - `simpan_barang_baru` lewat `FfiMesinKasir`, tutup, buka ulang -> barang & satuan tetap ada.
//! - `hitung_beli_nominal_ffi` (Rp 5.000 pada Rp 18.000/kg -> 278 gram, tolak `allow_fraction = false`).
//! - `tambah_baris_jual_satuan` + bayar tunai -> struk menampilkan `total = 5.000` dan `unit_name = "Kg"`.
//! - Masukan mengandung `harga_setor` ditolak rapi tanpa panic.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ata_core::perintah::hash_awal;
use ata_ffi::barang_satuan::{
    FfiBarangBaruInput, FfiSatuanInput, FfiTambahBarisSatuanInput, hitung_beli_nominal_ffi,
};
use ata_ffi::{FfiAction, FfiMesinKasir, FfiPembuatId, FfiSumberJam};

struct JamUji;
impl FfiSumberJam for JamUji {
    fn sekarang_ms(&self) -> i64 {
        1_700_000_000_000
    }
    fn tanggal_bisnis(&self) -> u32 {
        20261230
    }
}

struct IdUji(AtomicU64);
impl FfiPembuatId for IdUji {
    fn id_baru(&self) -> Vec<u8> {
        let n = self.0.fetch_add(1, Ordering::SeqCst);
        let mut out = [0u8; 16];
        out[8..16].copy_from_slice(&n.to_be_bytes());
        out.to_vec()
    }
}

fn id(n: u8) -> Vec<u8> {
    vec![n; 16]
}

#[test]
fn ffi_simpan_barang_tutup_buka_dan_jual_nominal_5000() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("uji_pr4d.db");
    let db_str = db_path.to_string_lossy().to_string();
    let kunci = vec![0x33u8; 32];

    // 1) Hitung nominal lewat FFI.
    let hitung = hitung_beli_nominal_ffi(5_000, 18_000, "Kg".to_owned(), 1_000, true)
        .expect("hitung nominal");
    assert_eq!(hitung.qty_milli, 278);
    assert_eq!(hitung.subtotal_terkunci_rp, 5_000);
    assert!(hitung_beli_nominal_ffi(5_000, 18_000, "Dus".to_owned(), 1_000, false).is_err());

    // 2) Buka FfiMesinKasir, inisialisasi dev seed, simpan barang baru, lalu tutup.
    {
        let mesin = FfiMesinKasir::buka(
            db_str.clone(),
            kunci.clone(),
            Arc::new(JamUji),
            Arc::new(IdUji(AtomicU64::new(100))),
            1,
        )
        .expect("buka mesin");
        mesin.isi_data_contoh_dev().expect("isi dev");

        let _ = mesin
            .simpan_barang_baru(FfiBarangBaruInput {
                command_id: id(140),
                actor_user_id: id(10),
                product_id: id(150),
                sku: "GULA-FFI".to_owned(),
                name: "Gula Pasir FFI".to_owned(),
                barcodes: vec!["899000123".to_owned()],
                ownership_kind: "milik_sendiri".to_owned(),
                primary_location: "Rak A1".to_owned(),
                backup_location: "Gudang B1".to_owned(),
                track_expiry: true,
                expiry_alert_days: Some(30),
                max_shrink_bps: None,
                min_stock_milli: 0,
                occurred_at_ms: 1_700_000_001_000,
                business_date: 20261230,
                catalog_version: 1,
                units: vec![
                    FfiSatuanInput {
                        unit_id: id(151),
                        unit_name: "Kg".to_owned(),
                        conversion_milli: 1_000,
                        barcode: None,
                        sell_price_rp: Some(18_000),
                        is_base: true,
                        active: true,
                        allow_fraction: true,
                    },
                    FfiSatuanInput {
                        unit_id: id(152),
                        unit_name: "Karung 25kg".to_owned(),
                        conversion_milli: 25_000,
                        barcode: None,
                        sell_price_rp: Some(440_000),
                        is_base: false,
                        active: true,
                        allow_fraction: false,
                    },
                ],
            })
            .expect("simpan barang via FFI");

        // Pastikan harga_setor ditolak rapi.
        assert!(
            mesin
                .simpan_barang_baru(FfiBarangBaruInput {
                    command_id: id(141),
                    actor_user_id: id(10),
                    product_id: id(160),
                    sku: "BAD-FFI".to_owned(),
                    name: "harga_setor rahasia".to_owned(),
                    barcodes: vec![],
                    ownership_kind: String::new(),
                    primary_location: String::new(),
                    backup_location: String::new(),
                    track_expiry: false,
                    expiry_alert_days: None,
                    max_shrink_bps: None,
                    min_stock_milli: 0,
                    occurred_at_ms: 1_700_000_002_000,
                    business_date: 20261230,
                    catalog_version: 1,
                    units: vec![FfiSatuanInput {
                        unit_id: id(161),
                        unit_name: "Pcs".to_owned(),
                        conversion_milli: 1_000,
                        barcode: None,
                        sell_price_rp: Some(1_000),
                        is_base: true,
                        active: true,
                        allow_fraction: false,
                    }],
                })
                .is_err()
        );
        // Pastikan variabel tidak menimbulkan warning unused import.
        let _ = hash_awal(&[1u8; 16], &[2u8; 16]);
    }

    // 3) Buka ulang FfiMesinKasir -> barang & 2 satuannya tetap ada.
    let mesin = FfiMesinKasir::buka(
        db_str,
        kunci,
        Arc::new(JamUji),
        Arc::new(IdUji(AtomicU64::new(200))),
        1,
    )
    .expect("buka ulang mesin");
    let daftar = mesin.daftar_barang_dengan_satuan().expect("daftar barang");
    let gula = daftar
        .iter()
        .find(|p| p.sku == "GULA-FFI")
        .expect("gula harus masih ada sesudah buka ulang");
    assert_eq!(gula.units.len(), 2);

    // 4) Buka kasir pakai user dev seed, buat keranjang, tambah nominal Rp 5.000 (278 gram), bayar.
    let st = mesin.state_saat_ini().expect("state");
    let user_id = st
        .users
        .iter()
        .find(|u| u.name.contains("Siti"))
        .expect("user Siti")
        .user_id
        .clone();
    let _ = mesin
        .dispatch(FfiAction::Login {
            user_id,
            pin: "123456".to_owned(),
        })
        .expect("login");
    let _ = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 100_000,
        })
        .expect("buka kasir");
    let st = mesin
        .buat_keranjang_satuan(id(170), id(171))
        .expect("buat keranjang satuan");
    let cart = st.cart.expect("keranjang baru");
    let st = mesin
        .tambah_baris_jual_satuan(FfiTambahBarisSatuanInput {
            cart_id: cart.cart_id,
            expected_revision: cart.revision,
            product_id: gula.product_id.clone(),
            unit_id: id(151),
            unit_name: "Kg".to_owned(),
            conversion_milli: 1_000,
            qty_milli: 278,
            unit_price: 18_000,
            locked_subtotal_rp: Some(5_000),
        })
        .expect("tambah nominal");
    let cart = st.cart.expect("keranjang sesudah tambah");
    assert_eq!(cart.total, 5_000);

    let st = mesin
        .dispatch(FfiAction::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 10_000,
        })
        .expect("bayar tunai");
    let bayar = st.payment.expect("hasil pembayaran");
    assert_eq!(bayar.total, 5_000);
    assert_eq!(bayar.change_due, 5_000);
    assert_eq!(bayar.lines[0].unit_name.as_deref(), Some("Kg"));
    assert_eq!(bayar.lines[0].line_total, 5_000);
}
