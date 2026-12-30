//! Tes validasi form tambah barang `PR-2.2` di `ata-core`.
//!
//! Memastikan aturan form dan jalur simpan (`validasi_product_create`) memakai
//! sumber kebenaran yang sama, termasuk:
//! 1. Hari pengingat kosong -> 30; terlalu besar -> ditolak.
//! 2. Jalur simpan dan form sama-sama menolak input terlarang/tidak valid.
//! 3. Isi satuan x 1000 dicek overflow.

use ata_core::buat_barang::{ErrorBuatBarang, validasi_product_create};
use ata_core::perintah::{PANJANG_ID, ProductCreateBody, ProductUnitDraft};
use ata_core::uang::SKALA_MILLI;
use ata_core::validasi_form_barang::{
    InputFormBarang, SatuanTambahanInput, validasi_form_barang, validasi_satuan_tambahan,
};

fn contoh_form_valid() -> InputFormBarang {
    InputFormBarang {
        nama: "  Kapal Api Special Mix  ".to_owned(),
        kode: "  KAPAL-01  ".to_owned(),
        rak_utama: "Rak A1".to_owned(),
        rak_cadangan: String::new(),
        barang_titipan: false,
        pantau_kedaluwarsa: true,
        teks_pengingat_hari: String::new(),
        nama_dasar: "Sachet".to_owned(),
        teks_harga_dasar: "2000".to_owned(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: vec![SatuanTambahanInput {
            nama: "Renceng".to_owned(),
            isi_dasar: 10,
            harga_jual_rp: 18_000,
            boleh_pecahan: false,
        }],
    }
}

#[test]
fn hari_pengingat_kosong_jadi_30_dan_terlalu_besar_ditolak() {
    let valid = validasi_form_barang(&contoh_form_valid());
    let ok = valid.unwrap();
    assert_eq!(ok.pengingat_hari, 30);
    assert_eq!(ok.nama, "Kapal Api Special Mix");
    assert_eq!(ok.kode, "KAPAL-01");

    for batas in ["0", "3650"] {
        let mut form = contoh_form_valid();
        form.teks_pengingat_hari = batas.to_owned();
        let hasil = validasi_form_barang(&form).unwrap();
        assert_eq!(hasil.pengingat_hari, batas.parse::<i32>().unwrap());
    }

    for salah in ["-1", "3651", "999999999999999999", "abc"] {
        let mut form = contoh_form_valid();
        form.teks_pengingat_hari = salah.to_owned();
        assert!(
            validasi_form_barang(&form).is_err(),
            "hari pengingat '{salah}' wajib ditolak, bukan jadi 30"
        );
    }
}

#[test]
fn isi_satuan_kali_1000_overflow_ditolak() {
    let batas_aman = i64::MAX / SKALA_MILLI;
    let tepat_aman =
        validasi_satuan_tambahan("Bal", &batas_aman.to_string(), "10000", false).unwrap();
    assert_eq!(tepat_aman.conversion_milli, batas_aman * SKALA_MILLI);

    let overflow_isi = batas_aman + 1;
    assert!(
        validasi_satuan_tambahan("Bal", &overflow_isi.to_string(), "10000", false).is_err(),
        "isi yang menyebabkan overflow x 1000 wajib ditolak"
    );

    let mut form = contoh_form_valid();
    form.satuan_tambahan = vec![SatuanTambahanInput {
        nama: "Bal Besar".to_owned(),
        isi_dasar: overflow_isi,
        harga_jual_rp: 10_000,
        boleh_pecahan: false,
    }];
    assert!(
        validasi_form_barang(&form).is_err(),
        "form barang wajib menolak satuan tambahan yang overflow x 1000"
    );

    assert!(validasi_satuan_tambahan("", "10", "1000", false).is_err());
    assert!(validasi_satuan_tambahan("Dus", "0", "1000", false).is_err());
    assert!(validasi_satuan_tambahan("Dus", "-2", "1000", false).is_err());
    assert!(validasi_satuan_tambahan("Dus", "10", "0", false).is_err());
    assert!(validasi_satuan_tambahan("Dus", "10", "abc", false).is_err());
}

#[test]
fn form_dan_jalur_simpan_memakai_aturan_sama() {
    // 1. Data modal terlarang ditolak di form maupun jalur simpan.
    let mut form_rahasia = contoh_form_valid();
    form_rahasia.rak_utama = "Rak Harga_Beli".to_owned();
    assert_eq!(
        validasi_form_barang(&form_rahasia),
        Err(ErrorBuatBarang::MengandungDataModalTerlarang)
    );

    let body_rahasia = ProductCreateBody {
        product_id: vec![1u8; PANJANG_ID],
        sku: "KAPAL-01".to_owned(),
        name: "Kapal Api".to_owned(),
        active: true,
        barcodes: Vec::new(),
        ownership_kind: "milik_sendiri".to_owned(),
        primary_location: "Rak Harga_Beli".to_owned(),
        backup_location: String::new(),
        track_expiry: true,
        expiry_alert_days: Some(30),
        max_shrink_bps: None,
        min_stock_milli: 0,
        units: vec![ProductUnitDraft {
            unit_id: vec![2u8; PANJANG_ID],
            unit_name: "Sachet".to_owned(),
            conversion_milli: SKALA_MILLI,
            barcode: None,
            sell_price_rp: Some(2000),
            is_base: true,
            active: true,
            allow_fraction: false,
        }],
    };
    assert_eq!(
        validasi_product_create(&body_rahasia),
        Err(ErrorBuatBarang::MengandungDataModalTerlarang)
    );

    // 2. Hari pengingat di luar batas ditolak di jalur simpan dengan aturan yang sama.
    let mut body_hari = body_rahasia;
    body_hari.primary_location = "Rak A1".to_owned();
    body_hari.expiry_alert_days = Some(3651);
    assert!(validasi_product_create(&body_hari).is_err());

    // 3. Karakter kontrol ditolak di form dengan pesan bahasa Indonesia awam.
    let mut form_kontrol = contoh_form_valid();
    form_kontrol.nama = "Kapal\nApi".to_owned();
    let msg_nama = validasi_form_barang(&form_kontrol).unwrap_err().to_string();
    assert!(msg_nama.contains("Nama barang"), "pesan: {msg_nama}");
    assert!(!msg_nama.contains("name"), "pesan: {msg_nama}");

    // 4. Pastikan seluruh label pesan memakai bahasa Indonesia awam.
    let mut form_kode_kosong = contoh_form_valid();
    form_kode_kosong.kode = String::new();
    let msg_kode = validasi_form_barang(&form_kode_kosong)
        .unwrap_err()
        .to_string();
    assert_eq!(msg_kode, "Kode barang tidak boleh kosong");

    let mut form_satuan_kosong = contoh_form_valid();
    form_satuan_kosong.nama_dasar = String::new();
    let msg_satuan = validasi_form_barang(&form_satuan_kosong)
        .unwrap_err()
        .to_string();
    assert_eq!(msg_satuan, "Nama satuan tidak boleh kosong");

    let mut form_rak_kontrol = contoh_form_valid();
    form_rak_kontrol.rak_utama = "Rak\t1".to_owned();
    let msg_rak = validasi_form_barang(&form_rak_kontrol)
        .unwrap_err()
        .to_string();
    assert!(msg_rak.contains("Rak utama"), "pesan: {msg_rak}");
    assert!(!msg_rak.contains("primary_location"), "pesan: {msg_rak}");

    let mut form_rak_cad = contoh_form_valid();
    form_rak_cad.rak_cadangan = "Rak\t2".to_owned();
    let msg_rak_cad = validasi_form_barang(&form_rak_cad).unwrap_err().to_string();
    assert!(msg_rak_cad.contains("Rak cadangan"), "pesan: {msg_rak_cad}");
    assert!(
        !msg_rak_cad.contains("backup_location"),
        "pesan: {msg_rak_cad}"
    );

    let msg_modal = ErrorBuatBarang::MengandungDataModalTerlarang.to_string();
    assert_eq!(
        msg_modal,
        "Data barang tidak boleh memuat harga beli atau harga setor."
    );
}
