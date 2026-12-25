use ata_core::uang::{
    BarisKeranjang, Diskon, ErrorUang, JumlahMilli, Rupiah, bagi_bulat_setengah_jauh_dari_nol,
    hitung_diskon, hitung_kembalian, hitung_nilai_baris, hitung_rincian_baris,
    hitung_total_keranjang,
};
use proptest::prelude::*;

#[test]
fn contoh_wajib_roadmap_1_5_kali_3333_sama_dengan_5000() {
    // 1,5 dalam satuan perseribu = 1.500.
    // 1,5 × 3.333 = 4.999,5 -> dibulatkan setengah ke atas = 5.000.
    let hasil = hitung_nilai_baris(JumlahMilli::dari_i64(1_500), Rupiah::dari_i64(3_333)).unwrap();
    assert_eq!(hasil, Rupiah::dari_i64(5_000));
}

#[test]
fn pembulatan_setengah_jauh_dari_nol_positif_dan_negatif() {
    // Nilai positif di sekitar batas 0,5.
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(4_499, 1_000), Ok(4));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(4_500, 1_000), Ok(5));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(4_501, 1_000), Ok(5));

    // Nilai negatif simetris (half away from zero).
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(-4_499, 1_000), Ok(-4));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(-4_500, 1_000), Ok(-5));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(-4_501, 1_000), Ok(-5));

    // Simetri untuk baris retur negatif.
    let positif =
        hitung_nilai_baris(JumlahMilli::dari_i64(1_500), Rupiah::dari_i64(3_333)).unwrap();
    let negatif =
        hitung_nilai_baris(JumlahMilli::dari_i64(-1_500), Rupiah::dari_i64(3_333)).unwrap();
    assert_eq!(negatif, Rupiah::dari_i64(-positif.nilai()));
}

#[test]
fn kasus_salah_ditolak_dengan_error_jelas() {
    // Jumlah nol atau negatif pada baris penjualan.
    assert_eq!(
        hitung_nilai_baris(JumlahMilli::dari_i64(0), Rupiah::dari_i64(1_000)),
        Err(ErrorUang::JumlahNol)
    );
    assert_eq!(
        hitung_rincian_baris(BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(0),
            harga_satuan: Rupiah::dari_i64(1_000),
            diskon: Diskon::tanpa_diskon(),
        }),
        Err(ErrorUang::JumlahHarusPositif { nilai: 0 })
    );
    assert_eq!(
        hitung_rincian_baris(BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(-500),
            harga_satuan: Rupiah::dari_i64(1_000),
            diskon: Diskon::tanpa_diskon(),
        }),
        Err(ErrorUang::JumlahHarusPositif { nilai: -500 })
    );

    // Harga negatif.
    assert_eq!(
        hitung_nilai_baris(JumlahMilli::dari_i64(1_000), Rupiah::dari_i64(-1)),
        Err(ErrorUang::HargaNegatif { nilai: -1 })
    );

    // Diskon negatif, persen di luar 0..=10.000, atau melebihi nilai.
    assert_eq!(
        hitung_diskon(
            Rupiah::dari_i64(10_000),
            Diskon::Nominal(Rupiah::dari_i64(-100))
        ),
        Err(ErrorUang::DiskonNegatif { nilai: -100 })
    );
    assert_eq!(
        hitung_diskon(Rupiah::dari_i64(10_000), Diskon::PersenBps(10_001)),
        Err(ErrorUang::PersenDiLuarBatas { bps: 10_001 })
    );
    assert_eq!(
        hitung_diskon(
            Rupiah::dari_i64(5_000),
            Diskon::Nominal(Rupiah::dari_i64(5_001))
        ),
        Err(ErrorUang::DiskonMelebihiNilai {
            nilai: 5_000,
            diskon: 5_001,
        })
    );

    // Uang diterima kurang dari total atau negatif.
    assert_eq!(
        hitung_kembalian(Rupiah::dari_i64(10_000), Rupiah::dari_i64(9_999)),
        Err(ErrorUang::UangKurang {
            total: 10_000,
            diterima: 9_999,
        })
    );
    assert_eq!(
        hitung_kembalian(Rupiah::dari_i64(10_000), Rupiah::dari_i64(-1)),
        Err(ErrorUang::UangDiterimaNegatif { nilai: -1 })
    );
    assert_eq!(
        hitung_kembalian(Rupiah::dari_i64(-1), Rupiah::dari_i64(0)),
        Err(ErrorUang::TotalNegatif { nilai: -1 })
    );

    // Overflow pada batas i64::MAX tidak boleh panic.
    // Karena qty_milli dibagi 1.000, pengali 2.000 menghasilkan 2 × i64::MAX (overflow).
    assert_eq!(
        hitung_nilai_baris(JumlahMilli::dari_i64(i64::MAX), Rupiah::dari_i64(2_000)),
        Err(ErrorUang::Overflow)
    );
    assert_eq!(
        Rupiah::dari_i64(i64::MAX).tambah(Rupiah::dari_i64(1)),
        Err(ErrorUang::Overflow)
    );
    assert_eq!(JumlahMilli::dari_satuan(i64::MAX), Err(ErrorUang::Overflow));
}

#[test]
fn diskon_persen_bps_dan_keranjang() {
    // 10% (1.000 bps) dari Rp 5.555 = 555,5 -> dibulatkan setengah ke atas = 556.
    assert_eq!(
        hitung_diskon(Rupiah::dari_i64(5_555), Diskon::PersenBps(1_000)),
        Ok(Rupiah::dari_i64(556))
    );
    // 0% = 0, 100% = nilai penuh.
    assert_eq!(
        hitung_diskon(Rupiah::dari_i64(5_555), Diskon::PersenBps(0)),
        Ok(Rupiah::NOL)
    );
    assert_eq!(
        hitung_diskon(Rupiah::dari_i64(5_555), Diskon::PersenBps(10_000)),
        Ok(Rupiah::dari_i64(5_555))
    );

    let keranjang = [
        BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(1_500),
            harga_satuan: Rupiah::dari_i64(3_333),
            diskon: Diskon::Nominal(Rupiah::dari_i64(500)),
        },
        BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(2_000),
            harga_satuan: Rupiah::dari_i64(4_000),
            diskon: Diskon::PersenBps(500), // 5% dari 8.000 = 400
        },
    ];
    let ringkasan =
        hitung_total_keranjang(&keranjang, Diskon::Nominal(Rupiah::dari_i64(1_000))).unwrap();
    assert_eq!(ringkasan.subtotal, Rupiah::dari_i64(13_000));
    assert_eq!(ringkasan.diskon_baris, Rupiah::dari_i64(900));
    assert_eq!(ringkasan.setelah_diskon_baris, Rupiah::dari_i64(12_100));
    assert_eq!(ringkasan.diskon_keranjang, Rupiah::dari_i64(1_000));
    assert_eq!(ringkasan.total_diskon, Rupiah::dari_i64(1_900));
    assert_eq!(ringkasan.total, Rupiah::dari_i64(11_100));

    let kembalian = hitung_kembalian(ringkasan.total, Rupiah::dari_i64(20_000)).unwrap();
    assert_eq!(kembalian, Rupiah::dari_i64(8_900));
}

fn strategi_diskon() -> impl Strategy<Value = Diskon> {
    prop_oneof![
        (0_i64..=100_000_i64).prop_map(|n| Diskon::Nominal(Rupiah::dari_i64(n))),
        (0_u16..=10_000_u16).prop_map(Diskon::PersenBps),
    ]
}

fn strategi_baris() -> impl Strategy<Value = BarisKeranjang> {
    (
        1_i64..=100_000_i64,
        0_i64..=10_000_000_i64,
        strategi_diskon(),
    )
        .prop_map(|(qty, harga, diskon)| BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(qty),
            harga_satuan: Rupiah::dari_i64(harga),
            diskon,
        })
}

proptest! {
    #[test]
    fn proptest_nilai_baris_selalu_setengah_jauh_dari_nol(
        qty in -1_000_000_i64..=1_000_000_i64,
        harga in 0_i64..=100_000_000_i64,
    ) {
        prop_assume!(qty != 0);
        let hasil = hitung_nilai_baris(JumlahMilli::dari_i64(qty), Rupiah::dari_i64(harga)).unwrap();

        // Eksak = (qty * harga) / 1000. Selisih |hasil * 1000 - eksak_num| <= 500.
        let eksak_num = i128::from(qty) * i128::from(harga);
        let hasil_num = i128::from(hasil.nilai()) * 1_000;
        let selisih = (hasil_num - eksak_num).unsigned_abs();
        prop_assert!(selisih <= 500);

        // Jika tepat setengah (selisih == 500), |hasil| harus menjauh dari nol.
        if selisih == 500 {
            prop_assert!(hasil_num.unsigned_abs() > eksak_num.unsigned_abs());
        }

        // Simetri tanda: nilai(-qty, harga) == -nilai(qty, harga).
        let lawan = hitung_nilai_baris(JumlahMilli::dari_i64(-qty), Rupiah::dari_i64(harga)).unwrap();
        prop_assert_eq!(lawan.nilai(), -hasil.nilai());
    }

    #[test]
    fn proptest_tidak_pernah_panic_pada_masukan_ekstrem(
        qty in any::<i64>(),
        harga in any::<i64>(),
        bps in any::<u16>(),
        uang in any::<i64>(),
    ) {
        let _ = hitung_nilai_baris(JumlahMilli::dari_i64(qty), Rupiah::dari_i64(harga));
        let _ = hitung_diskon(Rupiah::dari_i64(harga), Diskon::PersenBps(bps));
        let _ = hitung_kembalian(Rupiah::dari_i64(harga), Rupiah::dari_i64(uang));
    }

    #[test]
    fn proptest_invarian_keranjang_dan_kembalian(
        baris in prop::collection::vec(strategi_baris(), 0..20),
        diskon_keranjang in strategi_diskon(),
        tambahan_bayar in 0_i64..=1_000_000_i64,
    ) {
        if let Ok(ringkasan) = hitung_total_keranjang(&baris, diskon_keranjang) {
            prop_assert!(ringkasan.subtotal.nilai() >= 0);
            prop_assert!(ringkasan.total_diskon.nilai() >= 0);
            prop_assert!(ringkasan.total.nilai() >= 0);
            prop_assert!(ringkasan.total.nilai() <= ringkasan.subtotal.nilai());
            prop_assert_eq!(
                ringkasan.subtotal.nilai() - ringkasan.total_diskon.nilai(),
                ringkasan.total.nilai()
            );

            let diterima = ringkasan.total.tambah(Rupiah::dari_i64(tambahan_bayar)).unwrap();
            let kembalian = hitung_kembalian(ringkasan.total, diterima).unwrap();
            prop_assert_eq!(kembalian.nilai(), tambahan_bayar);
            prop_assert_eq!(diterima.nilai() - kembalian.nilai(), ringkasan.total.nilai());
        }
    }
}
