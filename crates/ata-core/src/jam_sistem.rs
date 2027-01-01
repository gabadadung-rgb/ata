//! Sumber jam dan pembuat ID produksi di dalam `ata-core` (ADR-0049).
//!
//! - Jam dinding (`SystemTime`) dipakai untuk `occurred_at_ms`, tanggal bisnis WIB,
//!   dan peringatan jam mundur (`device_state.last_seen_wall_ms`).
//! - Jam monotonik tahan tidur (`CLOCK_BOOTTIME` di Linux/Android via `rustix`)
//!   dipakai untuk aturan keamanan: kunci PIN (`locked_until_boot_ms`), batas diam,
//!   dan TTL tiket izin.
//! - Bila `CLOCK_BOOTTIME` gagal dibaca atau overflow, fungsi mengembalikan `Err`
//!   (*fail-closed*), tidak pernah diam-diam mengembalikan `0`.

use core::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::id_uuid::buat_uuid_v7_baru;
use crate::tanggal::tanggal_bisnis_wib_dari_ms;
use crate::ui::{PembuatId, SumberJam};

/// Kesalahan pembacaan jam sistem di `ata-core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorJam {
    /// Jam dinding sistem berada sebelum Unix epoch atau overflow ke `i64`.
    JamDindingTidakValid,
    /// `CLOCK_BOOTTIME` gagal dibaca, bernilai negatif, atau overflow ke `i64`.
    BootTimeGagal,
}

impl fmt::Display for ErrorJam {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JamDindingTidakValid => f.write_str("jam dinding perangkat tidak valid"),
            Self::BootTimeGagal => {
                f.write_str("jam monotonik perangkat (CLOCK_BOOTTIME) gagal dibaca")
            }
        }
    }
}

impl std::error::Error for ErrorJam {}

/// Membaca waktu dinding UTC saat ini dalam milidetik sejak Unix epoch.
///
/// # Errors
/// Mengembalikan [`ErrorJam::JamDindingTidakValid`] bila waktu sebelum 1970 atau overflow.
pub fn sekarang_wall_ms() -> Result<i64, ErrorJam> {
    let durasi = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ErrorJam::JamDindingTidakValid)?;
    i64::try_from(durasi.as_millis()).map_err(|_| ErrorJam::JamDindingTidakValid)
}

/// Membaca `CLOCK_BOOTTIME` saat ini dalam milidetik (tetap berjalan saat HP tidur).
///
/// Pada Linux/Android memakai `rustix::time::clock_gettime(ClockId::Boottime)` tanpa `unsafe`.
///
/// # Errors
/// Mengembalikan [`ErrorJam::BootTimeGagal`] bila nilai negatif atau overflow ke `i64`.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn sekarang_boot_ms() -> Result<i64, ErrorJam> {
    let ts = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    if ts.tv_sec < 0 || ts.tv_nsec < 0 || ts.tv_nsec >= 1_000_000_000 {
        return Err(ErrorJam::BootTimeGagal);
    }
    let detik_ms = ts
        .tv_sec
        .checked_mul(1_000)
        .ok_or(ErrorJam::BootTimeGagal)?;
    let nsec_ms = ts.tv_nsec / 1_000_000;
    detik_ms.checked_add(nsec_ms).ok_or(ErrorJam::BootTimeGagal)
}

/// Fallback `Instant` hanya untuk platform pengembangan non-Linux/non-Android.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn sekarang_boot_ms() -> Result<i64, ErrorJam> {
    use std::sync::OnceLock;
    use std::time::Instant;
    static AWAL: OnceLock<Instant> = OnceLock::new();
    let awal = AWAL.get_or_init(Instant::now);
    i64::try_from(awal.elapsed().as_millis()).map_err(|_| ErrorJam::BootTimeGagal)
}

/// Implementasi produksi [`SumberJam`] di dalam `ata-core`.
#[derive(Debug, Default, Clone, Copy)]
pub struct JamSistem;

impl SumberJam for JamSistem {
    fn sekarang_ms(&self) -> Result<i64, ErrorJam> {
        sekarang_wall_ms()
    }

    fn tanggal_bisnis(&self) -> Result<u32, ErrorJam> {
        let ms = self.sekarang_ms()?;
        Ok(tanggal_bisnis_wib_dari_ms(ms))
    }

    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        sekarang_boot_ms()
    }
}

/// Implementasi produksi [`PembuatId`] (UUIDv7 RFC 9562) di dalam `ata-core`.
#[derive(Debug, Default, Clone, Copy)]
pub struct PembuatIdSistem;

impl PembuatId for PembuatIdSistem {
    fn id_baru(&self) -> Result<[u8; 16], crate::id_uuid::ErrorUuid> {
        let ms = sekarang_wall_ms().map_err(|_| crate::id_uuid::ErrorUuid::JamTidakValid)?;
        buat_uuid_v7_baru(ms)
    }
}
