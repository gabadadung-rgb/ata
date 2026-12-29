//! Pengelolaan periode akuntansi (`accounting_period`).

use super::{ErrorAkuntansi, set_tenant_lokal};
use tokio_postgres::Client;
use uuid::Uuid;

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
