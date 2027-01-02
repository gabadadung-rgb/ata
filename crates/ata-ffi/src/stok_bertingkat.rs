//! Jembatan UniFFI tipis untuk PR 1d: stok bertingkat append-only dan stok minimum.

use crate::barang_katalog::peta_error_katalog_publik;
use crate::{FfiMesinKasir, FfiUiError, FfiUiErrorCode, peta_error};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::perintah::PANJANG_ID;
use ata_core::stok_bertingkat::{
    InputMutasiStok, atur_stok_minimum, catat_mutasi_stok, daftar_mutasi_stok,
    ringkasan_stok_barang,
};
use ata_core::ui::peta_error_buat_barang;

/// Ringkasan stok satu barang siap dirender oleh UI Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiRingkasanStokBarang {
    pub saldo_milli: i64,
    pub stok_tampil: String,
    pub min_stock_milli: i64,
    pub peringatan_minus: bool,
    pub peringatan_menipis: bool,
    pub pesan_peringatan: String,
}

/// Satu baris mutasi stok *append-only* untuk riwayat kartu stok.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBarisMutasiStok {
    pub id: i64,
    pub delta_milli: i64,
    pub reason_kind: String,
    pub note: String,
    pub created_at_ms: i64,
}

fn err_ffi(code: FfiUiErrorCode, msg: String) -> FfiUiError {
    FfiUiError::Kode {
        code,
        detail: Some(msg),
        sisa_percobaan: None,
        locked_until_ms: None,
    }
}

fn ke_id16(v: Vec<u8>) -> Result<[u8; PANJANG_ID], FfiUiError> {
    v.try_into().map_err(|_| {
        err_ffi(
            FfiUiErrorCode::InvalidInput,
            "product_id wajib 16 byte".to_owned(),
        )
    })
}

fn peta_ringkasan(r: ata_core::stok_bertingkat::RingkasanStokBarang) -> FfiRingkasanStokBarang {
    FfiRingkasanStokBarang {
        saldo_milli: r.saldo_milli,
        stok_tampil: r.stok_tampil,
        min_stock_milli: r.min_stock_milli,
        peringatan_minus: r.peringatan_minus,
        peringatan_menipis: r.peringatan_menipis,
        pesan_peringatan: r.pesan_peringatan,
    }
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Mengambil ringkasan stok bertingkat satu barang dari `ata-core`.
    pub fn ringkasan_stok_barang_ffi(
        &self,
        product_id: Vec<u8>,
    ) -> Result<FfiRingkasanStokBarang, FfiUiError> {
        let pid = ke_id16(product_id)?;
        let r = self
            .mesin
            .dengan_db(|db| Ok(ringkasan_stok_barang(db, pid).map_err(peta_error_katalog_publik)))
            .map_err(peta_error)??;
        Ok(peta_ringkasan(r))
    }

    /// Mencatat mutasi stok baru ke `stock_ledger` (*append-only*, ikut rantai hash).
    pub fn catat_mutasi_stok_ffi(
        &self,
        product_id: Vec<u8>,
        delta_milli: i64,
        reason_kind: String,
        note: String,
        pin_opsional: Option<String>,
    ) -> Result<FfiRingkasanStokBarang, FfiUiError> {
        let pid = ke_id16(product_id)?;
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let actor_id = pengguna
            .as_ref()
            .map(|u| u.user_id)
            .ok_or_else(|| err_ffi(FfiUiErrorCode::Unauthorized, "Belum login.".to_owned()))?;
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
        let r = self
            .mesin
            .dengan_db(|db| {
                Ok(catat_mutasi_stok(
                    db,
                    tiket,
                    &InputMutasiStok {
                        product_id: pid,
                        delta_milli,
                        reason_kind: &reason_kind,
                        note: &note,
                        actor_user_id: actor_id,
                        created_at_ms: sekarang_ms,
                    },
                )
                .map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;
        Ok(peta_ringkasan(r))
    }

    /// Mengatur batas stok minimum barang.
    pub fn atur_stok_minimum_ffi(
        &self,
        product_id: Vec<u8>,
        min_stock_milli: i64,
        pin_opsional: Option<String>,
    ) -> Result<FfiRingkasanStokBarang, FfiUiError> {
        let pid = ke_id16(product_id)?;
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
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
        let r = self
            .mesin
            .dengan_db(|db| {
                Ok(atur_stok_minimum(db, tiket, pid, min_stock_milli)
                    .map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;
        Ok(peta_ringkasan(r))
    }

    /// Mengambil riwayat mutasi stok satu barang (urut terbaru dulu).
    pub fn daftar_mutasi_stok_ffi(
        &self,
        product_id: Vec<u8>,
    ) -> Result<Vec<FfiBarisMutasiStok>, FfiUiError> {
        let pid = ke_id16(product_id)?;
        let rows = self
            .mesin
            .dengan_db(|db| Ok(daftar_mutasi_stok(db, pid).map_err(peta_error_katalog_publik)))
            .map_err(peta_error)??;
        Ok(rows
            .into_iter()
            .map(|r| FfiBarisMutasiStok {
                id: r.id,
                delta_milli: r.delta_milli,
                reason_kind: r.reason_kind,
                note: r.note,
                created_at_ms: r.created_at_ms,
            })
            .collect())
    }

    /// Mencatat mutasi stok dari teks bilangan bulat satuan dasar (skala `milli` dihitung di Rust).
    pub fn catat_mutasi_stok_teks_ffi(
        &self,
        product_id: Vec<u8>,
        jumlah_teks: String,
        reason_kind: String,
        note: String,
        pin_opsional: Option<String>,
    ) -> Result<FfiRingkasanStokBarang, FfiUiError> {
        let angka: i64 = jumlah_teks.trim().parse().map_err(|_| {
            err_ffi(
                FfiUiErrorCode::InvalidInput,
                "Masukkan angka bulat satuan dasar.".to_owned(),
            )
        })?;
        let delta_milli = angka.checked_mul(1000).ok_or_else(|| {
            err_ffi(
                FfiUiErrorCode::InvalidInput,
                "Jumlah stok terlalu besar.".to_owned(),
            )
        })?;
        self.catat_mutasi_stok_ffi(product_id, delta_milli, reason_kind, note, pin_opsional)
    }

    /// Mengatur batas stok minimum dari teks bilangan bulat satuan dasar (skala `milli` dihitung di Rust).
    pub fn atur_stok_minimum_teks_ffi(
        &self,
        product_id: Vec<u8>,
        minimum_teks: String,
        pin_opsional: Option<String>,
    ) -> Result<FfiRingkasanStokBarang, FfiUiError> {
        let angka: i64 = minimum_teks.trim().parse().map_err(|_| {
            err_ffi(
                FfiUiErrorCode::InvalidInput,
                "Masukkan batas minimum angka bulat.".to_owned(),
            )
        })?;
        let min_milli = angka.checked_mul(1000).ok_or_else(|| {
            err_ffi(
                FfiUiErrorCode::InvalidInput,
                "Batas stok minimum terlalu besar.".to_owned(),
            )
        })?;
        self.atur_stok_minimum_ffi(product_id, min_milli, pin_opsional)
    }
}
