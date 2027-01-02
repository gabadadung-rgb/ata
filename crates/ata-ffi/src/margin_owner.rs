//! Jembatan UniFFI tipis untuk PR 5: margin owner dengan amplop kedua (`ADR-0055`).

use crate::{FfiMesinKasir, FfiUiError, FfiUiErrorCode, peta_error};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::margin_owner::{
    ErrorMarginOwner, StatusMarginOwner, baca_harga_beli_dan_margin_owner,
    bungkus_ulang_kunci_margin_ganti_pin, siapkan_kunci_margin_owner,
    simpan_amplop_harga_beli_owner, status_kunci_margin_owner,
};
use ata_core::ui::peta_error_buat_barang;

/// Hasil pembacaan harga beli & margin untuk dirender hanya pada layar owner setelah PIN.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusMarginOwner {
    Tersedia {
        harga_beli_rp: i64,
        harga_jual_rp: i64,
        margin_rp: i64,
    },
    BelumBisaDibaca {
        keterangan: String,
    },
}

fn err_ffi(code: FfiUiErrorCode, msg: String) -> FfiUiError {
    FfiUiError::Kode {
        code,
        detail: Some(msg),
        sisa_percobaan: None,
        locked_until_ms: None,
    }
}

fn peta_err_margin(e: ErrorMarginOwner) -> FfiUiError {
    let code = match e {
        ErrorMarginOwner::PinSalahAtauKunciRusak => FfiUiErrorCode::InvalidPin,
        ErrorMarginOwner::KekTidakValid
        | ErrorMarginOwner::HargaTidakValid(_)
        | ErrorMarginOwner::AmplopRusak => FfiUiErrorCode::InvalidInput,
        ErrorMarginOwner::BelumDisiapkan | ErrorMarginOwner::SudahDisiapkan => {
            FfiUiErrorCode::Unauthorized
        }
        ErrorMarginOwner::Kripto(_) | ErrorMarginOwner::Database(_) => FfiUiErrorCode::DbError,
    };
    err_ffi(code, e.to_string())
}

fn ke_id16(v: Vec<u8>, label: &str) -> Result<[u8; 16], FfiUiError> {
    v.try_into().map_err(|_| {
        err_ffi(
            FfiUiErrorCode::InvalidInput,
            format!("{label} wajib 16 byte"),
        )
    })
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Owner menyiapkan pasangan kunci X25519 margin owner yang dibungkus KEK Keystore + PIN.
    pub fn siapkan_kunci_margin_owner_ffi(
        &self,
        kek_keystore: Vec<u8>,
        pin_owner: String,
    ) -> Result<Vec<u8>, FfiUiError> {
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
        let pk = self
            .mesin
            .dengan_db(|db| {
                Ok(
                    siapkan_kunci_margin_owner(db, tiket, &kek_keystore, &pin_owner, sekarang_ms)
                        .map_err(peta_err_margin),
                )
            })
            .map_err(peta_error)??;
        Ok(pk.to_vec())
    }

    /// Membungkus ulang kunci privat margin owner secara atomik saat PIN owner diganti.
    pub fn bungkus_ulang_kunci_margin_ganti_pin_ffi(
        &self,
        kek_keystore: Vec<u8>,
        pin_lama: String,
        pin_baru: String,
    ) -> Result<(), FfiUiError> {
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
                    &pin_lama,
                    jam.as_ref(),
                )
                .map_err(|e| peta_error(peta_error_buat_barang(ErrorBuatBarang::Otorisasi(e)))))
            })
            .map_err(peta_error)??;
        self.mesin
            .dengan_db(|db| {
                Ok(bungkus_ulang_kunci_margin_ganti_pin(
                    db,
                    tiket,
                    &kek_keystore,
                    &pin_lama,
                    &pin_baru,
                    sekarang_ms,
                )
                .map_err(peta_err_margin))
            })
            .map_err(peta_error)??;
        Ok(())
    }

    /// Menyimpan amplop kedua `harga_beli` yang dienkripsi ke kunci publik owner (write-only).
    pub fn simpan_amplop_harga_beli_owner_ffi(
        &self,
        product_id: Vec<u8>,
        command_id: Vec<u8>,
        harga_beli_rp: i64,
        pin_owner: String,
    ) -> Result<(), FfiUiError> {
        let pid = ke_id16(product_id, "product_id")?;
        let cid = ke_id16(command_id, "command_id")?;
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
                Ok(
                    simpan_amplop_harga_beli_owner(db, tiket, pid, cid, harga_beli_rp, sekarang_ms)
                        .map_err(peta_err_margin),
                )
            })
            .map_err(peta_error)??;
        Ok(())
    }

    /// Membuka harga beli dan margin khusus owner setelah verifikasi PIN.
    pub fn baca_harga_beli_dan_margin_owner_ffi(
        &self,
        kek_keystore: Vec<u8>,
        pin_owner: String,
        product_id: Vec<u8>,
    ) -> Result<FfiStatusMarginOwner, FfiUiError> {
        let pid = ke_id16(product_id, "product_id")?;
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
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
        let status = self
            .mesin
            .dengan_db(|db| {
                Ok(
                    baca_harga_beli_dan_margin_owner(db, tiket, &kek_keystore, &pin_owner, pid)
                        .map_err(peta_err_margin),
                )
            })
            .map_err(peta_error)??;
        Ok(match status {
            StatusMarginOwner::Tersedia {
                harga_beli_rp,
                harga_jual_rp,
                margin_rp,
            } => FfiStatusMarginOwner::Tersedia {
                harga_beli_rp,
                harga_jual_rp,
                margin_rp,
            },
            StatusMarginOwner::BelumBisaDibaca { keterangan } => {
                FfiStatusMarginOwner::BelumBisaDibaca { keterangan }
            }
        })
    }

    /// Memeriksa apakah kunci margin owner sudah diaktifkan pada perangkat ini.
    pub fn status_kunci_margin_owner_ffi(&self) -> Result<bool, FfiUiError> {
        self.mesin
            .dengan_db(|db| Ok(status_kunci_margin_owner(db).map_err(peta_err_margin)))
            .map_err(peta_error)?
    }

    /// Membuka salinan kunci margin owner memakai Kode Pemulihan lalu membungkus ulang
    /// dengan Keystore KEK baru dan PIN baru (untuk lupa PIN atau HP baru).
    pub fn pulihkan_kunci_margin_dengan_kode_ffi(
        &self,
        kode_pemulihan: String,
        kek_keystore_baru: Vec<u8>,
        pin_baru: String,
    ) -> Result<(), FfiUiError> {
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
                Ok(ata_core::margin_owner::pulihkan_kunci_margin_dengan_kode(
                    db,
                    tiket,
                    &kode_pemulihan,
                    &kek_keystore_baru,
                    &pin_baru,
                    sekarang_ms,
                )
                .map_err(peta_err_margin))
            })
            .map_err(peta_error)?
    }
}
