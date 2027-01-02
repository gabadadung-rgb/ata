//! Jembatan UniFFI tipis untuk PR 3: ekspor/impor CSV, Kode Pemulihan,
//! cadangan terenkripsi `ATABKP01`, pemulihan ke DB kosong, dan reset PIN.

use crate::barang_katalog::peta_error_katalog_publik;
use crate::{FfiMesinKasir, FfiUiError, FfiUiErrorCode, peta_error};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::csv_katalog::{ekspor_csv_tanpa_harga_beli, impor_csv_katalog};
use ata_core::kode_pemulihan::{
    ErrorPemulihan, buat_cadangan_terenkripsi, pengingat_cadangan, pulihkan_cadangan_ke_db_kosong,
    reset_pin_dengan_kode_pemulihan, terbitkan_kode_pemulihan,
};
use ata_core::ui::peta_error_buat_barang;

/// Hasil impor CSV yang dirender oleh UI Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHasilImporCsv {
    pub jumlah_diimpor: u32,
    pub ada_harga_beli: bool,
    pub pesan_peringatan_hapus: String,
}

fn err_ffi(code: FfiUiErrorCode, msg: String) -> FfiUiError {
    FfiUiError::Kode {
        code,
        detail: Some(msg),
        sisa_percobaan: None,
        locked_until_ms: None,
    }
}

fn peta_err_pemulihan(e: ErrorPemulihan) -> FfiUiError {
    let code = match e {
        ErrorPemulihan::KodeTidakValid(_) | ErrorPemulihan::CadanganRusak(_) => {
            FfiUiErrorCode::InvalidInput
        }
        ErrorPemulihan::Terkunci(_) => FfiUiErrorCode::UserLocked,
        ErrorPemulihan::BelumDiterbitkan | ErrorPemulihan::DbTidakKosong => {
            FfiUiErrorCode::DeviceNotReady
        }
        ErrorPemulihan::Kripto(_) | ErrorPemulihan::Database(_) => FfiUiErrorCode::DbError,
    };
    err_ffi(code, e.to_string())
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Mengekspor katalog barang ke CSV tanpa kolom harga beli/modal.
    pub fn ekspor_csv_tanpa_harga_beli_ffi(&self) -> Result<String, FfiUiError> {
        self.mesin
            .dengan_db(|db| Ok(ekspor_csv_tanpa_harga_beli(db).map_err(peta_error_katalog_publik)))
            .map_err(peta_error)?
    }

    /// Mengimpor katalog CSV semua-atau-tidak-sama-sekali (harga_beli opsional langsung dienkripsi).
    pub fn impor_csv_katalog_ffi(
        &self,
        teks_csv: String,
        pin_opsional: Option<String>,
    ) -> Result<FfiHasilImporCsv, FfiUiError> {
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let sekarang_ms = jam
            .sekarang_ms()
            .map_err(|e| err_ffi(FfiUiErrorCode::DbError, e.to_string()))?;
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
                Ok(impor_csv_katalog(db, tiket, sekarang_ms, &teks_csv)
                    .map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;
        Ok(FfiHasilImporCsv {
            jumlah_diimpor: hasil.jumlah_diimpor as u32,
            ada_harga_beli: hasil.ada_harga_beli,
            pesan_peringatan_hapus: hasil.pesan_peringatan_hapus,
        })
    }

    /// Menerbitkan Kode Pemulihan baru (hanya owner; ditampilkan sekali dengan FLAG_SECURE).
    pub fn terbitkan_kode_pemulihan_ffi(&self, pin_owner: String) -> Result<String, FfiUiError> {
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let sekarang_ms = jam
            .sekarang_ms()
            .map_err(|e| err_ffi(FfiUiErrorCode::DbError, e.to_string()))?;
        let tiket = self
            .mesin
            .dengan_db(|db| {
                Ok(ata_core::otorisasi::terbitkan_tiket_tambah_barang(
                    db,
                    pengguna.as_ref(),
                    &pin_owner,
                    jam.as_ref(),
                )
                .map_err(|e| peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(e)))))
            })
            .map_err(peta_error)??;
        self.mesin
            .dengan_db(|db| {
                Ok(terbitkan_kode_pemulihan(db, tiket, sekarang_ms).map_err(peta_err_pemulihan))
            })
            .map_err(peta_error)?
    }

    /// Membuat file cadangan penuh terenkripsi (`ATABKP02`).
    /// Hanya Owner yang login dengan PIN terverifikasi di `ata-core` yang diizinkan.
    pub fn buat_cadangan_terenkripsi_ffi(
        &self,
        pin_owner: String,
        wrapped_owner_margin_key: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, FfiUiError> {
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let sekarang_ms = jam
            .sekarang_ms()
            .map_err(|e| err_ffi(FfiUiErrorCode::DbError, e.to_string()))?;
        let tiket = self
            .mesin
            .dengan_db(|db| {
                Ok(ata_core::otorisasi::terbitkan_tiket_cadangan_owner(
                    db,
                    pengguna.as_ref(),
                    &pin_owner,
                    jam.as_ref(),
                )
                .map_err(|e| peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(e)))))
            })
            .map_err(peta_error)??;
        self.mesin
            .dengan_db(|db| {
                Ok(
                    buat_cadangan_terenkripsi(db, tiket, sekarang_ms, wrapped_owner_margin_key)
                        .map_err(peta_err_pemulihan),
                )
            })
            .map_err(peta_error)?
    }

    /// Memulihkan file cadangan penuh `ATABKP02` ke DB kosong dengan Kode Pemulihan.
    pub fn pulihkan_cadangan_ffi(
        &self,
        berkas: Vec<u8>,
        kode_pemulihan: String,
    ) -> Result<String, FfiUiError> {
        let sekarang_ms = self
            .mesin
            .jam()
            .sekarang_ms()
            .map_err(|e| err_ffi(FfiUiErrorCode::DbError, e.to_string()))?;
        let tiket = self
            .mesin
            .dengan_db(|db| {
                Ok(ata_core::otorisasi::terbitkan_tiket_pemulihan_db_kosong(db)
                    .map_err(|e| peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(e)))))
            })
            .map_err(peta_error)??;
        let (_muatan, pesan) =
            self.mesin
                .dengan_db(|db| {
                    Ok(pulihkan_cadangan_ke_db_kosong(
                        db,
                        tiket,
                        &berkas,
                        &kode_pemulihan,
                        sekarang_ms,
                    )
                    .map_err(peta_err_pemulihan))
                })
                .map_err(peta_error)??;
        Ok(pesan)
    }

    /// Reset PIN owner dengan Kode Pemulihan (tiket hanya terbit sesudah kode terverifikasi).
    pub fn reset_pin_pemulihan_ffi(
        &self,
        owner_user_id: Vec<u8>,
        kode_pemulihan: String,
        pin_baru: String,
    ) -> Result<String, FfiUiError> {
        let uid: [u8; 16] = owner_user_id.try_into().map_err(|_| {
            err_ffi(
                FfiUiErrorCode::InvalidInput,
                "owner_user_id wajib 16 byte".to_owned(),
            )
        })?;
        let sekarang_ms = self
            .mesin
            .jam()
            .sekarang_ms()
            .map_err(|e| err_ffi(FfiUiErrorCode::DbError, e.to_string()))?;
        let tiket = self
            .mesin
            .dengan_db(|db| {
                Ok(
                    ata_core::otorisasi::terbitkan_tiket_pemulihan_terverifikasi(
                        db,
                        &kode_pemulihan,
                        sekarang_ms,
                    )
                    .map_err(|e| peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(e)))),
                )
            })
            .map_err(peta_error)??;
        self.mesin
            .dengan_db(|db| {
                Ok(reset_pin_dengan_kode_pemulihan(
                    db,
                    tiket,
                    uid,
                    &kode_pemulihan,
                    &pin_baru,
                    sekarang_ms,
                )
                .map_err(peta_err_pemulihan))
            })
            .map_err(peta_error)?
    }

    /// Mengambil pengingat cadangan berkala dari `ata-core`.
    pub fn pengingat_cadangan_ffi(&self) -> Result<Option<String>, FfiUiError> {
        let sekarang_ms = self
            .mesin
            .jam()
            .sekarang_ms()
            .map_err(|e| err_ffi(FfiUiErrorCode::DbError, e.to_string()))?;
        self.mesin
            .dengan_db(|db| Ok(pengingat_cadangan(db, sekarang_ms).map_err(peta_err_pemulihan)))
            .map_err(peta_error)?
    }
}
