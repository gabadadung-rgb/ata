//! Penanda generasi pemulihan server (`ATA_RESTORE_EPOCH`) dan pemeriksaan saat menyala.
//!
//! Acuan:
//! - `docs/rfc/RFC-0017-penanda-restore-unduh-ulang.md` (bagian 1A, 1B, 7 PR 2)
//! - `docs/adr/ADR-0033-penanda-restore-epoch-dan-change-token.md`
//! - `docs/BUG.md` (`BUG-0057`)
//!
//! Aturan:
//! - `ATA_RESTORE_EPOCH` wajib diisi **UUID v4** yang valid (di luar backup PostgreSQL).
//!   Kosong, nol (`nil`), format rusak, atau UUID versi selain 4 ditolak (*fail-closed*).
//! - `sync_restore_epoch` adalah tabel global satu baris (`one = 1`) tanpa data tenant.
//! - Bila PostgreSQL mengizinkan membaca `pg_control_system()`, server juga memeriksa
//!   `system_identifier`. Jika `system_identifier` berubah tetapi `ATA_RESTORE_EPOCH`
//!   belum diganti, server menolak menyala dan mengingatkan operator untuk memutar epoch.

use std::fmt;

use deadpool_postgres::Pool;
use uuid::{Uuid, Version};

/// Kode error PostgreSQL untuk hak akses kurang (`insufficient_privilege`).
const SQLSTATE_INSUFFICIENT_PRIVILEGE: &str = "42501";

/// Hasil sinkronisasi `ATA_RESTORE_EPOCH` saat server menyala.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilCekRestoreEpoch {
    /// Epoch UUID v4 yang aktif di server saat ini.
    pub epoch_aktif: Uuid,
    /// `true` jika tabel `sync_restore_epoch` baru diisi atau diperbarui dengan epoch baru.
    pub diperbarui: bool,
    /// `system_identifier` cluster PostgreSQL bila diizinkan dibaca oleh peran DB.
    pub pg_system_identifier: Option<i64>,
    /// Pesan peringatan bila ada pengecekan tambahan yang dilewati karena hak akses.
    pub peringatan: Option<String>,
}

/// Kesalahan validasi atau sinkronisasi `ATA_RESTORE_EPOCH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorRestoreEpoch {
    /// `ATA_RESTORE_EPOCH` tidak diisi, format salah, atau bukan UUID v4.
    Konfigurasi(String),
    /// `system_identifier` cluster PostgreSQL berubah sementara `ATA_RESTORE_EPOCH` masih sama.
    SystemIdentifierBerubah {
        epoch_saat_ini: Uuid,
        sys_id_tersimpan: i64,
        sys_id_sekarang: i64,
    },
    /// Gagal membaca atau memperbarui database (termasuk tabel `sync_restore_epoch` belum ada).
    Database(String),
}

impl fmt::Display for ErrorRestoreEpoch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Konfigurasi(pesan) => {
                write!(f, "konfigurasi ATA_RESTORE_EPOCH tidak valid: {pesan}")
            }
            Self::SystemIdentifierBerubah {
                epoch_saat_ini,
                sys_id_tersimpan,
                sys_id_sekarang,
            } => write!(
                f,
                "system_identifier cluster PostgreSQL berubah ({sys_id_tersimpan} -> {sys_id_sekarang}), tetapi ATA_RESTORE_EPOCH masih memakai nilai lama ({epoch_saat_ini}). Putar ATA_RESTORE_EPOCH ke UUID v4 baru sebelum menyalakan server."
            ),
            Self::Database(pesan) => {
                write!(f, "gagal memeriksa sync_restore_epoch di database: {pesan}")
            }
        }
    }
}

impl std::error::Error for ErrorRestoreEpoch {}

/// Memvalidasi nilai variabel lingkungan `ATA_RESTORE_EPOCH`.
///
/// Hanya menerima **UUID v4** yang valid (tidak kosong, bukan nil, bukan versi lain seperti v1/v7).
pub fn baca_restore_epoch(raw: Option<&str>) -> Result<Uuid, ErrorRestoreEpoch> {
    let trimmed = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ErrorRestoreEpoch::Konfigurasi(
                "variabel ATA_RESTORE_EPOCH wajib diisi dengan UUID v4 acak di luar backup database"
                    .to_owned(),
            )
        })?;

    let uuid = Uuid::parse_str(trimmed).map_err(|e| {
        ErrorRestoreEpoch::Konfigurasi(format!("bukan format UUID yang valid: {e}"))
    })?;

    if uuid.is_nil() {
        return Err(ErrorRestoreEpoch::Konfigurasi(
            "tidak boleh berupa UUID nol (00000000-0000-0000-0000-000000000000)".to_owned(),
        ));
    }

    if uuid.get_version() != Some(Version::Random) {
        return Err(ErrorRestoreEpoch::Konfigurasi(format!(
            "wajib berupa UUID v4 (ditemukan versi {})",
            uuid.get_version_num()
        )));
    }

    Ok(uuid)
}

/// Memeriksa dan menyinkronkan `ATA_RESTORE_EPOCH` dengan tabel global `sync_restore_epoch`
/// serta membandingkan `system_identifier` PostgreSQL bila diizinkan oleh hak akses peran DB.
pub async fn periksa_dan_sinkronkan_restore_epoch(
    pool: &Pool,
    epoch_env: Uuid,
) -> Result<HasilCekRestoreEpoch, ErrorRestoreEpoch> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| ErrorRestoreEpoch::Database(format!("gagal mengambil koneksi pool: {e}")))?;

    // Coba baca system_identifier di LUAR transaksi sebagai pengaman tambahan jika dipulihkan
    // ke cluster baru. Jika dijalankan di dalam transaksi lalu ditolak (42501), PostgreSQL
    // menandai seluruh transaksi menjadi "aborted" (25P02) sehingga query berikutnya ikut gagal.
    let (sys_id_sekarang, peringatan) = match client
        .query_one("SELECT system_identifier FROM pg_control_system()", &[])
        .await
    {
        Ok(row) => {
            let sys_id: i64 = row.try_get(0).map_err(|e| {
                ErrorRestoreEpoch::Database(format!(
                    "gagal membaca kolom system_identifier: {e}"
                ))
            })?;
            (Some(sys_id), None)
        }
        Err(err) if err.code().map(|c| c.code()) == Some(SQLSTATE_INSUFFICIENT_PRIVILEGE) => (
            None,
            Some(
                "PERINGATAN: peran DB tidak diizinkan membaca pg_control_system(); pemeriksaan tambahan system_identifier dilewati."
                    .to_owned(),
            ),
        ),
        Err(err) => {
            return Err(ErrorRestoreEpoch::Database(format!(
                "gagal menjalankan pg_control_system(): {err}"
            )));
        }
    };

    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorRestoreEpoch::Database(format!("gagal memulai transaksi: {e}")))?;

    let baris = tx
        .query_opt(
            "SELECT restore_epoch, pg_system_identifier
             FROM sync_restore_epoch
             WHERE one = 1
             FOR UPDATE",
            &[],
        )
        .await
        .map_err(|e| {
            ErrorRestoreEpoch::Database(format!(
                "gagal membaca tabel sync_restore_epoch (pastikan migrasi 0010 sudah diterapkan): {e}"
            ))
        })?;

    let diperbarui = match baris {
        None => {
            tx.execute(
                "INSERT INTO sync_restore_epoch (one, restore_epoch, pg_system_identifier, updated_at)
                 VALUES (1, $1, $2, now())",
                &[&epoch_env, &sys_id_sekarang],
            )
            .await
            .map_err(|e| {
                ErrorRestoreEpoch::Database(format!(
                    "gagal menyimpan epoch awal ke sync_restore_epoch: {e}"
                ))
            })?;
            true
        }
        Some(row) => {
            let epoch_db: Uuid = row.try_get(0).map_err(|e| {
                ErrorRestoreEpoch::Database(format!("gagal membaca kolom restore_epoch: {e}"))
            })?;
            let sys_id_db: Option<i64> = row.try_get(1).map_err(|e| {
                ErrorRestoreEpoch::Database(format!(
                    "gagal membaca kolom pg_system_identifier: {e}"
                ))
            })?;

            if epoch_db == epoch_env {
                if let (Some(lama), Some(baru)) = (sys_id_db, sys_id_sekarang)
                    && lama != baru
                {
                    return Err(ErrorRestoreEpoch::SystemIdentifierBerubah {
                        epoch_saat_ini: epoch_env,
                        sys_id_tersimpan: lama,
                        sys_id_sekarang: baru,
                    });
                }

                // Jika sebelumnya pg_system_identifier kosong tetapi sekarang tersedia, lengkapi.
                if sys_id_db.is_none() && sys_id_sekarang.is_some() {
                    tx.execute(
                        "UPDATE sync_restore_epoch
                         SET pg_system_identifier = $1, updated_at = now()
                         WHERE one = 1",
                        &[&sys_id_sekarang],
                    )
                    .await
                    .map_err(|e| {
                        ErrorRestoreEpoch::Database(format!(
                            "gagal melengkapi pg_system_identifier di sync_restore_epoch: {e}"
                        ))
                    })?;
                }
                false
            } else {
                tx.execute(
                    "UPDATE sync_restore_epoch
                     SET restore_epoch = $1, pg_system_identifier = $2, updated_at = now()
                     WHERE one = 1",
                    &[&epoch_env, &sys_id_sekarang],
                )
                .await
                .map_err(|e| {
                    ErrorRestoreEpoch::Database(format!(
                        "gagal memperbarui restore_epoch baru di sync_restore_epoch: {e}"
                    ))
                })?;
                true
            }
        }
    };

    tx.commit()
        .await
        .map_err(|e| ErrorRestoreEpoch::Database(format!("gagal commit transaksi: {e}")))?;

    Ok(HasilCekRestoreEpoch {
        epoch_aktif: epoch_env,
        diperbarui,
        pg_system_identifier: sys_id_sekarang,
        peringatan,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menolak_kosong_spasi_dan_format_rusak() {
        assert!(matches!(
            baca_restore_epoch(None),
            Err(ErrorRestoreEpoch::Konfigurasi(_))
        ));
        assert!(matches!(
            baca_restore_epoch(Some("")),
            Err(ErrorRestoreEpoch::Konfigurasi(_))
        ));
        assert!(matches!(
            baca_restore_epoch(Some("   \t\n ")),
            Err(ErrorRestoreEpoch::Konfigurasi(_))
        ));
        assert!(matches!(
            baca_restore_epoch(Some("bukan-uuid-valid")),
            Err(ErrorRestoreEpoch::Konfigurasi(_))
        ));
    }

    #[test]
    fn menolak_uuid_nol() {
        assert!(matches!(
            baca_restore_epoch(Some("00000000-0000-0000-0000-000000000000")),
            Err(ErrorRestoreEpoch::Konfigurasi(_))
        ));
    }

    #[test]
    fn menolak_uuid_valid_yang_bukan_v4() {
        // UUID v1
        assert!(matches!(
            baca_restore_epoch(Some("6ba7b810-9dad-11d1-80b4-00c04fd430c8")),
            Err(ErrorRestoreEpoch::Konfigurasi(_))
        ));
        // UUID v7
        assert!(matches!(
            baca_restore_epoch(Some("01950000-0000-7000-8000-000000000001")),
            Err(ErrorRestoreEpoch::Konfigurasi(_))
        ));
        // UUID v5
        assert!(matches!(
            baca_restore_epoch(Some("886313e1-3b8a-5372-9b90-0c9aee199e5d")),
            Err(ErrorRestoreEpoch::Konfigurasi(_))
        ));
    }

    #[test]
    fn menerima_uuid_v4_valid_dan_memangkas_spasi() {
        let u1 = baca_restore_epoch(Some("550e8400-e29b-41d4-a716-446655440000")).unwrap();
        assert_eq!(u1.get_version(), Some(Version::Random));

        let u2 = baca_restore_epoch(Some("  F47AC10B-58CC-4372-A567-0E02B2C3D479  ")).unwrap();
        assert_eq!(u2.get_version(), Some(Version::Random));
    }
}
