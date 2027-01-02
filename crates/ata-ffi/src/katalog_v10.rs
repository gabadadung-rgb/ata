//! Jembatan UniFFI tipis untuk `katalog_v10`: Expired Awal, Paket Sembako tanpa harga,
//! template & pratinjau CSV atomik (satuan bertingkat + stok awal), dan filter Aktif/Tipis/Exp/Arsip.

use crate::barang_katalog::peta_error_katalog_publik;
use crate::{FfiMesinKasir, FfiUiError, FfiUiErrorCode, peta_error};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::katalog_v10::{
    FilterBarangV10, daftar_id_barang_terfilter, daftar_paket_sembako_tanpa_harga,
    impor_csv_v10_atomik, pratinjau_csv_katalog_v10, ringkasan_filter_barang,
    tambah_bulan_expired_awal, template_csv_katalog_v10,
};
use ata_core::ui::peta_error_buat_barang;

/// Pilihan filter tersegmentasi layar Barang.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiFilterBarangV10 {
    Aktif,
    Tipis,
    Exp,
    Arsip,
}

/// Jumlah item untuk tiap segmen filter layar Barang.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiRingkasanFilterBarang {
    pub aktif: u32,
    pub tipis: u32,
    pub exp: u32,
    pub arsip: u32,
}

/// Satu item katalog `Paket Sembako` **tanpa harga**.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiItemPaketSembako {
    pub kode: String,
    pub nama: String,
    pub satuan_dasar: String,
    pub kategori: String,
    pub avatar_simbol: String,
}

/// Satu baris hasil pratinjau CSV sebelum konfirmasi impor.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBarisPratinjauCsvV10 {
    pub nomor_baris: u32,
    pub sku: String,
    pub nama: String,
    pub kategori: String,
    pub satuan_dasar: String,
    pub harga_eceran_rp: i64,
    pub stok_awal_milli: i64,
    pub satuan_tambahan: String,
    pub expired_awal: String,
    pub valid: bool,
    pub pesan_status: String,
}

/// Hasil impor CSV atomik.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHasilImporCsvV10 {
    pub jumlah_diimpor: u32,
    pub pesan_peringatan_hapus: String,
}

/// Mengembalikan daftar template `Paket Sembako` tanpa harga dari Rust.
#[uniffi::export]
#[must_use]
pub fn daftar_paket_sembako_ffi() -> Vec<FfiItemPaketSembako> {
    daftar_paket_sembako_tanpa_harga()
        .into_iter()
        .map(|i| FfiItemPaketSembako {
            kode: i.kode.to_owned(),
            nama: i.nama.to_owned(),
            satuan_dasar: i.satuan_dasar.to_owned(),
            kategori: i.kategori.to_owned(),
            avatar_simbol: i.avatar_simbol.to_owned(),
        })
        .collect()
}

/// Mengembalikan isi template CSV resmi v10 (dengan satuan bertingkat & stok awal).
#[uniffi::export]
#[must_use]
pub fn template_csv_katalog_v10_ffi() -> String {
    template_csv_katalog_v10()
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Menghitung teks `MM/YYYY` untuk `+3 Bln`, `+6 Bln`, atau `+1 Thn` sepenuhnya di Rust.
    pub fn hitung_expired_tambah_bulan_ffi(&self, tambah_bulan: i32) -> Result<String, FfiUiError> {
        let sekarang_ms = self
            .mesin
            .jam()
            .sekarang_ms()
            .map_err(|e| FfiUiError::Kode {
                code: FfiUiErrorCode::DbError,
                detail: Some(e.to_string()),
                sisa_percobaan: None,
                locked_until_ms: None,
            })?;
        Ok(tambah_bulan_expired_awal(sekarang_ms, tambah_bulan))
    }

    /// Mengurai dan memvalidasi CSV per baris untuk pratinjau tanpa menulis ke database.
    pub fn pratinjau_csv_v10_ffi(
        &self,
        teks_csv: String,
    ) -> Result<Vec<FfiBarisPratinjauCsvV10>, FfiUiError> {
        let rows = self
            .mesin
            .dengan_db(|db| {
                Ok(pratinjau_csv_katalog_v10(db, &teks_csv).map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;
        Ok(rows
            .into_iter()
            .map(|r| FfiBarisPratinjauCsvV10 {
                nomor_baris: r.nomor_baris,
                sku: r.sku,
                nama: r.nama,
                kategori: r.kategori,
                satuan_dasar: r.satuan_dasar,
                harga_eceran_rp: r.harga_eceran_rp,
                stok_awal_milli: r.stok_awal_milli,
                satuan_tambahan: r.satuan_tambahan,
                expired_awal: r.expired_awal,
                valid: r.valid,
                pesan_status: r.pesan_status,
            })
            .collect())
    }

    /// Mengimpor baris CSV terpilih secara semua-atau-tidak-sama-sekali.
    pub fn impor_csv_v10_atomik_ffi(
        &self,
        teks_csv: String,
        nomor_baris_dipilih: Vec<u32>,
        pin_opsional: Option<String>,
    ) -> Result<FfiHasilImporCsvV10, FfiUiError> {
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let sekarang_ms = jam.sekarang_ms().map_err(|e| FfiUiError::Kode {
            code: FfiUiErrorCode::DbError,
            detail: Some(e.to_string()),
            sisa_percobaan: None,
            locked_until_ms: None,
        })?;
        let pin_ada = pin_opsional.filter(|p| !p.trim().is_empty());
        let tiket = if let Some(ref pin) = pin_ada {
            self.mesin
                .dengan_db(|db| {
                    Ok(ata_core::otorisasi::terbitkan_tiket_tambah_barang(
                        db,
                        pengguna.as_ref(),
                        pin,
                        jam.as_ref(),
                    )
                    .map_err(|e| peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(e)))))
                })
                .map_err(peta_error)??
        } else {
            self.mesin
                .ambil_tiket_sesi_kelola_barang()
                .map_err(peta_error)?
        };
        let hasil = self
            .mesin
            .dengan_db(|db| {
                Ok(
                    impor_csv_v10_atomik(db, tiket, sekarang_ms, &teks_csv, &nomor_baris_dipilih)
                        .map_err(peta_error_katalog_publik),
                )
            })
            .map_err(peta_error)??;
        Ok(FfiHasilImporCsvV10 {
            jumlah_diimpor: hasil.jumlah_diimpor,
            pesan_peringatan_hapus: hasil.pesan_peringatan_hapus,
        })
    }

    /// Menghitung jumlah barang untuk segmen filter `Aktif`, `Tipis`, `Exp`, `Arsip`.
    pub fn ringkasan_filter_barang_ffi(&self) -> Result<FfiRingkasanFilterBarang, FfiUiError> {
        let r = self
            .mesin
            .dengan_db(|db| Ok(ringkasan_filter_barang(db).map_err(peta_error_katalog_publik)))
            .map_err(peta_error)??;
        Ok(FfiRingkasanFilterBarang {
            aktif: r.aktif,
            tipis: r.tipis,
            exp: r.exp,
            arsip: r.arsip,
        })
    }

    /// Mengembalikan daftar `product_id` untuk segmen filter terpilih.
    pub fn daftar_id_barang_terfilter_ffi(
        &self,
        filter: FfiFilterBarangV10,
    ) -> Result<Vec<Vec<u8>>, FfiUiError> {
        let f = match filter {
            FfiFilterBarangV10::Aktif => FilterBarangV10::Aktif,
            FfiFilterBarangV10::Tipis => FilterBarangV10::Tipis,
            FfiFilterBarangV10::Exp => FilterBarangV10::Exp,
            FfiFilterBarangV10::Arsip => FilterBarangV10::Arsip,
        };
        let ids = self
            .mesin
            .dengan_db(
                |db| Ok(daftar_id_barang_terfilter(db, f).map_err(peta_error_katalog_publik)),
            )
            .map_err(peta_error)??;
        Ok(ids.into_iter().map(|i| i.to_vec()).collect())
    }
}
