//! Format, kode acak, hash berdomain, dan verifikasi kunci Ed25519 untuk
//! pendaftaran perangkat baru (bagian 4.3, `ADR-0017`).

use crate::proto_api::{decode_hex, encode_hex};
use aws_lc_rs::rand as aws_rand;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Panjang kode daftar mentah (128-bit = 16 byte = 32 karakter hex).
pub use ata_core::pendaftaran::PANJANG_KODE_BYTE;

/// Panjang hash BLAKE3 kode daftar.
pub use ata_core::pendaftaran::PANJANG_HASH_KODE;

/// Panjang kunci publik Ed25519.
pub use ata_core::pendaftaran::PANJANG_KUNCI_PUBLIK_ED25519;

/// Panjang tanda tangan Ed25519.
pub const PANJANG_TANDA_TANGAN_ED25519: usize = 64;

/// Masa berlaku default kode daftar (15 menit).
pub const MASA_BERLAKU_DEFAULT_DETIK: i64 = 15 * 60;

/// Batas bawah masa berlaku kode daftar (1 menit).
pub const MASA_BERLAKU_MIN_DETIK: i64 = 60;

/// Batas atas masa berlaku kode daftar (24 jam).
pub const MASA_BERLAKU_MAKS_DETIK: i64 = 24 * 60 * 60;

/// Status perangkat sesuai `docs/Rancangan_Ata_revisi.md` bagian 4.3, 6, dan 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusPerangkat {
    Active,
    Draining,
    Revoked,
    Lost,
}

impl StatusPerangkat {
    /// Nama teks persis seperti nilai kolom `device.status` di PostgreSQL.
    #[must_use]
    pub fn sebagai_teks(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Draining => "draining",
            Self::Revoked => "revoked",
            Self::Lost => "lost",
        }
    }

    /// Memeriksa apakah perpindahan status diizinkan.
    /// `revoked` dan `lost` adalah status akhir (tidak boleh kembali ke `active`).
    #[must_use]
    pub fn boleh_pindah_ke(self, tujuan: Self) -> bool {
        matches!(
            (self, tujuan),
            (Self::Active, Self::Draining | Self::Revoked | Self::Lost)
                | (Self::Draining, Self::Revoked | Self::Lost)
        )
    }
}

/// Permintaan JSON yang diterima `POST /v1/devices/enroll`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaftarPerangkatRequest {
    pub tenant_id: String,
    pub enrollment_code: String,
    pub public_key: String,
    pub proof_signature: String,
}

/// Hasil parsing permintaan `POST /v1/devices/enroll`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaftarPerangkatMasuk {
    pub tenant_id: Uuid,
    pub code_hash: [u8; PANJANG_HASH_KODE],
    pub public_key: [u8; PANJANG_KUNCI_PUBLIK_ED25519],
    pub proof_signature: [u8; PANJANG_TANDA_TANGAN_ED25519],
}

impl DaftarPerangkatMasuk {
    /// Memvalidasi field permintaan dan menghitung hash kode daftar.
    pub fn dari_request(req: &DaftarPerangkatRequest) -> Result<Self, String> {
        let tenant_id = Uuid::parse_str(req.tenant_id.trim())
            .map_err(|_| "format tenant_id bukan UUID valid".to_owned())?;
        let kode_bytes = decode_kode_daftar(&req.enrollment_code)?;
        let code_hash = hash_kode_daftar(&kode_bytes);

        let public_key_vec = decode_hex(&req.public_key)?;
        let public_key: [u8; PANJANG_KUNCI_PUBLIK_ED25519] = public_key_vec
            .as_slice()
            .try_into()
            .map_err(|_| {
                format!(
                    "panjang public_key Ed25519 harus {PANJANG_KUNCI_PUBLIK_ED25519} byte, ditemukan {}",
                    public_key_vec.len()
                )
            })?;

        let sig_vec = decode_hex(&req.proof_signature)?;
        let proof_signature: [u8; PANJANG_TANDA_TANGAN_ED25519] = sig_vec
            .as_slice()
            .try_into()
            .map_err(|_| {
                format!(
                    "panjang proof_signature Ed25519 harus {PANJANG_TANDA_TANGAN_ED25519} byte, ditemukan {}",
                    sig_vec.len()
                )
            })?;

        Ok(Self {
            tenant_id,
            code_hash,
            public_key,
            proof_signature,
        })
    }
}

/// Balasan JSON saat pendaftaran perangkat berhasil.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalasanDaftarPerangkat {
    pub device_id: String,
    pub store_id: String,
    pub store_code: String,
    pub device_code: String,
    pub status: StatusPerangkat,
    /// Kunci verifikasi publik Ed25519 (32 byte hex, *trust anchor* `RFC-0022` / `ADR-0044`).
    /// Opsional agar HP versi lama tetap bisa mendaftar dan tidak dikirim bila fitur nonaktif.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_key_ed25519_hex: Option<String>,
}

/// Batas panjang karakter `device_code` (`ADR-0026`).
pub const MAKS_PANJANG_DEVICE_CODE: usize = 16;

/// Memvalidasi `device_code`: 1..=16 karakter, hanya `A-Z`, `a-z`, `0-9`, dan `-`.
pub fn validasi_device_code(nilai: &str) -> Result<String, String> {
    let rapi = nilai.trim();
    if rapi.is_empty() {
        return Err("device_code tidak boleh kosong".to_owned());
    }
    if rapi.len() > MAKS_PANJANG_DEVICE_CODE {
        return Err(format!(
            "device_code maksimal {MAKS_PANJANG_DEVICE_CODE} karakter"
        ));
    }
    if !rapi.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("device_code hanya boleh berisi huruf A-Z/a-z, angka 0-9, dan '-'".to_owned());
    }
    Ok(rapi.to_owned())
}

/// Hasil pembuatan kode daftar internal untuk disimpan/diberikan ke admin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KodeDaftarBaru {
    pub code_id: Uuid,
    pub enrollment_code: String,
    pub code_hash: [u8; PANJANG_HASH_KODE],
}

/// Menghasilkan kode daftar acak 128-bit memakai CSPRNG `aws-lc-rs`.
pub fn buat_kode_daftar_acak() -> Result<(String, [u8; PANJANG_HASH_KODE]), String> {
    let mut raw = [0_u8; PANJANG_KODE_BYTE];
    aws_rand::fill(&mut raw)
        .map_err(|_| "gagal membangkitkan angka acak kriptografis untuk kode daftar".to_owned())?;
    let teks = encode_hex(&raw);
    let hash = hash_kode_daftar(&raw);
    Ok((teks, hash))
}

/// Memvalidasi masa berlaku kode daftar dalam detik.
pub fn validasi_masa_berlaku_detik(detik: i64) -> Result<i64, String> {
    if !(MASA_BERLAKU_MIN_DETIK..=MASA_BERLAKU_MAKS_DETIK).contains(&detik) {
        return Err(format!(
            "masa berlaku kode daftar harus antara {MASA_BERLAKU_MIN_DETIK} dan {MASA_BERLAKU_MAKS_DETIK} detik"
        ));
    }
    Ok(detik)
}

/// Mendekode teks kode daftar hex dan memastikan panjangnya tepat 16 byte.
pub fn decode_kode_daftar(input: &str) -> Result<[u8; PANJANG_KODE_BYTE], String> {
    let bersih = input.trim();
    let bytes = decode_hex(bersih)?;
    bytes.as_slice().try_into().map_err(|_| {
        format!(
            "panjang enrollment_code harus {PANJANG_KODE_BYTE} byte (32 karakter hex), ditemukan {}",
            bytes.len()
        )
    })
}

/// Menghitung `BLAKE3_derive_key("ata.enroll.code.v1", kode_raw)`.
#[must_use]
pub fn hash_kode_daftar(kode_raw: &[u8; PANJANG_KODE_BYTE]) -> [u8; PANJANG_HASH_KODE] {
    ata_core::pendaftaran::hash_kode_daftar(kode_raw)
}

/// Menyusun pesan baku yang ditandatangani perangkat sebagai bukti kepemilikan kunci.
#[must_use]
pub fn pesan_bukti_kunci(
    tenant_id: Uuid,
    code_hash: &[u8; PANJANG_HASH_KODE],
    public_key: &[u8; PANJANG_KUNCI_PUBLIK_ED25519],
) -> Vec<u8> {
    ata_core::pendaftaran::pesan_bukti_kunci(tenant_id.as_bytes(), code_hash, public_key)
}

/// Memverifikasi tanda tangan Ed25519 bukti kepemilikan kunci publik saat pendaftaran
/// memakai `verify_strict` (menolak tanda tangan non-kanonis & kunci titik identitas/orde kecil).
pub fn verifikasi_bukti_kunci(masuk: &DaftarPerangkatMasuk) -> Result<(), String> {
    let pesan = pesan_bukti_kunci(masuk.tenant_id, &masuk.code_hash, &masuk.public_key);
    let kunci = VerifyingKey::from_bytes(&masuk.public_key)
        .map_err(|_| "kunci publik Ed25519 tidak valid".to_owned())?;
    let sig = Signature::from_bytes(&masuk.proof_signature);
    kunci
        .verify_strict(&pesan, &sig)
        .map_err(|_| "tanda tangan bukti kepemilikan kunci Ed25519 tidak valid".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    fn buat_pasangan_kunci() -> (Ed25519KeyPair, [u8; 32]) {
        let mut seed = [0_u8; 32];
        assert!(aws_rand::fill(&mut seed).is_ok());
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("seed 32 byte valid");
        let pub_bytes: [u8; 32] = pair
            .public_key()
            .as_ref()
            .try_into()
            .expect("panjang kunci publik Ed25519 selalu 32 byte");
        (pair, pub_bytes)
    }

    #[test]
    fn kode_daftar_acak_dan_hash_stabil() {
        let (kode1, hash1) = buat_kode_daftar_acak().expect("kode 1 berhasil");
        let (kode2, hash2) = buat_kode_daftar_acak().expect("kode 2 berhasil");
        assert_eq!(kode1.len(), 32);
        assert_ne!(kode1, kode2);
        assert_ne!(hash1, hash2);

        let raw1 = decode_kode_daftar(&kode1).expect("decode kode 1 valid");
        assert_eq!(hash_kode_daftar(&raw1), hash1);
    }

    #[test]
    fn verifikasi_bukti_kunci_valid_dan_rusak() {
        let tenant_id = Uuid::now_v7();
        let (kode, code_hash) = buat_kode_daftar_acak().expect("kode valid");
        let (pair, public_key) = buat_pasangan_kunci();

        let pesan = pesan_bukti_kunci(tenant_id, &code_hash, &public_key);
        let sig = pair.sign(&pesan);

        let req = DaftarPerangkatRequest {
            tenant_id: tenant_id.to_string(),
            enrollment_code: kode,
            public_key: encode_hex(&public_key),
            proof_signature: encode_hex(sig.as_ref()),
        };

        let masuk = DaftarPerangkatMasuk::dari_request(&req).expect("request valid");
        assert!(verifikasi_bukti_kunci(&masuk).is_ok());

        let mut masuk_rusak = masuk.clone();
        masuk_rusak.proof_signature[0] ^= 0xff;
        assert!(verifikasi_bukti_kunci(&masuk_rusak).is_err());

        let mut masuk_tenant_lain = masuk;
        masuk_tenant_lain.tenant_id = Uuid::now_v7();
        assert!(verifikasi_bukti_kunci(&masuk_tenant_lain).is_err());
    }

    #[test]
    fn tolak_panjang_masukan_salah() {
        let req = DaftarPerangkatRequest {
            tenant_id: Uuid::now_v7().to_string(),
            enrollment_code: "abcd".to_owned(),
            public_key: "00".repeat(32),
            proof_signature: "00".repeat(64),
        };
        assert!(DaftarPerangkatMasuk::dari_request(&req).is_err());

        let req_kunci_salah = DaftarPerangkatRequest {
            tenant_id: Uuid::now_v7().to_string(),
            enrollment_code: "11".repeat(16),
            public_key: "22".repeat(16),
            proof_signature: "33".repeat(64),
        };
        assert!(DaftarPerangkatMasuk::dari_request(&req_kunci_salah).is_err());

        let req_uuid_salah = DaftarPerangkatRequest {
            tenant_id: "bukan-uuid".to_owned(),
            enrollment_code: "11".repeat(16),
            public_key: "22".repeat(32),
            proof_signature: "33".repeat(64),
        };
        assert!(DaftarPerangkatMasuk::dari_request(&req_uuid_salah).is_err());
    }

    #[test]
    fn aturan_transisi_status_perangkat() {
        assert!(StatusPerangkat::Active.boleh_pindah_ke(StatusPerangkat::Draining));
        assert!(StatusPerangkat::Active.boleh_pindah_ke(StatusPerangkat::Revoked));
        assert!(StatusPerangkat::Active.boleh_pindah_ke(StatusPerangkat::Lost));
        assert!(StatusPerangkat::Draining.boleh_pindah_ke(StatusPerangkat::Revoked));
        assert!(StatusPerangkat::Draining.boleh_pindah_ke(StatusPerangkat::Lost));

        assert!(!StatusPerangkat::Draining.boleh_pindah_ke(StatusPerangkat::Active));
        assert!(!StatusPerangkat::Revoked.boleh_pindah_ke(StatusPerangkat::Active));
        assert!(!StatusPerangkat::Lost.boleh_pindah_ke(StatusPerangkat::Active));
        assert!(!StatusPerangkat::Revoked.boleh_pindah_ke(StatusPerangkat::Draining));
    }

    #[test]
    fn validasi_masa_berlaku_kode() {
        assert!(validasi_masa_berlaku_detik(MASA_BERLAKU_DEFAULT_DETIK).is_ok());
        assert!(validasi_masa_berlaku_detik(59).is_err());
        assert!(validasi_masa_berlaku_detik(MASA_BERLAKU_MAKS_DETIK + 1).is_err());
    }
}
