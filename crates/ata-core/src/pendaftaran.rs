//! Konstanta dan fungsi murni pendaftaran perangkat (`BUG-0039`, `ADR-0017`, `ADR-0029`).
//!
//! Dipakai bersama oleh `ata-server` dan `ata-ffi` sebagai satu sumber kebenaran,
//! tanpa menambah dependensi `uuid` di `ata-core` (`tenant_id` berupa 16 byte mentah).

/// Domain hash kode daftar agar tidak bentrok dengan hash lain di sistem.
pub const DOMAIN_KODE_DAFTAR: &str = "ata.enroll.code.v1";

/// Domain pesan bukti kepemilikan kunci publik (*proof of possession*).
pub const DOMAIN_BUKTI_KUNCI: &[u8] = b"ata.enroll.pop.v1";

/// Panjang kode daftar mentah (128-bit = 16 byte = 32 karakter hex).
pub const PANJANG_KODE_BYTE: usize = 16;

/// Panjang hash BLAKE3 kode daftar.
pub const PANJANG_HASH_KODE: usize = 32;

/// Panjang kunci publik Ed25519.
pub const PANJANG_KUNCI_PUBLIK_ED25519: usize = 32;

/// Menghitung `BLAKE3_derive_key("ata.enroll.code.v1", kode_raw)`.
#[must_use]
pub fn hash_kode_daftar(kode_raw: &[u8; PANJANG_KODE_BYTE]) -> [u8; PANJANG_HASH_KODE] {
    blake3::derive_key(DOMAIN_KODE_DAFTAR, kode_raw)
}

/// Menyusun pesan baku yang ditandatangani perangkat sebagai bukti kepemilikan kunci.
///
/// Format: `"ata.enroll.pop.v1" || tenant_id (16 byte) || code_hash (32 byte) || public_key (32 byte)`.
#[must_use]
pub fn pesan_bukti_kunci(
    tenant_id: &[u8; 16],
    code_hash: &[u8; PANJANG_HASH_KODE],
    public_key: &[u8; PANJANG_KUNCI_PUBLIK_ED25519],
) -> Vec<u8> {
    let mut pesan = Vec::with_capacity(
        DOMAIN_BUKTI_KUNCI.len() + 16 + PANJANG_HASH_KODE + PANJANG_KUNCI_PUBLIK_ED25519,
    );
    pesan.extend_from_slice(DOMAIN_BUKTI_KUNCI);
    pesan.extend_from_slice(tenant_id);
    pesan.extend_from_slice(code_hash);
    pesan.extend_from_slice(public_key);
    pesan
}
