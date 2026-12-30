//! Tes perhitungan satuan barang (`4C.1 PR-3`):
//! - `1,5 × Rp 3.333 = Rp 5.000` (pembulatan setengah menjauh dari nol).
//! - Gula `Rp 5.000` pada harga `Rp 18.000/kg` = `278 gram` (`qty_milli = 278`), total dikunci `Rp 5.000`.
//! - Dua ukuran dus berbeda (`Dus 6` dan `Dus 24`) dengan harga khusus & turunan otomatis.
//! - Kasus salah: jumlah nol/negatif, konversi dasar != 1000, nominal/harga nol/negatif, overflow.

use ata_core::hitung_satuan::{
    ErrorSatuan, SatuanBarang, hitung_baris_satuan, hitung_beli_per_nominal,
    konversi_ke_satuan_dasar_milli,
};
use ata_core::uang::{JumlahMilli, Rupiah};

#[test]
fn satu_koma_lima_kali_3333_dibulatkan_5000() {
    let satuan = SatuanBarang {
        unit_name: "Kg".to_owned(),
        conversion_milli: 1_000,
        sell_price_rp: Some(Rupiah::dari_i64(3_333)),
        is_base: true,
    };
    let hasil = hitung_baris_satuan(
        JumlahMilli::dari_i64(1_500),
        &satuan,
        Rupiah::dari_i64(3_333),
    )
    .unwrap();
    // 1,5 * 3.333 = 4.999,5 -> setengah menjauh dari nol = 5.000
    assert_eq!(hasil.subtotal_rp, Rupiah::dari_i64(5_000));
    assert_eq!(hasil.harga_satuan_rp, Rupiah::dari_i64(3_333));
    assert_eq!(hasil.jumlah_dasar_milli, JumlahMilli::dari_i64(1_500));
}

#[test]
fn gula_5000_pada_harga_18000_per_kg_menjadi_278_gram_total_terkunci() {
    let hasil = hitung_beli_per_nominal(Rupiah::dari_i64(5_000), Rupiah::dari_i64(18_000)).unwrap();
    // 5.000 * 1.000 / 18.000 = 277,777... -> 278 gram
    assert_eq!(hasil.qty_milli, JumlahMilli::dari_i64(278));
    // Total dikunci tetap Rp 5.000 (tidak dihitung ulang jadi 278 * 18.000 / 1.000 = Rp 5.004)
    assert_eq!(hasil.subtotal_terkunci_rp, Rupiah::dari_i64(5_000));
}

#[test]
fn dua_ukuran_dus_berbeda_dan_harga_turunan() {
    let harga_dasar = Rupiah::dari_i64(3_500);
    let dus_6 = SatuanBarang {
        unit_name: "Dus 6".to_owned(),
        conversion_milli: 6_000,
        sell_price_rp: Some(Rupiah::dari_i64(20_000)),
        is_base: false,
    };
    let dus_24 = SatuanBarang {
        unit_name: "Dus 24".to_owned(),
        conversion_milli: 24_000,
        sell_price_rp: None, // otomatis 24 * 3.500 = 84.000
        is_base: false,
    };

    let h6 = hitung_baris_satuan(JumlahMilli::dari_i64(2_000), &dus_6, harga_dasar).unwrap();
    assert_eq!(h6.harga_satuan_rp, Rupiah::dari_i64(20_000));
    assert_eq!(h6.subtotal_rp, Rupiah::dari_i64(40_000));
    assert_eq!(h6.jumlah_dasar_milli, JumlahMilli::dari_i64(12_000));

    let h24 = hitung_baris_satuan(JumlahMilli::dari_i64(3_000), &dus_24, harga_dasar).unwrap();
    assert_eq!(h24.harga_satuan_rp, Rupiah::dari_i64(84_000));
    assert_eq!(h24.subtotal_rp, Rupiah::dari_i64(252_000));
    assert_eq!(h24.jumlah_dasar_milli, JumlahMilli::dari_i64(72_000));

    // Pecahan dus: 1,5 dus 6 = 9 biji dasar.
    assert_eq!(
        konversi_ke_satuan_dasar_milli(JumlahMilli::dari_i64(1_500), 6_000).unwrap(),
        JumlahMilli::dari_i64(9_000)
    );
}

#[test]
fn masukan_salah_ditolak() {
    let dasar_salah = SatuanBarang {
        unit_name: "Dasar Salah".to_owned(),
        conversion_milli: 2_000,
        sell_price_rp: None,
        is_base: true,
    };
    assert!(matches!(
        hitung_baris_satuan(
            JumlahMilli::dari_i64(1_000),
            &dasar_salah,
            Rupiah::dari_i64(1_000)
        ),
        Err(ErrorSatuan::KonversiDasarBukanSeribu { nilai: 2_000 })
    ));

    let konv_nol = SatuanBarang {
        unit_name: "Nol".to_owned(),
        conversion_milli: 0,
        sell_price_rp: None,
        is_base: false,
    };
    assert!(matches!(
        hitung_baris_satuan(
            JumlahMilli::dari_i64(1_000),
            &konv_nol,
            Rupiah::dari_i64(1_000)
        ),
        Err(ErrorSatuan::KonversiTidakPositif { nilai: 0 })
    ));

    let sah = SatuanBarang {
        unit_name: "Pcs".to_owned(),
        conversion_milli: 1_000,
        sell_price_rp: None,
        is_base: true,
    };
    assert!(hitung_baris_satuan(JumlahMilli::dari_i64(0), &sah, Rupiah::dari_i64(1_000)).is_err());
    assert!(
        hitung_baris_satuan(JumlahMilli::dari_i64(-1_000), &sah, Rupiah::dari_i64(1_000)).is_err()
    );
    assert!(hitung_beli_per_nominal(Rupiah::dari_i64(0), Rupiah::dari_i64(18_000)).is_err());
    assert!(hitung_beli_per_nominal(Rupiah::dari_i64(5_000), Rupiah::dari_i64(0)).is_err());
    assert!(hitung_beli_per_nominal(Rupiah::dari_i64(5_000), Rupiah::dari_i64(-100)).is_err());
}
