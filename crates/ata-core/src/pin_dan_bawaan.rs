//! Aturan validasi panjang input PIN dan nilai bawaan tampilan barang/satuan (PR-2.7).
//!
//! Nilai dan aturan disamakan persis dengan kode Kotlin di `main`:
//! - `MainActivity.kt:1378`: batas panjang PIN 12 digit angka.
//! - `LayarDaftarBarang.kt:197-198`: `isiDasarBulat.coerceAtLeast(1L)` dan `sellPriceRp ?: 0L`.
//! - `LayarJualSatuan.kt:73-75`: satuan bawaan `"Kg"`, isi `1`, harga `18_000`, dasar, boleh pecahan.

use crate::uang::SKALA_MILLI;

/// Batas maksimum digit PIN yang boleh diketik pada layar masuk.
pub const BATAS_PANJANG_PIN: usize = 12;

/// Memeriksa apakah teks PIN yang sedang diketik hanya berisi digit ASCII dengan panjang `<= 12`.
#[must_use]
pub fn validasi_input_pin_sedang_diketik(input: &str) -> bool {
    input.len() <= BATAS_PANJANG_PIN && input.chars().all(|c| c.is_ascii_digit())
}

/// Menghitung isi dasar bulat aman untuk tampilan (`>= 1`).
///
/// Sama persis dengan `u.isiDasarBulat.coerceAtLeast(1L)` di `LayarDaftarBarang.kt`.
#[must_use]
pub const fn isi_dasar_aman_dari_milli(conversion_milli: i64) -> i64 {
    let bulat = conversion_milli / SKALA_MILLI;
    if bulat < 1 { 1 } else { bulat }
}

/// Harga jual tampilan dalam rupiah (`None` -> `0`).
///
/// Sama persis dengan `u.sellPriceRp ?: 0L` di `LayarDaftarBarang.kt`.
#[must_use]
pub const fn harga_jual_tampil_rp(sell_price_rp: Option<i64>) -> i64 {
    match sell_price_rp {
        Some(rp) => rp,
        None => 0,
    }
}

/// Data satuan bawaan bila indeks satuan di layar jual berada di luar daftar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SatuanBawaan {
    pub nama: &'static str,
    pub isi_dasar: i64,
    pub harga_jual_rp: i64,
    pub adalah_dasar: bool,
    pub boleh_pecahan: bool,
}

/// Mengembalikan satuan bawaan yang sama persis dengan `LayarJualSatuan.kt:74`.
#[must_use]
pub const fn satuan_bawaan() -> SatuanBawaan {
    SatuanBawaan {
        nama: "Kg",
        isi_dasar: 1,
        harga_jual_rp: 18_000,
        adalah_dasar: true,
        boleh_pecahan: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validasi_input_pin_sesuai_batas_main() {
        assert!(validasi_input_pin_sedang_diketik(""));
        assert!(validasi_input_pin_sedang_diketik("0"));
        assert!(validasi_input_pin_sedang_diketik("123456"));
        assert!(validasi_input_pin_sedang_diketik("123456789012"));

        assert!(!validasi_input_pin_sedang_diketik("1234567890123"));
        assert!(!validasi_input_pin_sedang_diketik("1234a"));
        assert!(!validasi_input_pin_sedang_diketik("12 34"));
        assert!(!validasi_input_pin_sedang_diketik("-1234"));
        assert!(!validasi_input_pin_sedang_diketik("١٢٣٤"));
    }

    #[test]
    fn isi_dasar_aman_dan_harga_jual_tampil() {
        assert_eq!(isi_dasar_aman_dari_milli(0), 1);
        assert_eq!(isi_dasar_aman_dari_milli(500), 1);
        assert_eq!(isi_dasar_aman_dari_milli(-2_000), 1);
        assert_eq!(isi_dasar_aman_dari_milli(1_000), 1);
        assert_eq!(isi_dasar_aman_dari_milli(12_000), 12);

        assert_eq!(harga_jual_tampil_rp(None), 0);
        assert_eq!(harga_jual_tampil_rp(Some(0)), 0);
        assert_eq!(harga_jual_tampil_rp(Some(18_000)), 18_000);
    }

    #[test]
    fn satuan_bawaan_cocok_dengan_kotlin_main() {
        let s = satuan_bawaan();
        assert_eq!(s.nama, "Kg");
        assert_eq!(s.isi_dasar, 1);
        assert_eq!(s.harga_jual_rp, 18_000);
        assert!(s.adalah_dasar);
        assert!(s.boleh_pecahan);
    }
}
