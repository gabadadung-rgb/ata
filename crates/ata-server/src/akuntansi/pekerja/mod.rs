//! Pekerja jurnal otomatis `4B.2a` (`ADR-0040`, `RFC-0024`).
//!
//! Membaca `outbox` memakai peran `ata_outbox` dengan *keyset pagination* sehingga
//! event `needs_review` atau yang belum jatuh tempo tidak pernah memenuhi kuota batch
//! dan tidak menghalangi event baru yang sah (termasuk milik tenant lain).
//! Menulis jurnal seimbang memakai peran `ata_app` dengan RLS *fail-closed* (`app.tenant_id`).
//! `sale_cogs` (HPP) sengaja ditunda ke tugas `4B.3`.

mod bantu;
mod pemetaan;

pub use bantu::{backoff_detik, bangun_baris_penjualan, hitung_nilai_stok_awal};

use super::{ErrorAkuntansi, set_tenant_lokal};
use bantu::{RiwayatRetry, catat_riwayat_tx};
use deadpool_postgres::Pool;
use pemetaan::terapkan_event_ke_jurnal_tx;
use serde_json::Value;
use std::time::{Duration, SystemTime};
use tokio::sync::watch;
use tokio_postgres::Client;
use uuid::Uuid;

/// Versi aturan jurnal `4B.2a`.
pub const RULE_VERSION_4B2A: i32 = 1;

/// Batas maksimum percobaan sebelum kejadian dipindah ke antrean periksa (`needs_review`).
pub const MAKS_PERCOBAAN_RETRY: i32 = 5;

/// Satu baris antrean `outbox` yang dibaca memakai peran `ata_outbox`.
#[derive(Debug, Clone)]
pub struct EventOutbox {
    pub tenant_id: Uuid,
    pub event_id: Uuid,
    pub event_type: String,
    pub payload: Value,
}

/// Ringkasan hasil satu putaran pekerja jurnal `4B.2a`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RingkasanBatchJurnal {
    pub diperiksa: usize,
    pub berhasil: usize,
    pub dilewati: usize,
    pub dijadwalkan_ulang: usize,
    pub perlu_periksa: usize,
}

/// Memproses satu batch `outbox` yang memenuhi syarat (bukan `needs_review` dan sudah jatuh tempo)
/// lintas semua tenant.
pub async fn proses_batch_outbox(
    client_app: &mut Client,
    client_outbox: &mut Client,
    batas: i64,
) -> Result<RingkasanBatchJurnal, ErrorAkuntansi> {
    proses_batch_outbox_opsi(client_app, client_outbox, None, batas).await
}

/// Memproses satu batch `outbox` yang memenuhi syarat khusus untuk satu `tenant_id`.
pub async fn proses_batch_outbox_tenant(
    client_app: &mut Client,
    client_outbox: &mut Client,
    tenant_id: Uuid,
    batas: i64,
) -> Result<RingkasanBatchJurnal, ErrorAkuntansi> {
    proses_batch_outbox_opsi(client_app, client_outbox, Some(tenant_id), batas).await
}

/// Mengambil satu halaman baris `outbox` belum `published_at` dengan *keyset pagination*.
async fn ambil_halaman_outbox(
    client_outbox: &Client,
    filter_tenant: Option<Uuid>,
    kursor: Option<(SystemTime, Uuid)>,
    ukuran_halaman: i64,
) -> Result<Vec<(EventOutbox, SystemTime)>, ErrorAkuntansi> {
    let rows = match (filter_tenant, kursor) {
        (Some(tid), Some((ts, eid))) => {
            client_outbox
                .query(
                    "SELECT tenant_id, event_id, event_type, payload, created_at
                     FROM outbox
                     WHERE tenant_id = $1 AND published_at IS NULL
                       AND (created_at, event_id) > ($2, $3)
                     ORDER BY created_at ASC, event_id ASC
                     LIMIT $4",
                    &[&tid, &ts, &eid, &ukuran_halaman],
                )
                .await?
        }
        (Some(tid), None) => {
            client_outbox
                .query(
                    "SELECT tenant_id, event_id, event_type, payload, created_at
                     FROM outbox
                     WHERE tenant_id = $1 AND published_at IS NULL
                     ORDER BY created_at ASC, event_id ASC
                     LIMIT $2",
                    &[&tid, &ukuran_halaman],
                )
                .await?
        }
        (None, Some((ts, eid))) => {
            client_outbox
                .query(
                    "SELECT tenant_id, event_id, event_type, payload, created_at
                     FROM outbox
                     WHERE published_at IS NULL
                       AND (created_at, event_id) > ($1, $2)
                     ORDER BY created_at ASC, event_id ASC
                     LIMIT $3",
                    &[&ts, &eid, &ukuran_halaman],
                )
                .await?
        }
        (None, None) => {
            client_outbox
                .query(
                    "SELECT tenant_id, event_id, event_type, payload, created_at
                     FROM outbox
                     WHERE published_at IS NULL
                     ORDER BY created_at ASC, event_id ASC
                     LIMIT $1",
                    &[&ukuran_halaman],
                )
                .await?
        }
    };

    Ok(rows
        .into_iter()
        .map(|row| {
            let ev = EventOutbox {
                tenant_id: row.get(0),
                event_id: row.get(1),
                event_type: row.get(2),
                payload: row.get(3),
            };
            let created_at: SystemTime = row.get(4);
            (ev, created_at)
        })
        .collect())
}

async fn proses_batch_outbox_opsi(
    client_app: &mut Client,
    client_outbox: &mut Client,
    filter_tenant: Option<Uuid>,
    batas: i64,
) -> Result<RingkasanBatchJurnal, ErrorAkuntansi> {
    if batas <= 0 {
        return Ok(RingkasanBatchJurnal::default());
    }
    let target = usize::try_from(batas).unwrap_or(0);
    let ukuran_halaman = batas.saturating_mul(2).clamp(16, 200);
    let mut kursor: Option<(SystemTime, Uuid)> = None;
    let mut ringkasan = RingkasanBatchJurnal::default();

    while ringkasan.diperiksa < target {
        let halaman =
            ambil_halaman_outbox(client_outbox, filter_tenant, kursor, ukuran_halaman).await?;
        if halaman.is_empty() {
            break;
        }
        let jumlah_halaman = halaman.len();
        for (event, created_at) in halaman {
            kursor = Some((created_at, event.event_id));
            if ringkasan.diperiksa >= target {
                break;
            }

            // Lewati event yang berstatus `needs_review` atau belum jatuh tempo TANPA mengurangi kuota batch.
            let (tunda_karena_retry, attempts_lama) = {
                let tx_cek = client_app.transaction().await?;
                set_tenant_lokal(&tx_cek, event.tenant_id).await?;
                let q = tx_cek
                    .query_opt(
                        "SELECT state, attempts, (next_retry_at <= now())
                         FROM journal_retry_queue
                         WHERE tenant_id = $1 AND event_id = $2",
                        &[&event.tenant_id, &event.event_id],
                    )
                    .await?;
                tx_cek.commit().await?;
                match q {
                    Some(r) => {
                        let st: String = r.get(0);
                        let att: i32 = r.get(1);
                        let jatuh_tempo: bool = r.get(2);
                        (
                            st == "needs_review" || (st == "pending_retry" && !jatuh_tempo),
                            att,
                        )
                    }
                    None => (false, 0),
                }
            };
            if tunda_karena_retry {
                continue;
            }

            ringkasan.diperiksa += 1;
            let tx_app = client_app.transaction().await?;
            set_tenant_lokal(&tx_app, event.tenant_id).await?;
            match terapkan_event_ke_jurnal_tx(&tx_app, &event).await {
                Ok(dibuat) => {
                    let outcome = if dibuat { "succeeded" } else { "skipped" };
                    catat_riwayat_tx(
                        &tx_app,
                        &RiwayatRetry {
                            tenant_id: event.tenant_id,
                            event_id: event.event_id,
                            event_type: &event.event_type,
                            state_baru: "resolved",
                            outcome,
                            pesan_err: None,
                            delay_detik: 0,
                        },
                    )
                    .await?;
                    tx_app.commit().await?;
                    client_outbox
                        .execute(
                            "UPDATE outbox SET published_at = now()
                             WHERE tenant_id = $1 AND event_id = $2 AND published_at IS NULL",
                            &[&event.tenant_id, &event.event_id],
                        )
                        .await?;
                    if dibuat {
                        ringkasan.berhasil += 1;
                    } else {
                        ringkasan.dilewati += 1;
                    }
                }
                Err(err) => {
                    let pesan = err.to_string();
                    let att_baru = attempts_lama.saturating_add(1);
                    let (state_baru, outcome, delay) = if att_baru >= MAKS_PERCOBAAN_RETRY {
                        ringkasan.perlu_periksa += 1;
                        ("needs_review", "needs_review", 0)
                    } else {
                        ringkasan.dijadwalkan_ulang += 1;
                        ("pending_retry", "retry_scheduled", backoff_detik(att_baru))
                    };
                    tx_app.rollback().await?;
                    let tx_err = client_app.transaction().await?;
                    set_tenant_lokal(&tx_err, event.tenant_id).await?;
                    catat_riwayat_tx(
                        &tx_err,
                        &RiwayatRetry {
                            tenant_id: event.tenant_id,
                            event_id: event.event_id,
                            event_type: &event.event_type,
                            state_baru,
                            outcome,
                            pesan_err: Some(&pesan),
                            delay_detik: delay,
                        },
                    )
                    .await?;
                    tx_err.commit().await?;
                }
            }
        }
        if (jumlah_halaman as i64) < ukuran_halaman {
            break;
        }
    }
    Ok(ringkasan)
}

/// Menjalankan pekerja jurnal otomatis secara berkala di latar belakang proses server.
pub async fn jalankan_pekerja_jurnal(
    pool_app: Pool,
    pool_outbox: Pool,
    interval: Duration,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = tokio::time::sleep(interval) => {
                if let (Ok(mut c_app), Ok(mut c_outbox)) = (pool_app.get().await, pool_outbox.get().await) {
                    if let Err(err) = proses_batch_outbox(&mut c_app, &mut c_outbox, 50).await {
                        eprintln!("ata-server: pekerja jurnal 4B.2a gagal: {err}");
                    }
                } else {
                    eprintln!("ata-server: pekerja jurnal 4B.2a gagal mengambil koneksi pool");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{backoff_detik, bangun_baris_penjualan, hitung_nilai_stok_awal};

    #[test]
    fn hitung_nilai_stok_awal_pakai_pembulatan_setengah_jauh_dari_nol() {
        assert_eq!(
            hitung_nilai_stok_awal("1.500", "3333.0000").ok(),
            Some(5000)
        );
        assert_eq!(
            hitung_nilai_stok_awal("10.000", "5500.5000").ok(),
            Some(55005)
        );
    }

    #[test]
    fn bangun_baris_penjualan_seimbang_dengan_diskon() {
        let baris = bangun_baris_penjualan(15_000, 5_000, 2_000, 1_000)
            .ok()
            .unwrap_or_default();
        let d: i64 = baris.iter().map(|b| b.debit).sum();
        let c: i64 = baris.iter().map(|b| b.credit).sum();
        assert_eq!(d, 23_000);
        assert_eq!(c, 23_000);
    }

    #[test]
    fn backoff_meningkat_bertahap() {
        assert_eq!(backoff_detik(1), 10);
        assert_eq!(backoff_detik(2), 30);
        assert_eq!(backoff_detik(3), 120);
        assert_eq!(backoff_detik(4), 600);
        assert_eq!(backoff_detik(5), 3600);
    }
}
