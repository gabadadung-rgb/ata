//! Modul buku besar akuntansi server (tugas `4B.1`).
//!
//! Mengikuti `docs/Rancangan_Ata_akuntansi.md` bagian 3 & 6 dan
//! `docs/adr/ADR-0038-bagan-akun-awal-4b.md`.
//!
//! Semua operasi database wajib memakai transaksi dengan `app.tenant_id` lokal
//! agar RLS *fail-closed* selalu aktif.

use std::fmt;
use uuid::Uuid;

pub mod coa;
pub mod jurnal;
pub mod periode;

pub use coa::{AKUN_MVP, DefinisiAkun, seed_akun_mvp};
pub use jurnal::{BarisJurnalInput, JurnalInput, catat_jurnal_seimbang};
pub use periode::{buat_periode_terbuka, tutup_periode};

/// Kesalahan operasi buku besar akuntansi.
#[derive(Debug)]
pub enum ErrorAkuntansi {
    /// Masukan tidak memenuhi aturan dasar sebelum dikirim ke database.
    InputTidakValid(String),
    /// Jumlah baris jurnal kosong atau total debit tidak sama dengan total kredit.
    JurnalTidakSeimbang { debit: i128, credit: i128 },
    /// Kesalahan dari PostgreSQL (termasuk pelanggaran trigger, FK, UNIQUE, atau RLS).
    Database(tokio_postgres::Error),
}

impl fmt::Display for ErrorAkuntansi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputTidakValid(pesan) => write!(f, "input akuntansi tidak valid: {pesan}"),
            Self::JurnalTidakSeimbang { debit, credit } => {
                write!(f, "jurnal tidak seimbang: debit={debit}, credit={credit}")
            }
            Self::Database(err) => match err.as_db_error() {
                Some(db_err) => write!(f, "kesalahan database akuntansi: {}", db_err.message()),
                None => write!(f, "kesalahan database akuntansi: {err}"),
            },
        }
    }
}

impl std::error::Error for ErrorAkuntansi {}

impl From<tokio_postgres::Error> for ErrorAkuntansi {
    fn from(value: tokio_postgres::Error) -> Self {
        Self::Database(value)
    }
}

/// Menyetel `app.tenant_id` khusus di dalam transaksi aktif (`is_local = true`).
pub(crate) async fn set_tenant_lokal(
    tx: &tokio_postgres::Transaction<'_>,
    tenant_id: Uuid,
) -> Result<(), ErrorAkuntansi> {
    tx.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&tenant_id.to_string()],
    )
    .await?;
    Ok(())
}
