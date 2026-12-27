//! Format permintaan dan balasan HTTP/JSON untuk API `POST /v1/commands`.
//!
//! Mengikuti `docs/Rancangan_Ata_teknis.md` bagian 2.1 dan 2.4 serta `ADR-0016`.

use ata_core::perintah::{PANJANG_HASH, PANJANG_ID};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Nilai `durable_seq` sebelum mekanisme backup/replikasi pusat aktif (tugas 5.5).
/// Mengembalikan `0` menjaga sifat `NoLoss`: kasir tidak boleh menghapus antrean lokal.
pub const DURABLE_SEQ_AWAL: u64 = 0;

/// Status balasan pusat sesuai `docs/Rancangan_Ata_teknis.md` bagian 2.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StatusBalasan {
    Accepted,
    Duplicate,
    Gap,
    HashMismatch,
    Quarantined,
    DeviceRejected,
    UnsupportedVersion,
}

/// Permintaan JSON yang diterima `POST /v1/commands`.
/// Seluruh byte biner dikirim sebagai teks heksadesimal agar mudah diaudit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KirimPerintahRequest {
    pub header: String,
    pub body: String,
    pub prev_hash: String,
    pub hash: String,
}

/// Balasan JSON dari `POST /v1/commands` sesuai teknis bagian 2.4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalasanPerintah {
    pub status: StatusBalasan,
    pub last_seq: u64,
    pub durable_seq: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Parameter query untuk `GET /v1/devices/status`.
#[derive(Debug, Clone, Deserialize)]
pub struct StatusPerangkatQuery {
    pub tenant_id: String,
    pub device_id: String,
}

/// Balasan JSON baca-saja dari `GET /v1/devices/status` (ADR-0022).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalasanStatusPerangkat {
    pub device_id: String,
    pub status: String,
    pub last_seq: u64,
    pub durable_seq: u64,
}

impl BalasanPerintah {
    #[must_use]
    pub fn accepted(last_seq: u64) -> Self {
        Self {
            status: StatusBalasan::Accepted,
            last_seq,
            durable_seq: DURABLE_SEQ_AWAL,
            detail: None,
        }
    }

    #[must_use]
    pub fn duplicate(last_seq: u64) -> Self {
        Self {
            status: StatusBalasan::Duplicate,
            last_seq,
            durable_seq: DURABLE_SEQ_AWAL,
            detail: None,
        }
    }

    #[must_use]
    pub fn gap(last_seq: u64) -> Self {
        Self {
            status: StatusBalasan::Gap,
            last_seq,
            durable_seq: DURABLE_SEQ_AWAL,
            detail: Some("nomor urut melompat; kirim ulang mulai last_seq + 1".to_owned()),
        }
    }

    #[must_use]
    pub fn hash_mismatch(last_seq: u64, detail: impl Into<String>) -> Self {
        Self {
            status: StatusBalasan::HashMismatch,
            last_seq,
            durable_seq: DURABLE_SEQ_AWAL,
            detail: Some(detail.into()),
        }
    }

    #[must_use]
    pub fn quarantined(last_seq: u64, detail: impl Into<String>) -> Self {
        Self {
            status: StatusBalasan::Quarantined,
            last_seq,
            durable_seq: DURABLE_SEQ_AWAL,
            detail: Some(detail.into()),
        }
    }

    #[must_use]
    pub fn device_rejected(last_seq: u64, detail: impl Into<String>) -> Self {
        Self {
            status: StatusBalasan::DeviceRejected,
            last_seq,
            durable_seq: DURABLE_SEQ_AWAL,
            detail: Some(detail.into()),
        }
    }

    #[must_use]
    pub fn unsupported_version(last_seq: u64, version: u32) -> Self {
        Self {
            status: StatusBalasan::UnsupportedVersion,
            last_seq,
            durable_seq: DURABLE_SEQ_AWAL,
            detail: Some(format!("format_version {version} belum didukung")),
        }
    }

    #[must_use]
    pub fn unsupported_command_type(last_seq: u64, command_type: i32) -> Self {
        Self {
            status: StatusBalasan::UnsupportedVersion,
            last_seq,
            durable_seq: DURABLE_SEQ_AWAL,
            detail: Some(format!("command_type {command_type} belum didukung server")),
        }
    }
}

/// Hasil parsing byte heksadesimal dari `KirimPerintahRequest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerintahMasuk {
    pub header: Vec<u8>,
    pub body: Vec<u8>,
    pub prev_hash: [u8; PANJANG_HASH],
    pub hash: [u8; PANJANG_HASH],
}

impl PerintahMasuk {
    /// Mengubah `KirimPerintahRequest` (hex) menjadi byte mentah siap verifikasi.
    pub fn dari_request(req: &KirimPerintahRequest) -> Result<Self, String> {
        let header = decode_hex(&req.header)?;
        let body = decode_hex(&req.body)?;
        let prev_hash_vec = decode_hex(&req.prev_hash)?;
        let hash_vec = decode_hex(&req.hash)?;

        let prev_hash = cek_hash_32(&prev_hash_vec, "prev_hash")?;
        let hash = cek_hash_32(&hash_vec, "hash")?;

        Ok(Self {
            header,
            body,
            prev_hash,
            hash,
        })
    }
}

/// Mengubah slice byte menjadi string heksadesimal huruf kecil.
#[must_use]
pub fn encode_hex(bytes: &[u8]) -> String {
    const TABEL: &[u8; 16] = b"0123456789abcdef";
    let mut hasil = String::with_capacity(bytes.len().saturating_mul(2));
    for &b in bytes {
        let atas = usize::from(b >> 4);
        let bawah = usize::from(b & 0x0f);
        if let (Some(&c1), Some(&c2)) = (TABEL.get(atas), TABEL.get(bawah)) {
            hasil.push(char::from(c1));
            hasil.push(char::from(c2));
        }
    }
    hasil
}

/// Mengubah string heksadesimal (huruf besar atau kecil) menjadi `Vec<u8>`.
pub fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
    let bytes = input.as_bytes();
    let (pasangan_semua, sisa) = bytes.as_chunks::<2>();
    if !sisa.is_empty() {
        return Err("panjang teks hex harus genap".to_owned());
    }
    let mut hasil = Vec::with_capacity(pasangan_semua.len());
    for &[b1, b2] in pasangan_semua {
        let n1 = nilai_nibble(b1)?;
        let n2 = nilai_nibble(b2)?;
        hasil.push((n1 << 4) | n2);
    }
    Ok(hasil)
}

fn nilai_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(format!("karakter hex tidak valid: {}", char::from(b))),
    }
}

/// Memastikan slice berukuran tepat 16 byte dan mengembalikannya sebagai `Uuid` beserta array byte.
pub fn cek_id_16(slice: &[u8], nama: &'static str) -> Result<(Uuid, [u8; PANJANG_ID]), String> {
    let arr: [u8; PANJANG_ID] = slice
        .try_into()
        .map_err(|_| format!("panjang {nama} harus 16 byte, ditemukan {}", slice.len()))?;
    Ok((Uuid::from_bytes(arr), arr))
}

/// Memastikan slice berukuran tepat 32 byte.
pub fn cek_hash_32(slice: &[u8], nama: &'static str) -> Result<[u8; PANJANG_HASH], String> {
    slice
        .try_into()
        .map_err(|_| format!("panjang {nama} harus 32 byte, ditemukan {}", slice.len()))
}

/// Memformat `qty_milli` (perseribu) menjadi teks desimal 3 angka tanpa float.
/// Contoh: `1500` -> `"1.500"`, `-1500` -> `"-1.500"`.
#[must_use]
pub fn format_qty_milli(qty_milli: i64) -> String {
    let tanda = if qty_milli < 0 { "-" } else { "" };
    let absolut = qty_milli.unsigned_abs();
    let bulat = absolut / 1000;
    let pecahan = absolut % 1000;
    format!("{tanda}{bulat}.{pecahan:03}")
}

/// Memformat `business_date` (`YYYYMMDD`) menjadi `YYYY-MM-DD` untuk kolom `date` PostgreSQL.
pub fn format_tanggal_bisnis(tanggal: u32) -> Result<String, String> {
    let tahun = tanggal / 10_000;
    let bulan = (tanggal / 100) % 100;
    let hari = tanggal % 100;
    if tahun < 2000 || !(1..=12).contains(&bulan) || !(1..=31).contains(&hari) {
        return Err(format!("business_date tidak valid: {tanggal}"));
    }
    Ok(format!("{tahun:04}-{bulan:02}-{hari:02}"))
}
