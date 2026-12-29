//! Pengelolaan periode akuntansi (`accounting_period`).

use super::{ErrorAkuntansi, set_tenant_lokal};
use tokio_postgres::{Client, Transaction};
use uuid::Uuid;

/// Batas maksimum jumlah bulan yang boleh dibuat sekaligus dalam satu perintah.
pub const MAKS_JUMLAH_BULAN: u32 = 24;

/// Memeriksa apakah suatu tahun Gregorian adalah tahun kabisat.
fn adalah_kabisat(tahun: i32) -> bool {
    (tahun % 4 == 0 && tahun % 100 != 0) || (tahun % 400 == 0)
}

/// Menghitung jumlah hari dalam satu bulan kalender.
fn jumlah_hari_bulan(tahun: i32, bulan: u32) -> Result<u32, ErrorAkuntansi> {
    match bulan {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Ok(31),
        4 | 6 | 9 | 11 => Ok(30),
        2 => Ok(if adalah_kabisat(tahun) { 29 } else { 28 }),
        _ => Err(ErrorAkuntansi::InputTidakValid(format!(
            "bulan harus 1..=12, diterima: {bulan}"
        ))),
    }
}

/// Mengembalikan `(start_date, end_date)` berformat ISO `YYYY-MM-DD` untuk satu bulan kalender.
pub fn rentang_bulan(tahun: i32, bulan: u32) -> Result<(String, String), ErrorAkuntansi> {
    if !(2000..=2100).contains(&tahun) {
        return Err(ErrorAkuntansi::InputTidakValid(format!(
            "tahun harus di rentang 2000..=2100, diterima: {tahun}"
        )));
    }
    let hari_akhir = jumlah_hari_bulan(tahun, bulan)?;
    Ok((
        format!("{tahun:04}-{bulan:02}-01"),
        format!("{tahun:04}-{bulan:02}-{hari_akhir:02}"),
    ))
}

/// Menambah `offset` bulan ke pasangan `(tahun, bulan)`.
pub fn tambah_bulan(tahun: i32, bulan: u32, offset: u32) -> Result<(i32, u32), ErrorAkuntansi> {
    if !(1..=12).contains(&bulan) {
        return Err(ErrorAkuntansi::InputTidakValid(format!(
            "bulan harus 1..=12, diterima: {bulan}"
        )));
    }
    let total = u32::try_from(tahun)
        .map_err(|_| ErrorAkuntansi::InputTidakValid(format!("tahun tidak valid: {tahun}")))?
        .saturating_mul(12)
        .saturating_add(bulan - 1)
        .saturating_add(offset);
    let tahun_baru = i32::try_from(total / 12)
        .map_err(|_| ErrorAkuntansi::InputTidakValid("tahun hasil melampaui batas".to_owned()))?;
    let bulan_baru = (total % 12) + 1;
    Ok((tahun_baru, bulan_baru))
}

/// Membuat periode bulanan terbuka secara idempoten (`ON CONFLICT (tenant_id, start_date) DO NOTHING`).
///
/// Periode yang sudah ada (termasuk yang sudah ditutup) tidak diubah dan tidak dibuka kembali.
pub async fn pastikan_periode_bulanan_tx(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    tahun_awal: i32,
    bulan_awal: u32,
    jumlah_bulan: u32,
) -> Result<u64, ErrorAkuntansi> {
    if jumlah_bulan == 0 || jumlah_bulan > MAKS_JUMLAH_BULAN {
        return Err(ErrorAkuntansi::InputTidakValid(format!(
            "jumlah_bulan harus 1..={MAKS_JUMLAH_BULAN}, diterima: {jumlah_bulan}"
        )));
    }

    let mut ditambah = 0u64;
    for offset in 0..jumlah_bulan {
        let (tahun, bulan) = tambah_bulan(tahun_awal, bulan_awal, offset)?;
        let (start_date, end_date) = rentang_bulan(tahun, bulan)?;
        let hasil = tx
            .execute(
                "INSERT INTO accounting_period (tenant_id, start_date, end_date, closed_at)
                 VALUES ($1, $2::text::date, $3::text::date, NULL)
                 ON CONFLICT (tenant_id, start_date) DO NOTHING",
                &[&tenant_id, &start_date, &end_date],
            )
            .await?;
        ditambah = ditambah.saturating_add(hasil);
    }

    Ok(ditambah)
}

/// Mengambil bulan berjalan menurut zona waktu PostgreSQL lalu membuat `jumlah_bulan` periode.
pub async fn pastikan_periode_bulanan_dari_tz_tx(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    timezone: &str,
    jumlah_bulan: u32,
) -> Result<u64, ErrorAkuntansi> {
    let tz = timezone.trim();
    if tz.is_empty() {
        return Err(ErrorAkuntansi::InputTidakValid(
            "timezone wajib diisi untuk menentukan bulan berjalan".to_owned(),
        ));
    }
    let row = tx
        .query_one(
            "SELECT
               EXTRACT(YEAR FROM date_trunc('month', now() AT TIME ZONE $1))::int,
               EXTRACT(MONTH FROM date_trunc('month', now() AT TIME ZONE $1))::int",
            &[&tz],
        )
        .await?;
    let tahun: i32 = row.get(0);
    let bulan_i32: i32 = row.get(1);
    let bulan = u32::try_from(bulan_i32)
        .map_err(|_| ErrorAkuntansi::InputTidakValid("bulan dari server tidak valid".to_owned()))?;
    pastikan_periode_bulanan_tx(tx, tenant_id, tahun, bulan, jumlah_bulan).await
}

/// Membuka periode akuntansi baru untuk satu tenant.
///
/// Format tanggal memakai ISO `YYYY-MM-DD` agar tidak memerlukan library tanggal tambahan.
/// PostgreSQL menolak periode tumpang tindih lewat `EXCLUDE USING gist`.
pub async fn buat_periode_terbuka(
    client: &mut Client,
    tenant_id: Uuid,
    start_date: &str,
    end_date: &str,
) -> Result<(), ErrorAkuntansi> {
    let start = start_date.trim();
    let end = end_date.trim();
    if start.is_empty() || end.is_empty() {
        return Err(ErrorAkuntansi::InputTidakValid(
            "tanggal mulai dan akhir periode wajib diisi".to_owned(),
        ));
    }

    let tx = client.transaction().await?;
    set_tenant_lokal(&tx, tenant_id).await?;
    tx.execute(
        "INSERT INTO accounting_period (tenant_id, start_date, end_date, closed_at)
         VALUES ($1, $2::text::date, $3::text::date, NULL)",
        &[&tenant_id, &start, &end],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Menutup periode akuntansi yang dimulai pada `start_date`.
///
/// Periode yang sudah ditutup tidak dapat menerima jurnal baru.
pub async fn tutup_periode(
    client: &mut Client,
    tenant_id: Uuid,
    start_date: &str,
) -> Result<(), ErrorAkuntansi> {
    let start = start_date.trim();
    if start.is_empty() {
        return Err(ErrorAkuntansi::InputTidakValid(
            "tanggal mulai periode wajib diisi".to_owned(),
        ));
    }

    let tx = client.transaction().await?;
    set_tenant_lokal(&tx, tenant_id).await?;
    let diubah = tx
        .execute(
            "UPDATE accounting_period
                SET closed_at = now()
              WHERE tenant_id = $1
                AND start_date = $2::text::date
                AND closed_at IS NULL",
            &[&tenant_id, &start],
        )
        .await?;
    if diubah == 0 {
        return Err(ErrorAkuntansi::InputTidakValid(
            "periode tidak ditemukan atau sudah ditutup".to_owned(),
        ));
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{rentang_bulan, tambah_bulan};

    #[test]
    fn rentang_bulan_menangani_31_30_28_dan_kabisat() {
        assert_eq!(
            rentang_bulan(2026, 12).ok(),
            Some(("2026-12-01".to_owned(), "2026-12-31".to_owned()))
        );
        assert_eq!(
            rentang_bulan(2026, 4).ok(),
            Some(("2026-04-01".to_owned(), "2026-04-30".to_owned()))
        );
        assert_eq!(
            rentang_bulan(2026, 2).ok(),
            Some(("2026-02-01".to_owned(), "2026-02-28".to_owned()))
        );
        assert_eq!(
            rentang_bulan(2028, 2).ok(),
            Some(("2028-02-01".to_owned(), "2028-02-29".to_owned()))
        );
        assert!(rentang_bulan(2026, 13).is_err());
        assert_eq!(tambah_bulan(2026, 12, 1).ok(), Some((2027, 1)));
    }
}
