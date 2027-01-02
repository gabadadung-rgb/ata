//! Jembatan UniFFI tipis untuk PR 1c: ubah barang, ubah harga cepat + riwayat,
//! arsipkan/aktifkan tanpa hapus, serta panjang PIN resmi.

use crate::barang_katalog::peta_error_katalog_publik;
use crate::{FfiMesinKasir, FfiUiError, peta_error};
use ata_core::barang_ubah_arsip::{
    InputUbahBarang, InputUbahHargaCepat, atur_arsip_barang, daftar_riwayat_harga,
    panjang_pin_resmi, ubah_barang, ubah_harga_cepat,
};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::perintah::PANJANG_ID;
use ata_core::ui::peta_error_buat_barang;

/// Masukan mentah ubah barang dari UI Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiInputUbahBarang {
    pub product_id: Vec<u8>,
    pub nama: String,
    pub sku: String,
    pub category: String,
    pub avatar_symbol: String,
    pub barcode_dasar: String,
    pub harga_jual_teks: String,
    pub harga_grosir_teks: String,
    pub alasan: String,
}

/// Masukan mentah ubah harga cepat dari UI Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiInputUbahHargaCepat {
    pub product_id: Vec<u8>,
    pub unit_id: Option<Vec<u8>>,
    pub harga_jual_baru_teks: String,
    pub harga_grosir_baru_teks: String,
    pub alasan: String,
}

/// Satu baris riwayat perubahan harga untuk dirender UI Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBarisRiwayatHarga {
    pub id: i64,
    pub unit_name: String,
    pub old_price_rp: i64,
    pub new_price_rp: i64,
    pub old_wholesale_rp: Option<i64>,
    pub new_wholesale_rp: Option<i64>,
    pub reason: String,
    pub created_at_ms: i64,
}

fn err_ffi(code: crate::FfiUiErrorCode, msg: String) -> FfiUiError {
    FfiUiError::Kode {
        code,
        detail: Some(msg),
        sisa_percobaan: None,
        locked_until_ms: None,
    }
}

fn vec_ke_id16(v: Vec<u8>, label: &str) -> Result<[u8; PANJANG_ID], FfiUiError> {
    v.try_into().map_err(|_| {
        err_ffi(
            crate::FfiUiErrorCode::InvalidInput,
            format!("{label} wajib 16 byte"),
        )
    })
}

/// Mengembalikan panjang PIN resmi dari `ata-core` agar Kotlin tidak meng-hardcode angka.
#[uniffi::export]
#[must_use]
pub fn panjang_pin_resmi_ffi() -> u32 {
    panjang_pin_resmi()
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Mengubah barang memakai sesi Kelola Barang aktif atau `pin_opsional`.
    pub fn ubah_barang_ffi(
        &self,
        input: FfiInputUbahBarang,
        pin_opsional: Option<String>,
    ) -> Result<String, FfiUiError> {
        let product_id = vec_ke_id16(input.product_id, "product_id")?;
        let req = InputUbahBarang {
            product_id,
            nama: input.nama,
            sku: input.sku,
            category: input.category,
            avatar_symbol: input.avatar_symbol,
            barcode_dasar: input.barcode_dasar,
            harga_jual_teks: input.harga_jual_teks,
            harga_grosir_teks: input.harga_grosir_teks,
            alasan: input.alasan,
        };
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let actor_id = pengguna.as_ref().map(|u| u.user_id).ok_or_else(|| {
            err_ffi(
                crate::FfiUiErrorCode::Unauthorized,
                "Belum login.".to_owned(),
            )
        })?;
        let sekarang_ms = jam
            .sekarang_ms()
            .map_err(|e| err_ffi(crate::FfiUiErrorCode::DbError, e.to_string()))?;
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
                Ok(ubah_barang(db, tiket, actor_id, sekarang_ms, &req)
                    .map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;
        if let Some(ref pin) = pin_ada {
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
        Ok(hasil)
    }

    /// Mengubah harga satuan secara cepat dan mencatat riwayat berantai hash.
    pub fn ubah_harga_cepat_ffi(
        &self,
        input: FfiInputUbahHargaCepat,
        pin_opsional: Option<String>,
    ) -> Result<String, FfiUiError> {
        let product_id = vec_ke_id16(input.product_id, "product_id")?;
        let unit_id = input
            .unit_id
            .map(|u| vec_ke_id16(u, "unit_id"))
            .transpose()?;
        let req = InputUbahHargaCepat {
            product_id,
            unit_id,
            harga_jual_baru_teks: input.harga_jual_baru_teks,
            harga_grosir_baru_teks: input.harga_grosir_baru_teks,
            alasan: input.alasan,
        };
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let actor_id = pengguna.as_ref().map(|u| u.user_id).ok_or_else(|| {
            err_ffi(
                crate::FfiUiErrorCode::Unauthorized,
                "Belum login.".to_owned(),
            )
        })?;
        let sekarang_ms = jam
            .sekarang_ms()
            .map_err(|e| err_ffi(crate::FfiUiErrorCode::DbError, e.to_string()))?;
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
        self.mesin
            .dengan_db(|db| {
                Ok(ubah_harga_cepat(db, tiket, actor_id, sekarang_ms, &req)
                    .map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)?
    }

    /// Mengarsipkan (`arsipkan = true`) atau mengaktifkan kembali barang tanpa menghapus.
    pub fn atur_arsip_barang_ffi(
        &self,
        product_id: Vec<u8>,
        arsipkan: bool,
        alasan: String,
        pin_opsional: Option<String>,
    ) -> Result<String, FfiUiError> {
        let pid = vec_ke_id16(product_id, "product_id")?;
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let actor_id = pengguna.as_ref().map(|u| u.user_id).ok_or_else(|| {
            err_ffi(
                crate::FfiUiErrorCode::Unauthorized,
                "Belum login.".to_owned(),
            )
        })?;
        let sekarang_ms = jam
            .sekarang_ms()
            .map_err(|e| err_ffi(crate::FfiUiErrorCode::DbError, e.to_string()))?;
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
        self.mesin
            .dengan_db(|db| {
                Ok(
                    atur_arsip_barang(db, tiket, actor_id, sekarang_ms, pid, arsipkan, &alasan)
                        .map_err(peta_error_katalog_publik),
                )
            })
            .map_err(peta_error)?
    }

    /// Mengambil riwayat perubahan harga satu barang (terbaru dulu).
    pub fn daftar_riwayat_harga_ffi(
        &self,
        product_id: Vec<u8>,
    ) -> Result<Vec<FfiBarisRiwayatHarga>, FfiUiError> {
        let pid = vec_ke_id16(product_id, "product_id")?;
        let baris = self
            .mesin
            .dengan_db(|db| Ok(daftar_riwayat_harga(db, pid).map_err(peta_error_katalog_publik)))
            .map_err(peta_error)??;
        Ok(baris
            .into_iter()
            .map(|b| FfiBarisRiwayatHarga {
                id: b.id,
                unit_name: b.unit_name,
                old_price_rp: b.old_price_rp,
                new_price_rp: b.new_price_rp,
                old_wholesale_rp: b.old_wholesale_rp,
                new_wholesale_rp: b.new_wholesale_rp,
                reason: b.reason,
                created_at_ms: b.created_at_ms,
            })
            .collect())
    }
}
