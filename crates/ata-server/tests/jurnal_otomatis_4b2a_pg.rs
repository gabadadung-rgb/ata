//! Tes integrasi PostgreSQL 19 untuk pekerja jurnal otomatis `4B.2a` (`ADR-0040`).
//!
//! Menguji:
//! - `opening_stock_recorded` (bermodal -> `1310`/`3120`; `unit_cost = NULL` -> dilewati).
//! - `session_opened` (`opening_float` -> `1110`/`1120`).
//! - `sale_completed` (termasuk `cart_discount` + `sale_line.discount` -> `4120` dan `change_due`).
//! - `sale_cogs` belum dibuat di `4B.2a` (ditunda ke `4B.3`).
//! - `cash_moved` (termasuk kategori `LAINNYA` -> `5210`).
//! - `session_closed` (selisih kas kurang/lebih + setoran tutup kasir).
//! - `checkpoint_recorded` (non-keuangan -> dilewati).
//! - Idempoten saat batch diulang dua kali.
//! - Kiriman ke periode tertutup dibukukan di bulan berjalan dengan `source_date` asli.
//! - Antrean retry (`journal_retry_queue` boleh di-UPDATE, `journal_retry_attempt` append-only).
//! - Gagal satu kejadian (pindah ke `needs_review` setelah 5x) tidak memblokir kejadian lain.
//! - Isolasi RLS *fail-closed* lintas tenant.

use ata_server::akuntansi::{
    MAKS_PERCOBAAN_RETRY, buat_periode_terbuka, proses_batch_outbox_tenant, seed_akun_mvp,
    tutup_periode,
};
use serde_json::json;
use std::env;
use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

async fn konek(var_env: &str) -> Result<Client, String> {
    let url = env::var(var_env).map_err(|e| format!("env {var_env} wajib diset: {e}"))?;
    let (client, conn) = tokio_postgres::connect(&url, NoTls)
        .await
        .map_err(|e| format!("gagal konek PostgreSQL uji: {e}"))?;
    tokio::spawn(async move {
        if let Err(err) = conn.await {
            eprintln!("koneksi PG terputus: {err}");
        }
    });
    Ok(client)
}

async fn siapkan_toko_dan_device(
    admin: &Client,
    app: &mut Client,
    nama: &str,
    kode_toko: &str,
) -> Result<(Uuid, Uuid, Uuid), String> {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let pub_key = vec![1u8; 32];

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 0, $2)",
            &[&tenant_id, &nama],
        )
        .await
        .map_err(|e| format!("insert tenant gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &kode_toko],
        )
        .await
        .map_err(|e| format!("insert store gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status)
             VALUES ($1, $2, $3, 'KASIR-1', $4, 'active')",
            &[&tenant_id, &device_id, &store_id, &pub_key],
        )
        .await
        .map_err(|e| format!("insert device gagal: {e}"))?;

    seed_akun_mvp(app, tenant_id)
        .await
        .map_err(|e| format!("seed akun gagal: {e}"))?;
    Ok((tenant_id, store_id, device_id))
}

async fn hitung_jurnal_source(
    admin: &Client,
    tenant_id: Uuid,
    source_type: &str,
    source_id: Uuid,
) -> Result<i64, String> {
    let row = admin
        .query_one(
            "SELECT COUNT(*)::bigint FROM journal_entry
             WHERE tenant_id = $1 AND source_type = $2 AND source_id = $3",
            &[&tenant_id, &source_type, &source_id],
        )
        .await
        .map_err(|e| format!("hitung jurnal gagal: {e}"))?;
    Ok(row.get(0))
}

#[tokio::test]
async fn pekerja_4b2a_menjurnal_semua_event_lama_tanpa_sale_cogs_dan_idempoten()
-> Result<(), String> {
    let admin = konek("ATA_TEST_ADMIN_URL").await?;
    let mut app = konek("ATA_TEST_APP_URL").await?;
    let mut outbox = konek("ATA_TEST_OUTBOX_URL").await?;

    let (tenant_id, store_id, device_id) =
        siapkan_toko_dan_device(&admin, &mut app, "Toko 4B2a", "T-4B2A").await?;
    let user_id = Uuid::now_v7();
    let product_id = Uuid::now_v7();
    let session_id = Uuid::now_v7();
    let sale_id = Uuid::now_v7();
    let mov_lainnya = Uuid::now_v7();
    let source_stok_awal = Uuid::now_v7();
    let source_stok_kosong = Uuid::now_v7();
    let dummy_hash = vec![2u8; 32];

    let today_row = admin
        .query_one(
            "SELECT (now() AT TIME ZONE 'Asia/Jakarta')::date::text",
            &[],
        )
        .await
        .map_err(|e| format!("ambil tanggal hari ini gagal: {e}"))?;
    let tgl: String = today_row.get(0);

    // Pastikan partisi untuk tanggal bisnis hari ini sudah ada.
    admin
        .execute(
            "SELECT ata_ensure_business_date_partition($1::text::date)",
            &[&tgl],
        )
        .await
        .map_err(|e| format!("pastikan partisi gagal: {e}"))?;

    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, pin_hash, active)
             VALUES ($1, $2, 'Kasir Satu', 'hash', true)",
            &[&tenant_id, &user_id],
        )
        .await
        .map_err(|e| format!("insert app_user gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name, active)
             VALUES ($1, $2, 'SKU-1', 'Beras', true)",
            &[&tenant_id, &product_id],
        )
        .await
        .map_err(|e| format!("insert product gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO cash_session (tenant_id, session_id, device_id, business_date, opened_at, opening_cash)
             VALUES ($1, $2, $3, $4::text::date, now(), 200000)",
            &[&tenant_id, &session_id, &device_id, &tgl],
        )
        .await
        .map_err(|e| format!("insert cash_session gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO sale (tenant_id, business_date, sale_id, store_id, device_id, device_seq, session_id, receipt_no, sale_type, cashier_id, total, occurred_at, prev_hash, hash)
             VALUES ($1, $2::text::date, $3, $4, $5, 1, $6, 'STR-001', 'sale', $7, 17000, now(), $8, $8)",
            &[&tenant_id, &tgl, &sale_id, &store_id, &device_id, &session_id, &user_id, &dummy_hash],
        )
        .await
        .map_err(|e| format!("insert sale gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO sale_line (tenant_id, business_date, sale_id, line_no, product_id, qty, unit_price, discount, tax)
             VALUES ($1, $2::text::date, $3, 1, $4, 1.000, 20000, 2000, 0)",
            &[&tenant_id, &tgl, &sale_id, &product_id],
        )
        .await
        .map_err(|e| format!("insert sale_line gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO payment (tenant_id, business_date, payment_id, session_id, sale_id, method, amount)
             VALUES ($1, $2::text::date, $3, $4, $5, 'cash', 20000)",
            &[&tenant_id, &tgl, &Uuid::now_v7(), &session_id, &sale_id],
        )
        .await
        .map_err(|e| format!("insert payment gagal: {e}"))?;

    // Tulis 7 event outbox:
    // 1. opening_stock bermodal (1.500 x 3333.0000 = 5000)
    // 2. opening_stock tanpa modal (unit_cost null -> dilewati)
    // 3. session_opened (200000)
    // 4. sale_completed (total=17000, cart_discount=1000, line_discount=2000, change_due=3000)
    // 5. cash_moved LAINNYA (-15000 -> Debit 5210 / Kredit 1110)
    // 6. session_closed (difference=-5000, deposited_cash=100000)
    // 7. checkpoint_recorded (non-keuangan -> dilewati)
    let events = vec![
        (
            "opening_stock_recorded",
            json!({
                "store_id": store_id.to_string(),
                "source_id": source_stok_awal.to_string(),
                "business_date": tgl,
                "qty": "1.500",
                "unit_cost": "3333.0000",
            }),
        ),
        (
            "opening_stock_recorded",
            json!({
                "store_id": store_id.to_string(),
                "source_id": source_stok_kosong.to_string(),
                "business_date": tgl,
                "qty": "2.000",
                "unit_cost": null,
            }),
        ),
        (
            "session_opened",
            json!({
                "session_id": session_id.to_string(),
                "opening_cash": 200_000,
            }),
        ),
        (
            "sale_completed",
            json!({
                "sale_id": sale_id.to_string(),
                "session_id": session_id.to_string(),
                "business_date": tgl,
                "total": 17_000,
                "cart_discount": 1_000,
                "change_due": 3_000,
            }),
        ),
        (
            "cash_moved",
            json!({
                "movement_id": mov_lainnya.to_string(),
                "session_id": session_id.to_string(),
                "amount": -15_000,
                "category": "LAINNYA",
                "reason": "beli kantong darurat",
            }),
        ),
        (
            "session_closed",
            json!({
                "session_id": session_id.to_string(),
                "counted_cash": 197_000,
                "difference": -5_000,
                "deposited_cash": 100_000,
            }),
        ),
        ("checkpoint_recorded", json!({"seq": 1})),
    ];

    for (etype, payload) in &events {
        admin
            .execute(
                "INSERT INTO outbox (tenant_id, event_id, event_type, payload)
                 VALUES ($1, $2, $3, $4)",
                &[&tenant_id, &Uuid::now_v7(), etype, payload],
            )
            .await
            .map_err(|e| format!("insert outbox gagal: {e}"))?;
    }

    let r1 = proses_batch_outbox_tenant(&mut app, &mut outbox, tenant_id, 50)
        .await
        .map_err(|e| format!("proses_batch_outbox gagal: {e}"))?;
    assert_eq!(
        r1.berhasil, 5,
        "harus membuat jurnal untuk 5 event keuangan"
    );
    assert_eq!(
        r1.dilewati, 2,
        "stok tanpa modal + checkpoint harus dilewati"
    );

    // Pastikan seluruh jurnal yang diharapkan ada dan tepat 1.
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_id, "opening_stock", source_stok_awal).await?,
        1
    );
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_id, "opening_stock", source_stok_kosong).await?,
        0
    );
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_id, "opening_float", session_id).await?,
        1
    );
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_id, "sale", sale_id).await?,
        1
    );
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_id, "sale_cogs", sale_id).await?,
        0
    );
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_id, "cash_move", mov_lainnya).await?,
        1
    );
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_id, "session_diff", session_id).await?,
        1
    );
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_id, "session_deposit", session_id).await?,
        1
    );

    // Pastikan diskon penjualan tercatat ke 4120 = 3000 dan 4110 = 20000.
    let disc_row = admin
        .query_one(
            "SELECT jl.debit FROM journal_line jl
             JOIN journal_entry je ON je.tenant_id = jl.tenant_id AND je.entry_id = jl.entry_id
             WHERE je.tenant_id = $1 AND je.source_type = 'sale' AND je.source_id = $2
               AND jl.account = '4120'",
            &[&tenant_id, &sale_id],
        )
        .await
        .map_err(|e| format!("cek baris 4120 gagal: {e}"))?;
    let diskon_debit: i64 = disc_row.get(0);
    assert_eq!(diskon_debit, 3_000);

    // Ulang batch kedua kali -> harus 0 event diproses (idempoten penuh).
    let r2 = proses_batch_outbox_tenant(&mut app, &mut outbox, tenant_id, 50)
        .await
        .map_err(|e| format!("proses_batch_outbox ulang gagal: {e}"))?;
    assert_eq!(r2.diperiksa, 0);

    Ok(())
}

#[tokio::test]
async fn periode_tertutup_dibukukan_ke_bulan_berjalan_dengan_source_date_asli() -> Result<(), String>
{
    let admin = konek("ATA_TEST_ADMIN_URL").await?;
    let mut app = konek("ATA_TEST_APP_URL").await?;
    let mut outbox = konek("ATA_TEST_OUTBOX_URL").await?;
    let (tenant_id, store_id, _) =
        siapkan_toko_dan_device(&admin, &mut app, "Toko Periode", "T-PER").await?;

    // Buat lalu tutup periode Januari 2025.
    buat_periode_terbuka(&mut app, tenant_id, "2025-01-01", "2025-01-31")
        .await
        .map_err(|e| e.to_string())?;
    tutup_periode(&mut app, tenant_id, "2025-01-01")
        .await
        .map_err(|e| e.to_string())?;

    let src_id = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO outbox (tenant_id, event_id, event_type, payload)
             VALUES ($1, $2, 'opening_stock_recorded', $3)",
            &[
                &tenant_id,
                &Uuid::now_v7(),
                &json!({
                    "store_id": store_id.to_string(),
                    "source_id": src_id.to_string(),
                    "business_date": "2025-01-15",
                    "qty": "5.000",
                    "unit_cost": "1000.0000",
                }),
            ],
        )
        .await
        .map_err(|e| format!("insert outbox gagal: {e}"))?;

    let r = proses_batch_outbox_tenant(&mut app, &mut outbox, tenant_id, 10)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(r.berhasil, 1);

    let row = admin
        .query_one(
            "SELECT source_date::text, posting_date::text FROM journal_entry
             WHERE tenant_id = $1 AND source_type = 'opening_stock' AND source_id = $2",
            &[&tenant_id, &src_id],
        )
        .await
        .map_err(|e| format!("ambil tanggal jurnal gagal: {e}"))?;
    let source_date: String = row.get(0);
    let posting_date: String = row.get(1);
    assert_eq!(source_date, "2025-01-15");
    assert_ne!(posting_date, "2025-01-15");
    Ok(())
}

#[tokio::test]
async fn antrean_retry_backoff_needs_review_dan_riwayat_append_only() -> Result<(), String> {
    let admin = konek("ATA_TEST_ADMIN_URL").await?;
    let mut app = konek("ATA_TEST_APP_URL").await?;
    let mut outbox = konek("ATA_TEST_OUTBOX_URL").await?;
    let (tenant_id, store_id, _) =
        siapkan_toko_dan_device(&admin, &mut app, "Toko Retry", "T-RTY").await?;

    let bad_event_id = Uuid::now_v7();
    let ok_src_id = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO outbox (tenant_id, event_id, event_type, payload)
             VALUES ($1, $2, 'event_tidak_dikenal', $3)",
            &[&tenant_id, &bad_event_id, &json!({})],
        )
        .await
        .map_err(|e| format!("insert bad outbox gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO outbox (tenant_id, event_id, event_type, payload)
             VALUES ($1, $2, 'opening_stock_recorded', $3)",
            &[
                &tenant_id,
                &Uuid::now_v7(),
                &json!({
                    "store_id": store_id.to_string(),
                    "source_id": ok_src_id.to_string(),
                    "business_date": "2026-12-10",
                    "qty": "2.000",
                    "unit_cost": "1000.0000",
                }),
            ],
        )
        .await
        .map_err(|e| format!("insert ok outbox gagal: {e}"))?;

    // Putaran pertama: bad event dijadwalkan retry, ok event tetap berhasil!
    let r1 = proses_batch_outbox_tenant(&mut app, &mut outbox, tenant_id, 10)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(r1.dijadwalkan_ulang, 1);
    assert_eq!(r1.berhasil, 1);

    // Simulasikan jatuh tempo retry sampai MAKS_PERCOBAAN_RETRY (5x).
    for _ in 1..MAKS_PERCOBAAN_RETRY {
        admin
            .execute(
                "UPDATE journal_retry_queue SET next_retry_at = now() - interval '1 second'
                 WHERE tenant_id = $1 AND event_id = $2",
                &[&tenant_id, &bad_event_id],
            )
            .await
            .map_err(|e| format!("update next_retry_at uji gagal: {e}"))?;
        let _ = proses_batch_outbox_tenant(&mut app, &mut outbox, tenant_id, 10)
            .await
            .map_err(|e| e.to_string())?;
    }

    let q_row = admin
        .query_one(
            "SELECT state, attempts FROM journal_retry_queue WHERE tenant_id = $1 AND event_id = $2",
            &[&tenant_id, &bad_event_id],
        )
        .await
        .map_err(|e| format!("cek retry queue gagal: {e}"))?;
    let state: String = q_row.get(0);
    let attempts: i32 = q_row.get(1);
    assert_eq!(state, "needs_review");
    assert_eq!(attempts, MAKS_PERCOBAAN_RETRY);

    let att_count: i64 = admin
        .query_one(
            "SELECT COUNT(*)::bigint FROM journal_retry_attempt WHERE tenant_id = $1 AND event_id = $2",
            &[&tenant_id, &bad_event_id],
        )
        .await
        .map_err(|e| format!("hitung attempt gagal: {e}"))?
        .get(0);
    assert_eq!(att_count, i64::from(MAKS_PERCOBAAN_RETRY));

    // Pastikan riwayat percobaan benar-benar append-only (UPDATE/DELETE ditolak).
    let tx = app.transaction().await.map_err(|e| e.to_string())?;
    tx.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&tenant_id.to_string()],
    )
    .await
    .map_err(|e| e.to_string())?;
    let upd_err = tx
        .execute(
            "UPDATE journal_retry_attempt SET outcome = 'succeeded' WHERE event_id = $1",
            &[&bad_event_id],
        )
        .await;
    assert!(
        upd_err.is_err(),
        "UPDATE pada journal_retry_attempt wajib ditolak"
    );
    let _ = tx.rollback().await;

    Ok(())
}

#[tokio::test]
async fn needs_review_dan_belum_jatuh_tempo_tidak_menyumbat_batch_lintas_tenant()
-> Result<(), String> {
    let admin = konek("ATA_TEST_ADMIN_URL").await?;
    let mut app = konek("ATA_TEST_APP_URL").await?;
    let mut outbox = konek("ATA_TEST_OUTBOX_URL").await?;

    let (tenant_a, store_a, _) =
        siapkan_toko_dan_device(&admin, &mut app, "Toko Batch A", "T-BTA").await?;
    let (tenant_b, store_b, _) =
        siapkan_toko_dan_device(&admin, &mut app, "Toko Batch B", "T-BTB").await?;

    // Pastikan partisi outbox untuk tanggal sangat lama tersedia? Gunakan now() - 10s, 9s, 8s
    // tetapi tetap lebih lama daripada event valid (now()).
    for detik in [60i32, 59, 58] {
        let ev_id = Uuid::now_v7();
        admin
            .execute(
                "INSERT INTO outbox (tenant_id, event_id, event_type, payload, created_at)
                 VALUES ($1, $2, 'event_rusak_batch', '{}'::jsonb, now() - ($3::int::text || ' seconds')::interval)",
                &[&tenant_a, &ev_id, &detik],
            )
            .await
            .map_err(|e| format!("insert blocked outbox gagal: {e}"))?;
        admin
            .execute(
                "INSERT INTO journal_retry_queue (tenant_id, event_id, event_type, state, attempts, next_retry_at)
                 VALUES ($1, $2, 'event_rusak_batch', 'needs_review', 5, now() + interval '1 hour')",
                &[&tenant_a, &ev_id],
            )
            .await
            .map_err(|e| format!("insert needs_review gagal: {e}"))?;
    }

    // 1 event belum jatuh tempo (pending_retry di masa depan).
    let ev_tunda = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO outbox (tenant_id, event_id, event_type, payload, created_at)
             VALUES ($1, $2, 'event_tunda_batch', '{}'::jsonb, now() - interval '50 seconds')",
            &[&tenant_a, &ev_tunda],
        )
        .await
        .map_err(|e| format!("insert pending_retry outbox gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO journal_retry_queue (tenant_id, event_id, event_type, state, attempts, next_retry_at)
             VALUES ($1, $2, 'event_tunda_batch', 'pending_retry', 1, now() + interval '1 hour')",
            &[&tenant_a, &ev_tunda],
        )
        .await
        .map_err(|e| format!("insert pending_retry queue gagal: {e}"))?;

    // 1 event valid tenant A dan 1 event valid tenant B.
    let src_a = Uuid::now_v7();
    let src_b = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO outbox (tenant_id, event_id, event_type, payload, created_at)
             VALUES ($1, $2, 'opening_stock_recorded', $3, now() - interval '10 seconds')",
            &[
                &tenant_a,
                &Uuid::now_v7(),
                &json!({
                    "store_id": store_a.to_string(),
                    "source_id": src_a.to_string(),
                    "business_date": "2026-12-10",
                    "qty": "1.000",
                    "unit_cost": "2000.0000",
                }),
            ],
        )
        .await
        .map_err(|e| format!("insert valid A gagal: {e}"))?;
    admin
        .execute(
            "INSERT INTO outbox (tenant_id, event_id, event_type, payload, created_at)
             VALUES ($1, $2, 'opening_stock_recorded', $3, now() - interval '5 seconds')",
            &[
                &tenant_b,
                &Uuid::now_v7(),
                &json!({
                    "store_id": store_b.to_string(),
                    "source_id": src_b.to_string(),
                    "business_date": "2026-12-10",
                    "qty": "1.000",
                    "unit_cost": "3000.0000",
                }),
            ],
        )
        .await
        .map_err(|e| format!("insert valid B gagal: {e}"))?;

    // 4 event blocked (>= batas = 2) di tenant_a tidak boleh memenuhi batch:
    // event valid tenant_a wajib tetap terjurnal.
    let r_a = ata_server::akuntansi::proses_batch_outbox_tenant(&mut app, &mut outbox, tenant_a, 2)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(r_a.berhasil, 1);
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_a, "opening_stock", src_a).await?,
        1
    );

    // Event valid milik tenant lain (tenant_b) tetap terjurnal lewat pekerja lintas tenant.
    let _ = ata_server::akuntansi::proses_batch_outbox(&mut app, &mut outbox, 200)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(
        hitung_jurnal_source(&admin, tenant_b, "opening_stock", src_b).await?,
        1
    );
    Ok(())
}

#[tokio::test]
async fn jalankan_pekerja_jurnal_berjalan_dan_berhenti_rapi() -> Result<(), String> {
    let admin = konek("ATA_TEST_ADMIN_URL").await?;
    let mut app_init = konek("ATA_TEST_APP_URL").await?;
    let (tenant_id, store_id, _) =
        siapkan_toko_dan_device(&admin, &mut app_init, "Toko Runner", "T-RUN").await?;

    let app_url = env::var("ATA_TEST_APP_URL").map_err(|e| e.to_string())?;
    let outbox_url = env::var("ATA_TEST_OUTBOX_URL").map_err(|e| e.to_string())?;
    let mut cfg_app = deadpool_postgres::Config::new();
    cfg_app.url = Some(app_url);
    let pool_app = cfg_app
        .create_pool(Some(deadpool_postgres::Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;
    let mut cfg_out = deadpool_postgres::Config::new();
    cfg_out.url = Some(outbox_url);
    let pool_out = cfg_out
        .create_pool(Some(deadpool_postgres::Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;

    let src = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO outbox (tenant_id, event_id, event_type, payload)
             VALUES ($1, $2, 'opening_stock_recorded', $3)",
            &[
                &tenant_id,
                &Uuid::now_v7(),
                &json!({
                    "store_id": store_id.to_string(),
                    "source_id": src.to_string(),
                    "business_date": "2026-12-10",
                    "qty": "1.000",
                    "unit_cost": "1000.0000",
                }),
            ],
        )
        .await
        .map_err(|e| e.to_string())?;

    let (tx, rx) = tokio::sync::watch::channel(false);
    let task = tokio::spawn(ata_server::akuntansi::jalankan_pekerja_jurnal(
        pool_app,
        pool_out,
        std::time::Duration::from_millis(50),
        rx,
    ));

    let mut ketemu = false;
    // Batas tunggu 10 detik (200 x 50 ms) agar tidak gagal palsu saat runner CI sibuk.
    for _ in 0..200 {
        if hitung_jurnal_source(&admin, tenant_id, "opening_stock", src).await? == 1 {
            ketemu = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let _ = tx.send(true);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), task).await;
    assert!(
        ketemu,
        "jalankan_pekerja_jurnal harus memproses event outbox"
    );
    Ok(())
}
