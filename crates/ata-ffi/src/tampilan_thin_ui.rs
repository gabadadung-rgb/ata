//! Helper UniFFI murni untuk memindahkan seluruh hitungan skala `milli` dan
//! pratinjau jual satuan (`THIN-UI-01`) dari Kotlin ke Rust (`ata-core`).
//!
//! Tidak memakai `unsafe` dan tidak memakai *zero-copy*.

use ata_core::hitung_satuan::{SatuanBarang, hitung_baris_satuan, hitung_beli_per_nominal};
use ata_core::uang::{JumlahMilli, Rupiah};

const SKALA_MILLI: i64 = 1_000;

/// Hasil pratinjau layar Jual Satuan (Utuh / Berat / Nominal) yang seluruh
/// perhitungannya dilakukan oleh `ata-core` di sisi Rust.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPratinjauJualSatuan {
    pub teks_jumlah: String,
    pub total_rp: i64,
    pub catatan: String,
    pub qty_milli: Option<i64>,
    pub nominal_terkunci_rp: Option<i64>,
}

/// Format bilangan bulat dengan pemisah ribuan titik (`18000` -> `"18.000"`).
fn format_ribuan_id(nilai: i64) -> String {
    let negatif = nilai < 0;
    let abs = nilai.unsigned_abs().to_string();
    let mut out = String::with_capacity(abs.len() + abs.len() / 3 + 1);
    if negatif {
        out.push('-');
    }
    let bytes = abs.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(*b as char);
    }
    out
}

/// Menghitung skala bilangan utuh ke perseribu (`milli`), aman terhadap overflow.
#[uniffi::export]
pub fn skala_ke_milli_ffi(nilai_utuh: i64) -> i64 {
    nilai_utuh.checked_mul(SKALA_MILLI).unwrap_or(0)
}

/// Mengubah nilai perseribu (`milli`) ke bilangan utuh (pemotongan menuju nol).
#[uniffi::export]
pub fn milli_ke_utuh_ffi(milli: i64) -> i64 {
    milli / SKALA_MILLI
}

/// Nilai konstanta 1 satuan barang dalam skala perseribu (`1_000`).
#[uniffi::export]
pub fn satu_satuan_milli_ffi() -> i64 {
    SKALA_MILLI
}

/// Menghitung jumlah baru saat kasir menekan tombol stepper `+` atau `−`.
/// Mengembalikan `None` bila jumlah sudah `<= 1` dan tombol `−` ditekan (artinya hapus baris).
#[uniffi::export]
pub fn ubah_qty_stepper_milli_ffi(qty_milli: i64, tambah: bool) -> Option<i64> {
    if tambah {
        qty_milli.checked_add(SKALA_MILLI)
    } else if qty_milli > SKALA_MILLI {
        qty_milli.checked_sub(SKALA_MILLI)
    } else {
        None
    }
}

/// Memformat jumlah perseribu (`1000` -> `"1"`, `1500` -> `"1,5"`, `278` -> `"0,278"`).
#[uniffi::export]
pub fn format_qty_milli_ffi(qty_milli: i64) -> String {
    let utuh = qty_milli / SKALA_MILLI;
    let sisa = (qty_milli % SKALA_MILLI).abs();
    if sisa == 0 {
        return utuh.to_string();
    }
    let pecahan_full = format!("{sisa:03}");
    let pecahan = pecahan_full.trim_end_matches('0');
    format!("{utuh},{pecahan}")
}

/// Menghitung subtotal pratinjau untuk baris keranjang pada pratinjau debug tanpa `unsafe`.
#[uniffi::export]
pub fn hitung_subtotal_baris_ffi(harga_satuan_rp: i64, qty_milli: i64) -> i64 {
    if harga_satuan_rp <= 0 || qty_milli <= 0 {
        return 0;
    }
    let satuan = SatuanBarang {
        unit_name: "Dasar".to_owned(),
        conversion_milli: SKALA_MILLI,
        sell_price_rp: Some(Rupiah::dari_i64(harga_satuan_rp)),
        is_base: true,
        allow_fraction: true,
    };
    hitung_baris_satuan(
        JumlahMilli::dari_i64(qty_milli),
        &satuan,
        Rupiah::dari_i64(harga_satuan_rp),
    )
    .map(|h| h.subtotal_rp.nilai())
    .unwrap_or(0)
}

/// Menghitung pratinjau layar Jual Satuan (mode `"UTUH"`, `"BERAT"`, atau `"NOMINAL"`)
/// memakai aturan pembulatan resmi `ata-core` (ADR-0043).
#[uniffi::export]
pub fn pratinjau_jual_satuan_ffi(
    mode: String,
    nama_satuan: String,
    harga_rp: i64,
    isi_dasar: i64,
    boleh_pecahan: bool,
    teks_input: String,
) -> FfiPratinjauJualSatuan {
    let angka = teks_input.trim().parse::<i64>().unwrap_or(0);
    if harga_rp <= 0 || angka <= 0 {
        return FfiPratinjauJualSatuan {
            teks_jumlah: match mode.as_str() {
                "UTUH" => format!("0 {nama_satuan}"),
                _ => "0 gram".to_owned(),
            },
            total_rp: 0,
            catatan: "Masukkan angka lebih dari 0.".to_owned(),
            qty_milli: None,
            nominal_terkunci_rp: None,
        };
    }

    match mode.as_str() {
        "UTUH" => {
            let isi_aman = isi_dasar.max(1);
            let konv_milli = isi_aman.checked_mul(SKALA_MILLI).unwrap_or(SKALA_MILLI);
            let satuan = SatuanBarang {
                unit_name: nama_satuan.clone(),
                conversion_milli: konv_milli,
                sell_price_rp: Some(Rupiah::dari_i64(harga_rp)),
                is_base: isi_aman == 1,
                allow_fraction: false,
            };
            let qty_milli = angka.checked_mul(SKALA_MILLI).unwrap_or(0);
            match hitung_baris_satuan(
                JumlahMilli::dari_i64(qty_milli),
                &satuan,
                Rupiah::dari_i64(harga_rp),
            ) {
                Ok(h) => {
                    let dasar_utuh = h.jumlah_dasar_milli.nilai() / SKALA_MILLI;
                    FfiPratinjauJualSatuan {
                        teks_jumlah: format!("{angka} {nama_satuan} (= {dasar_utuh} satuan dasar)"),
                        total_rp: h.subtotal_rp.nilai(),
                        catatan: "Dijual utuh tanpa pecahan.".to_owned(),
                        qty_milli: Some(qty_milli),
                        nominal_terkunci_rp: None,
                    }
                }
                Err(_) => FfiPratinjauJualSatuan {
                    teks_jumlah: format!("0 {nama_satuan}"),
                    total_rp: 0,
                    catatan: "Angka terlalu besar atau satuan tidak valid.".to_owned(),
                    qty_milli: None,
                    nominal_terkunci_rp: None,
                },
            }
        }
        "BERAT" => {
            let satuan = SatuanBarang {
                unit_name: nama_satuan,
                conversion_milli: SKALA_MILLI,
                sell_price_rp: Some(Rupiah::dari_i64(harga_rp)),
                is_base: true,
                allow_fraction: boleh_pecahan,
            };
            match hitung_baris_satuan(
                JumlahMilli::dari_i64(angka),
                &satuan,
                Rupiah::dari_i64(harga_rp),
            ) {
                Ok(h) => FfiPratinjauJualSatuan {
                    teks_jumlah: format!("{} gram", format_ribuan_id(angka)),
                    total_rp: h.subtotal_rp.nilai(),
                    catatan:
                        "Subtotal dihitung dari berat dan dibulatkan setengah menjauh dari nol."
                            .to_owned(),
                    qty_milli: Some(angka),
                    nominal_terkunci_rp: None,
                },
                Err(_) => FfiPratinjauJualSatuan {
                    teks_jumlah: format!("{} gram", format_ribuan_id(angka)),
                    total_rp: 0,
                    catatan: "Satuan ini tidak boleh dijual pecahan / berat.".to_owned(),
                    qty_milli: None,
                    nominal_terkunci_rp: None,
                },
            }
        }
        "NOMINAL" => {
            let satuan = SatuanBarang {
                unit_name: nama_satuan,
                conversion_milli: SKALA_MILLI,
                sell_price_rp: Some(Rupiah::dari_i64(harga_rp)),
                is_base: true,
                allow_fraction: boleh_pecahan,
            };
            match hitung_beli_per_nominal(
                Rupiah::dari_i64(angka),
                Rupiah::dari_i64(harga_rp),
                &satuan,
            ) {
                Ok(h) => FfiPratinjauJualSatuan {
                    teks_jumlah: format!("{} gram", format_ribuan_id(h.qty_milli.nilai())),
                    total_rp: h.subtotal_terkunci_rp.nilai(),
                    catatan: format!(
                        "Total dikunci Rp {} (tidak dihitung ulang dari berat).",
                        format_ribuan_id(h.subtotal_terkunci_rp.nilai())
                    ),
                    qty_milli: None,
                    nominal_terkunci_rp: Some(h.subtotal_terkunci_rp.nilai()),
                },
                Err(_) => FfiPratinjauJualSatuan {
                    teks_jumlah: "0 gram".to_owned(),
                    total_rp: angka,
                    catatan: if !boleh_pecahan {
                        "Barang ini tidak boleh dijual per nominal.".to_owned()
                    } else {
                        "Nominal terlalu kecil (kurang dari 1 gram).".to_owned()
                    },
                    qty_milli: None,
                    nominal_terkunci_rp: None,
                },
            }
        }
        _ => FfiPratinjauJualSatuan {
            teks_jumlah: "0".to_owned(),
            total_rp: 0,
            catatan: "Mode jual tidak dikenali.".to_owned(),
            qty_milli: None,
            nominal_terkunci_rp: None,
        },
    }
}
