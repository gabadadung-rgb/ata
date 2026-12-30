//! Perhitungan penjualan berdasarkan satuan (`4C.1 PR-3`):
//! - Satuan dasar (`is_base = true`, `conversion_milli = 1_000`) dan banyak ukuran dus (`6`, `12`, `24`, `48`+).
//! - Pembulatan uang dan jumlah selalu memakai bilangan bulat (`i64`) dengan aturan
//!   setengah menjauh dari nol (*half away from zero*, `ADR-0043`). Tidak ada float.
//! - `allow_fraction` bawaan `false` (bijian/utuh): jumlah pecahan dan beli per nominal ditolak.
//! - Harga `0` dan negatif ditolak.
//! - Pembelian per nominal (hanya bila `allow_fraction = true`): total rupiah dikunci
//!   (`subtotal_terkunci_rp`), jumlah barang (`qty_milli`) dibulatkan setengah menjauh dari nol.

use core::fmt;

use crate::uang::{
    ErrorUang, JumlahMilli, Rupiah, SKALA_MILLI, bagi_bulat_setengah_jauh_dari_nol,
    hitung_nilai_baris,
};

/// Definisi satu satuan jual untuk suatu barang.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SatuanBarang {
    /// Nama satuan (mis. `"Biji"`, `"Kg"`, `"Dus 6"`, `"Dus 24"`).
    pub unit_name: String,
    /// Isi satuan dalam perseribu satuan dasar (wajib `> 0`; `1_000` untuk satuan dasar).
    pub conversion_milli: i64,
    /// Harga jual khusus satuan. Bila `None`, diturunkan dari harga dasar × konversi.
    /// Bila diisi, wajib lebih dari `Rp 0`.
    pub sell_price_rp: Option<Rupiah>,
    /// Menandai apakah ini satuan dasar barang.
    pub is_base: bool,
    /// `false` (bawaan) = bijian/utuh (tidak boleh pecahan atau beli per nominal).
    /// `true` = timbangan/curah (boleh pecahan dan boleh beli per nominal).
    pub allow_fraction: bool,
}

/// Hasil perhitungan satu baris penjualan berbasis satuan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HasilHitungSatuan {
    /// Harga jual per satu satuan yang dipakai.
    pub harga_satuan_rp: Rupiah,
    /// Subtotal baris dalam rupiah bulat (`half away from zero`).
    pub subtotal_rp: Rupiah,
    /// Jumlah setara dalam satuan dasar perseribu (`qty_milli`) untuk pemotongan stok.
    pub jumlah_dasar_milli: JumlahMilli,
}

/// Hasil perhitungan pembelian per nominal rupiah.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HasilBeliNominal {
    /// Nominal rupiah yang dikunci (tidak dihitung ulang dari hasil pembulatan jumlah).
    pub subtotal_terkunci_rp: Rupiah,
    /// Jumlah barang hasil pembagian dalam perseribu (mis. `278` = `278 gram` untuk harga per kg).
    pub qty_milli: JumlahMilli,
}

/// Kesalahan perhitungan satuan barang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorSatuan {
    KonversiTidakPositif { nilai: i64 },
    KonversiDasarBukanSeribu { nilai: i64 },
    NominalHarusPositif { nilai: i64 },
    HargaHarusPositif { nilai: i64 },
    PecahanTidakDiizinkan { unit_name: String, nilai: i64 },
    BeliNominalTidakDiizinkan { unit_name: String },
    Uang(ErrorUang),
}

impl From<ErrorUang> for ErrorSatuan {
    fn from(err: ErrorUang) -> Self {
        Self::Uang(err)
    }
}

impl fmt::Display for ErrorSatuan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KonversiTidakPositif { nilai } => {
                write!(f, "conversion_milli harus lebih dari 0, diterima {nilai}")
            }
            Self::KonversiDasarBukanSeribu { nilai } => {
                write!(
                    f,
                    "satuan dasar wajib memiliki conversion_milli = 1000, diterima {nilai}"
                )
            }
            Self::NominalHarusPositif { nilai } => {
                write!(f, "nominal rupiah harus lebih dari 0, diterima {nilai}")
            }
            Self::HargaHarusPositif { nilai } => {
                write!(f, "harga satuan harus lebih dari 0, diterima {nilai}")
            }
            Self::PecahanTidakDiizinkan { unit_name, nilai } => {
                write!(
                    f,
                    "satuan '{unit_name}' tidak boleh dijual pecahan (diterima {nilai} milli)"
                )
            }
            Self::BeliNominalTidakDiizinkan { unit_name } => {
                write!(
                    f,
                    "satuan '{unit_name}' tidak boleh dijual per nominal rupiah"
                )
            }
            Self::Uang(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ErrorSatuan {}

/// Memvalidasi aturan dasar `SatuanBarang`.
pub fn validasi_satuan(satuan: &SatuanBarang) -> Result<(), ErrorSatuan> {
    if satuan.conversion_milli <= 0 {
        return Err(ErrorSatuan::KonversiTidakPositif {
            nilai: satuan.conversion_milli,
        });
    }
    if satuan.is_base && satuan.conversion_milli != SKALA_MILLI {
        return Err(ErrorSatuan::KonversiDasarBukanSeribu {
            nilai: satuan.conversion_milli,
        });
    }
    if let Some(harga) = satuan.sell_price_rp
        && harga.nilai() <= 0
    {
        return Err(ErrorSatuan::HargaHarusPositif {
            nilai: harga.nilai(),
        });
    }
    Ok(())
}

/// Mengonversi jumlah dalam suatu satuan ke satuan dasar (`qty_milli`).
pub fn konversi_ke_satuan_dasar_milli(
    jumlah_satuan: JumlahMilli,
    conversion_milli: i64,
) -> Result<JumlahMilli, ErrorSatuan> {
    if jumlah_satuan.nilai() <= 0 {
        return Err(ErrorSatuan::Uang(ErrorUang::JumlahHarusPositif {
            nilai: jumlah_satuan.nilai(),
        }));
    }
    if conversion_milli <= 0 {
        return Err(ErrorSatuan::KonversiTidakPositif {
            nilai: conversion_milli,
        });
    }
    let pembilang = i128::from(jumlah_satuan.nilai())
        .checked_mul(i128::from(conversion_milli))
        .ok_or(ErrorSatuan::Uang(ErrorUang::Overflow))?;
    let hasil = bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(SKALA_MILLI))?;
    Ok(JumlahMilli::dari_i64(hasil))
}

/// Menghitung harga satuan, subtotal rupiah, dan jumlah satuan dasar untuk satu baris.
pub fn hitung_baris_satuan(
    jumlah_satuan: JumlahMilli,
    satuan: &SatuanBarang,
    harga_dasar_rp: Rupiah,
) -> Result<HasilHitungSatuan, ErrorSatuan> {
    validasi_satuan(satuan)?;
    if jumlah_satuan.nilai() <= 0 {
        return Err(ErrorSatuan::Uang(ErrorUang::JumlahHarusPositif {
            nilai: jumlah_satuan.nilai(),
        }));
    }
    if !satuan.allow_fraction && jumlah_satuan.nilai() % SKALA_MILLI != 0 {
        return Err(ErrorSatuan::PecahanTidakDiizinkan {
            unit_name: satuan.unit_name.clone(),
            nilai: jumlah_satuan.nilai(),
        });
    }
    if harga_dasar_rp.nilai() <= 0 {
        return Err(ErrorSatuan::HargaHarusPositif {
            nilai: harga_dasar_rp.nilai(),
        });
    }

    let harga_satuan_rp = match satuan.sell_price_rp {
        Some(khusus) => khusus,
        None => hitung_nilai_baris(
            JumlahMilli::dari_i64(satuan.conversion_milli),
            harga_dasar_rp,
        )?,
    };
    let subtotal_rp = hitung_nilai_baris(jumlah_satuan, harga_satuan_rp)?;
    let jumlah_dasar_milli =
        konversi_ke_satuan_dasar_milli(jumlah_satuan, satuan.conversion_milli)?;

    Ok(HasilHitungSatuan {
        harga_satuan_rp,
        subtotal_rp,
        jumlah_dasar_milli,
    })
}

/// Menghitung pembelian berdasarkan nominal rupiah (mis. beli gula Rp 5.000 pada Rp 18.000/kg).
///
/// Hanya diizinkan bila `satuan.allow_fraction = true`.
/// Keputusan pemilik (`ADR-0043`):
/// - Total rupiah dikunci sesuai nominal yang diminta pelanggan (`subtotal_terkunci_rp`).
/// - Jumlah barang (`qty_milli`) dibulatkan setengah menjauh dari nol (*half away from zero*).
pub fn hitung_beli_per_nominal(
    nominal_terkunci_rp: Rupiah,
    harga_per_satuan_rp: Rupiah,
    satuan: &SatuanBarang,
) -> Result<HasilBeliNominal, ErrorSatuan> {
    validasi_satuan(satuan)?;
    if !satuan.allow_fraction {
        return Err(ErrorSatuan::BeliNominalTidakDiizinkan {
            unit_name: satuan.unit_name.clone(),
        });
    }
    if nominal_terkunci_rp.nilai() <= 0 {
        return Err(ErrorSatuan::NominalHarusPositif {
            nilai: nominal_terkunci_rp.nilai(),
        });
    }
    if harga_per_satuan_rp.nilai() <= 0 {
        return Err(ErrorSatuan::HargaHarusPositif {
            nilai: harga_per_satuan_rp.nilai(),
        });
    }

    let pembilang = i128::from(nominal_terkunci_rp.nilai())
        .checked_mul(i128::from(SKALA_MILLI))
        .ok_or(ErrorSatuan::Uang(ErrorUang::Overflow))?;
    let qty_milli =
        bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(harga_per_satuan_rp.nilai()))?;
    if qty_milli <= 0 {
        return Err(ErrorSatuan::Uang(ErrorUang::JumlahHarusPositif {
            nilai: qty_milli,
        }));
    }

    Ok(HasilBeliNominal {
        subtotal_terkunci_rp: nominal_terkunci_rp,
        qty_milli: JumlahMilli::dari_i64(qty_milli),
    })
}

/// Menghitung pengurangan/perubahan stok dalam satuan dasar perseribu (`qty_milli`)
/// memakai aritmetika `i128` dan pembulatan setengah menjauh dari nol (`ADR-0043`).
///
/// Dipakai bersama oleh HP (`ata-core`) dan server (`ata-server`) agar hasil
/// selalu identik.
/// - `conversion_milli = None` berarti format lama (`v1`) atau tanpa satuan -> `1_000`.
/// - `qty_milli <= 0`, `conversion_milli <= 0`, dan hasil pembulatan `0` ditolak.
pub fn hitung_stok_dasar_milli(
    qty_milli: i64,
    conversion_milli: Option<i64>,
) -> Result<i64, ErrorSatuan> {
    if qty_milli <= 0 {
        return Err(ErrorSatuan::Uang(ErrorUang::JumlahHarusPositif {
            nilai: qty_milli,
        }));
    }
    let konversi = conversion_milli.unwrap_or(SKALA_MILLI);
    if konversi <= 0 {
        return Err(ErrorSatuan::KonversiTidakPositif { nilai: konversi });
    }
    let pembilang = i128::from(qty_milli)
        .checked_mul(i128::from(konversi))
        .ok_or(ErrorSatuan::Uang(ErrorUang::Overflow))?;
    let hasil = bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(SKALA_MILLI))?;
    if hasil <= 0 {
        return Err(ErrorSatuan::Uang(ErrorUang::JumlahHarusPositif {
            nilai: hasil,
        }));
    }
    Ok(hasil)
}
