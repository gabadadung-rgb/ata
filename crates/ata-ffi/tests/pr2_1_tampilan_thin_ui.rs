//! Tes unit PR-2.1 untuk memastikan seluruh helper `THIN-UI-01` yang dipindah
//! dari Kotlin ke Rust menghasilkan angka tepat sesuai `ata-core` (ADR-0043).

use ata_ffi::tampilan_thin_ui::{
    format_qty_milli_ffi, hitung_subtotal_baris_ffi, milli_ke_utuh_ffi, pratinjau_jual_satuan_ffi,
    satu_satuan_milli_ffi, skala_ke_milli_ffi, ubah_qty_stepper_milli_ffi,
};

#[test]
fn skala_stepper_dan_format_qty_milli() {
    assert_eq!(satu_satuan_milli_ffi(), 1_000);
    assert_eq!(skala_ke_milli_ffi(25), 25_000);
    assert_eq!(milli_ke_utuh_ffi(25_000), 25);
    assert_eq!(milli_ke_utuh_ffi(1_500), 1);

    assert_eq!(ubah_qty_stepper_milli_ffi(2_000, true), Some(3_000));
    assert_eq!(ubah_qty_stepper_milli_ffi(2_000, false), Some(1_000));
    assert_eq!(ubah_qty_stepper_milli_ffi(1_000, false), None);

    assert_eq!(format_qty_milli_ffi(1_000), "1");
    assert_eq!(format_qty_milli_ffi(1_500), "1,5");
    assert_eq!(format_qty_milli_ffi(278), "0,278");
}

#[test]
fn pratinjau_jual_satuan_sesuai_adr0043() {
    // 1) Beli per nominal: gula Rp 5.000 pada Rp 18.000/kg = 278 gram, total terkunci Rp 5.000.
    let nom = pratinjau_jual_satuan_ffi(
        "NOMINAL".to_owned(),
        "Kg".to_owned(),
        18_000,
        1,
        true,
        "5000".to_owned(),
    );
    assert_eq!(nom.teks_jumlah, "278 gram");
    assert_eq!(nom.total_rp, 5_000);
    assert_eq!(nom.nominal_terkunci_rp, Some(5_000));
    assert_eq!(nom.qty_milli, None);

    // 2) Beli berat: 1,5 kg x Rp 3.333 = Rp 5.000 (setengah menjauh dari nol).
    let berat = pratinjau_jual_satuan_ffi(
        "BERAT".to_owned(),
        "Kg".to_owned(),
        3_333,
        1,
        true,
        "1500".to_owned(),
    );
    assert_eq!(berat.teks_jumlah, "1.500 gram");
    assert_eq!(berat.total_rp, 5_000);
    assert_eq!(berat.qty_milli, Some(1_500));

    // 3) Beli utuh: 2 karung 25kg @ Rp 440.000 = Rp 880.000 (= 50 satuan dasar).
    let utuh = pratinjau_jual_satuan_ffi(
        "UTUH".to_owned(),
        "Karung 25kg".to_owned(),
        440_000,
        25,
        false,
        "2".to_owned(),
    );
    assert_eq!(utuh.teks_jumlah, "2 Karung 25kg (= 50 satuan dasar)");
    assert_eq!(utuh.total_rp, 880_000);
    assert_eq!(utuh.qty_milli, Some(2_000));

    // 4) Subtotal pratinjau baris keranjang: 5 kg @ Rp 18.000 = Rp 90.000.
    assert_eq!(hitung_subtotal_baris_ffi(18_000, 5_000), 90_000);
    assert_eq!(hitung_subtotal_baris_ffi(18_000, 0), 0);
}
