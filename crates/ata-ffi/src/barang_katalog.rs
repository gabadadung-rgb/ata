//! Jembatan UniFFI tipis untuk katalog barang `PR 1a`.
//!
//! Seluruh satuan baku, SKU pendek acak (`ADR-0051`), deteksi dobel
//! (barcode/SKU tolak keras, nama sama minta konfirmasi), sesi kelola barang
//! 5 menit monotonik (`ADR-0050`), pencarian lokal, dan pesan sukses berasal dari `ata-core`.

use crate::barang_satuan::FfiBarangDenganSatuanView;
use crate::{FfiMesinKasir, FfiUiError, FfiUiErrorCode, peta_error};
use ata_core::barang_katalog::{
    ErrorBarangKatalog, InputBarangSederhana, StatusSimpanBarang, cocok_kueri_barang,
    daftar_satuan_bawaan,
};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::harga_beli_wo::ErrorHargaBeliWo;
use ata_core::ui::peta_error_buat_barang;

/// Masukan mentah dari form tambah barang sederhana (`PR 1a`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiInputBarangSederhana {
    pub nama: String,
    pub harga_jual_teks: String,
    pub harga_beli_teks: String,
    pub satuan: String,
    pub barcode: String,
    pub sku_opsional: String,
    pub konfirmasi_nama_sama: bool,
}

/// Hasil simpan barang sederhana yang diputuskan sepenuhnya oleh Rust.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusSimpanBarang {
    Tersimpan {
        product_id: Vec<u8>,
        sku: String,
        pesan_sukses: String,
    },
    PerluKonfirmasiNamaSama {
        pesan_peringatan: String,
    },
}

/// Mengembalikan daftar satuan baku ritel/UMKM dari `ata-core`.
#[uniffi::export]
#[must_use]
pub fn daftar_satuan_bawaan_ffi() -> Vec<String> {
    daftar_satuan_bawaan()
}

pub(crate) fn peta_error_katalog_publik(err: ErrorBarangKatalog) -> FfiUiError {
    peta_error_katalog(err)
}

fn peta_error_katalog(err: ErrorBarangKatalog) -> FfiUiError {
    match err {
        ErrorBarangKatalog::MasukanTidakValid(msg) | ErrorBarangKatalog::Duplikat(msg) => {
            FfiUiError::dari(FfiUiErrorCode::InvalidInput, Some(msg))
        }
        ErrorBarangKatalog::HargaBeliWo(inner) => match inner {
            ErrorHargaBeliWo::BuatBarang(b) => peta_error(peta_error_buat_barang(b)),
            ErrorHargaBeliWo::Otorisasi(o) => {
                peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(o)))
            }
            ErrorHargaBeliWo::NominalTidakValid => {
                FfiUiError::dari(FfiUiErrorCode::InvalidInput, Some(inner.to_string()))
            }
            ErrorHargaBeliWo::KunciServerBelumAda => {
                FfiUiError::dari(FfiUiErrorCode::DeviceNotReady, Some(inner.to_string()))
            }
            ErrorHargaBeliWo::EnkripsiGagal(_) | ErrorHargaBeliWo::Database(_) => {
                FfiUiError::dari(FfiUiErrorCode::DbError, Some(inner.to_string()))
            }
        },
        ErrorBarangKatalog::Database(msg) => FfiUiError::dari(FfiUiErrorCode::DbError, Some(msg)),
    }
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Membuka sesi Kelola Barang 5 menit (`ADR-0050`) setelah verifikasi PIN Owner.
    pub fn buka_sesi_kelola_barang(&self, pin: String) -> Result<(), FfiUiError> {
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let jam = self.mesin.jam();
        let tiket = self
            .mesin
            .dengan_db(|db| {
                Ok(ata_core::otorisasi::terbitkan_tiket_tambah_barang(
                    db,
                    pengguna.as_ref(),
                    &pin,
                    jam.as_ref(),
                )
                .map_err(|e| peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(e)))))
            })
            .map_err(peta_error)??;
        self.mesin
            .buka_sesi_kelola_barang(tiket)
            .map_err(peta_error)
    }

    /// Mengunci sesi Kelola Barang seketika (dipanggil saat keluar menu, ON_STOP, atau logout).
    pub fn kunci_sesi_kelola_barang(&self) -> Result<(), FfiUiError> {
        self.mesin.kunci_sesi_kelola_barang().map_err(peta_error)
    }

    /// Memeriksa status aktif sesi Kelola Barang berbasis jam monotonik Rust (`ADR-0050`).
    pub fn sesi_kelola_barang_aktif(&self) -> Result<bool, FfiUiError> {
        self.mesin.sesi_kelola_barang_aktif().map_err(peta_error)
    }

    /// Menyimpan barang sederhana memakai sesi Kelola Barang aktif atau membuka sesi dengan `pin_opsional`.
    pub fn simpan_barang_sederhana_wo(
        &self,
        input: FfiInputBarangSederhana,
        pin_opsional: Option<String>,
    ) -> Result<FfiStatusSimpanBarang, FfiUiError> {
        let req = InputBarangSederhana {
            nama: input.nama,
            harga_jual_teks: input.harga_jual_teks,
            harga_beli_teks: input.harga_beli_teks,
            satuan: input.satuan,
            barcode: input.barcode,
            sku_opsional: input.sku_opsional,
            konfirmasi_nama_sama: input.konfirmasi_nama_sama,
        };
        let tiket = if let Some(pin) = pin_opsional.filter(|p| !p.trim().is_empty()) {
            let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
            let jam = self.mesin.jam();
            self.mesin
                .dengan_db(|db| {
                    Ok(ata_core::otorisasi::terbitkan_tiket_tambah_barang(
                        db,
                        pengguna.as_ref(),
                        &pin,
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
            .simpan_barang_sederhana_sesi_wo(&req, tiket)
            .map_err(peta_error_katalog)?;
        Ok(match hasil {
            StatusSimpanBarang::Tersimpan {
                product_id,
                sku,
                pesan_sukses,
            } => FfiStatusSimpanBarang::Tersimpan {
                product_id: product_id.to_vec(),
                sku,
                pesan_sukses,
            },
            StatusSimpanBarang::PerluKonfirmasiNamaSama { pesan_peringatan } => {
                FfiStatusSimpanBarang::PerluKonfirmasiNamaSama { pesan_peringatan }
            }
        })
    }

    /// Mencari daftar barang lokal berdasarkan nama, SKU, atau barcode di `ata-core`.
    pub fn cari_barang_dengan_satuan(
        &self,
        kueri: String,
    ) -> Result<Vec<FfiBarangDenganSatuanView>, FfiUiError> {
        let semua = self.daftar_barang_dengan_satuan()?;
        if kueri.trim().is_empty() {
            return Ok(semua);
        }
        let tersaring = semua
            .into_iter()
            .filter(|barang| {
                let daftar_bc: Vec<&str> = barang
                    .units
                    .iter()
                    .filter_map(|u| u.barcode.as_deref())
                    .collect();
                cocok_kueri_barang(&barang.name, &barang.sku, &daftar_bc, &kueri)
            })
            .collect();
        Ok(tersaring)
    }
}
