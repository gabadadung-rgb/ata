//! Uji integrasi & adversarial PostgreSQL 19 untuk arah turun (`GET /v1/sync/downlink`).
//!
//! Acuan: `docs/rfc/RFC-0011-unduh-data-kasir.md`, `docs/adr/ADR-0020-unduh-data-kasir.md`,
//! dan `docs/adr/ADR-0018-kewajiban-tes-adversarial.md`.
//!
//! Menguji:
//! - Anti-bocor harga beli (`BUG-0007`) pada `sync_change_log` dan byte Protobuf HTTP.
//! - Constraint PostgreSQL menolak `unit_cost` / `avg_cost` di `sync_change_log.payload`.
//! - Cursor ter-serialisasi per tenant aman terhadap transaksi paralel / commit terlambat.
//! - Rollback tidak meninggalkan celah nomor urut.
//! - Paginasi `cursor` (`BUG-0010`) + penerapan atomik ke database SQLCipher `ata-core`.
//! - `ambil_katalog_kasir_halaman` berpaginasi.
//! - Isolasi tenant RLS *fail-closed* peran `ata_app`.
//! - Penandatanganan dan verifikasi Ed25519 paket USB ujung-ke-ujung.

use std::env;
use std::sync::Arc;
use std::time::Duration;

use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::sinkron_turun::proto::DownlinkEnvelope;
use ata_core::sinkron_turun::{
    HasilTerapUnduh, SumberPaket, terapkan_paket_unduh, terapkan_paket_unduh_bytes,
    verifikasi_dan_urai_amplop,
};
use ata_server::downlink::{
    OperasiSync, PerubahanAmanKasir, VerifierEd25519Map, tanda_tangani_paket_unduh,
};
use ata_server::handler::buat_router;
use ata_server::store::StorePg;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use deadpool_postgres::{Config, Runtime};
use prost::Message;
use reqwest::StatusCode;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio_postgres::NoTls;
use uuid::Uuid;

struct KonteksUji {
    admin_pool: deadpool_postgres::Pool,
    app_pool: deadpool_postgres::Pool,
    store: Arc<StorePg>,
    base_url: String,
    tenant_a: Uuid,
    store_a: Uuid,
    user_a: Uuid,
    tenant_b: Uuid,
    store_b: Uuid,
}

async fn siapkan_konteks() -> KonteksUji {
    let admin_url = env::var("ATA_TEST_ADMIN_URL")
        .expect("ATA_TEST_ADMIN_URL wajib diisi saat menjalankan pg-tests");
    let app_url = env::var("ATA_TEST_APP_URL")
        .expect("ATA_TEST_APP_URL wajib diisi saat menjalankan pg-tests");

    let mut admin_cfg = Config::new();
    admin_cfg.url = Some(admin_url);
    let admin_pool = admin_cfg.create_pool(Some(Runtime::Tokio1), NoTls).unwrap();

    let mut app_cfg = Config::new();
    app_cfg.url = Some(app_url);
    let app_pool = app_cfg.create_pool(Some(Runtime::Tokio1), NoTls).unwrap();

    let tenant_a = Uuid::now_v7();
    let store_a = Uuid::now_v7();
    let user_a = Uuid::now_v7();
    let tenant_b = Uuid::now_v7();
    let store_b = Uuid::now_v7();

    let admin = admin_pool.get().await.unwrap();
    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Toko A'), ($2, 2, 'Toko B')",
            &[&tenant_a, &tenant_b],
        )
        .await
        .unwrap();
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) \
             VALUES ($1, $2, 'TA1', 'Asia/Jakarta'), ($3, $4, 'TB1', 'Asia/Jakarta')",
            &[&tenant_a, &store_a, &tenant_b, &store_b],
        )
        .await
        .unwrap();
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, pin_hash, active) \
             VALUES ($1, $2, 'Admin A', '$argon2id$v=19$m=19456,t=2,p=1$dummy$dummy', true)",
            &[&tenant_a, &user_a],
        )
        .await
        .unwrap();
    admin
        .execute(
            "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) \
             VALUES ($1, $2, 'owner', NULL)",
            &[&tenant_a, &user_a],
        )
        .await
        .unwrap();

    let store = Arc::new(StorePg::baru(app_pool.clone()));
    let app = buat_router(store.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    KonteksUji {
        admin_pool,
        app_pool,
        store,
        base_url: format!("http://{addr}"),
        tenant_a,
        store_a,
        user_a,
        tenant_b,
        store_b,
    }
}

fn ke_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn siapkan_db_lokal(tenant_id: Uuid, store_id: Uuid) -> (tempfile::TempDir, Database) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("kasir_sync.db");
    let db = buka_db(&path, &KunciDb::dari_bytes([0x55u8; 32])).unwrap();
    let dev_id = Uuid::now_v7();
    let t_hex = ke_hex(tenant_id.as_bytes());
    let s_hex = ke_hex(store_id.as_bytes());
    let d_hex = ke_hex(dev_id.as_bytes());
    let sql = format!(
        "INSERT INTO device_state \
           (one, tenant_id, store_id, device_id, device_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor, store_code) \
         VALUES (1, X'{t_hex}', X'{s_hex}', X'{d_hex}', 'K01', 1, X'00', 0, 0, 0, 'TA1');"
    );
    db.conn().execute_batch(&sql).unwrap();
    (dir, db)
}

#[tokio::test]
async fn bug0007_anti_bocor_harga_beli_dan_constraint_db() {
    let ctx = siapkan_konteks().await;
    let csv = "\
sku,name,barcode,price_rp,opening_qty,opening_unit_cost
GULA-1,Gula Pasir 1kg,899000100001,18000,10,77777.5000
KOPI-1,Kopi Bubuk,899000100002,12000,5,66666
";
    ctx.store
        .impor_produk_csv(
            ctx.tenant_a,
            ctx.store_a,
            ctx.user_a,
            "2026-12-26",
            csv.as_bytes(),
        )
        .await
        .unwrap();

    // Ambil lewat HTTP GET /v1/sync/downlink
    let client = reqwest::Client::new();
    let resp = client
        .get(format!(
            "{}/v1/sync/downlink?tenant_id={}&store_id={}&cursor=0&limit=100",
            ctx.base_url, ctx.tenant_a, ctx.store_a
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.bytes().await.unwrap();

    // Pastikan tidak ada harga beli ataupun nama kolom terlarang pada payload mentah.
    let body_lossy = String::from_utf8_lossy(&body);
    assert!(!body_lossy.contains("unit_cost"));
    assert!(!body_lossy.contains("avg_cost"));
    assert!(!body_lossy.contains("opening_unit_cost"));
    assert!(!body_lossy.contains("77777"));
    assert!(!body_lossy.contains("66666"));

    // Pastikan payload juga valid dan bisa diterapkan atomik ke SQLCipher lokal.
    let (_dir, mut db) = siapkan_db_lokal(ctx.tenant_a, ctx.store_a);
    let hasil =
        terapkan_paket_unduh_bytes(db.conn_mut(), &body, SumberPaket::Online, None).unwrap();
    assert!(matches!(
        hasil,
        HasilTerapUnduh::Diterapkan {
            jumlah_perubahan: 6, // 2 produk + 2 barcode + 2 harga
            sync_cursor: 6,
            has_more: false,
        }
    ));

    // Constraint PostgreSQL langsung wajib menolak penyisipan key harga beli ke sync_change_log.
    let admin = ctx.admin_pool.get().await.unwrap();
    let err = admin
        .execute(
            "INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload) \
             VALUES ($1, 999, NULL, 'product', 'upsert', 'bad', '{\"unit_cost\": 123}'::jsonb)",
            &[&ctx.tenant_a],
        )
        .await
        .unwrap_err();
    assert_eq!(err.code().map(|c| c.code()), Some("23514")); // check_violation
}

#[tokio::test]
async fn cursor_aman_terhadap_transaksi_paralel_commit_terlambat_dan_rollback() {
    let ctx = siapkan_konteks().await;
    let p1 = Uuid::now_v7();
    let p2 = Uuid::now_v7();
    let p_rollback = Uuid::now_v7();

    // Uji rollback tidak meninggalkan celah.
    {
        let mut c = ctx.app_pool.get().await.unwrap();
        let tx = c.transaction().await.unwrap();
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&ctx.tenant_a.to_string()],
        )
        .await
        .unwrap();
        let seq_rb = StorePg::catat_perubahan_sync_tx(
            &tx,
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Produk {
                product_id: p_rollback,
                sku: "RB-1".to_owned(),
                name: "Batal".to_owned(),
                active: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(seq_rb, 1);
        tx.rollback().await.unwrap();
    }

    // Transaksi A mulai duluan, menahan kunci, lalu commit belakangan.
    let mut c_a = ctx.app_pool.get().await.unwrap();
    let tx_a = c_a.transaction().await.unwrap();
    tx_a.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&ctx.tenant_a.to_string()],
    )
    .await
    .unwrap();
    let seq_a = StorePg::catat_perubahan_sync_tx(
        &tx_a,
        ctx.tenant_a,
        OperasiSync::Upsert,
        &PerubahanAmanKasir::Produk {
            product_id: p1,
            sku: "PAR-1".to_owned(),
            name: "Pertama".to_owned(),
            active: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(seq_a, 1);

    let app_pool_b = ctx.app_pool.clone();
    let tenant_a = ctx.tenant_a;
    let task_b = tokio::spawn(async move {
        let mut c_b = app_pool_b.get().await.unwrap();
        let tx_b = c_b.transaction().await.unwrap();
        tx_b.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_a.to_string()],
        )
        .await
        .unwrap();
        let seq_b = StorePg::catat_perubahan_sync_tx(
            &tx_b,
            tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Produk {
                product_id: p2,
                sku: "PAR-2".to_owned(),
                name: "Kedua".to_owned(),
                active: true,
            },
        )
        .await
        .unwrap();
        tx_b.commit().await.unwrap();
        seq_b
    });

    // Beri waktu agar B benar-benar menunggu kunci baris A, lalu commit A.
    tokio::time::sleep(Duration::from_millis(120)).await;
    tx_a.commit().await.unwrap();
    let seq_b = task_b.await.unwrap();
    assert_eq!(seq_b, 2);

    let amplop = ctx
        .store
        .ambil_paket_unduh(ctx.tenant_a, ctx.store_a, 0, 10)
        .await
        .unwrap();
    let paket = verifikasi_dan_urai_amplop(&amplop, SumberPaket::Online, None).unwrap();
    assert_eq!(paket.changes.len(), 2);
    assert_eq!(paket.changes[0].change_seq, 1);
    assert_eq!(paket.changes[1].change_seq, 2);
    assert_eq!(paket.next_cursor, 2);
    assert!(!paket.has_more);
}

#[tokio::test]
async fn bug0010_paginasi_cursor_dan_katalog_halaman_serta_validasi_limit() {
    let ctx = siapkan_konteks().await;

    // 5 produk -> 15 baris sync_change_log (5 produk + 5 barcode + 5 harga).
    let mut csv = String::from("sku,name,barcode,price_rp,opening_qty,opening_unit_cost\n");
    for i in 1..=5 {
        csv.push_str(&format!(
            "PG-{i:03},Produk {i},899990000{i:03},{}000,1,500\n",
            i * 2
        ));
    }
    ctx.store
        .impor_produk_csv(
            ctx.tenant_a,
            ctx.store_a,
            ctx.user_a,
            "2026-12-26",
            csv.as_bytes(),
        )
        .await
        .unwrap();

    // Validasi limit 0 dan limit > 1000 ditolak 400.
    let client = reqwest::Client::new();
    for bad_limit in [0, 1001] {
        let resp = client
            .get(format!(
                "{}/v1/sync/downlink?tenant_id={}&store_id={}&cursor=0&limit={bad_limit}",
                ctx.base_url, ctx.tenant_a, ctx.store_a
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    // Tarik bertahap dengan limit = 4 lalu terapkan ke SQLite lokal.
    let (_dir, mut db) = siapkan_db_lokal(ctx.tenant_a, ctx.store_a);
    let mut cursor = 0i64;
    let mut total_diterapkan = 0usize;
    let mut jumlah_halaman = 0usize;
    loop {
        let resp = client
            .get(format!(
                "{}/v1/sync/downlink?tenant_id={}&store_id={}&cursor={cursor}&limit=4",
                ctx.base_url, ctx.tenant_a, ctx.store_a
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.bytes().await.unwrap();
        jumlah_halaman += 1;

        match terapkan_paket_unduh_bytes(db.conn_mut(), &bytes, SumberPaket::Online, None).unwrap()
        {
            HasilTerapUnduh::Diterapkan {
                jumlah_perubahan,
                sync_cursor,
                has_more,
            } => {
                total_diterapkan += jumlah_perubahan;
                cursor = sync_cursor;
                if !has_more {
                    break;
                }
            }
            other => panic!("hasil tak terduga: {other:?}"),
        }
    }
    assert_eq!(total_diterapkan, 15);
    assert_eq!(jumlah_halaman, 4); // 4 + 4 + 4 + 3 = 15

    // Katalog kasir berpaginasi berdasarkan SKU.
    let h1 = ctx
        .store
        .ambil_katalog_kasir_halaman(ctx.tenant_a, ctx.store_a, None, 2)
        .await
        .unwrap();
    assert_eq!(h1.items.len(), 2);
    assert!(h1.has_more);
    assert_eq!(h1.next_after_sku.as_deref(), Some("PG-002"));

    let h2 = ctx
        .store
        .ambil_katalog_kasir_halaman(ctx.tenant_a, ctx.store_a, h1.next_after_sku.as_deref(), 2)
        .await
        .unwrap();
    assert_eq!(h2.items.len(), 2);
    assert!(h2.has_more);
    assert_eq!(h2.next_after_sku.as_deref(), Some("PG-004"));

    let h3 = ctx
        .store
        .ambil_katalog_kasir_halaman(ctx.tenant_a, ctx.store_a, h2.next_after_sku.as_deref(), 2)
        .await
        .unwrap();
    assert_eq!(h3.items.len(), 1);
    assert!(!h3.has_more);
}

#[tokio::test]
async fn isolasi_tenant_dan_rls_fail_closed() {
    let ctx = siapkan_konteks().await;
    let p_a = Uuid::now_v7();
    let p_b = Uuid::now_v7();

    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Produk {
                product_id: p_a,
                sku: "ISO-A".to_owned(),
                name: "Produk A".to_owned(),
                active: true,
            },
        )
        .await
        .unwrap();
    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_b,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Produk {
                product_id: p_b,
                sku: "ISO-B".to_owned(),
                name: "Produk B".to_owned(),
                active: true,
            },
        )
        .await
        .unwrap();

    // Tenant A tidak boleh menerima baris Tenant B.
    let env_a = ctx
        .store
        .ambil_paket_unduh(ctx.tenant_a, ctx.store_a, 0, 50)
        .await
        .unwrap();
    let pkt_a = verifikasi_dan_urai_amplop(&env_a, SumberPaket::Online, None).unwrap();
    assert_eq!(pkt_a.changes.len(), 1);
    assert!(String::from_utf8_lossy(&env_a.payload).contains("ISO-A"));
    assert!(!String::from_utf8_lossy(&env_a.payload).contains("ISO-B"));

    // Tenant B tidak boleh menerima baris Tenant A.
    let env_b = ctx
        .store
        .ambil_paket_unduh(ctx.tenant_b, ctx.store_b, 0, 50)
        .await
        .unwrap();
    let pkt_b = verifikasi_dan_urai_amplop(&env_b, SumberPaket::Online, None).unwrap();
    assert_eq!(pkt_b.changes.len(), 1);
    assert!(String::from_utf8_lossy(&env_b.payload).contains("ISO-B"));
    assert!(!String::from_utf8_lossy(&env_b.payload).contains("ISO-A"));

    // Query langsung sebagai ata_app tanpa set_config('app.tenant_id') wajib gagal (fail-closed):
    // 42704 (undefined_object) pada koneksi baru, atau 22P02 (invalid_text_representation)
    // pada koneksi pool yang variabel lokalnya sudah direset ke '' setelah commit.
    let client = ctx.app_pool.get().await.unwrap();
    let err = client
        .query("SELECT change_seq FROM sync_change_log", &[])
        .await
        .unwrap_err();
    let code = err.code().map(|c| c.code());
    assert!(
        matches!(code, Some("42704") | Some("22P02")),
        "kode error RLS tidak terduga: {code:?}"
    );
}

#[tokio::test]
async fn paket_usb_ed25519_ujung_ke_ujung() {
    let ctx = siapkan_konteks().await;
    let p_id = Uuid::now_v7();
    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Produk {
                product_id: p_id,
                sku: "USB-1".to_owned(),
                name: "Barang USB".to_owned(),
                active: true,
            },
        )
        .await
        .unwrap();

    let env_online = ctx
        .store
        .ambil_paket_unduh(ctx.tenant_a, ctx.store_a, 0, 10)
        .await
        .unwrap();
    let paket = verifikasi_dan_urai_amplop(&env_online, SumberPaket::Online, None).unwrap();

    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let pk_bytes: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
    let key_id = Uuid::now_v7();

    let mut verifier = VerifierEd25519Map::baru();
    verifier.tambah_kunci(key_id, pk_bytes);

    let env_usb = tanda_tangani_paket_unduh(&paket, key_id, pkcs8.as_ref()).unwrap();
    let (_dir, mut db) = siapkan_db_lokal(ctx.tenant_a, ctx.store_a);
    let hasil =
        terapkan_paket_unduh(db.conn_mut(), &env_usb, SumberPaket::Usb, Some(&verifier)).unwrap();
    assert_eq!(
        hasil,
        HasilTerapUnduh::Diterapkan {
            jumlah_perubahan: 1,
            sync_cursor: 1,
            has_more: false,
        }
    );

    // Merusak 1 byte tanda tangan wajib ditolak.
    let mut env_rusak: DownlinkEnvelope =
        DownlinkEnvelope::decode(env_usb.encode_to_vec().as_slice()).unwrap();
    env_rusak.signature[0] ^= 0xFF;
    let err = terapkan_paket_unduh(db.conn_mut(), &env_rusak, SumberPaket::Usb, Some(&verifier))
        .unwrap_err();
    assert_eq!(
        err,
        ata_core::sinkron_turun::ErrorUnduh::TandaTanganTidakValid
    );
}
