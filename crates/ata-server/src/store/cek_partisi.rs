use super::{ErrorStore, StorePg};
use crate::partisi::{SQL_LOCK_TIMEOUT, apakah_lock_timeout};
use deadpool_postgres::Transaction;
use uuid::Uuid;

/// Batas bawah `business_date` selaras dengan `ata_ensure_business_date_partition`.
pub(super) const BATAS_BAWAH_BUSINESS_DATE: &str = "2020-01-01";

/// Mencocokkan nama constraint pada tabel induk (`<tabel>_<suffix>`) maupun
/// partisi anak bulanan (`<tabel>_YYYY_MM_<suffix>`).
pub(super) fn cocok_constraint_partisi_bulanan(nama: &str, tabel: &str, suffix: &str) -> bool {
    let Some(sisa) = nama.strip_prefix(tabel).and_then(|s| s.strip_prefix('_')) else {
        return false;
    };
    if sisa == suffix {
        return true;
    }
    let Some(tanpa_suffix) = sisa.strip_suffix(suffix).and_then(|s| s.strip_suffix('_')) else {
        return false;
    };
    let b = tanpa_suffix.as_bytes();
    if b.len() != 7 || b[4] != b'_' {
        return false;
    }
    let tahun_ok = b[0..4].iter().all(u8::is_ascii_digit);
    let bulan_ok = b[5].is_ascii_digit() && b[6].is_ascii_digit();
    if !tahun_ok || !bulan_ok {
        return false;
    }
    let bulan = (b[5] - b'0') * 10 + (b[6] - b'0');
    (1..=12).contains(&bulan)
}

/// Memeriksa validitas tanggal kalender Gregorian `YYYYMMDD` (termasuk tahun kabisat).
pub(super) fn tanggal_kalender_valid(tanggal: u32) -> bool {
    let tahun = tanggal / 10_000;
    let bulan = (tanggal / 100) % 100;
    let hari = tanggal % 100;
    if tahun < 2000 || !(1..=12).contains(&bulan) || hari == 0 {
        return false;
    }
    let kabisat =
        (tahun.is_multiple_of(4) && !tahun.is_multiple_of(100)) || tahun.is_multiple_of(400);
    let maks_hari = match bulan {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if kabisat => 29,
        2 => 28,
        _ => return false,
    };
    hari <= maks_hari
}

/// Membandingkan tanggal ISO `YYYY-MM-DD` terhadap `[2020-01-01 .. batas_atas_utc]`.
pub(super) fn dalam_batas_business_date(tgl_iso: &str, batas_atas_utc: &str) -> bool {
    tgl_iso >= BATAS_BAWAH_BUSINESS_DATE && tgl_iso <= batas_atas_utc
}

impl StorePg {
    /// Memastikan 6 partisi bulanan untuk `tanggal_iso` (`YYYY-MM-DD`) tersedia
    /// di dalam **transaksi pendek terpisah** dengan `SET LOCAL lock_timeout = '5s'`.
    ///
    /// Bila terjadi `lock_timeout` (`SQLSTATE 55P03`), mengembalikan `ErrorStore::Sementara`
    /// agar klien mengirim ulang nanti — tidak dikarantina dan tidak memajukan `last_seq`.
    pub(super) async fn pastikan_partisi_bulan_terpisah(
        &self,
        tenant_id: Uuid,
        tanggal_iso: &str,
    ) -> Result<(), ErrorStore> {
        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal mengambil koneksi pool: {e}")))?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal membuka transaksi partisi: {e}")))?;

        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorStore::Database(format!("gagal mengatur app.tenant_id: {e}")))?;
        tx.batch_execute(SQL_LOCK_TIMEOUT)
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal mengatur lock_timeout: {e}")))?;

        if let Err(err) = tx
            .execute(
                "SELECT ata_ensure_business_date_partition($1::text::date)",
                &[&tanggal_iso],
            )
            .await
        {
            if apakah_lock_timeout(&err) {
                return Err(ErrorStore::Sementara(
                    "pembuatan partisi sedang menunggu kunci tabel (lock_timeout); silakan kirim ulang".to_owned(),
                ));
            }
            return Err(ErrorStore::Database(format!(
                "gagal membuat partisi bulan untuk business_date '{tanggal_iso}': {err}"
            )));
        }

        tx.commit()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal commit transaksi partisi: {e}")))?;
        Ok(())
    }
}

/// Memeriksa secara ringan (tanpa kunci berat) apakah 6 partisi bulanan buku besar
/// untuk `tanggal_iso` (`YYYY-MM-DD`) sudah terpasang pada tabel induknya.
pub(super) async fn partisi_bulanan_lengkap(
    tx: &Transaction<'_>,
    tanggal_iso: &str,
) -> Result<bool, String> {
    let suffix = if tanggal_iso.len() >= 7 {
        format!("{}_{}", &tanggal_iso[0..4], &tanggal_iso[5..7])
    } else {
        return Err(format!("format tanggal ISO tidak valid: {tanggal_iso}"));
    };
    let nama_partisi = [
        format!("sale_{suffix}"),
        format!("sale_line_{suffix}"),
        format!("payment_{suffix}"),
        format!("payment_event_{suffix}"),
        format!("stock_movement_{suffix}"),
        format!("chain_checkpoint_{suffix}"),
    ];
    let refs: Vec<&str> = nama_partisi.iter().map(String::as_str).collect();

    let row = tx
        .query_one(
            "SELECT count(*)::bigint AS jumlah \
             FROM pg_inherits i \
             JOIN pg_class c ON c.oid = i.inhrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' \
               AND c.relname = ANY($1)",
            &[&refs],
        )
        .await
        .map_err(|e| format!("gagal memeriksa keberadaan partisi bulanan: {e}"))?;
    let jumlah: i64 = row
        .try_get("jumlah")
        .map_err(|e| format!("kolom jumlah partisi tidak terbaca: {e}"))?;
    Ok(jumlah == 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validasi_tanggal_kalender_gregorian() {
        assert!(tanggal_kalender_valid(20240229));
        assert!(!tanggal_kalender_valid(20260229));
        assert!(!tanggal_kalender_valid(20260230));
        assert!(tanggal_kalender_valid(20261231));
        assert!(!tanggal_kalender_valid(20260431));
    }

    #[test]
    fn cocok_constraint_partisi_bulanan_ketat() {
        assert!(cocok_constraint_partisi_bulanan(
            "sale_pkey",
            "sale",
            "pkey"
        ));
        assert!(cocok_constraint_partisi_bulanan(
            "sale_2026_12_pkey",
            "sale",
            "pkey"
        ));
        assert!(!cocok_constraint_partisi_bulanan(
            "sale_2026_13_pkey",
            "sale",
            "pkey"
        ));
        assert!(!cocok_constraint_partisi_bulanan(
            "sale_line_2026_12_pkey",
            "sale",
            "pkey"
        ));
    }

    #[test]
    fn transaksi_dini_hari_wib_diterima_batas_utc() {
        // Pada server (perintah.rs:108), batas_atas_utc adalah (now() AT TIME ZONE 'UTC')::date + 31.
        // Saat 00:00-07:00 WIB, tanggal bisnis WIB = tanggal UTC + 1 hari.
        // Kasus 1: 2026-12-30 17:00-23:59 UTC == 2026-12-31 00:00-06:59 WIB.
        // batas_atas_utc = 2026-12-30 + 31 hari = 2027-01-30.
        assert!(tanggal_kalender_valid(20_261_231));
        assert!(dalam_batas_business_date("2026-12-31", "2027-01-30"));

        // Kasus 2: pergantian tahun 2026-12-31 17:00-23:59 UTC == 2027-01-01 00:00-06:59 WIB.
        // batas_atas_utc = 2026-12-31 + 31 hari = 2027-01-31.
        assert!(tanggal_kalender_valid(20_270_101));
        assert!(dalam_batas_business_date("2027-01-01", "2027-01-31"));
    }
}
