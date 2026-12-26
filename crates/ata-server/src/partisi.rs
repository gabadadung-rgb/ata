//! Pemeliharaan partisi PostgreSQL otomatis (`BUG-0012`, `ADR-0021`).
//!
//! Prinsip:
//! - Pool pemeliharaan memakai akun login khusus (`ata_maint_worker`, `NOINHERIT`)
//!   dari `ATA_MAINT_DATABASE_URL`, dan setiap transaksi menjalankan `SET LOCAL ROLE ata_maint;`
//!   serta `SET LOCAL lock_timeout = '5s';` sebelum memanggil `ata_ensure_partitions`.
//! - Server menolak menyala (*fail-fast*) bila `ATA_MAINT_DATABASE_URL` kosong,
//!   kecuali opsi eksplisit dev/tes `ATA_DISABLE_PARTITION_SCHEDULER=1` aktif.
//! - Bila siklus berkala gagal, error dicatat jelas ke `stderr` dan dicoba ulang setelah 5 menit.

use std::fmt;
use std::time::Duration;

use deadpool_postgres::Pool;
use tokio::sync::watch;

/// Jeda normal penjadwal pemeliharaan partisi (6 jam).
pub const INTERVAL_PARTISI_NORMAL: Duration = Duration::from_secs(6 * 60 * 60);

/// Jeda coba ulang bila pemeliharaan partisi berkala gagal (5 menit).
pub const INTERVAL_PARTISI_ULANG: Duration = Duration::from_secs(5 * 60);

/// Batas tunggu kunci tabel saat membuat partisi (5 detik).
pub const SQL_LOCK_TIMEOUT: &str = "SET LOCAL lock_timeout = '5s'";

/// Nama kode error PostgreSQL untuk `lock_not_available` (termasuk `lock_timeout`).
pub const SQLSTATE_LOCK_TIMEOUT: &str = "55P03";

/// Konfigurasi startup pemeliharaan partisi (Pilihan 2B).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KonfigPartisi {
    /// Penjadwal aktif menggunakan URL koneksi akun `ata_maint_worker`.
    Aktif(String),
    /// Dimatikan secara eksplisit khusus untuk dev/tes.
    NonaktifDevTes,
}

/// Kesalahan pemeliharaan partisi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorPartisi {
    Konfigurasi(String),
    LockTimeout(String),
    Database(String),
}

impl fmt::Display for ErrorPartisi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Konfigurasi(pesan) => write!(f, "konfigurasi partisi tidak valid: {pesan}"),
            Self::LockTimeout(pesan) => write!(f, "batas tunggu kunci partisi habis: {pesan}"),
            Self::Database(pesan) => write!(f, "kesalahan database partisi: {pesan}"),
        }
    }
}

impl std::error::Error for ErrorPartisi {}

/// Membaca konfigurasi pemeliharaan partisi dari nilai variabel lingkungan.
///
/// Menolak start (*fail-fast*) jika `maint_url` kosong dan `disable_flag != Some("1")`.
pub fn baca_konfig_partisi(
    maint_url: Option<&str>,
    disable_flag: Option<&str>,
) -> Result<KonfigPartisi, ErrorPartisi> {
    if let Some(url) = maint_url.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(KonfigPartisi::Aktif(url.to_owned()));
    }
    if disable_flag.map(str::trim) == Some("1") {
        return Ok(KonfigPartisi::NonaktifDevTes);
    }
    Err(ErrorPartisi::Konfigurasi(
        "variabel ATA_MAINT_DATABASE_URL wajib diisi (atau set ATA_DISABLE_PARTITION_SCHEDULER=1 khusus dev/tes)".to_owned(),
    ))
}

/// Memeriksa apakah error `tokio_postgres::Error` adalah `lock_timeout` (`SQLSTATE 55P03`).
#[must_use]
pub fn apakah_lock_timeout(err: &tokio_postgres::Error) -> bool {
    err.code().map(|c| c.code()) == Some(SQLSTATE_LOCK_TIMEOUT)
}

/// Menjalankan `ata_ensure_partitions` untuk tanggal UTC saat ini di bawah `SET LOCAL ROLE ata_maint`.
pub async fn pastikan_partisi_rutin(pool: &Pool) -> Result<(), ErrorPartisi> {
    jalankan_ensure_partitions(pool, None).await
}

/// Menjalankan `ata_ensure_partitions` untuk tanggal acuan tertentu (`YYYY-MM-DD`).
/// Digunakan juga oleh tes simulasi lewat tanggal.
pub async fn pastikan_partisi_untuk_tanggal(
    pool: &Pool,
    tanggal_iso: &str,
) -> Result<(), ErrorPartisi> {
    jalankan_ensure_partitions(pool, Some(tanggal_iso)).await
}

async fn jalankan_ensure_partitions(
    pool: &Pool,
    tanggal_iso: Option<&str>,
) -> Result<(), ErrorPartisi> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| ErrorPartisi::Database(format!("gagal mengambil koneksi maint pool: {e}")))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorPartisi::Database(format!("gagal membuka transaksi maint: {e}")))?;

    tx.batch_execute("SET LOCAL ROLE ata_maint;")
        .await
        .map_err(|e| {
            ErrorPartisi::Database(format!("gagal menjalankan SET LOCAL ROLE ata_maint: {e}"))
        })?;
    tx.batch_execute(SQL_LOCK_TIMEOUT)
        .await
        .map_err(|e| ErrorPartisi::Database(format!("gagal mengatur lock_timeout: {e}")))?;

    let hasil = match tanggal_iso {
        Some(tgl) => {
            tx.execute("SELECT ata_ensure_partitions($1::text::date)", &[&tgl])
                .await
        }
        None => {
            tx.execute(
                "SELECT ata_ensure_partitions((now() AT TIME ZONE 'UTC')::date)",
                &[],
            )
            .await
        }
    };

    if let Err(err) = hasil {
        if apakah_lock_timeout(&err) {
            return Err(ErrorPartisi::LockTimeout(format!(
                "gagal membuat partisi rutin karena lock_timeout: {err}"
            )));
        }
        return Err(ErrorPartisi::Database(format!(
            "gagal menjalankan ata_ensure_partitions: {err}"
        )));
    }

    tx.commit()
        .await
        .map_err(|e| ErrorPartisi::Database(format!("gagal commit pemeliharaan partisi: {e}")))?;
    Ok(())
}

/// Menjalankan loop penjadwal berkala pemeliharaan partisi di latar belakang.
///
/// - Normal: ulang tiap 6 jam (`INTERVAL_PARTISI_NORMAL`).
/// - Saat gagal: catat error jelas ke `stderr` dan coba ulang tiap 5 menit (`INTERVAL_PARTISI_ULANG`).
pub async fn jalankan_penjadwal_partisi(pool: Pool, mut shutdown_rx: watch::Receiver<bool>) {
    let mut jeda = INTERVAL_PARTISI_NORMAL;
    loop {
        tokio::select! {
            () = tokio::time::sleep(jeda) => {
                match pastikan_partisi_rutin(&pool).await {
                    Ok(()) => {
                        jeda = INTERVAL_PARTISI_NORMAL;
                    }
                    Err(err) => {
                        eprintln!(
                            "PERINGATAN: pemeliharaan partisi berkala gagal ({err}); mencoba ulang dalam {} detik",
                            INTERVAL_PARTISI_ULANG.as_secs()
                        );
                        jeda = INTERVAL_PARTISI_ULANG;
                    }
                }
            }
            res = shutdown_rx.changed() => {
                if res.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }
}
