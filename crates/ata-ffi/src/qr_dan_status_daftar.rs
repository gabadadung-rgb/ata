//! Lapisan UniFFI tipis untuk parser QR pendaftaran, status pendaftaran lokal,
//! dan rencana pemulihan saat aplikasi dibuka (PR-2.8).
//!
//! Tidak memakai `unsafe` dan tidak memakai *zero-copy*.

use ata_core::qr_dan_status_daftar::{
    KeputusanAwalPendaftaran, ModeAplikasi, StatusDaftar, format_status_daftar_json,
    parse_qr_daftar, parse_status_daftar_json, parse_uuid_ke_bytes, pesan_hasil_daftar_peringatan,
    rencana_saat_dibuka,
};

use crate::{FfiUiError, FfiUiErrorCode};

/// Hasil verifikasi QR pendaftaran lewat UniFFI.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiDataQrDaftar {
    pub versi: i32,
    pub server_url: String,
    pub tenant_id: String,
    pub tenant_id_bytes: Vec<u8>,
    pub enrollment_code: String,
}

/// Mode penyimpanan aktif di perangkat lewat UniFFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiModeAplikasi {
    BelumDipilih,
    Contoh,
    Toko,
}

/// Status pendaftaran lokal tahan mati mendadak lewat UniFFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusDaftar {
    Belum,
    Mendaftar,
    Terdaftar,
}

/// Cuplikan status pendaftaran lokal hasil parsing JSON di `ata-core`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiDataStatusDaftar {
    pub mode_aktif: FfiModeAplikasi,
    pub server_url: Option<String>,
    pub status_daftar: FfiStatusDaftar,
    pub file_rusak: bool,
}

/// Keputusan alur awal saat aplikasi dibuka.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiKeputusanAwalPendaftaran {
    TampilkanDaftar,
    PulihkanMintaKodeBaru,
    SiapkanDataToko,
    SiapMasuk,
    SiapMasukSinkronBerhenti,
    ErrorStatusAtauUrlHilang,
}

/// Rencana tindakan saat aplikasi dibuka dari `ata-core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiRencanaSaatDibuka {
    pub keputusan_jika_sukses: FfiKeputusanAwalPendaftaran,
    pub keputusan_jika_gagal_efek: FfiKeputusanAwalPendaftaran,
    pub perlu_simpan_terdaftar: bool,
    pub perlu_pasang_klien: bool,
}

const fn ke_ffi_mode(m: ModeAplikasi) -> FfiModeAplikasi {
    match m {
        ModeAplikasi::BelumDipilih => FfiModeAplikasi::BelumDipilih,
        ModeAplikasi::Contoh => FfiModeAplikasi::Contoh,
        ModeAplikasi::Toko => FfiModeAplikasi::Toko,
    }
}

const fn dari_ffi_mode(m: FfiModeAplikasi) -> ModeAplikasi {
    match m {
        FfiModeAplikasi::BelumDipilih => ModeAplikasi::BelumDipilih,
        FfiModeAplikasi::Contoh => ModeAplikasi::Contoh,
        FfiModeAplikasi::Toko => ModeAplikasi::Toko,
    }
}

const fn ke_ffi_status(s: StatusDaftar) -> FfiStatusDaftar {
    match s {
        StatusDaftar::Belum => FfiStatusDaftar::Belum,
        StatusDaftar::Mendaftar => FfiStatusDaftar::Mendaftar,
        StatusDaftar::Terdaftar => FfiStatusDaftar::Terdaftar,
    }
}

const fn dari_ffi_status(s: FfiStatusDaftar) -> StatusDaftar {
    match s {
        FfiStatusDaftar::Belum => StatusDaftar::Belum,
        FfiStatusDaftar::Mendaftar => StatusDaftar::Mendaftar,
        FfiStatusDaftar::Terdaftar => StatusDaftar::Terdaftar,
    }
}

const fn ke_ffi_keputusan(k: KeputusanAwalPendaftaran) -> FfiKeputusanAwalPendaftaran {
    match k {
        KeputusanAwalPendaftaran::TampilkanDaftar => FfiKeputusanAwalPendaftaran::TampilkanDaftar,
        KeputusanAwalPendaftaran::PulihkanMintaKodeBaru => {
            FfiKeputusanAwalPendaftaran::PulihkanMintaKodeBaru
        }
        KeputusanAwalPendaftaran::SiapkanDataToko => FfiKeputusanAwalPendaftaran::SiapkanDataToko,
        KeputusanAwalPendaftaran::SiapMasuk => FfiKeputusanAwalPendaftaran::SiapMasuk,
        KeputusanAwalPendaftaran::SiapMasukSinkronBerhenti => {
            FfiKeputusanAwalPendaftaran::SiapMasukSinkronBerhenti
        }
        KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang => {
            FfiKeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang
        }
    }
}

/// Mem-parse dan memvalidasi teks QR pendaftaran di `ata-core`.
#[uniffi::export]
pub fn parse_qr_daftar_ffi(raw: String) -> Result<FfiDataQrDaftar, FfiUiError> {
    let data = parse_qr_daftar(&raw).map_err(|detail| FfiUiError::Kode {
        code: FfiUiErrorCode::InvalidInput,
        detail: Some(detail),
        sisa_percobaan: None,
        locked_until_ms: None,
    })?;
    Ok(FfiDataQrDaftar {
        versi: data.versi,
        server_url: data.server_url,
        tenant_id: data.tenant_id,
        tenant_id_bytes: data.tenant_id_bytes.to_vec(),
        enrollment_code: data.enrollment_code,
    })
}

/// Mengurai UUID kanonik menjadi 16 byte di `ata-core`.
#[uniffi::export]
pub fn parse_uuid_ke_bytes_ffi(raw: String) -> Option<Vec<u8>> {
    parse_uuid_ke_bytes(&raw).map(|b| b.to_vec())
}

/// Memetakan teks mode aplikasi menjadi enum `FfiModeAplikasi`.
#[uniffi::export]
pub fn mode_aplikasi_dari_teks_ffi(raw: Option<String>) -> FfiModeAplikasi {
    ke_ffi_mode(ModeAplikasi::dari_teks(raw.as_deref()))
}

/// Memetakan teks status daftar menjadi enum `FfiStatusDaftar`.
#[uniffi::export]
pub fn status_daftar_dari_teks_ffi(raw: Option<String>) -> FfiStatusDaftar {
    ke_ffi_status(StatusDaftar::dari_teks(raw.as_deref()))
}

/// Mem-parse isi JSON file `ata_enroll_state.json` di `ata-core`.
#[uniffi::export]
pub fn parse_status_daftar_json_ffi(raw: String) -> FfiDataStatusDaftar {
    let data = parse_status_daftar_json(&raw);
    FfiDataStatusDaftar {
        mode_aktif: ke_ffi_mode(data.mode_aktif),
        server_url: data.server_url,
        status_daftar: ke_ffi_status(data.status_daftar),
        file_rusak: data.file_rusak,
    }
}

/// Menyusun isi JSON file `ata_enroll_state.json` di `ata-core`.
#[uniffi::export]
pub fn format_status_daftar_json_ffi(
    mode: FfiModeAplikasi,
    status: FfiStatusDaftar,
    server_url: Option<String>,
) -> String {
    format_status_daftar_json(
        dari_ffi_mode(mode),
        dari_ffi_status(status),
        server_url.as_deref(),
    )
}

/// Menghitung rencana tindakan pemulihan saat aplikasi dibuka di `ata-core`.
#[uniffi::export]
pub fn rencana_saat_dibuka_ffi(
    device_registered: bool,
    initial_sync_done: bool,
    file_rusak: bool,
    server_url_kosong: bool,
    status_daftar: FfiStatusDaftar,
) -> FfiRencanaSaatDibuka {
    let r = rencana_saat_dibuka(
        device_registered,
        initial_sync_done,
        file_rusak,
        server_url_kosong,
        dari_ffi_status(status_daftar),
    );
    FfiRencanaSaatDibuka {
        keputusan_jika_sukses: ke_ffi_keputusan(r.keputusan_jika_sukses),
        keputusan_jika_gagal_efek: ke_ffi_keputusan(r.keputusan_jika_gagal_efek),
        perlu_simpan_terdaftar: r.perlu_simpan_terdaftar,
        perlu_pasang_klien: r.perlu_pasang_klien,
    }
}

/// Memilih pesan peringatan aman sesudah pendaftaran DB berhasil tetapi efek lanjutan gagal.
#[uniffi::export]
pub fn pesan_hasil_daftar_peringatan_ffi(status_tersimpan: bool, klien_terpasang: bool) -> String {
    pesan_hasil_daftar_peringatan(status_tersimpan, klien_terpasang).to_owned()
}
