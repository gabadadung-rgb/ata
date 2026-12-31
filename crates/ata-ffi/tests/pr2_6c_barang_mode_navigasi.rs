//! Tes `ata-ffi` untuk aturan PR-2.6c:
//! - `mode_jual_yang_diizinkan_ffi` (6 kombinasi enum `FfiModeJualSatuan` x `boleh_pecahan`).
//! - `boleh_kembali_ke_pilihan_awal_di_layar_ffi` (12 kombinasi `FfiScreen` x `boleh_kembali`).
//! - `harus_keluar_menyiapkan_data_toko_ffi` (2 kombinasi).
//! - `daftar_barang_dengan_satuan` mengisi `is_titipan` dan mengurutkan barang bersatuan lebih dulu.

use ata_ffi::FfiScreen;
use ata_ffi::tampilan_thin_ui::{
    FfiModeJualSatuan, boleh_kembali_ke_pilihan_awal_di_layar_ffi,
    harus_keluar_menyiapkan_data_toko_ffi, mode_jual_yang_diizinkan_ffi,
};

#[test]
fn mode_jual_yang_diizinkan_ffi_enam_kombinasi() {
    assert_eq!(
        mode_jual_yang_diizinkan_ffi(FfiModeJualSatuan::Utuh, true),
        FfiModeJualSatuan::Utuh
    );
    assert_eq!(
        mode_jual_yang_diizinkan_ffi(FfiModeJualSatuan::Berat, true),
        FfiModeJualSatuan::Berat
    );
    assert_eq!(
        mode_jual_yang_diizinkan_ffi(FfiModeJualSatuan::Nominal, true),
        FfiModeJualSatuan::Nominal
    );
    assert_eq!(
        mode_jual_yang_diizinkan_ffi(FfiModeJualSatuan::Utuh, false),
        FfiModeJualSatuan::Utuh
    );
    assert_eq!(
        mode_jual_yang_diizinkan_ffi(FfiModeJualSatuan::Berat, false),
        FfiModeJualSatuan::Utuh
    );
    assert_eq!(
        mode_jual_yang_diizinkan_ffi(FfiModeJualSatuan::Nominal, false),
        FfiModeJualSatuan::Utuh
    );
}

#[test]
fn boleh_kembali_ke_pilihan_awal_di_layar_ffi_dua_belas_kombinasi() {
    let semua_layar = [
        (FfiScreen::Masuk, true),
        (FfiScreen::BukaKasir, true),
        (FfiScreen::Jual, true),
        (FfiScreen::Bayar, false),
        (FfiScreen::TutupKasir, false),
        (FfiScreen::StatusSinkron, false),
    ];
    for (layar, diharapkan_saat_boleh) in semua_layar {
        assert_eq!(
            boleh_kembali_ke_pilihan_awal_di_layar_ffi(layar, true),
            diharapkan_saat_boleh,
            "salah untuk {layar:?} saat boleh_kembali=true"
        );
        assert!(
            !boleh_kembali_ke_pilihan_awal_di_layar_ffi(layar, false),
            "wajib false untuk {layar:?} saat boleh_kembali=false"
        );
    }
}

#[test]
fn harus_keluar_menyiapkan_data_toko_ffi_dua_kombinasi() {
    assert!(harus_keluar_menyiapkan_data_toko_ffi(true));
    assert!(!harus_keluar_menyiapkan_data_toko_ffi(false));
}

#[cfg(feature = "dev-seed")]
#[test]
fn daftar_barang_dengan_satuan_urut_stabil_dan_flag_titipan() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use ata_ffi::barang_satuan::{FfiBarangBaruInput, FfiSatuanInput};
    use ata_ffi::{FfiMesinKasir, FfiPembuatId, FfiSumberJam};

    struct JamUji;
    impl FfiSumberJam for JamUji {
        fn sekarang_ms(&self) -> i64 {
            1_700_000_000_000
        }
        fn tanggal_bisnis(&self) -> u32 {
            20261231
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

    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("uji_pr26c.db");
    let mesin = FfiMesinKasir::buka(
        db_path.to_string_lossy().to_string(),
        vec![0x44u8; 32],
        Arc::new(JamUji),
        Arc::new(IdUji(AtomicU64::new(1))),
        1,
    )
    .expect("buka FfiMesinKasir");
    let _ = mesin.isi_data_contoh_dev().expect("seed dev");
    {
        let kunci_db = ata_core::db::KunciDb::dari_bytes([0x44u8; 32]);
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

    mesin
        .simpan_barang_baru(
            FfiBarangBaruInput {
                command_id: vec![0xA1u8; 16],
                catalog_version: 1,
                product_id: vec![0xB1u8; 16],
                sku: "TTP-001".to_owned(),
                name: "AAA Titipan".to_owned(),
                barcodes: vec![],
                ownership_kind: "titipan".to_owned(),
                primary_location: "Rak T".to_owned(),
                backup_location: String::new(),
                track_expiry: false,
                expiry_alert_days: Some(30),
                max_shrink_bps: Some(0),
                min_stock_milli: 0,
                units: vec![FfiSatuanInput {
                    unit_id: vec![0xC1u8; 16],
                    unit_name: "Pcs".to_owned(),
                    conversion_milli: 1_000,
                    barcode: None,
                    sell_price_rp: Some(5_000),
                    is_base: true,
                    active: true,
                    allow_fraction: false,
                }],
            },
            "123456".to_owned(),
        )
        .expect("simpan barang titipan");

    mesin
        .simpan_barang_baru(
            FfiBarangBaruInput {
                command_id: vec![0xA2u8; 16],
                catalog_version: 2,
                product_id: vec![0xB2u8; 16],
                sku: "MLK-001".to_owned(),
                name: "BBB Milik Toko".to_owned(),
                barcodes: vec![],
                ownership_kind: "milik_sendiri".to_owned(),
                primary_location: "Rak M".to_owned(),
                backup_location: String::new(),
                track_expiry: false,
                expiry_alert_days: Some(30),
                max_shrink_bps: Some(0),
                min_stock_milli: 0,
                units: vec![FfiSatuanInput {
                    unit_id: vec![0xC2u8; 16],
                    unit_name: "Pcs".to_owned(),
                    conversion_milli: 1_000,
                    barcode: None,
                    sell_price_rp: Some(7_000),
                    is_base: true,
                    active: true,
                    allow_fraction: false,
                }],
            },
            "123456".to_owned(),
        )
        .expect("simpan barang milik toko");

    let daftar = mesin.daftar_barang_dengan_satuan().expect("daftar barang");
    // Pastikan semua barang bersatuan berada sebelum barang tanpa satuan (bila ada).
    let mut sudah_ketemu_kosong = false;
    for item in &daftar {
        if item.units.is_empty() {
            sudah_ketemu_kosong = true;
        } else {
            assert!(
                !sudah_ketemu_kosong,
                "barang bersatuan '{}' tidak boleh muncul sesudah barang tanpa satuan",
                item.name
            );
        }
    }

    let titipan = daftar
        .iter()
        .find(|b| b.sku == "TTP-001")
        .expect("barang titipan ada");
    assert!(titipan.is_titipan);

    let milik = daftar
        .iter()
        .find(|b| b.sku == "MLK-001")
        .expect("barang milik toko ada");
    assert!(!milik.is_titipan);

    // Pastikan urutan relatif kelompok bersatuan tetap alfabetis (AAA sebelum BBB).
    let pos_aaa = daftar.iter().position(|b| b.sku == "TTP-001").unwrap();
    let pos_bbb = daftar.iter().position(|b| b.sku == "MLK-001").unwrap();
    assert!(pos_aaa < pos_bbb);
}
