//! Tes perhitungan satuan barang (`4C.1 PR-3`):
//! - `1,5 × Rp 3.333 = Rp 5.000` (pembulatan setengah menjauh dari nol, `allow_fraction = true`).
//! - Gula `Rp 5.000` pada harga `Rp 18.000/kg` = `278 gram` (`qty_milli = 278`), total dikunci `Rp 5.000`.
//! - Dua ukuran dus berbeda (`Dus 6` dan `Dus 24`, `allow_fraction = false`), 2 dus utuh tetap boleh.
//! - Barang bijian (`allow_fraction = false` bawaan) menolak jumlah pecahan dan beli per nominal.
//! - Harga `0` dan negatif ditolak; beli per nominal yang menghasilkan `qty_milli = 0` ditolak.

use ata_core::hitung_satuan::{
    ErrorSatuan, SatuanBarang, hitung_baris_satuan, hitung_beli_per_nominal,
    konversi_ke_satuan_dasar_milli,
};
use ata_core::uang::{ErrorUang, JumlahMilli, Rupiah};

fn satuan_timbangan(nama: &str, harga_khusus: Option<i64>) -> SatuanBarang {
    SatuanBarang {
        unit_name: nama.to_owned(),
        conversion_milli: 1_000,
        sell_price_rp: harga_khusus.map(Rupiah::dari_i64),
        is_base: true,
        allow_fraction: true,
    }
}

#[test]
fn satu_koma_lima_kali_3333_dibulatkan_5000() {
    let satuan = satuan_timbangan("Kg", Some(3_333));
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
    let kg = satuan_timbangan("Kg", Some(18_000));
    let hasil =
        hitung_beli_per_nominal(Rupiah::dari_i64(5_000), Rupiah::dari_i64(18_000), &kg).unwrap();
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
        allow_fraction: false,
    };
    let dus_24 = SatuanBarang {
        unit_name: "Dus 24".to_owned(),
        conversion_milli: 24_000,
        sell_price_rp: None, // otomatis 24 * 3.500 = 84.000
        is_base: false,
        allow_fraction: false,
    };

    // 2 dus utuh tetap boleh walau allow_fraction = false.
    let h6 = hitung_baris_satuan(JumlahMilli::dari_i64(2_000), &dus_6, harga_dasar).unwrap();
    assert_eq!(h6.harga_satuan_rp, Rupiah::dari_i64(20_000));
    assert_eq!(h6.subtotal_rp, Rupiah::dari_i64(40_000));
    assert_eq!(h6.jumlah_dasar_milli, JumlahMilli::dari_i64(12_000));

    let h24 = hitung_baris_satuan(JumlahMilli::dari_i64(3_000), &dus_24, harga_dasar).unwrap();
    assert_eq!(h24.harga_satuan_rp, Rupiah::dari_i64(84_000));
    assert_eq!(h24.subtotal_rp, Rupiah::dari_i64(252_000));
    assert_eq!(h24.jumlah_dasar_milli, JumlahMilli::dari_i64(72_000));

    // Konversi mentah untuk kasus khusus pecahan dus: 1,5 dus 6 = 9 biji dasar.
    assert_eq!(
        konversi_ke_satuan_dasar_milli(JumlahMilli::dari_i64(1_500), 6_000).unwrap(),
        JumlahMilli::dari_i64(9_000)
    );
}

#[test]
fn bijian_menolak_pecahan_dan_beli_per_nominal() {
    let default_satuan = SatuanBarang::default();
    assert!(!default_satuan.allow_fraction);

    let pcs = SatuanBarang {
        unit_name: "Pcs".to_owned(),
        conversion_milli: 1_000,
        sell_price_rp: Some(Rupiah::dari_i64(3_500)),
        is_base: true,
        ..Default::default()
    };

    // Pecahan pada barang bijian ditolak.
    assert!(matches!(
        hitung_baris_satuan(JumlahMilli::dari_i64(1_500), &pcs, Rupiah::dari_i64(3_500)),
        Err(ErrorSatuan::PecahanTidakDiizinkan { nilai: 1_500, .. })
    ));

    // Beli per nominal pada barang bijian ditolak.
    assert!(matches!(
        hitung_beli_per_nominal(Rupiah::dari_i64(5_000), Rupiah::dari_i64(3_500), &pcs),
        Err(ErrorSatuan::BeliNominalTidakDiizinkan { .. })
    ));

    // Jumlah utuh tetap boleh.
    let ok =
        hitung_baris_satuan(JumlahMilli::dari_i64(2_000), &pcs, Rupiah::dari_i64(3_500)).unwrap();
    assert_eq!(ok.subtotal_rp, Rupiah::dari_i64(7_000));
}

#[test]
fn harga_nol_negatif_dan_qty_milli_nol_ditolak() {
    let kg = satuan_timbangan("Kg", None);

    // Beli per nominal menghasilkan qty_milli = 0 (1 * 1000 / 10_000 = 0,1 -> 0) wajib ditolak.
    assert!(matches!(
        hitung_beli_per_nominal(Rupiah::dari_i64(1), Rupiah::dari_i64(10_000), &kg),
        Err(ErrorSatuan::Uang(ErrorUang::JumlahHarusPositif {
            nilai: 0
        }))
    ));

    // Harga 0 dan negatif ditolak di hitung_baris_satuan maupun hitung_beli_per_nominal.
    for harga in [0, -100] {
        assert!(matches!(
            hitung_baris_satuan(JumlahMilli::dari_i64(1_000), &kg, Rupiah::dari_i64(harga)),
            Err(ErrorSatuan::HargaHarusPositif { .. })
        ));
        assert!(matches!(
            hitung_beli_per_nominal(Rupiah::dari_i64(5_000), Rupiah::dari_i64(harga), &kg),
            Err(ErrorSatuan::HargaHarusPositif { .. })
        ));
    }

    let harga_khusus_nol = satuan_timbangan("Kg", Some(0));
    assert!(matches!(
        hitung_baris_satuan(
            JumlahMilli::dari_i64(1_000),
            &harga_khusus_nol,
            Rupiah::dari_i64(10_000)
        ),
        Err(ErrorSatuan::HargaHarusPositif { nilai: 0 })
    ));

    let dasar_salah = SatuanBarang {
        unit_name: "Dasar Salah".to_owned(),
        conversion_milli: 2_000,
        sell_price_rp: None,
        is_base: true,
        allow_fraction: false,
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
        allow_fraction: false,
    };
    assert!(matches!(
        hitung_baris_satuan(
            JumlahMilli::dari_i64(1_000),
            &konv_nol,
            Rupiah::dari_i64(1_000)
        ),
        Err(ErrorSatuan::KonversiTidakPositif { nilai: 0 })
    ));

    assert!(hitung_baris_satuan(JumlahMilli::dari_i64(0), &kg, Rupiah::dari_i64(1_000)).is_err());
    assert!(
        hitung_baris_satuan(JumlahMilli::dari_i64(-1_000), &kg, Rupiah::dari_i64(1_000)).is_err()
    );
    assert!(hitung_beli_per_nominal(Rupiah::dari_i64(0), Rupiah::dari_i64(18_000), &kg).is_err());
}

#[test]
fn nol_koma_dua_lima_kg_menghitung_total_dan_stok_tepat() {
    let kg = satuan_timbangan("Kg", Some(18_000));

    // 0,25 kg x Rp 18.000/kg = Rp 4.500, pengurangan stok dasar = 250 milli (250 gram).
    let hasil =
        hitung_baris_satuan(JumlahMilli::dari_i64(250), &kg, Rupiah::dari_i64(18_000)).unwrap();
    assert_eq!(hasil.subtotal_rp, Rupiah::dari_i64(4_500));
    assert_eq!(hasil.harga_satuan_rp, Rupiah::dari_i64(18_000));
    assert_eq!(hasil.jumlah_dasar_milli, JumlahMilli::dari_i64(250));

    // 0,25 kg x Rp 3.333/kg = 833,25 -> Rp 833.
    let kg_3333 = satuan_timbangan("Kg", Some(3_333));
    let h_bawah = hitung_baris_satuan(
        JumlahMilli::dari_i64(250),
        &kg_3333,
        Rupiah::dari_i64(3_333),
    )
    .unwrap();
    assert_eq!(h_bawah.subtotal_rp, Rupiah::dari_i64(833));

    // 0,25 kg x Rp 3.334/kg = 833,5 -> setengah menjauh dari nol = Rp 834.
    let kg_3334 = satuan_timbangan("Kg", Some(3_334));
    let h_atas = hitung_baris_satuan(
        JumlahMilli::dari_i64(250),
        &kg_3334,
        Rupiah::dari_i64(3_334),
    )
    .unwrap();
    assert_eq!(h_atas.subtotal_rp, Rupiah::dari_i64(834));

    // Barang bijian tetap menolak jumlah 0,25.
    let pcs = SatuanBarang {
        unit_name: "Pcs".to_owned(),
        conversion_milli: 1_000,
        sell_price_rp: Some(Rupiah::dari_i64(4_000)),
        is_base: true,
        allow_fraction: false,
    };
    assert!(matches!(
        hitung_baris_satuan(JumlahMilli::dari_i64(250), &pcs, Rupiah::dari_i64(4_000)),
        Err(ErrorSatuan::PecahanTidakDiizinkan { nilai: 250, .. })
    ));
}
