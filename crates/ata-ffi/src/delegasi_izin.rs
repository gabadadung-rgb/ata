//! Jembatan UniFFI tipis untuk PR 4: delegasi izin per karyawan & daftar menunggu diperiksa.

use crate::barang_katalog::peta_error_katalog_publik;
use crate::{FfiMesinKasir, FfiUiError, FfiUiErrorCode, peta_error};
use ata_core::buat_barang::ErrorBuatBarang;
use ata_core::delegasi_izin::{
    InputAturIzin, InputTambahKaryawan, atur_izin_karyawan, daftar_karyawan_dengan_izin,
    daftar_menunggu_diperiksa, hak_menu_pengguna, punya_izin_karyawan, selesaikan_review_owner,
    tambah_karyawan_oleh_owner,
};
use ata_core::ui::peta_error_buat_barang;

/// Satu baris daftar "menunggu diperiksa" untuk dirender UI Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiItemMenungguDiperiksa {
    pub id: i64,
    pub action_kind: String,
    pub summary: String,
    pub status: String,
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
    /// Owner menambah akun karyawan baru dengan PIN sendiri (seluruh izin delegasi awalnya mati).
    pub fn tambah_karyawan_oleh_owner_ffi(
        &self,
        nama: String,
        peran: String,
        pin_karyawan: String,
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
        let id = self
            .mesin
            .dengan_db(|db| {
                Ok(tambah_karyawan_oleh_owner(
                    db,
                    tiket,
                    &InputTambahKaryawan {
                        nama: &nama,
                        peran: &peran,
                        pin_karyawan: &pin_karyawan,
                        sekarang_ms,
                    },
                )
                .map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;
        Ok(id.to_vec())
    }

    /// Owner mengaktifkan atau mencabut satu izin delegasi karyawan.
    pub fn atur_izin_karyawan_ffi(
        &self,
        target_user_id: Vec<u8>,
        izin_key: String,
        aktif: bool,
        note: String,
        pin_owner: String,
    ) -> Result<(), FfiUiError> {
        let target_id = ke_id16(target_user_id, "target_user_id")?;
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let owner_id = pengguna
            .as_ref()
            .map(|u| u.user_id)
            .ok_or_else(|| err_ffi(FfiUiErrorCode::Unauthorized, "Belum login.".to_owned()))?;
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
                Ok(atur_izin_karyawan(
                    db,
                    tiket,
                    &InputAturIzin {
                        owner_user_id: owner_id,
                        target_user_id: target_id,
                        izin_key: &izin_key,
                        aktif,
                        note: &note,
                        sekarang_ms,
                    },
                )
                .map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)?
    }

    /// Memeriksa status satu izin delegasi karyawan.
    pub fn punya_izin_karyawan_ffi(
        &self,
        user_id: Vec<u8>,
        izin_key: String,
    ) -> Result<bool, FfiUiError> {
        let uid = ke_id16(user_id, "user_id")?;
        self.mesin
            .dengan_db(|db| {
                Ok(punya_izin_karyawan(db, uid, &izin_key).map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)?
    }

    /// Mengambil daftar "menunggu diperiksa" untuk owner.
    pub fn daftar_menunggu_diperiksa_ffi(
        &self,
    ) -> Result<Vec<FfiItemMenungguDiperiksa>, FfiUiError> {
        let rows = self
            .mesin
            .dengan_db(|db| Ok(daftar_menunggu_diperiksa(db).map_err(peta_error_katalog_publik)))
            .map_err(peta_error)??;
        Ok(rows
            .into_iter()
            .map(|r| FfiItemMenungguDiperiksa {
                id: r.id,
                action_kind: r.action_kind,
                summary: r.summary,
                status: r.status,
                created_at_ms: r.created_at_ms,
            })
            .collect())
    }

    /// Owner menyetujui atau menolak satu item pada daftar "menunggu diperiksa".
    pub fn selesaikan_review_owner_ffi(
        &self,
        item_id: i64,
        setujui: bool,
        pin_owner: String,
    ) -> Result<(), FfiUiError> {
        let jam = self.mesin.jam();
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let owner_id = pengguna
            .as_ref()
            .map(|u| u.user_id)
            .ok_or_else(|| err_ffi(FfiUiErrorCode::Unauthorized, "Belum login.".to_owned()))?;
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
                    selesaikan_review_owner(db, tiket, owner_id, item_id, setujui, sekarang_ms)
                        .map_err(peta_error_katalog_publik),
                )
            })
            .map_err(peta_error)?
    }

    /// Mengambil daftar karyawan non-owner beserta status ketiga izin delegasinya.
    pub fn daftar_karyawan_dengan_izin_ffi(
        &self,
    ) -> Result<Vec<FfiKaryawanDenganIzin>, FfiUiError> {
        let rows = self
            .mesin
            .dengan_db(|db| Ok(daftar_karyawan_dengan_izin(db).map_err(peta_error_katalog_publik)))
            .map_err(peta_error)??;
        Ok(rows
            .into_iter()
            .map(|r| FfiKaryawanDenganIzin {
                user_id: r.user_id.to_vec(),
                name: r.name,
                role: r.role,
                tambah_barang: r.tambah_barang,
                isi_harga_beli: r.isi_harga_beli,
                ubah_harga: r.ubah_harga,
            })
            .collect())
    }

    /// Menghitung hak menu pengguna aktif langsung dari `ata-core`.
    pub fn hak_menu_pengguna_ffi(&self) -> Result<FfiHakMenuPengguna, FfiUiError> {
        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let Some(p) = pengguna else {
            return Ok(FfiHakMenuPengguna {
                apakah_owner: false,
                boleh_kelola_barang: false,
                boleh_tambah_barang: false,
                boleh_isi_harga_beli: false,
                boleh_ubah_harga: false,
                boleh_kelola_karyawan: false,
                boleh_lihat_margin: false,
                kunci_margin_aktif: false,
            });
        };
        let is_owner = p.role == ata_core::sesi::Peran::Owner;
        let h = self
            .mesin
            .dengan_db(|db| {
                Ok(hak_menu_pengguna(db, p.user_id, is_owner).map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;
        Ok(FfiHakMenuPengguna {
            apakah_owner: h.apakah_owner,
            boleh_kelola_barang: h.boleh_kelola_barang,
            boleh_tambah_barang: h.boleh_tambah_barang,
            boleh_isi_harga_beli: h.boleh_isi_harga_beli,
            boleh_ubah_harga: h.boleh_ubah_harga,
            boleh_kelola_karyawan: h.boleh_kelola_karyawan,
            boleh_lihat_margin: h.boleh_lihat_margin,
            kunci_margin_aktif: h.kunci_margin_aktif,
        })
    }

    /// Owner mengaktifkan/mencabut izin delegasi memakai enum bertipe dari Rust.
    pub fn atur_izin_karyawan_jenis_ffi(
        &self,
        target_user_id: Vec<u8>,
        jenis: FfiJenisIzinDelegasi,
        aktif: bool,
        note: String,
        pin_owner: String,
    ) -> Result<(), FfiUiError> {
        let key = match jenis {
            FfiJenisIzinDelegasi::TambahBarang => "tambah_barang",
            FfiJenisIzinDelegasi::IsiModal => "isi_harga_beli",
            FfiJenisIzinDelegasi::UbahHarga => "ubah_harga",
        };
        self.atur_izin_karyawan_ffi(target_user_id, key.to_owned(), aktif, note, pin_owner)
    }
}

/// Jenis izin delegasi bertipe agar UI tidak memegang string aturan bisnis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiJenisIzinDelegasi {
    TambahBarang,
    IsiModal,
    UbahHarga,
}

/// Ringkasan satu karyawan beserta status ketiga izin delegasinya.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiKaryawanDenganIzin {
    pub user_id: Vec<u8>,
    pub name: String,
    pub role: String,
    pub tambah_barang: bool,
    pub isi_harga_beli: bool,
    pub ubah_harga: bool,
}

/// Hak menu yang dihitung sepenuhnya oleh `ata-core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiHakMenuPengguna {
    pub apakah_owner: bool,
    pub boleh_kelola_barang: bool,
    pub boleh_tambah_barang: bool,
    pub boleh_isi_harga_beli: bool,
    pub boleh_ubah_harga: bool,
    pub boleh_kelola_karyawan: bool,
    pub boleh_lihat_margin: bool,
    pub kunci_margin_aktif: bool,
}
