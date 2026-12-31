#![cfg(feature = "dev-seed")]
//! Tes integrasi UniFFI PR-2.3:
//! - Memicu seluruh 7 `FfiUiErrorCode` baru lewat fungsi FFI asli.
//! - Memastikan SKU dan barcode kembar mengembalikan `InvalidInput` dengan detail jelas,
//!   bukan `DbError`.
//! - Memastikan error SQLite asli tetap `DbError` dengan `detail == None`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ata_core::db::{KunciDb, buka_db};
use ata_ffi::barang_satuan::{
    FfiBarangBaruInput, FfiSatuanInput, FfiTambahBarisSatuanInput, hitung_beli_nominal_ffi,
};
use ata_ffi::{FfiAction, FfiMesinKasir, FfiPembuatId, FfiSumberJam, FfiUiError, FfiUiErrorCode};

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

fn barang_ffi(
    command_id: u8,
    product_id: u8,
    sku: &str,
    name: &str,
    barcode: &str,
    unit_base_id: u8,
    unit_karung_id: u8,
) -> FfiBarangBaruInput {
    FfiBarangBaruInput {
        command_id: id(command_id),
        product_id: id(product_id),
        sku: sku.to_owned(),
        name: name.to_owned(),
        barcodes: vec![barcode.to_owned()],
        ownership_kind: "milik_sendiri".to_owned(),
        primary_location: "Rak A1".to_owned(),
        backup_location: "Gudang B1".to_owned(),
        track_expiry: false,
        expiry_alert_days: None,
        max_shrink_bps: None,
        min_stock_milli: 0,
        catalog_version: 1,
        units: vec![
            FfiSatuanInput {
                unit_id: id(unit_base_id),
                unit_name: "Kg".to_owned(),
                conversion_milli: 1_000,
                barcode: None,
                sell_price_rp: Some(18_000),
                is_base: true,
                active: true,
                allow_fraction: true,
            },
            FfiSatuanInput {
                unit_id: id(unit_karung_id),
                unit_name: "Karung".to_owned(),
                conversion_milli: 25_000,
                barcode: None,
                sell_price_rp: Some(430_000),
                is_base: false,
                active: true,
                allow_fraction: false,
            },
        ],
    }
}

fn kode_dan_detail(err: FfiUiError) -> (FfiUiErrorCode, Option<String>) {
    match err {
        FfiUiError::Kode { code, detail, .. } => (code, detail),
    }
}

#[test]
fn ffi_tujuh_kode_error_baru_dan_duplikat_sku_barcode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("pr2_3_ffi.db");
    let db_str = db_path.to_string_lossy().to_string();
    let kunci = vec![0x35u8; 32];

    let mesin = FfiMesinKasir::buka(
        db_str.clone(),
        kunci.clone(),
        Arc::new(JamUji),
        Arc::new(IdUji(AtomicU64::new(1))),
        1,
    )
    .expect("buka mesin");
    mesin.isi_data_contoh_dev().expect("isi dev");
    {
        let kunci_db = ata_core::db::KunciDb::dari_bytes([0x35u8; 32]);
        let db_owner = ata_core::db::buka_db(&db_path, &kunci_db).expect("buka db owner");
        let hash_owner = ata_core::sesi::buat_hash_pin("123456").expect("hash owner");
        db_owner
            .conn()
            .execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Pemilik Uji', 'owner', ?2, 1)",
                (&[0x99u8; 16][..], &hash_owner),
            )
            .expect("insert owner");
    }
    mesin
        .dispatch(ata_ffi::FfiAction::Login {
            user_id: vec![0x99u8; 16],
            pin: "123456".to_owned(),
        })
        .expect("login owner");

    let _ = mesin
        .simpan_barang_baru(
            barang_ffi(140, 150, "SKU-FFI-1", "Gula FFI", "899555001", 151, 152),
            "123456".to_owned(),
        )
        .expect("simpan barang 1");
    let _ = mesin
        .simpan_barang_baru(
            barang_ffi(141, 160, "SKU-FFI-2", "Beras FFI", "899555002", 161, 162),
            "123456".to_owned(),
        )
        .expect("simpan barang 2");

    // ForbiddenCostField
    let (code, _) = kode_dan_detail(
        mesin
            .simpan_barang_baru(
                barang_ffi(42, 70, "SKU-COST", "Kopi harga_beli", "899555003", 71, 72),
                "123456".to_owned(),
            )
            .expect_err("harga_beli wajib ditolak"),
    );
    assert_eq!(code, FfiUiErrorCode::ForbiddenCostField);

    // SKU kembar -> InvalidInput dengan detail jelas
    let (code_sku, detail_sku) = kode_dan_detail(
        mesin
            .simpan_barang_baru(
                barang_ffi(43, 73, "SKU-FFI-1", "Gula Duplikat", "899555004", 74, 75),
                "123456".to_owned(),
            )
            .expect_err("SKU kembar wajib ditolak"),
    );
    assert_eq!(code_sku, FfiUiErrorCode::InvalidInput);
    assert!(detail_sku.unwrap_or_default().contains("sudah dipakai"));

    // Barcode kembar -> InvalidInput dengan detail jelas
    let (code_bc, detail_bc) = kode_dan_detail(
        mesin
            .simpan_barang_baru(
                barang_ffi(
                    44,
                    76,
                    "SKU-FFI-UNIK",
                    "Gula BC Duplikat",
                    "899555001",
                    77,
                    78,
                ),
                "123456".to_owned(),
            )
            .expect_err("barcode kembar wajib ditolak"),
    );
    assert_eq!(code_bc, FfiUiErrorCode::InvalidInput);
    assert!(detail_bc.unwrap_or_default().contains("sudah dipakai"));

    // NonPositiveAmount lewat simpan_barang_baru_isi_utuh
    let (code_isi, _) = kode_dan_detail(
        mesin
            .simpan_barang_baru_isi_utuh(
                barang_ffi(45, 79, "SKU-ISI", "Gula Isi Nol", "899555005", 80, 81),
                vec![1, 0],
                "123456".to_owned(),
            )
            .expect_err("isi 0 wajib ditolak"),
    );
    assert_eq!(code_isi, FfiUiErrorCode::NonPositiveAmount);

    // UnitNominalNotAllowed lewat hitung_beli_nominal_ffi
    let (code_nom_ffi, _) = kode_dan_detail(
        hitung_beli_nominal_ffi(5_000, 18_000, "Karung".to_owned(), 25_000, false)
            .expect_err("nominal non-pecahan wajib ditolak"),
    );
    assert_eq!(code_nom_ffi, FfiUiErrorCode::UnitNominalNotAllowed);

    // Login dan buka sesi kasir sebelum transaksi keranjang.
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
            user_id: user_id.clone(),
            pin: "123456".to_owned(),
        })
        .expect("login");
    let _ = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 100_000,
        })
        .expect("buka kasir");

    // Buat keranjang
    let _ = mesin
        .buat_keranjang_satuan(id(90), id(91))
        .expect("buat keranjang");

    // UnitProductMismatch
    let (code_mismatch, _) = kode_dan_detail(
        mesin
            .tambah_baris_jual_satuan(FfiTambahBarisSatuanInput {
                cart_id: id(90),
                expected_revision: 1,
                product_id: id(150),
                unit_id: id(161),
                qty_milli: Some(1_000),
                nominal_terkunci_rp: None,
                sekarang_ms: 1_700_000_002_000,
            })
            .expect_err("unit beda produk wajib ditolak"),
    );
    assert_eq!(code_mismatch, FfiUiErrorCode::UnitProductMismatch);

    // UnitFractionNotAllowed
    let (code_pecahan, _) = kode_dan_detail(
        mesin
            .tambah_baris_jual_satuan(FfiTambahBarisSatuanInput {
                cart_id: id(90),
                expected_revision: 1,
                product_id: id(150),
                unit_id: id(152),
                qty_milli: Some(1_500),
                nominal_terkunci_rp: None,
                sekarang_ms: 1_700_000_002_000,
            })
            .expect_err("pecahan wajib ditolak"),
    );
    assert_eq!(code_pecahan, FfiUiErrorCode::UnitFractionNotAllowed);

    // Tambah baris sah lalu tahan untuk uji UnitConversionChanged lewat dispatch ResumeCart
    let _ = mesin
        .tambah_baris_jual_satuan(FfiTambahBarisSatuanInput {
            cart_id: id(90),
            expected_revision: 1,
            product_id: id(150),
            unit_id: id(152),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        })
        .expect("tambah baris karung");
    let _ = mesin
        .dispatch(FfiAction::HoldCart {
            cart_id: id(90),
            revision: 2,
        })
        .expect("hold cart");
    drop(mesin);

    {
        let db = buka_db(&db_path, &KunciDb::dari_bytes([0x35; 32])).expect("buka db");
        db.conn()
            .execute(
                "UPDATE product_unit SET conversion_milli = 20000 WHERE unit_id = ?1",
                [&id(152)[..]],
            )
            .expect("ubah konversi");
        db.conn()
            .execute(
                "UPDATE product_unit SET active = 0 WHERE unit_id = ?1",
                [&id(162)[..]],
            )
            .expect("nonaktifkan unit");
    }

    let mesin = FfiMesinKasir::buka(
        db_str,
        kunci,
        Arc::new(JamUji),
        Arc::new(IdUji(AtomicU64::new(100))),
        1,
    )
    .expect("buka ulang mesin");
    let _ = mesin
        .dispatch(FfiAction::Login {
            user_id,
            pin: "123456".to_owned(),
        })
        .expect("login ulang");

    let (code_konv, _) = kode_dan_detail(
        mesin
            .dispatch(FfiAction::ResumeCart {
                cart_id: id(90),
                revision: 3,
            })
            .expect_err("konversi berubah wajib ditolak"),
    );
    assert_eq!(code_konv, FfiUiErrorCode::UnitConversionChanged);

    let _ = mesin
        .buat_keranjang_satuan(id(92), id(93))
        .expect("buat keranjang 2");
    let (code_nonaktif, _) = kode_dan_detail(
        mesin
            .tambah_baris_jual_satuan(FfiTambahBarisSatuanInput {
                cart_id: id(92),
                expected_revision: 1,
                product_id: id(160),
                unit_id: id(162),
                qty_milli: Some(1_000),
                nominal_terkunci_rp: None,
                sekarang_ms: 1_700_000_003_000,
            })
            .expect_err("unit nonaktif wajib ditolak"),
    );
    assert_eq!(code_nonaktif, FfiUiErrorCode::UnitInactive);

    // Simulasi error database asli -> DbError dengan detail == None
    drop(mesin);
    {
        let db = buka_db(&db_path, &KunciDb::dari_bytes([0x35; 32])).expect("buka db");
        db.conn()
            .execute("DROP TABLE barcode", [])
            .expect("drop barcode");
    }
    let mesin = FfiMesinKasir::buka(
        db_path.to_string_lossy().to_string(),
        vec![0x35u8; 32],
        Arc::new(JamUji),
        Arc::new(IdUji(AtomicU64::new(200))),
        1,
    )
    .expect("buka ulang mesin db rusak");
    mesin
        .dispatch(ata_ffi::FfiAction::Login {
            user_id: vec![0x99u8; 16],
            pin: "123456".to_owned(),
        })
        .expect("login ulang owner");
    let (code_db, detail_db) = kode_dan_detail(
        mesin
            .simpan_barang_baru(
                barang_ffi(46, 85, "SKU-DB-ERR", "Teh DB", "899555006", 86, 87),
                "123456".to_owned(),
            )
            .expect_err("tabel barcode hilang wajib DbError"),
    );
    assert_eq!(code_db, FfiUiErrorCode::DbError);
    assert_eq!(detail_db, None);
}
