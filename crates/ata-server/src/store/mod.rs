//! Penyimpanan PostgreSQL 19 untuk menerima perintah kasir.
//!
//! Mengikuti `docs/Rancangan_Ata_revisi.md` bagian 10, 10.1, 10.2,
//! `docs/Rancangan_Ata_teknis.md` bagian 2.1–2.4, `ADR-0014`, dan `ADR-0016`.
//!
//! Catatan keamanan:
//! - Koneksi wajib memakai peran `ata_app` (bukan superuser, tanpa `BYPASSRLS`).
//! - Setiap transaksi wajib menjalankan `set_config('app.tenant_id', $1, true)`
//!   (setara `SET LOCAL app.tenant_id`) sebelum menyentuh tabel mana pun.

mod barang;
mod cek_partisi;
mod daftar;
mod error_pg;
mod impor;
mod penjualan;
mod perintah;
mod sesi;
mod unduh;

use crate::csv_import::ErrorParseCsv;
use core::fmt;
use deadpool_postgres::Pool;
use uuid::Uuid;

/// Kesalahan saat memproses perintah pada lapisan penyimpanan.
#[derive(Debug)]
pub enum ErrorStore {
    /// Permintaan rusak secara struktural (header Protobuf tidak terbaca, dll.).
    MasukanTidakValid(String),
    /// Gangguan sementara (mis. `lock_timeout` saat membuat partisi); aman dikirim ulang.
    Sementara(String),
    /// Kesalahan pool atau query PostgreSQL.
    Database(String),
}

impl fmt::Display for ErrorStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MasukanTidakValid(pesan) => write!(f, "masukan tidak valid: {pesan}"),
            Self::Sementara(pesan) => write!(f, "sementara tidak tersedia: {pesan}"),
            Self::Database(pesan) => write!(f, "kesalahan database: {pesan}"),
        }
    }
}

impl std::error::Error for ErrorStore {}

/// Kesalahan saat membuat atau menukar kode pendaftaran perangkat.
#[derive(Debug)]
pub enum ErrorDaftar {
    /// Masukan tidak valid (kode perangkat kosong, masa berlaku di luar batas).
    MasukanTidakValid(String),
    /// Pembuat kode tidak punya peran `owner` atau `manager` aktif.
    TidakBerwenang(String),
    /// Tanda tangan bukti kepemilikan kunci publik Ed25519 tidak valid.
    BuktiKunciTidakValid(String),
    /// Kode daftar tidak ditemukan untuk tenant tersebut.
    KodeTidakDitemukan,
    /// Kode daftar sudah pernah digunakan.
    KodeSudahDipakai,
    /// Kode daftar sudah dicabut.
    KodeDicabut,
    /// Kode daftar sudah kedaluwarsa.
    KodeKedaluwarsa,
    /// `device_code` atau `public_key` sudah terpakai.
    KonflikPerangkat(String),
    /// Kesalahan pool atau query PostgreSQL.
    Database(String),
}

impl fmt::Display for ErrorDaftar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MasukanTidakValid(p) => write!(f, "masukan pendaftaran tidak valid: {p}"),
            Self::TidakBerwenang(p) => write!(f, "tidak berwenang membuat kode daftar: {p}"),
            Self::BuktiKunciTidakValid(p) => write!(f, "bukti kunci tidak valid: {p}"),
            Self::KodeTidakDitemukan => write!(f, "kode daftar tidak ditemukan"),
            Self::KodeSudahDipakai => write!(f, "kode daftar sudah pernah dipakai"),
            Self::KodeDicabut => write!(f, "kode daftar sudah dicabut"),
            Self::KodeKedaluwarsa => write!(f, "kode daftar sudah kedaluwarsa"),
            Self::KonflikPerangkat(p) => write!(f, "konflik data perangkat: {p}"),
            Self::Database(p) => write!(f, "kesalahan database: {p}"),
        }
    }
}

impl std::error::Error for ErrorDaftar {}

/// Pembungkus pool koneksi PostgreSQL dengan peran `ata_app`.
#[derive(Clone)]
pub struct StorePg {
    pool: Pool,
    trust_anchor_ed25519: Option<[u8; 32]>,
}

impl StorePg {
    #[must_use]
    pub fn baru(pool: Pool) -> Self {
        Self {
            pool,
            trust_anchor_ed25519: None,
        }
    }

    /// Memasang kunci verifikasi publik Ed25519 (32 byte, bukan kunci privat) untuk
    /// endpoint `GET /v1/devices/trust-anchor` (`ADR-0044`).
    #[must_use]
    pub fn dengan_trust_anchor(mut self, verify_key_ed25519: [u8; 32]) -> Self {
        self.trust_anchor_ed25519 = Some(verify_key_ed25519);
        self
    }

    /// Mengembalikan kunci verifikasi publik Ed25519 (32 byte) bila sudah dikonfigurasi.
    #[must_use]
    pub const fn trust_anchor_ed25519(&self) -> Option<[u8; 32]> {
        self.trust_anchor_ed25519
    }

    pub(crate) fn pool(&self) -> &Pool {
        &self.pool
    }
}

/// Hasil klasifikasi kesalahan saat menerapkan perintah di dalam `SAVEPOINT`.
pub(super) enum ErrorDomain {
    /// Kesalahan permanen yang terpetakan jelas -> dikarantina (`422 QUARANTINED`).
    Permanen(String),
    /// Kesalahan sementara (mis. partisi hilang, `lock_timeout`, deadlock) -> `503`.
    Sementara(String),
    /// Kesalahan tidak dikenal -> `500`, TIDAK otomatis dikarantina.
    TidakDikenal(String),
}

pub(super) struct KonteksTerapkan<'a> {
    pub(super) tenant_id: Uuid,
    pub(super) store_id: Uuid,
    pub(super) device_id: Uuid,
    pub(super) device_seq: i64,
    pub(super) actor_user_id: Uuid,
    pub(super) command_id: Uuid,
    pub(super) command_type: i32,
    pub(super) occurred_at_ms: i64,
    pub(super) tgl_bisnis: &'a str,
    pub(super) format_version: u32,
}

/// Kesalahan saat mengimpor katalog produk CSV atau membaca katalog kasir.
#[derive(Debug)]
pub enum ErrorImporCsv {
    /// Kesalahan format file atau validasi baris CSV (atomik penuh).
    Csv(ErrorParseCsv),
    /// Masukan parameter impor tidak valid (misalnya format tanggal bisnis salah).
    MasukanTidakValid(String),
    /// Pemanggil bukan `owner` atau `manager` aktif untuk toko tujuan.
    TidakBerwenang(String),
    /// Konflik data pada baris CSV tertentu (misalnya barcode sudah dipakai SKU lain).
    KonflikBaris { line_no: usize, pesan: String },
    /// Kesalahan pool atau query PostgreSQL.
    Database(String),
}

impl fmt::Display for ErrorImporCsv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Csv(e) => write!(f, "{e}"),
            Self::MasukanTidakValid(p) => write!(f, "masukan impor CSV tidak valid: {p}"),
            Self::TidakBerwenang(p) => write!(f, "tidak berwenang mengimpor CSV: {p}"),
            Self::KonflikBaris { line_no, pesan } => {
                write!(f, "baris {line_no}: konflik data: {pesan}")
            }
            Self::Database(p) => write!(f, "kesalahan database: {p}"),
        }
    }
}

impl std::error::Error for ErrorImporCsv {}
