//! Jembatan UniFFI tipis untuk katalog barang bertingkat `PR 1b`.

use crate::barang_katalog::{FfiStatusSimpanBarang, peta_error_katalog_publik};
use crate::{FfiMesinKasir, FfiUiError, peta_error};
use ata_core::barang_katalog::StatusSimpanBarang;
use ata_core::barang_satuan_bertingkat::{
    InputBarangBertingkat, InputSatuanTambahanMentah, SATUAN_LAINNYA_LABEL, daftar_avatar_bawaan,
    daftar_kategori_bawaan, petunjuk_sesi_kelola_barang, simpan_barang_bertingkat_wo,
};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::ui::peta_error_buat_barang;

/// Masukan mentah satu satuan bertingkat tambahan dari layar Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSatuanTambahanMentah {
    pub nama_satuan: String,
    pub isi_konversi_teks: String,
    pub harga_eceran_teks: String,
    pub harga_grosir_teks: String,
    pub barcode: String,
    pub boleh_pecahan: bool,
}

/// Masukan mentah form barang lengkap `PR 1b`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiInputBarangBertingkat {
    pub nama: String,
    pub kategori: String,
    pub avatar_simbol: String,
    pub satuan_dasar: String,
    pub harga_eceran_dasar_teks: String,
    pub harga_grosir_dasar_teks: String,
    pub harga_beli_teks: String,
    pub barcode_dasar: String,
    pub sku_opsional: String,
    pub boleh_pecahan_dasar: bool,
    pub satuan_tambahan: Vec<FfiSatuanTambahanMentah>,
    pub konfirmasi_nama_sama: bool,
}

/// Mengembalikan daftar kategori baku dari `ata-core`.
#[uniffi::export]
#[must_use]
pub fn daftar_kategori_bawaan_ffi() -> Vec<String> {
    daftar_kategori_bawaan()
}

/// Mengembalikan daftar avatar/simbol barang dari `ata-core`.
#[uniffi::export]
#[must_use]
pub fn daftar_avatar_bawaan_ffi() -> Vec<String> {
    daftar_avatar_bawaan()
}

/// Mengembalikan label resmi opsi satuan ketik bebas dari `ata-core`.
#[uniffi::export]
#[must_use]
pub fn satuan_lainnya_label_ffi() -> String {
    SATUAN_LAINNYA_LABEL.to_owned()
}

/// Mengembalikan teks petunjuk sesi PIN Kelola Barang resmi dari `ata-core`.
#[uniffi::export]
#[must_use]
pub fn petunjuk_sesi_kelola_barang_ffi() -> String {
    petunjuk_sesi_kelola_barang().to_owned()
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Menyimpan barang lengkap `PR 1b` (satuan bertingkat, grosir, barcode per satuan,
    /// timbang/nominal, kategori, avatar, dan `harga_beli` *write-only*) memakai sesi
    /// Kelola Barang aktif atau `pin_opsional`.
    pub fn simpan_barang_bertingkat_wo(
        &self,
        input: FfiInputBarangBertingkat,
        pin_opsional: Option<String>,
    ) -> Result<FfiStatusSimpanBarang, FfiUiError> {
        let req = InputBarangBertingkat {
            nama: input.nama,
            kategori: input.kategori,
            avatar_simbol: input.avatar_simbol,
            satuan_dasar: input.satuan_dasar,
            harga_eceran_dasar_teks: input.harga_eceran_dasar_teks,
            harga_grosir_dasar_teks: input.harga_grosir_dasar_teks,
            harga_beli_teks: input.harga_beli_teks,
            barcode_dasar: input.barcode_dasar,
            sku_opsional: input.sku_opsional,
            boleh_pecahan_dasar: input.boleh_pecahan_dasar,
            satuan_tambahan: input
                .satuan_tambahan
                .into_iter()
                .map(|s| InputSatuanTambahanMentah {
                    nama_satuan: s.nama_satuan,
                    isi_konversi_teks: s.isi_konversi_teks,
                    harga_eceran_teks: s.harga_eceran_teks,
                    harga_grosir_teks: s.harga_grosir_teks,
                    barcode: s.barcode,
                    boleh_pecahan: s.boleh_pecahan,
                })
                .collect(),
            konfirmasi_nama_sama: input.konfirmasi_nama_sama,
        };

        let jam = self.mesin.jam();
        let pin_ada = pin_opsional.filter(|p| !p.trim().is_empty());
        let tiket = if let Some(ref pin) = pin_ada {
            let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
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
                Ok(simpan_barang_bertingkat_wo(db, tiket, jam.as_ref(), &req)
                    .map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;

        if let Some(ref pin) = pin_ada {
            let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
            let tiket_sesi = self
                .mesin
                .dengan_db(|db| {
                    Ok(ata_core::otorisasi::terbitkan_tiket_tambah_barang(
                        db,
                        pengguna.as_ref(),
                        pin,
                        jam.as_ref(),
                    )
                    .map_err(|e| peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(e)))))
                })
                .map_err(peta_error)??;
            self.mesin
                .buka_sesi_kelola_barang(tiket_sesi)
                .map_err(peta_error)?;
        }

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
}
