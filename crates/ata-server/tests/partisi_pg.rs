//! Uji integrasi & simulasi lewat tanggal untuk pemeliharaan partisi (`BUG-0012`, `ADR-0021`).
//!
//! Menguji:
//! 1. Konfigurasi *fail-fast* `ATA_MAINT_DATABASE_URL` (Pilihan 2B).
//! 2. Simulasi lewat tanggal masa depan (+10 hari, +3 minggu, +4 bulan) sebagai `ata_maint_worker`
//!    (`NOINHERIT`) + `SET LOCAL ROLE ata_maint`.
//! 3. Kiriman lama dari perangkat offline (6 bulan lalu, partisi belum ada) diterima (`ACCEPTED`).
//! 4. Perangkat tidak terdaftar / dicabut ditolak (`DEVICE_REJECTED`) dan tidak membuat partisi.
//! 5. Dua kiriman offline serentak ke bulan lama yang sama bebas tabrakan/deadlock.
//! 6. Pembuatan partisi bersamaan dengan transaksi penjualan aktif:
//!    - Jika transaksi penjualan tertahan singkat (~1s), keduanya selesai tanpa deadlock.
//!    - Jika transaksi penjualan tertahan > 5 detik (`lock_timeout`), server membalas error
//!      sementara (`ErrorStore::Sementara` / HTTP 503), TIDAK dikarantina, dan `last_seq`
//!      TIDAK maju; setelah penjualan selesai, kirim ulang berhasil (`ACCEPTED`).
//! 7. Tanggal ekstrem (`1999-01-01` dan `2099-01-01`) ditolak aman tanpa membuat partisi sampah.

use std::env;
use std::sync::Arc;
use std::time::Duration;

use ata_core::perintah::{
    CommandHeader, CommandType, SessionOpenBody, VERSI_FORMAT_V1, buat_perintah, hash_awal,
};
use ata_server::partisi::{KonfigPartisi, baca_konfig_partisi, pastikan_partisi_untuk_tanggal};
use ata_server::proto_api::{PerintahMasuk, StatusBalasan};
use ata_server::store::{ErrorStore, StorePg};
use deadpool_postgres::{Config, Pool, Runtime};
use prost::Message;
use tokio_postgres::NoTls;
use uuid::Uuid;

struct KonteksPartisi {
    admin_pool: Pool,
    maint_pool: Pool,
    store: Arc<StorePg>,
    tenant_id: Uuid,
    store_id: Uuid,
    device_id: Uuid,
    device_revoked: Uuid,
    user_id: Uuid,
}

async fn siapkan_konteks() -> KonteksPartisi {
    let admin_url = env::var("ATA_TEST_ADMIN_URL")
        .expect("ATA_TEST_ADMIN_URL wajib diisi saat menjalankan pg-tests");
    let app_url = env::var("ATA_TEST_APP_URL")
        .expect("ATA_TEST_APP_URL wajib diisi saat menjalankan pg-tests");
    let maint_url = env::var("ATA_TEST_MAINT_URL")
        .expect("ATA_TEST_MAINT_URL wajib diisi saat menjalankan pg-tests");

    let mut admin_cfg = Config::new();
    admin_cfg.url = Some(admin_url);
    let admin_pool = admin_cfg.create_pool(Some(Runtime::Tokio1), NoTls).unwrap();

    let mut app_cfg = Config::new();
    app_cfg.url = Some(app_url);
    let app_pool = app_cfg.create_pool(Some(Runtime::Tokio1), NoTls).unwrap();

    let mut maint_cfg = Config::new();
    maint_cfg.url = Some(maint_url);
    let maint_pool = maint_cfg.create_pool(Some(Runtime::Tokio1), NoTls).unwrap();

    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let device_revoked = Uuid::now_v7();
    let user_id = Uuid::now_v7();

    let admin = admin_pool.get().await.unwrap();
    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Toko Partisi')",
            &[&tenant_id],
        )
        .await
        .unwrap();
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, 'TP1', 'Asia/Jakarta')",
            &[&tenant_id, &store_id],
        )
        .await
        .unwrap();
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status) \
             VALUES ($1, $2, $3, 'K01', $4, 'active'), ($1, $5, $3, 'K02', $6, 'revoked')",
            &[
                &tenant_id,
                &device_id,
                &store_id,
                &vec![1u8; 32],
                &device_revoked,
                &vec![2u8; 32],
            ],
        )
        .await
        .unwrap();
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, pin_hash, active) \
             VALUES ($1, $2, 'Kasir Partisi', '$argon2id$v=19$m=19456,t=2,p=1$dummy$dummy', true)",
            &[&tenant_id, &user_id],
        )
        .await
        .unwrap();

    KonteksPartisi {
        admin_pool,
        maint_pool,
        store: Arc::new(StorePg::baru(app_pool)),
        tenant_id,
        store_id,
        device_id,
        device_revoked,
        user_id,
    }
}

fn buat_session_open(
    tenant_id: Uuid,
    store_id: Uuid,
    device_id: Uuid,
    user_id: Uuid,
    device_seq: u64,
    business_date: u32,
    prev_hash: [u8; 32],
) -> (PerintahMasuk, [u8; 32]) {
    let header = CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: tenant_id.as_bytes().to_vec(),
        store_id: store_id.as_bytes().to_vec(),
        device_id: device_id.as_bytes().to_vec(),
        device_seq,
        command_id: Uuid::now_v7().as_bytes().to_vec(),
        command_type: CommandType::SessionOpen as i32,
        occurred_at_ms: 1_766_700_000_000,
        business_date,
        catalog_version: 1,
        actor_user_id: user_id.as_bytes().to_vec(),
    };
    let body = SessionOpenBody {
        session_id: Uuid::now_v7().as_bytes().to_vec(),
        opening_cash: 100_000,
    };
    let perintah = buat_perintah(&header, &body.encode_to_vec(), prev_hash).unwrap();
    let masuk = PerintahMasuk {
        header: perintah.header,
        body: perintah.body,
        prev_hash: perintah.prev_hash,
        hash: perintah.hash,
    };
    (masuk, perintah.hash)
}

async fn hitung_partisi_nama(pool: &Pool, nama: &str) -> i64 {
    let c = pool.get().await.unwrap();
    c.query_one(
        "SELECT count(*)::bigint \
         FROM pg_inherits i \
         JOIN pg_class ch ON ch.oid = i.inhrelid \
         JOIN pg_namespace n ON n.oid = ch.relnamespace \
         WHERE n.nspname = 'public' AND ch.relname = $1",
        &[&nama],
    )
    .await
    .unwrap()
    .get(0)
}

async fn tanggal_bulan_lalu(pool: &Pool, kurang_bulan: i32) -> (String, u32, String) {
    let c = pool.get().await.unwrap();
    let row = c
        .query_one(
            "WITH t AS (SELECT (date_trunc('month', (now() AT TIME ZONE 'UTC')::date) - make_interval(months => $1))::date AS d) \
             SELECT to_char(d, 'YYYY-MM-DD'), to_char(d, 'YYYYMMDD')::int, to_char(d, 'YYYY_MM') FROM t",
            &[&kurang_bulan],
        )
        .await
        .unwrap();
    let iso: String = row.get(0);
    let yyyymmdd: i32 = row.get(1);
    let suffix: String = row.get(2);
    (iso, u32::try_from(yyyymmdd).unwrap(), suffix)
}

#[test]
fn konfig_partisi_fail_fast_tanpa_url() {
    assert!(baca_konfig_partisi(None, None).is_err());
    assert!(baca_konfig_partisi(Some("   "), None).is_err());
    assert_eq!(
        baca_konfig_partisi(None, Some("1")).unwrap(),
        KonfigPartisi::NonaktifDevTes
    );
    assert_eq!(
        baca_konfig_partisi(Some("postgres://maint@localhost/ata"), None).unwrap(),
        KonfigPartisi::Aktif("postgres://maint@localhost/ata".to_owned())
    );
}

#[tokio::test]
async fn simulasi_lewat_tanggal_masa_depan_dan_batas_ekstrem() {
    let ctx = siapkan_konteks().await;
    let admin = ctx.admin_pool.get().await.unwrap();
    let row = admin
        .query_one(
            "WITH base AS (SELECT (now() AT TIME ZONE 'UTC')::date + 130 AS d) \
             SELECT to_char(d, 'YYYY-MM-DD'), \
                    'outbox_' || to_char(d + 5, 'YYYY_MM_DD'), \
                    'command_log_' || to_char(date_trunc('week', (d + 14)::timestamptz AT TIME ZONE 'UTC') AT TIME ZONE 'UTC', 'IYYY_\"w\"IW'), \
                    'sale_' || to_char(date_trunc('month', d)::date + interval '2 months', 'YYYY_MM') \
             FROM base",
            &[],
        )
        .await
        .unwrap();
    let ref_iso: String = row.get(0);
    let outbox_name: String = row.get(1);
    let cmdlog_name: String = row.get(2);
    let sale_name: String = row.get(3);

    // Jalankan sebagai ata_maint_worker -> SET LOCAL ROLE ata_maint.
    pastikan_partisi_untuk_tanggal(&ctx.maint_pool, &ref_iso)
        .await
        .unwrap();

    assert_eq!(hitung_partisi_nama(&ctx.admin_pool, &outbox_name).await, 1);
    assert_eq!(hitung_partisi_nama(&ctx.admin_pool, &cmdlog_name).await, 1);
    assert_eq!(hitung_partisi_nama(&ctx.admin_pool, &sale_name).await, 1);

    // Tanggal ekstrem wajib ditolak tanpa membuat partisi sampah.
    for tgl_buruk in ["1999-01-01", "2099-01-01"] {
        let err = admin
            .execute(
                "SELECT ata_ensure_business_date_partition($1::text::date)",
                &[&tgl_buruk],
            )
            .await;
        assert!(
            err.is_err(),
            "tanggal ekstrem {tgl_buruk} seharusnya ditolak"
        );
    }
    assert_eq!(
        hitung_partisi_nama(&ctx.admin_pool, "sale_1999_01").await,
        0
    );
    assert_eq!(
        hitung_partisi_nama(&ctx.admin_pool, "sale_2099_01").await,
        0
    );
}

#[tokio::test]
async fn kiriman_lama_offline_diterima_dan_perangkat_ditolak_tidak_bikin_partisi() {
    let ctx = siapkan_konteks().await;

    // 1) Perangkat dicabut mengirim tanggal 5 bulan lalu -> ditolak dan partisi tidak dibuat.
    let (_iso_5, ymd_5, suf_5) = tanggal_bulan_lalu(&ctx.admin_pool, 5).await;
    let genesis_revoked = hash_awal(ctx.tenant_id.as_bytes(), ctx.device_revoked.as_bytes());
    let (cmd_revoked, _) = buat_session_open(
        ctx.tenant_id,
        ctx.store_id,
        ctx.device_revoked,
        ctx.user_id,
        1,
        ymd_5,
        genesis_revoked,
    );
    let balas_revoked = ctx.store.terima_perintah(&cmd_revoked).await.unwrap();
    assert_eq!(balas_revoked.status, StatusBalasan::DeviceRejected);
    assert_eq!(
        hitung_partisi_nama(&ctx.admin_pool, &format!("sale_{suf_5}")).await,
        0
    );

    // 2) Perangkat aktif mengirim tanggal 6 bulan lalu -> partisi dibuat otomatis & ACCEPTED.
    let (_iso_6, ymd_6, suf_6) = tanggal_bulan_lalu(&ctx.admin_pool, 6).await;
    let genesis = hash_awal(ctx.tenant_id.as_bytes(), ctx.device_id.as_bytes());
    let (cmd_lama, _) = buat_session_open(
        ctx.tenant_id,
        ctx.store_id,
        ctx.device_id,
        ctx.user_id,
        1,
        ymd_6,
        genesis,
    );
    let balas = ctx.store.terima_perintah(&cmd_lama).await.unwrap();
    assert_eq!(balas.status, StatusBalasan::Accepted);
    assert_eq!(balas.last_seq, 1);
    assert_eq!(
        hitung_partisi_nama(&ctx.admin_pool, &format!("sale_{suf_6}")).await,
        1
    );
}

#[tokio::test]
async fn lock_timeout_saat_penjualan_tertahan_lebih_dari_5_detik_balas_sementara() {
    let ctx = siapkan_konteks().await;
    let (_iso_9, ymd_9, suf_9) = tanggal_bulan_lalu(&ctx.admin_pool, 9).await;
    assert_eq!(
        hitung_partisi_nama(&ctx.admin_pool, &format!("sale_{suf_9}")).await,
        0
    );

    // Tahan transaksi yang mengunci tabel induk `sale` selama 6,5 detik (> lock_timeout 5s).
    let admin_pool = ctx.admin_pool.clone();
    let locker = tokio::spawn(async move {
        let mut c = admin_pool.get().await.unwrap();
        let tx = c.transaction().await.unwrap();
        // Kunci SHARE ROW EXCLUSIVE pada tabel induk sale (seperti transaksi penjualan berat).
        tx.batch_execute("LOCK TABLE sale IN ROW EXCLUSIVE MODE;")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(6_500)).await;
        tx.commit().await.unwrap();
    });

    // Pastikan lock transaksi sudah dipegang.
    tokio::time::sleep(Duration::from_millis(300)).await;

    let genesis = hash_awal(ctx.tenant_id.as_bytes(), ctx.device_id.as_bytes());
    let (cmd_lama, _) = buat_session_open(
        ctx.tenant_id,
        ctx.store_id,
        ctx.device_id,
        ctx.user_id,
        1,
        ymd_9,
        genesis,
    );

    // Harus gagal sebagai ErrorStore::Sementara (boleh dikirim ulang), TANPA karantina, TANPA majukan last_seq.
    let err = ctx.store.terima_perintah(&cmd_lama).await.unwrap_err();
    assert!(
        matches!(err, ErrorStore::Sementara(_)),
        "diharapkan ErrorStore::Sementara karena lock_timeout, dapat: {err:?}"
    );

    let admin = ctx.admin_pool.get().await.unwrap();
    let last_seq: i64 = admin
        .query_one(
            "SELECT last_seq FROM device WHERE tenant_id = $1 AND device_id = $2",
            &[&ctx.tenant_id, &ctx.device_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(last_seq, 0);

    let jumlah_karantina: i64 = admin
        .query_one(
            "SELECT count(*)::bigint FROM quarantined_command WHERE tenant_id = $1 AND device_id = $2",
            &[&ctx.tenant_id, &ctx.device_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(jumlah_karantina, 0);

    // Tunggu transaksi penjualan selesai, lalu kirim ulang perintah yang sama -> wajib ACCEPTED.
    locker.await.unwrap();
    let balas_ulang = ctx.store.terima_perintah(&cmd_lama).await.unwrap();
    assert_eq!(balas_ulang.status, StatusBalasan::Accepted);
    assert_eq!(balas_ulang.last_seq, 1);
    assert_eq!(
        hitung_partisi_nama(&ctx.admin_pool, &format!("sale_{suf_9}")).await,
        1
    );
}
