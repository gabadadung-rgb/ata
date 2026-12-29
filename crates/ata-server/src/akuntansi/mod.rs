//! Modul buku besar akuntansi server (tugas `4B.1`).
//!
//! Mengikuti `docs/Rancangan_Ata_akuntansi.md` bagian 3 & 6 dan
//! `docs/adr/ADR-0038-bagan-akun-awal-4b.md`.
//!
//! Semua operasi database wajib memakai transaksi dengan `app.tenant_id` lokal
//! agar RLS *fail-closed* selalu aktif.

use crate::bootstrap::pastikan_peran_bukan_admin;
use std::fmt;
use tokio_postgres::Client;
use uuid::Uuid;

pub mod coa;
pub mod jurnal;
pub mod pekerja;
pub mod periode;

pub use coa::{AKUN_MVP, DefinisiAkun, seed_akun_mvp, seed_akun_mvp_tx};
pub use jurnal::{BarisJurnalInput, JurnalInput, catat_jurnal_seimbang};
pub use pekerja::{
    EventOutbox, MAKS_PERCOBAAN_RETRY, RULE_VERSION_4B2A, RingkasanBatchJurnal, backoff_detik,
    bangun_baris_penjualan, hitung_nilai_stok_awal, jalankan_pekerja_jurnal, proses_batch_outbox,
    proses_batch_outbox_tenant,
};
pub use periode::{
    MAKS_JUMLAH_BULAN, buat_periode_terbuka, pastikan_periode_bulanan_dari_tz_tx,
    pastikan_periode_bulanan_tx, rentang_bulan, tambah_bulan, tutup_periode,
};

/// Ringkasan hasil penyiapan bagan akun dan periode bulanan untuk satu tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HasilSiapkanBukuBesar {
    pub tenant_id: Uuid,
    pub akun_ditambah: u64,
    pub periode_ditambah: u64,
}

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

/// Menyiapkan 13 akun awal dan `jumlah_bulan` periode bulanan terbuka untuk satu tenant lama.
///
/// Wajib dijalankan memakai peran non-admin (`ata_app`) agar RLS *fail-closed* tetap berlaku.
/// Jika `bulan_awal` kosong, bulan berjalan diambil dari zona waktu toko pertama milik tenant.
pub async fn siapkan_buku_besar_tenant(
    client: &mut Client,
    tenant_id: Uuid,
    bulan_awal: Option<(i32, u32)>,
    jumlah_bulan: u32,
) -> Result<HasilSiapkanBukuBesar, ErrorAkuntansi> {
    pastikan_peran_bukan_admin(client)
        .await
        .map_err(|e| ErrorAkuntansi::InputTidakValid(e.to_string()))?;

    let tx = client.transaction().await?;
    set_tenant_lokal(&tx, tenant_id).await?;

    let tz_row = tx
        .query_opt(
            "SELECT timezone FROM store WHERE tenant_id = $1 ORDER BY store_code ASC LIMIT 1",
            &[&tenant_id],
        )
        .await?;
    let timezone: String = match tz_row {
        Some(row) => row.get(0),
        None => {
            return Err(ErrorAkuntansi::InputTidakValid(
                "tenant tidak ditemukan atau belum memiliki toko".to_owned(),
            ));
        }
    };

    let akun_ditambah = seed_akun_mvp_tx(&tx, tenant_id).await?;
    let periode_ditambah = match bulan_awal {
        Some((tahun, bulan)) => {
            pastikan_periode_bulanan_tx(&tx, tenant_id, tahun, bulan, jumlah_bulan).await?
        }
        None => {
            pastikan_periode_bulanan_dari_tz_tx(&tx, tenant_id, &timezone, jumlah_bulan).await?
        }
    };

    tx.commit().await?;
    Ok(HasilSiapkanBukuBesar {
        tenant_id,
        akun_ditambah,
        periode_ditambah,
    })
}
