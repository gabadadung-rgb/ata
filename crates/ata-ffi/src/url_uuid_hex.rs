//! Lapisan UniFFI tipis untuk validasi URL dasar HTTPS, format/parse UUID, dan hex (PR-2.9a).
//!
//! Tidak memakai `unsafe` dan tidak memakai *zero-copy*.

use ata_core::url_uuid_hex::{
    format_uuid_dari_bytes, ke_hex_kecil, parse_hex_32_bytes, validasi_base_url_https,
};

use crate::{FfiUiError, FfiUiErrorCode};

/// Memvalidasi dan menormalkan URL dasar HTTPS di `ata-core`.
#[uniffi::export]
pub fn validasi_base_url_https_ffi(raw: String) -> Result<String, FfiUiError> {
    validasi_base_url_https(&raw).map_err(|pesan| FfiUiError::Kode {
        code: FfiUiErrorCode::InvalidInput,
        detail: Some(pesan.to_owned()),
        sisa_percobaan: None,
        locked_until_ms: None,
    })
}

/// Memformat 16 byte menjadi UUID huruf kecil kanonik (`8-4-4-4-12`).
#[uniffi::export]
pub fn format_uuid_dari_bytes_ffi(bytes: Vec<u8>) -> Option<String> {
    format_uuid_dari_bytes(&bytes)
}

/// Mengubah slice byte menjadi string hex huruf kecil.
#[uniffi::export]
pub fn ke_hex_kecil_ffi(bytes: Vec<u8>) -> String {
    ke_hex_kecil(&bytes)
}

/// Mengurai tepat 64 karakter hex menjadi 32 byte.
#[uniffi::export]
pub fn parse_hex_32_bytes_ffi(raw: String) -> Option<Vec<u8>> {
    parse_hex_32_bytes(&raw).map(|b| b.to_vec())
}

#[uniffi::export]
pub fn pintu_uji_buangan_ffi() -> u32 {
    1
}
