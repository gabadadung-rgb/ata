//! Perhitungan tanggal bisnis (`YYYYMMDD`) murni di `ata-core`.
//!
//! Menggunakan zona waktu tetap **WIB (UTC+7)** untuk seluruh transaksi tahap awal
//! agar tanggal bisnis selalu konsisten di seluruh jalur aplikasi Android tanpa
//! bergantung pada pengaturan zona waktu perangkat.

/// Selisih waktu WIB terhadap UTC dalam detik (`UTC+7`).
pub const OFFSET_WIB_DETIK: i64 = 7 * 3_600;

const MS_PER_DETIK: i64 = 1_000;
const DETIK_PER_HARI: i64 = 86_400;

/// Mengubah `epoch_ms` (milidetik sejak `1970-01-01T00:00:00Z`) menjadi
/// tanggal bisnis `YYYYMMDD` pada zona waktu **WIB (UTC+7)**.
///
/// Menggunakan aritmetika bilangan bulat murni tanpa *float* dan tanpa library
/// tanggal tambahan. Nilai di luar rentang kalender yang aman dipetakan ke
/// batas tanggal valid terdekat tanpa *panic* atau *overflow*.
#[must_use]
pub fn tanggal_bisnis_wib_dari_ms(epoch_ms: i64) -> u32 {
    let detik_utc = epoch_ms.div_euclid(MS_PER_DETIK);
    let detik_wib = detik_utc.saturating_add(OFFSET_WIB_DETIK);
    let hari_sejak_epoch = detik_wib.div_euclid(DETIK_PER_HARI);

    // Algoritma Gregorian sipil dari Howard Hinnant (civil_from_days).
    // Aman terhadap tahun kabisat dan pergantian abad tanpa tabel tanggal.
    let z = hari_sejak_epoch.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let mut tahun = yoe.saturating_add(era.saturating_mul(400));
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let hari = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let bulan = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    if bulan <= 2 {
        tahun = tahun.saturating_add(1);
    }

    if tahun < 1970 {
        return 19_700_101;
    }
    if tahun > 9999 {
        return 99_991_231;
    }

    let y = u32::try_from(tahun).unwrap_or(9999);
    let m = u32::try_from(bulan).unwrap_or(1);
    let d = u32::try_from(hari).unwrap_or(1);
    y * 10_000 + m * 100 + d
}

#[cfg(test)]
mod tests {
    use super::tanggal_bisnis_wib_dari_ms;

    // 1970-01-01 ke YYYY-MM-DD HH:MM:SS UTC dalam milidetik (untuk tes).
    fn utc_ms(tahun: i64, bulan: i64, hari: i64, jam: i64, menit: i64, detik: i64) -> i64 {
        let y = if bulan <= 2 { tahun - 1 } else { tahun };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = if bulan > 2 { bulan - 3 } else { bulan + 9 };
        let doy = (153 * mp + 2) / 5 + hari - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        (days * 86_400 + jam * 3_600 + menit * 60 + detik) * 1_000
    }

    #[test]
    fn batas_pergantian_hari_wib() {
        // 2026-12-30 16:59:59 UTC == 2026-12-30 23:59:59 WIB
        assert_eq!(
            tanggal_bisnis_wib_dari_ms(utc_ms(2026, 12, 30, 16, 59, 59)),
            20_261_230
        );
        // 2026-12-30 17:00:00 UTC == 2026-12-31 00:00:00 WIB
        assert_eq!(
            tanggal_bisnis_wib_dari_ms(utc_ms(2026, 12, 30, 17, 0, 0)),
            20_261_231
        );
        // 2026-12-30 23:59:59 UTC == 2026-12-31 06:59:59 WIB
        assert_eq!(
            tanggal_bisnis_wib_dari_ms(utc_ms(2026, 12, 30, 23, 59, 59)),
            20_261_231
        );
        // 2026-12-31 00:00:00 UTC == 2026-12-31 07:00:00 WIB
        assert_eq!(
            tanggal_bisnis_wib_dari_ms(utc_ms(2026, 12, 31, 0, 0, 0)),
            20_261_231
        );
    }

    #[test]
    fn pergantian_tahun_dan_kabisat() {
        // 2026-12-31 17:00:00 UTC == 2027-01-01 00:00:00 WIB
        assert_eq!(
            tanggal_bisnis_wib_dari_ms(utc_ms(2026, 12, 31, 17, 0, 0)),
            20_270_101
        );
        // Kabisat 2024: 28 Feb 17:00 UTC == 29 Feb 00:00 WIB
        assert_eq!(
            tanggal_bisnis_wib_dari_ms(utc_ms(2024, 2, 28, 17, 0, 0)),
            20_240_229
        );
        assert_eq!(
            tanggal_bisnis_wib_dari_ms(utc_ms(2024, 2, 29, 17, 0, 0)),
            20_240_301
        );
        // Non-kabisat 2025: 28 Feb 17:00 UTC == 1 Mar 00:00 WIB
        assert_eq!(
            tanggal_bisnis_wib_dari_ms(utc_ms(2025, 2, 28, 17, 0, 0)),
            20_250_301
        );
    }

    #[test]
    fn nilai_ekstrem_aman_tanpa_panic() {
        assert_eq!(tanggal_bisnis_wib_dari_ms(0), 19_700_101);
        assert_eq!(tanggal_bisnis_wib_dari_ms(-1_000), 19_700_101);
        assert_eq!(tanggal_bisnis_wib_dari_ms(i64::MIN), 19_700_101);
        assert_eq!(tanggal_bisnis_wib_dari_ms(i64::MAX), 99_991_231);
    }
}
