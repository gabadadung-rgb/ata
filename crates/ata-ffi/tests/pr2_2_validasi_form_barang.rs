//! Tes penerus UniFFI tipis untuk validasi form tambah barang (`PR-2.2`).

use ata_ffi::tampilan_thin_ui::{
    FfiInputFormBarang, FfiSatuanTambahanFormInput, validasi_form_barang_ffi,
    validasi_satuan_tambahan_ffi,
};

#[test]
fn validasi_ffi_meneruskan_aturan_ata_core() {
    let satuan = validasi_satuan_tambahan_ffi(
        "  Renceng ".to_owned(),
        "10".to_owned(),
        "18000".to_owned(),
        false,
    )
    .unwrap();
    assert_eq!(satuan.nama, "Renceng");
    assert_eq!(satuan.isi_dasar, 10);
    assert_eq!(satuan.conversion_milli, 10_000);
    assert_eq!(satuan.harga_jual_rp, 18_000);

    let overflow = ((i64::MAX / 1_000) + 1).to_string();
    assert!(
        validasi_satuan_tambahan_ffi("Bal".to_owned(), overflow, "10000".to_owned(), false)
            .is_err()
    );

    let valid = validasi_form_barang_ffi(FfiInputFormBarang {
        nama: "Kapal Api".to_owned(),
        kode: "KAPAL-01".to_owned(),
        rak_utama: "Rak A1".to_owned(),
        rak_cadangan: String::new(),
        barang_titipan: false,
        pantau_kedaluwarsa: true,
        teks_pengingat_hari: String::new(),
        nama_dasar: "Sachet".to_owned(),
        teks_harga_dasar: "2000".to_owned(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: vec![FfiSatuanTambahanFormInput {
            nama: "Renceng".to_owned(),
            isi_dasar: 10,
            harga_jual_rp: 18_000,
            boleh_pecahan: false,
        }],
    })
    .unwrap();
    assert_eq!(valid.pengingat_hari, 30);

    let terlalu_besar = validasi_form_barang_ffi(FfiInputFormBarang {
        nama: "Kapal Api".to_owned(),
        kode: "KAPAL-01".to_owned(),
        rak_utama: "Rak A1".to_owned(),
        rak_cadangan: String::new(),
        barang_titipan: false,
        pantau_kedaluwarsa: true,
        teks_pengingat_hari: "99999999999999".to_owned(),
        nama_dasar: "Sachet".to_owned(),
        teks_harga_dasar: "2000".to_owned(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: Vec::new(),
    });
    match terlalu_besar {
        Err(ata_ffi::FfiUiError::Kode {
            detail: Some(pesan),
            ..
        }) => {
            assert!(pesan.contains("Pengingat kedaluwarsa"), "pesan: {pesan}");
            assert!(!pesan.contains("expiry_alert_days"), "pesan: {pesan}");
        }
        lain => panic!("seharusnya Err dengan detail bahasa Indonesia, dapat {lain:?}"),
    }

    let kode_kosong = validasi_form_barang_ffi(FfiInputFormBarang {
        nama: "Kapal Api".to_owned(),
        kode: String::new(),
        rak_utama: "Rak A1".to_owned(),
        rak_cadangan: String::new(),
        barang_titipan: false,
        pantau_kedaluwarsa: true,
        teks_pengingat_hari: String::new(),
        nama_dasar: "Sachet".to_owned(),
        teks_harga_dasar: "2000".to_owned(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: Vec::new(),
    });
    match kode_kosong {
        Err(ata_ffi::FfiUiError::Kode {
            detail: Some(pesan),
            ..
        }) => {
            assert_eq!(pesan, "Kode barang tidak boleh kosong");
        }
        lain => panic!("seharusnya Err Kode barang tidak boleh kosong, dapat {lain:?}"),
    }
}
