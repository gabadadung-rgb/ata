//! Jembatan UniFFI tipis untuk katalog barang `PR 1a`.
//!
//! Seluruh satuan baku, SKU otomatis, deteksi dobel, validasi rupiah,
//! pencarian lokal, otorisasi Owner + PIN, dan pesan sukses berasal dari `ata-core`.

use crate::barang_satuan::FfiBarangDenganSatuanView;
use crate::{FfiMesinKasir, FfiUiError, FfiUiErrorCode, peta_error};
use ata_core::barang_katalog::{
    ErrorBarangKatalog, InputBarangSederhana, cocok_kueri_barang, daftar_satuan_bawaan,
    simpan_barang_sederhana_wo,
};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::harga_beli_wo::ErrorHargaBeliWo;
use ata_core::otorisasi::terbitkan_tiket_tambah_barang;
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
}

/// Hasil simpan barang sederhana beserta pesan sukses resmi dari Rust.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHasilBarangSederhana {
    pub product_id: Vec<u8>,
    pub sku: String,
    pub pesan_sukses: String,
}

/// Mengembalikan daftar satuan baku ritel/UMKM dari `ata-core`.
#[uniffi::export]
#[must_use]
pub fn daftar_satuan_bawaan_ffi() -> Vec<String> {
    daftar_satuan_bawaan()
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
    /// Menyimpan barang sederhana beserta opsional amplop `harga_beli` *write-only*.
    ///
    /// Seluruh validasi, pembuatan ID/SKU otomatis, deteksi dobel, dan pesan sukses
    /// dilakukan di `ata-core` dalam satu transaksi DB setelah verifikasi Owner + PIN.
    pub fn simpan_barang_sederhana_wo(
        &self,
        input: FfiInputBarangSederhana,
        pin: String,
    ) -> Result<FfiHasilBarangSederhana, FfiUiError> {
        let req = InputBarangSederhana {
            nama: input.nama,
            harga_jual_teks: input.harga_jual_teks,
            harga_beli_teks: input.harga_beli_teks,
            satuan: input.satuan,
            barcode: input.barcode,
            sku_opsional: input.sku_opsional,
        };
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let jam = self.mesin.jam();
        let hasil = self
            .mesin
            .dengan_db(|db| {
                let tiket = match terbitkan_tiket_tambah_barang(
                    db,
                    pengguna.as_ref(),
                    &pin,
                    jam.as_ref(),
                ) {
                    Ok(t) => t,
                    Err(e) => {
                        return Ok(Err(peta_error(peta_error_buat_barang(
                            ErrorBuatBarang::Otorisasi(e),
                        ))));
                    }
                };
                Ok(simpan_barang_sederhana_wo(db, tiket, jam.as_ref(), &req)
                    .map_err(peta_error_katalog))
            })
            .map_err(peta_error)??;
        Ok(FfiHasilBarangSederhana {
            product_id: hasil.product_id.to_vec(),
            sku: hasil.sku,
            pesan_sukses: hasil.pesan_sukses,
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
