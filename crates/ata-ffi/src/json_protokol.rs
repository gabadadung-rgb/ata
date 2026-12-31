//! Lapisan UniFFI tipis untuk serialisasi/parsing ketat JSON protokol (PR-2.9b).
//!
//! Tidak memakai `unsafe` dan tidak memakai *zero-copy*.

use ata_core::json_protokol::{
    BalasanDaftarOkJson, BalasanDownlink409, BalasanKirimPerintahJson, BalasanStatusPerangkatJson,
    ErrorUraiKirim, StatusBalasanPerintahJson, StatusPerangkatJson, susun_json_daftar_perangkat,
    susun_json_kirim_perintah, urai_balasan_daftar_ok, urai_balasan_downlink_409,
    urai_balasan_kirim_perintah, urai_balasan_status_perangkat, urai_balasan_trust_anchor_ok,
    urai_error_sederhana_aman, urai_error_sederhana_ketat,
};

use crate::{FfiStatusBalasanPerintah, FfiStatusPerangkat, FfiUiError, FfiUiErrorCode};

fn ke_ffi_status_perangkat(s: StatusPerangkatJson) -> FfiStatusPerangkat {
    match s {
        StatusPerangkatJson::Active => FfiStatusPerangkat::Active,
        StatusPerangkatJson::Draining => FfiStatusPerangkat::Draining,
        StatusPerangkatJson::Revoked => FfiStatusPerangkat::Revoked,
        StatusPerangkatJson::Lost => FfiStatusPerangkat::Lost,
    }
}

fn ke_ffi_status_balasan(s: StatusBalasanPerintahJson) -> FfiStatusBalasanPerintah {
    match s {
        StatusBalasanPerintahJson::Accepted => FfiStatusBalasanPerintah::Accepted,
        StatusBalasanPerintahJson::Duplicate => FfiStatusBalasanPerintah::Duplicate,
        StatusBalasanPerintahJson::Gap => FfiStatusBalasanPerintah::Gap,
        StatusBalasanPerintahJson::HashMismatch => FfiStatusBalasanPerintah::HashMismatch,
        StatusBalasanPerintahJson::Quarantined => FfiStatusBalasanPerintah::Quarantined,
        StatusBalasanPerintahJson::DeviceRejected => FfiStatusBalasanPerintah::DeviceRejected,
        StatusBalasanPerintahJson::UnsupportedVersion => {
            FfiStatusBalasanPerintah::UnsupportedVersion
        }
    }
}

fn err_ui(pesan: impl Into<String>) -> FfiUiError {
    FfiUiError::Kode {
        code: FfiUiErrorCode::InvalidInput,
        detail: Some(pesan.into()),
        sisa_percobaan: None,
        locked_until_ms: None,
    }
}

/// Hasil urai HTTP 409 `GET /v1/sync/downlink`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiBalasanDownlink409 {
    ResyncRequired {
        server_epoch: Vec<u8>,
        detail: String,
    },
    UpdateRequired {
        detail: String,
    },
    Lainnya,
}

/// Hasil urai HTTP 200 `GET /v1/devices/status`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBalasanStatusPerangkatJson {
    pub device_id: String,
    pub status: FfiStatusPerangkat,
    pub last_seq: u64,
    pub durable_seq: u64,
}

/// Hasil urai `POST /v1/commands`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBalasanKirimPerintahJson {
    pub status: FfiStatusBalasanPerintah,
    pub last_seq: u64,
    pub durable_seq: u64,
    pub detail: Option<String>,
}

/// Error urai `POST /v1/commands`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum FfiErrorUraiKirim {
    BalasanRusak { pesan: String },
    PermintaanDitolak { pesan: String, kode_error: String },
}

impl std::fmt::Display for FfiErrorUraiKirim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BalasanRusak { pesan } | Self::PermintaanDitolak { pesan, .. } => {
                write!(f, "{pesan}")
            }
        }
    }
}

/// Hasil urai HTTP 201 `POST /v1/devices/enroll`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBalasanDaftarOkJson {
    pub device_id: String,
    pub store_id: String,
    pub store_code: String,
    pub device_code: String,
    pub status: FfiStatusPerangkat,
    pub verify_key_ed25519: Option<Vec<u8>>,
}

#[uniffi::export]
pub fn susun_json_kirim_perintah_ffi(
    header: Vec<u8>,
    body: Vec<u8>,
    prev_hash: Vec<u8>,
    hash: Vec<u8>,
) -> Result<Vec<u8>, FfiUiError> {
    susun_json_kirim_perintah(&header, &body, &prev_hash, &hash).map_err(err_ui)
}

#[uniffi::export]
pub fn susun_json_daftar_perangkat_ffi(
    tenant_id: String,
    enrollment_code: String,
    public_key: Vec<u8>,
    proof_signature: Vec<u8>,
) -> Result<Vec<u8>, FfiUiError> {
    susun_json_daftar_perangkat(&tenant_id, &enrollment_code, &public_key, &proof_signature)
        .map_err(err_ui)
}

#[uniffi::export]
pub fn urai_balasan_trust_anchor_ok_ffi(
    teks: String,
    tenant_uuid_harapan: String,
) -> Result<Vec<u8>, FfiUiError> {
    urai_balasan_trust_anchor_ok(&teks, &tenant_uuid_harapan).map_err(err_ui)
}

#[uniffi::export]
#[must_use]
pub fn urai_error_sederhana_aman_ffi(teks: String) -> String {
    urai_error_sederhana_aman(&teks)
}

#[uniffi::export]
pub fn urai_error_sederhana_ketat_ffi(teks: String) -> Result<String, FfiUiError> {
    urai_error_sederhana_ketat(&teks).map_err(err_ui)
}

#[uniffi::export]
pub fn urai_balasan_downlink_409_ffi(teks: String) -> Result<FfiBalasanDownlink409, FfiUiError> {
    match urai_balasan_downlink_409(&teks).map_err(err_ui)? {
        BalasanDownlink409::ResyncRequired {
            server_epoch,
            detail,
        } => Ok(FfiBalasanDownlink409::ResyncRequired {
            server_epoch,
            detail,
        }),
        BalasanDownlink409::UpdateRequired { detail } => {
            Ok(FfiBalasanDownlink409::UpdateRequired { detail })
        }
        BalasanDownlink409::Lainnya => Ok(FfiBalasanDownlink409::Lainnya),
    }
}

#[uniffi::export]
pub fn urai_balasan_status_perangkat_ffi(
    teks: String,
) -> Result<FfiBalasanStatusPerangkatJson, FfiUiError> {
    let BalasanStatusPerangkatJson {
        device_id,
        status,
        last_seq,
        durable_seq,
    } = urai_balasan_status_perangkat(&teks).map_err(err_ui)?;
    Ok(FfiBalasanStatusPerangkatJson {
        device_id,
        status: ke_ffi_status_perangkat(status),
        last_seq,
        durable_seq,
    })
}

#[uniffi::export]
pub fn urai_balasan_kirim_perintah_ffi(
    http_code: u16,
    teks: String,
) -> Result<FfiBalasanKirimPerintahJson, FfiErrorUraiKirim> {
    match urai_balasan_kirim_perintah(http_code, &teks) {
        Ok(BalasanKirimPerintahJson {
            status,
            last_seq,
            durable_seq,
            detail,
        }) => Ok(FfiBalasanKirimPerintahJson {
            status: ke_ffi_status_balasan(status),
            last_seq,
            durable_seq,
            detail,
        }),
        Err(ErrorUraiKirim::BalasanRusak(pesan)) => Err(FfiErrorUraiKirim::BalasanRusak { pesan }),
        Err(ErrorUraiKirim::PermintaanDitolak { pesan, kode_error }) => {
            Err(FfiErrorUraiKirim::PermintaanDitolak { pesan, kode_error })
        }
    }
}

#[uniffi::export]
pub fn urai_balasan_daftar_ok_ffi(teks: String) -> Result<FfiBalasanDaftarOkJson, FfiUiError> {
    let BalasanDaftarOkJson {
        device_id,
        store_id,
        store_code,
        device_code,
        status,
        verify_key_ed25519,
    } = urai_balasan_daftar_ok(&teks).map_err(err_ui)?;
    Ok(FfiBalasanDaftarOkJson {
        device_id,
        store_id,
        store_code,
        device_code,
        status: ke_ffi_status_perangkat(status),
        verify_key_ed25519,
    })
}
