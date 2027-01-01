//! Tipe dan perhitungan uang serta jumlah barang untuk `ata-core`.
//!
//! Semua nominal uang disimpan sebagai bilangan bulat rupiah (`i64`).
//! Semua jumlah barang disimpan sebagai bilangan bulat perseribu (`i64`).
//! Tidak ada penggunaan angka pecahan (float) di modul ini.

use core::fmt;

/// Skala jumlah barang: `1.000` berarti 1 barang utuh.
pub const SKALA_MILLI: i64 = 1_000;

/// Skala persen berbasis basis poin: `10.000` berarti 100,00%.
pub const SKALA_BPS: u16 = 10_000;

/// Jenis kesalahan pada perhitungan uang atau jumlah barang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorUang {
    /// Jumlah barang pada baris penjualan harus lebih besar dari nol.
    JumlahHarusPositif {
        /// Nilai jumlah perseribu yang ditolak.
        nilai: i64,
    },
    /// Jumlah barang tidak boleh nol.
    JumlahNol,
    /// Harga satuan tidak boleh bernilai negatif.
    HargaNegatif {
        /// Nilai harga rupiah yang ditolak.
        nilai: i64,
    },
    /// Diskon nominal tidak boleh bernilai negatif.
    DiskonNegatif {
        /// Nilai diskon rupiah yang ditolak.
        nilai: i64,
    },
    /// Persentase diskon dalam basis poin harus berada di rentang `0..=10.000`.
    PersenDiLuarBatas {
        /// Nilai basis poin yang ditolak.
        bps: u16,
    },
    /// Nilai diskon melebihi nilai yang didiskon.
    DiskonMelebihiNilai {
        /// Nilai dasar sebelum diskon.
        nilai: i64,
        /// Nilai diskon yang diminta.
        diskon: i64,
    },
    /// Total tagihan tidak boleh bernilai negatif.
    TotalNegatif {
        /// Nilai total rupiah yang ditolak.
        nilai: i64,
    },
    /// Uang yang diterima tidak boleh bernilai negatif.
    UangDiterimaNegatif {
        /// Nilai uang diterima yang ditolak.
        nilai: i64,
    },
    /// Uang yang diterima kurang dari total tagihan.
    UangKurang {
        /// Total tagihan rupiah.
        total: i64,
        /// Uang yang diterima rupiah.
        diterima: i64,
    },
    /// Pembagi tidak boleh nol.
    PembagiNol,
    /// Hasil perhitungan melampaui batas penyimpanan bilangan bulat `i64`.
    Overflow,
}

impl fmt::Display for ErrorUang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JumlahHarusPositif { nilai } => {
                write!(f, "jumlah barang harus positif, diterima {nilai}")
            }
            Self::JumlahNol => write!(f, "jumlah barang tidak boleh nol"),
            Self::HargaNegatif { nilai } => {
                write!(f, "harga satuan tidak boleh negatif, diterima {nilai}")
            }
            Self::DiskonNegatif { nilai } => {
                write!(f, "diskon tidak boleh negatif, diterima {nilai}")
            }
            Self::PersenDiLuarBatas { bps } => {
                write!(
                    f,
                    "persen diskon harus antara 0 sampai {SKALA_BPS} bps, diterima {bps}"
                )
            }
            Self::DiskonMelebihiNilai { nilai, diskon } => {
                write!(f, "diskon Rp {diskon} melebihi nilai Rp {nilai}")
            }
            Self::TotalNegatif { nilai } => {
                write!(f, "total tagihan tidak boleh negatif, diterima {nilai}")
            }
            Self::UangDiterimaNegatif { nilai } => {
                write!(f, "uang diterima tidak boleh negatif, diterima {nilai}")
            }
            Self::UangKurang { total, diterima } => {
                write!(
                    f,
                    "uang diterima Rp {diterima} kurang dari total Rp {total}"
                )
            }
            Self::PembagiNol => write!(f, "pembagi tidak boleh nol"),
            Self::Overflow => write!(f, "hasil hitungan melampaui batas angka i64"),
        }
    }
}

impl std::error::Error for ErrorUang {}

/// Nominal uang dalam bilangan bulat rupiah (`i64`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rupiah(i64);

impl Rupiah {
    /// Nilai nol rupiah.
    pub const NOL: Self = Self(0);

    /// Membungkus bilangan bulat rupiah.
    #[must_use]
    pub const fn dari_i64(nilai: i64) -> Self {
        Self(nilai)
    }

    /// Mengambil angka bulat rupiah di dalamnya.
    #[must_use]
    pub const fn nilai(self) -> i64 {
        self.0
    }

    /// Menjumlahkan dua nilai rupiah dengan pengecekan overflow.
    pub fn tambah(self, lain: Self) -> Result<Self, ErrorUang> {
        self.0
            .checked_add(lain.0)
            .map(Self)
            .ok_or(ErrorUang::Overflow)
    }

    /// Mengurangkan dua nilai rupiah dengan pengecekan overflow.
    pub fn kurang(self, lain: Self) -> Result<Self, ErrorUang> {
        self.0
            .checked_sub(lain.0)
            .map(Self)
            .ok_or(ErrorUang::Overflow)
    }
}

/// Jumlah barang dalam satuan perseribu (`qty_milli`).
///
/// Contoh: `1,5` barang disimpan sebagai `1_500`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JumlahMilli(i64);

impl JumlahMilli {
    /// Membungkus jumlah barang dalam satuan perseribu.
    #[must_use]
    pub const fn dari_i64(nilai: i64) -> Self {
        Self(nilai)
    }

    /// Mengonversi jumlah barang utuh menjadi perseribu dengan pengecekan overflow.
    pub fn dari_satuan(utuh: i64) -> Result<Self, ErrorUang> {
        utuh.checked_mul(SKALA_MILLI)
            .map(Self)
            .ok_or(ErrorUang::Overflow)
    }

    /// Mengambil angka bulat perseribu di dalamnya.
    #[must_use]
    pub const fn nilai(self) -> i64 {
        self.0
    }
}

/// Pilihan diskon untuk baris barang atau seluruh keranjang.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Diskon {
    /// Potongan nominal dalam rupiah.
    Nominal(Rupiah),
    /// Potongan persentase dalam basis poin (`0..=10.000`, mis. 10% = `1_000`).
    PersenBps(u16),
}

impl Diskon {
    /// Membuat nilai tanpa diskon (potongan Rp 0).
    #[must_use]
    pub const fn tanpa_diskon() -> Self {
        Self::Nominal(Rupiah::NOL)
    }
}

/// Satu baris barang dalam keranjang penjualan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarisKeranjang {
    /// Jumlah barang dalam satuan perseribu (harus > 0).
    pub jumlah: JumlahMilli,
    /// Harga satuan dalam rupiah (tidak boleh negatif).
    pub harga_satuan: Rupiah,
    /// Diskon yang berlaku khusus untuk baris ini.
    pub diskon: Diskon,
}

/// Hasil perhitungan satu baris keranjang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RincianBaris {
    /// Nilai kotor sebelum diskon (`jumlah × harga_satuan`, dibulatkan setengah menjauh dari nol).
    pub nilai_kotor: Rupiah,
    /// Nilai potongan diskon baris.
    pub nilai_diskon: Rupiah,
    /// Total baris setelah diskon (`nilai_kotor - nilai_diskon`).
    pub total_baris: Rupiah,
}

/// Ringkasan hasil perhitungan seluruh keranjang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingkasanKeranjang {
    /// Jumlah nilai kotor semua baris sebelum diskon apa pun.
    pub subtotal: Rupiah,
    /// Jumlah seluruh potongan diskon per baris.
    pub diskon_baris: Rupiah,
    /// Subtotal setelah dikurangi diskon per baris.
    pub setelah_diskon_baris: Rupiah,
    /// Nilai potongan diskon tambahan di tingkat keranjang.
    pub diskon_keranjang: Rupiah,
    /// Gabungan diskon baris dan diskon keranjang.
    pub total_diskon: Rupiah,
    /// Total akhir yang harus dibayar pelanggan (`subtotal - total_diskon`).
    pub total: Rupiah,
}

/// Membagi `pembilang / penyebut` dan membulatkan setengah menjauh dari nol (*half away from zero*).
///
/// Contoh:
/// - `4.500 / 1.000 = 5`
/// - `-4.500 / 1.000 = -5`
pub fn bagi_bulat_setengah_jauh_dari_nol(
    pembilang: i128,
    penyebut: i128,
) -> Result<i64, ErrorUang> {
    if penyebut == 0 {
        return Err(ErrorUang::PembagiNol);
    }

    let negatif = (pembilang < 0) ^ (penyebut < 0);
    let abs_pembilang = pembilang.unsigned_abs();
    let abs_penyebut = penyebut.unsigned_abs();

    let mut hasil_abs = abs_pembilang / abs_penyebut;
    let sisa = abs_pembilang % abs_penyebut;

    // Bandingkan sisa >= (penyebut - sisa) agar tidak overflow saat dikali 2.
    if sisa >= abs_penyebut - sisa {
        hasil_abs = hasil_abs.checked_add(1).ok_or(ErrorUang::Overflow)?;
    }

    if negatif {
        let batas_min = i64::MIN.unsigned_abs() as u128;
        if hasil_abs > batas_min {
            return Err(ErrorUang::Overflow);
        }
        if hasil_abs == batas_min {
            return Ok(i64::MIN);
        }
        let nilai = i64::try_from(hasil_abs).map_err(|_| ErrorUang::Overflow)?;
        Ok(-nilai)
    } else {
        i64::try_from(hasil_abs).map_err(|_| ErrorUang::Overflow)
    }
}

/// Menghitung nilai satu baris (`jumlah × harga_satuan`) dalam rupiah.
///
/// Pembulatan memakai aturan setengah menjauh dari nol (*half away from zero*).
/// Jumlah negatif diperbolehkan agar simetris untuk keperluan retur nanti,
/// tetapi jumlah nol dan harga negatif ditolak.
pub fn hitung_nilai_baris(jumlah: JumlahMilli, harga_satuan: Rupiah) -> Result<Rupiah, ErrorUang> {
    if jumlah.0 == 0 {
        return Err(ErrorUang::JumlahNol);
    }
    if harga_satuan.0 < 0 {
        return Err(ErrorUang::HargaNegatif {
            nilai: harga_satuan.0,
        });
    }

    // Pakai i128 sebagai penampung sementara agar perkalian tidak cepat overflow.
    let pembilang = i128::from(jumlah.0)
        .checked_mul(i128::from(harga_satuan.0))
        .ok_or(ErrorUang::Overflow)?;
    let hasil = bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(SKALA_MILLI))?;
    Ok(Rupiah(hasil))
}

/// Menghitung nilai potongan diskon rupiah untuk sebuah nilai dasar non-negatif.
pub fn hitung_diskon(nilai: Rupiah, diskon: Diskon) -> Result<Rupiah, ErrorUang> {
    if nilai.0 < 0 {
        return Err(ErrorUang::TotalNegatif { nilai: nilai.0 });
    }

    let potongan = match diskon {
        Diskon::Nominal(nominal) => {
            if nominal.0 < 0 {
                return Err(ErrorUang::DiskonNegatif { nilai: nominal.0 });
            }
            nominal
        }
        Diskon::PersenBps(bps) => {
            if bps > SKALA_BPS {
                return Err(ErrorUang::PersenDiLuarBatas { bps });
            }
            let pembilang = i128::from(nilai.0)
                .checked_mul(i128::from(bps))
                .ok_or(ErrorUang::Overflow)?;
            let hasil = bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(SKALA_BPS))?;
            Rupiah(hasil)
        }
    };

    if potongan.0 > nilai.0 {
        return Err(ErrorUang::DiskonMelebihiNilai {
            nilai: nilai.0,
            diskon: potongan.0,
        });
    }

    Ok(potongan)
}

/// Menghitung rincian satu baris keranjang penjualan.
///
/// Jumlah barang wajib lebih besar dari nol (`qty_milli > 0`).
pub fn hitung_rincian_baris(baris: BarisKeranjang) -> Result<RincianBaris, ErrorUang> {
    if baris.jumlah.0 <= 0 {
        return Err(ErrorUang::JumlahHarusPositif {
            nilai: baris.jumlah.0,
        });
    }

    let nilai_kotor = hitung_nilai_baris(baris.jumlah, baris.harga_satuan)?;
    let nilai_diskon = hitung_diskon(nilai_kotor, baris.diskon)?;
    let total_baris = nilai_kotor.kurang(nilai_diskon)?;

    Ok(RincianBaris {
        nilai_kotor,
        nilai_diskon,
        total_baris,
    })
}

/// Menghitung subtotal, seluruh diskon, dan total akhir keranjang penjualan.
pub fn hitung_total_keranjang(
    baris: &[BarisKeranjang],
    diskon_keranjang: Diskon,
) -> Result<RingkasanKeranjang, ErrorUang> {
    let mut subtotal = Rupiah::NOL;
    let mut diskon_baris = Rupiah::NOL;

    for item in baris {
        let rincian = hitung_rincian_baris(*item)?;
        subtotal = subtotal.tambah(rincian.nilai_kotor)?;
        diskon_baris = diskon_baris.tambah(rincian.nilai_diskon)?;
    }

    let setelah_diskon_baris = subtotal.kurang(diskon_baris)?;
    let potongan_keranjang = hitung_diskon(setelah_diskon_baris, diskon_keranjang)?;
    let total_diskon = diskon_baris.tambah(potongan_keranjang)?;
    let total = subtotal.kurang(total_diskon)?;

    Ok(RingkasanKeranjang {
        subtotal,
        diskon_baris,
        setelah_diskon_baris,
        diskon_keranjang: potongan_keranjang,
        total_diskon,
        total,
    })
}

/// Menghitung uang kembalian pembayaran tunai (`uang_diterima - total`).
pub fn hitung_kembalian(total: Rupiah, uang_diterima: Rupiah) -> Result<Rupiah, ErrorUang> {
    if total.0 < 0 {
        return Err(ErrorUang::TotalNegatif { nilai: total.0 });
    }
    if uang_diterima.0 < 0 {
        return Err(ErrorUang::UangDiterimaNegatif {
            nilai: uang_diterima.0,
        });
    }
    if uang_diterima.0 < total.0 {
        return Err(ErrorUang::UangKurang {
            total: total.0,
            diterima: uang_diterima.0,
        });
    }

    uang_diterima.kurang(total)
}

/// Memvalidasi teks nominal uang bulat rupiah non-negatif dari layar kasir.
///
/// Seluruh kolom input uang di Android (`LayarBukaKasir`, `LayarBayar`, `LayarTutupKasir`)
/// hanya mengirim digit ASCII tanpa titik ribuan (`all { it.isDigit() }`), sehingga tanda `-`,
/// titik, koma, huruf, string kosong, serta nilai di atas `i64::MAX` ditolak dengan pesan awam.
pub fn parse_rupiah_non_negatif(teks: &str, nama_kolom: &str) -> Result<i64, String> {
    let label = nama_kolom.trim();
    let label_tampil = if label.is_empty() { "nominal" } else { label };
    let bersih = teks.trim();
    if bersih.is_empty() || !bersih.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "Masukkan {label_tampil} berupa angka bulat rupiah."
        ));
    }
    bersih.parse::<i64>().map_err(|_| {
        format!("Nilai {label_tampil} terlalu besar. Periksa kembali angka yang diisi.")
    })
}

/// Memformat bilangan bulat rupiah dengan pemisah ribuan titik (`'.'`), tanpa float.
///
/// Contoh: `0` -> `"0"`, `100_000` -> `"100.000"`, `1_250_000` -> `"1.250.000"`.
/// Nilai negatif memakai awalan `'-'` dan memakai `unsigned_abs()` sehingga aman untuk `i64::MIN`.
#[must_use]
pub fn format_rupiah_ribuan(nilai: i64) -> String {
    let negatif = nilai < 0;
    let angka = nilai.unsigned_abs().to_string();
    let len = angka.len();
    let mut hasil = String::with_capacity(len + len / 3 + usize::from(negatif));
    if negatif {
        hasil.push('-');
    }
    for (i, ch) in angka.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            hasil.push('.');
        }
        hasil.push(ch);
    }
    hasil
}

#[cfg(test)]
mod tests_parse_rupiah {
    use super::parse_rupiah_non_negatif;

    #[test]
    fn valid_digit_polos_diterima() {
        assert_eq!(parse_rupiah_non_negatif("0", "modal awal"), Ok(0));
        assert_eq!(
            parse_rupiah_non_negatif("250000", "modal awal"),
            Ok(250_000)
        );
        assert_eq!(
            parse_rupiah_non_negatif(" 1000 ", "uang diterima"),
            Ok(1_000)
        );
    }

    #[test]
    fn masukan_salah_dan_overflow_ditolak_dengan_pesan_awam() {
        for salah in ["", "   ", "-100", "10.000", "10,5", "abc"] {
            let err = parse_rupiah_non_negatif(salah, "uang diterima").unwrap_err();
            assert_eq!(err, "Masukkan uang diterima berupa angka bulat rupiah.");
        }
        let err_overflow =
            parse_rupiah_non_negatif("99999999999999999999999", "uang dihitung").unwrap_err();
        assert!(err_overflow.contains("terlalu besar"));
        assert!(!err_overflow.contains("code="));
        assert!(!err_overflow.contains("detail="));
    }

    #[test]
    fn format_rupiah_ribuan_nol_ribuan_jutaan_dan_maksimum() {
        assert_eq!(super::format_rupiah_ribuan(0), "0");
        assert_eq!(super::format_rupiah_ribuan(999), "999");
        assert_eq!(super::format_rupiah_ribuan(1_000), "1.000");
        assert_eq!(super::format_rupiah_ribuan(100_000), "100.000");
        assert_eq!(super::format_rupiah_ribuan(500_000), "500.000");
        assert_eq!(super::format_rupiah_ribuan(1_250_000), "1.250.000");
        assert_eq!(
            super::format_rupiah_ribuan(i64::MAX),
            "9.223.372.036.854.775.807"
        );
        assert_eq!(super::format_rupiah_ribuan(-100_000), "-100.000");
        assert_eq!(
            super::format_rupiah_ribuan(i64::MIN),
            "-9.223.372.036.854.775.808"
        );
    }
}
