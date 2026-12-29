//! Uji end-to-end PostgreSQL 19 untuk `RFC-0017` dan tugas `4.3` (restore/resync, jualan paralel, dan konsistensi).
//!
//! Catatan kejujuran penting:
//! - Tes `e2e_simulasi_*`, `e2e_jualan_saat_resync_*`, dan `e2e_penjualan_diterima_server_*`
//!   memakai **simulasi SQL** di PostgreSQL uji.
//! - Tes `e2e_pg_dump_dan_pg_restore_19_penuh_rekonsiliasi` memakai **`pg_dump` dan `pg_restore`
//!   versi 19 asli** (gagal bila alat tidak ada atau bukan versi 19; tidak pernah dilewati diam-diam).
//! - Seluruh tes ini **belum menguji backup produksi** (WAL/PITR/replikasi/storage luar), dan
//!   **`BUG-0062` tetap terbuka** sampai tugas `5.5`.
//! - Dijalankan di CI dengan `--features pg-tests -- --nocapture --test-threads=1`
//!   menggunakan variabel lingkungan `ATA_TEST_ADMIN_URL`, `ATA_TEST_APP_URL`, dan
//!   (di CI) `ATA_PG_CONTAINER`.

use std::env;
use std::sync::Arc;
use std::time::Duration;

use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::penjualan::{
    InputBayarTunai, InputBuatKeranjang, InputTambahBarang, bayar_tunai, buat_keranjang,
    tambah_barang,
};
use ata_core::perintah::hash_awal;
use ata_core::sesi::{InputBukaKasir, buka_kasir};
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, HasilTerapkanPerintah, HasilTerapkanStatus,
    StatusBalasanServer, StatusPerangkatServer, baca_status_sinkron_lokal,
    terapkan_balasan_perintah, terapkan_status_server_dan_ambil_batch,
};
use ata_core::sinkron_turun::{
    HasilTerapStaging, HasilTerapUnduh, SumberPaket, mulai_atau_ulang_unduh_ulang,
    siapkan_unduh_lanjutan, terapkan_paket_staging_bytes, terapkan_paket_unduh_bytes,
};
use ata_server::downlink::{OperasiSync, PerubahanAmanKasir};
use ata_server::handler::buat_router;
use ata_server::proto_api::{
    BalasanPerintah, BalasanStatusPerangkat, KirimPerintahRequest, StatusBalasan, encode_hex,
};
use ata_server::store::StorePg;
use deadpool_postgres::{Config, Pool, Runtime};
use reqwest::StatusCode;
use serde_json::Value;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio_postgres::NoTls;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const KUNCI_SQLCIPHER: [u8; 32] = [0x42; 32];
const WAKTU_MS: i64 = 1_760_000_000_000;
const TANGGAL_BISNIS: u32 = 20_251_009;

struct KonteksE2e {
    admin_pool: Pool,
    store: Arc<StorePg>,
    base_url: String,
    http: reqwest::Client,
    epoch_awal: Uuid,
    tenant_a: Uuid,
    store_a: Uuid,
    user_a: Uuid,
    device_a: Uuid,
    tenant_b: Uuid,
    store_b: Uuid,
}

fn buat_uuid_v4_uji() -> Result<Uuid, Box<dyn std::error::Error>> {
    let mut b = [0_u8; 16];
    aws_lc_rs::rand::fill(&mut b).map_err(|_| "gagal membuat byte acak UUID v4")?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    Ok(Uuid::from_bytes(b))
}

async fn siapkan_konteks() -> Result<KonteksE2e, Box<dyn std::error::Error>> {
    let admin_url = env::var("ATA_TEST_ADMIN_URL")
        .map_err(|_| "ATA_TEST_ADMIN_URL wajib diisi saat menjalankan pg-tests")?;
    let app_url = env::var("ATA_TEST_APP_URL")
        .map_err(|_| "ATA_TEST_APP_URL wajib diisi saat menjalankan pg-tests")?;

    let mut admin_cfg = Config::new();
    admin_cfg.url = Some(admin_url);
    let admin_pool = admin_cfg.create_pool(Some(Runtime::Tokio1), NoTls)?;

    let mut app_cfg = Config::new();
    app_cfg.url = Some(app_url);
    let app_pool = app_cfg.create_pool(Some(Runtime::Tokio1), NoTls)?;

    let tenant_a = Uuid::now_v7();
    let store_a = Uuid::now_v7();
    let user_a = Uuid::now_v7();
    let device_a = Uuid::now_v7();
    let tenant_b = Uuid::now_v7();
    let store_b = Uuid::now_v7();
    let epoch_awal = buat_uuid_v4_uji()?;

    let admin = admin_pool.get().await?;
    admin
        .execute(
            "INSERT INTO sync_restore_epoch (one, restore_epoch, updated_at) \
             VALUES (1, $1, now()) \
             ON CONFLICT (one) DO UPDATE SET restore_epoch = EXCLUDED.restore_epoch, updated_at = now()",
            &[&epoch_awal],
        )
        .await?;
    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Toko E2E A'), ($2, 2, 'Toko E2E B')",
            &[&tenant_a, &tenant_b],
        )
        .await?;
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) \
             VALUES ($1, $2, 'EA1', 'Asia/Jakarta'), ($3, $4, 'EB1', 'Asia/Jakarta')",
            &[&tenant_a, &store_a, &tenant_b, &store_b],
        )
        .await?;
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, pin_hash, active) \
             VALUES ($1, $2, 'Kasir E2E', '$argon2id$v=19$m=19456,t=2,p=1$dummy$dummy', true)",
            &[&tenant_a, &user_a],
        )
        .await?;
    admin
        .execute(
            "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) \
             VALUES ($1, $2, 'cashier', $3)",
            &[&tenant_a, &user_a, &store_a],
        )
        .await?;
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status) \
             VALUES ($1, $2, $3, 'HP1', $4, 'active')",
            &[&tenant_a, &device_a, &store_a, &vec![7_u8; 32]],
        )
        .await?;

    let store = Arc::new(StorePg::baru(app_pool));
    let router = buat_router(Arc::clone(&store));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;

    Ok(KonteksE2e {
        admin_pool,
        store,
        base_url: format!("http://{addr}"),
        http,
        epoch_awal,
        tenant_a,
        store_a,
        user_a,
        device_a,
        tenant_b,
        store_b,
    })
}

async fn bersihkan_konteks(ctx: &KonteksE2e) -> TestResult {
    let admin = ctx.admin_pool.get().await?;
    for tenant in [ctx.tenant_a, ctx.tenant_b] {
        for tabel in [
            "payment_event",
            "payment_ref",
            "payment",
            "sale_line",
            "sale",
            "cash_session",
            "quarantined_command",
            "command_log",
            "sync_change_log",
            "sync_tenant_cursor",
            "price",
            "product_barcode",
            "product",
            "role_assignment",
            "app_user",
            "device",
            "store",
            "tenant",
        ] {
            let _ = admin
                .execute(
                    &format!("DELETE FROM {tabel} WHERE tenant_id = $1"),
                    &[&tenant],
                )
                .await;
        }
    }
    Ok(())
}

fn siapkan_db_hp(
    path: &std::path::Path,
    ctx: &KonteksE2e,
) -> Result<Database, Box<dyn std::error::Error>> {
    let db = buka_db(path, &KunciDb::dari_bytes(KUNCI_SQLCIPHER))?;
    let head = hash_awal(ctx.tenant_a.as_bytes(), ctx.device_a.as_bytes());
    db.conn().execute(
        "INSERT INTO device_state \
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, \
          sent_seq, durable_seq, sync_cursor, initial_sync_done) \
         VALUES (1, ?1, ?2, ?3, 'EA1', 'HP1', 1, ?4, 0, 0, 0, 0)",
        (
            ctx.tenant_a.as_bytes().as_slice(),
            ctx.store_a.as_bytes().as_slice(),
            ctx.device_a.as_bytes().as_slice(),
            &head[..],
        ),
    )?;
    Ok(db)
}

async fn panggil_downlink(
    ctx: &KonteksE2e,
    tenant_id: Uuid,
    store_id: Uuid,
    cursor: i64,
    limit: usize,
    epoch: Option<Uuid>,
    cursor_token: Option<Uuid>,
) -> Result<(StatusCode, Vec<u8>), Box<dyn std::error::Error>> {
    let mut url = format!(
        "{}/v1/sync/downlink?tenant_id={tenant_id}&store_id={store_id}&cursor={cursor}&limit={limit}",
        ctx.base_url
    );
    if let Some(ep) = epoch {
        url.push_str(&format!("&epoch={ep}"));
    }
    if let Some(tok) = cursor_token {
        url.push_str(&format!("&cursor_token={tok}"));
    }
    let resp = ctx.http.get(url).send().await?;
    let status = resp.status();
    let bytes = resp.bytes().await?.to_vec();
    Ok((status, bytes))
}

async fn isi_katalog_awal(ctx: &KonteksE2e) -> Result<(Uuid, Uuid), Box<dyn std::error::Error>> {
    let prod_a = Uuid::now_v7();
    let prod_b = Uuid::now_v7();
    let admin = ctx.admin_pool.get().await?;
    admin
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name) \
             VALUES ($1, $2, 'SKU-A', 'Kopi Sachet'), ($1, $3, 'SKU-B', 'Teh Celup')",
            &[&ctx.tenant_a, &prod_a, &prod_b],
        )
        .await?;
    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Pengguna {
                user_id: ctx.user_a,
                name: "Kasir E2E".to_owned(),
                pin_hash: "$argon2id$v=19$m=19456,t=2,p=1$dummy$dummy".to_owned(),
                active: true,
            },
        )
        .await?;
    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Peran {
                user_id: ctx.user_a,
                role: "cashier".to_owned(),
                store_id: Some(ctx.store_a),
            },
        )
        .await?;
    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Produk {
                product_id: prod_a,
                sku: "SKU-A".to_owned(),
                name: "Kopi Sachet".to_owned(),
                active: true,
            },
        )
        .await?;
    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Harga {
                store_id: ctx.store_a,
                product_id: prod_a,
                valid_from_ms: WAKTU_MS - 1_000,
                valid_to_ms: None,
                amount_rp: 5_000,
            },
        )
        .await?;
    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Produk {
                product_id: prod_b,
                sku: "SKU-B".to_owned(),
                name: "Teh Celup".to_owned(),
                active: true,
            },
        )
        .await?;
    ctx.store
        .catat_perubahan_sync(
            ctx.tenant_a,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Harga {
                store_id: ctx.store_a,
                product_id: prod_b,
                valid_from_ms: WAKTU_MS - 1_000,
                valid_to_ms: None,
                amount_rp: 7_000,
            },
        )
        .await?;
    Ok((prod_a, prod_b))
}

async fn unduh_awal_sampai_selesai(
    ctx: &KonteksE2e,
    db: &mut Database,
    limit: usize,
) -> TestResult {
    loop {
        let req = siapkan_unduh_lanjutan(db.conn())?
            .ok_or("siapkan_unduh_lanjutan mengembalikan None saat unduh awal")?;
        let epoch_param = req.epoch.map(Uuid::from_bytes);
        let token_param = req.cursor_token.map(Uuid::from_bytes);
        let (status, bytes) = panggil_downlink(
            ctx,
            ctx.tenant_a,
            ctx.store_a,
            req.cursor,
            limit,
            epoch_param,
            token_param,
        )
        .await?;
        assert_eq!(status, StatusCode::OK, "unduh awal harus 200 OK");
        let hasil = terapkan_paket_unduh_bytes(db.conn_mut(), &bytes, SumberPaket::Online, None)?;
        match hasil {
            HasilTerapUnduh::Diterapkan { has_more, .. } => {
                if !has_more {
                    break;
                }
            }
            HasilTerapUnduh::SudahDiterapkan { .. } | HasilTerapUnduh::TidakAdaPerubahan { .. } => {
                break;
            }
        }
    }
    Ok(())
}

async fn jalankan_resync_dari_server(
    ctx: &KonteksE2e,
    db: &mut Database,
    target_epoch: Uuid,
    limit: usize,
) -> TestResult {
    mulai_atau_ulang_unduh_ulang(db.conn_mut(), *target_epoch.as_bytes())?;
    loop {
        let req = siapkan_unduh_lanjutan(db.conn())?
            .ok_or("siapkan_unduh_lanjutan mengembalikan None saat resync")?;
        assert!(
            req.sedang_unduh_ulang,
            "unduh ulang wajib berjalan dalam mode resync"
        );
        let (status, bytes) = panggil_downlink(
            ctx,
            ctx.tenant_a,
            ctx.store_a,
            req.cursor,
            limit,
            Some(target_epoch),
            req.cursor_token.map(Uuid::from_bytes),
        )
        .await?;
        assert_eq!(status, StatusCode::OK, "halaman resync harus 200 OK");
        let hasil = terapkan_paket_staging_bytes(
            db.conn_mut(),
            &bytes,
            SumberPaket::Online,
            None,
            WAKTU_MS,
        )?;
        if matches!(hasil, HasilTerapStaging::SelesaiDitukar { .. }) {
            break;
        }
    }
    Ok(())
}

fn baca_perintah_lokal(
    db: &Database,
    seq: i64,
) -> Result<KirimPerintahRequest, Box<dyn std::error::Error>> {
    let (h, b, p, hh): (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) = db.conn().query_row(
        "SELECT header, body, prev_hash, hash FROM command WHERE device_seq = ?1",
        [seq],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    Ok(KirimPerintahRequest {
        header: encode_hex(&h),
        body: encode_hex(&b),
        prev_hash: encode_hex(&p),
        hash: encode_hex(&hh),
    })
}

async fn kirim_semua_antrean_ke_server(ctx: &KonteksE2e, db: &Database) -> TestResult {
    let rencana = match ata_core::sinkron_naik::siapkan_tanya_status(
        db.conn(),
        ata_core::sinkron_naik::PemicuSinkron::SaatAplikasiDibuka,
        WAKTU_MS,
    )? {
        ata_core::sinkron_naik::HasilSiapkanTanya::Lanjut(r) => r,
        ata_core::sinkron_naik::HasilSiapkanTanya::Berhenti(_) => return Ok(()),
    };

    let status_url = format!(
        "{}/v1/devices/status?tenant_id={}&device_id={}",
        ctx.base_url, ctx.tenant_a, ctx.device_a
    );
    let resp_status = ctx.http.get(&status_url).send().await?;
    assert_eq!(resp_status.status(), StatusCode::OK);
    let body_status: BalasanStatusPerangkat = resp_status.json().await?;
    let balasan_status = BalasanStatusServer {
        device_id: *ctx.device_a.as_bytes(),
        status: StatusPerangkatServer::Active,
        last_seq: body_status.last_seq,
        durable_seq: body_status.durable_seq,
    };

    let (mut kemajuan, batch) = match terapkan_status_server_dan_ambil_batch(
        db.conn(),
        &rencana,
        Ok(balasan_status),
        WAKTU_MS,
        0,
    )? {
        HasilTerapkanStatus::Lanjut { kemajuan, batch } => (kemajuan, batch),
        HasilTerapkanStatus::Berhenti(_) => return Ok(()),
    };

    for item in batch {
        let req = baca_perintah_lokal(db, item.device_seq as i64)?;
        let resp = ctx
            .http
            .post(format!("{}/v1/commands", ctx.base_url))
            .json(&req)
            .send()
            .await?;
        let http_status = resp.status();
        let bal: BalasanPerintah = resp.json().await?;
        assert_eq!(
            http_status,
            StatusCode::OK,
            "POST /v1/commands seq={} gagal: {http_status} {bal:?}",
            item.device_seq
        );
        let status_core = match bal.status {
            StatusBalasan::Accepted => StatusBalasanServer::Accepted,
            StatusBalasan::Duplicate => StatusBalasanServer::Duplicate,
            StatusBalasan::Gap => StatusBalasanServer::Gap,
            StatusBalasan::HashMismatch => StatusBalasanServer::HashMismatch,
            StatusBalasan::Quarantined => StatusBalasanServer::Quarantined,
            StatusBalasan::DeviceRejected => StatusBalasanServer::DeviceRejected,
            StatusBalasan::UnsupportedVersion => StatusBalasanServer::UnsupportedVersion,
        };
        match terapkan_balasan_perintah(
            db.conn(),
            item.device_seq,
            kemajuan,
            Ok(BalasanKirim {
                status: status_core,
                last_seq: bal.last_seq,
                durable_seq: bal.durable_seq,
                detail: bal.detail,
            }),
            WAKTU_MS,
            0,
        )? {
            HasilTerapkanPerintah::Lanjut(k) => kemajuan = k,
            HasilTerapkanPerintah::Berhenti(_) => break,
        }
    }
    Ok(())
}

fn catat_buka_shift_dan_jual(
    db: &mut Database,
    ctx: &KonteksE2e,
    prod_id: Uuid,
    qty_milli: i64,
    paid_rp: i64,
) -> Result<(Uuid, i64), Box<dyn std::error::Error>> {
    let session_id = *Uuid::now_v7().as_bytes();
    buka_kasir(
        db,
        &InputBukaKasir {
            command_id: *Uuid::now_v7().as_bytes(),
            session_id,
            actor_user_id: *ctx.user_a.as_bytes(),
            business_date: TANGGAL_BISNIS,
            occurred_at_ms: WAKTU_MS,
            catalog_version: 1,
            opening_cash: 100_000,
        },
    )?;
    let cart_id = *Uuid::now_v7().as_bytes();
    let sale_id = Uuid::now_v7();
    let k0 = buat_keranjang(
        db,
        &InputBuatKeranjang {
            cart_id,
            sale_id: *sale_id.as_bytes(),
        },
    )?;
    let k1 = tambah_barang(
        db,
        &InputTambahBarang {
            cart_id,
            expected_revision: k0.revision,
            product_id: *prod_id.as_bytes(),
            qty_milli,
            sekarang_ms: WAKTU_MS,
        },
    )?;
    let hasil = bayar_tunai(
        db,
        &InputBayarTunai {
            command_id: *Uuid::now_v7().as_bytes(),
            payment_id: *Uuid::now_v7().as_bytes(),
            print_job_id: *Uuid::now_v7().as_bytes(),
            cart_id,
            expected_revision: k1.revision,
            actor_user_id: *ctx.user_a.as_bytes(),
            occurred_at_ms: WAKTU_MS + 1_000,
            catalog_version: 1,
            paid: paid_rp,
        },
    )?;
    Ok((sale_id, hasil.total))
}

#[tokio::test]
async fn e2e_hp_baru_mempelajari_epoch_dan_selesaikan_unduh_pertama() -> TestResult {
    let ctx = siapkan_konteks().await?;
    let hasil: TestResult = async {
        isi_katalog_awal(&ctx).await?;
        let tmp = tempdir()?;
        let mut db = siapkan_db_hp(&tmp.path().join("hp.db"), &ctx)?;

        unduh_awal_sampai_selesai(&ctx, &mut db, 2).await?;

        let (epoch_lokal, cursor_lokal, sync_done): (Option<Vec<u8>>, i64, i64) = db
            .conn()
            .query_row(
                "SELECT server_restore_epoch, sync_cursor, initial_sync_done FROM device_state WHERE one = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
        assert_eq!(sync_done, 1);
        assert_eq!(cursor_lokal, 6);
        assert_eq!(epoch_lokal.as_deref(), Some(ctx.epoch_awal.as_bytes().as_slice()));
        Ok(())
    }
    .await;
    bersihkan_konteks(&ctx).await?;
    hasil
}

#[tokio::test]
async fn e2e_simulasi_restore_rotasi_epoch_resync_dan_barang_hilang_nonaktif() -> TestResult {
    let ctx = siapkan_konteks().await?;
    let hasil: TestResult = async {
        let (_prod_a, prod_b) = isi_katalog_awal(&ctx).await?;
        let tmp = tempdir()?;
        let mut db = siapkan_db_hp(&tmp.path().join("hp.db"), &ctx)?;
        unduh_awal_sampai_selesai(&ctx, &mut db, 10).await?;

        // Simulasi restore: putar epoch ke epoch_2, hapus log > 2, tulis produk_c baru.
        let epoch_2 = buat_uuid_v4_uji()?;
        let prod_c = Uuid::now_v7();
        let admin = ctx.admin_pool.get().await?;
        admin
            .execute(
                "UPDATE sync_restore_epoch SET restore_epoch = $1, updated_at = now() WHERE one = 1",
                &[&epoch_2],
            )
            .await?;
        admin
            .execute(
                "DELETE FROM sync_change_log WHERE tenant_id = $1 AND change_seq > 2",
                &[&ctx.tenant_a],
            )
            .await?;
        admin
            .execute(
                "UPDATE sync_tenant_cursor SET last_seq = 2 WHERE tenant_id = $1",
                &[&ctx.tenant_a],
            )
            .await?;
        ctx.store
            .catat_perubahan_sync(
                ctx.tenant_a,
                OperasiSync::Upsert,
                &PerubahanAmanKasir::Produk {
                    product_id: prod_c,
                    sku: "SKU-C".to_owned(),
                    name: "Gula Pasir".to_owned(),
                    active: true,
                },
            )
            .await?;
        ctx.store
            .catat_perubahan_sync(
                ctx.tenant_a,
                OperasiSync::Upsert,
                &PerubahanAmanKasir::Harga {
                    store_id: ctx.store_a,
                    product_id: prod_c,
                    valid_from_ms: WAKTU_MS - 1_000,
                    valid_to_ms: None,
                    amount_rp: 16_000,
                },
            )
            .await?;

        let req = siapkan_unduh_lanjutan(db.conn())?.ok_or("rencana unduh kosong")?;
        let (st, body) = panggil_downlink(
            &ctx,
            ctx.tenant_a,
            ctx.store_a,
            req.cursor,
            10,
            req.epoch.map(Uuid::from_bytes),
            req.cursor_token.map(Uuid::from_bytes),
        )
        .await?;
        assert_eq!(st, StatusCode::CONFLICT);
        let json: Value = serde_json::from_slice(&body)?;
        assert_eq!(json["code"], "RESYNC_REQUIRED");
        assert_eq!(json["server_epoch"], epoch_2.to_string());

        jalankan_resync_dari_server(&ctx, &mut db, epoch_2, 2).await?;

        let active_b: i64 = db.conn().query_row(
            "SELECT active FROM product WHERE product_id = ?1",
            [prod_b.as_bytes().as_slice()],
            |r| r.get(0),
        )?;
        assert_eq!(
            active_b, 0,
            "barang yang hilang pasca-restore wajib dinonaktifkan, bukan dihapus"
        );

        let active_c: i64 = db.conn().query_row(
            "SELECT active FROM product WHERE product_id = ?1",
            [prod_c.as_bytes().as_slice()],
            |r| r.get(0),
        )?;
        assert_eq!(active_c, 1);

        let ep_lokal: Vec<u8> = db.conn().query_row(
            "SELECT server_restore_epoch FROM device_state WHERE one = 1",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(ep_lokal.as_slice(), epoch_2.as_bytes().as_slice());
        Ok(())
    }
    .await;
    bersihkan_konteks(&ctx).await?;
    hasil
}

#[tokio::test]
async fn e2e_simulasi_restore_tanpa_rotasi_epoch_terdeteksi_change_token() -> TestResult {
    let ctx = siapkan_konteks().await?;
    let hasil: TestResult = async {
        isi_katalog_awal(&ctx).await?;
        let tmp = tempdir()?;
        let mut db = siapkan_db_hp(&tmp.path().join("hp.db"), &ctx)?;
        unduh_awal_sampai_selesai(&ctx, &mut db, 10).await?;

        let admin = ctx.admin_pool.get().await?;
        admin
            .execute(
                "DELETE FROM sync_change_log WHERE tenant_id = $1 AND change_seq = 6",
                &[&ctx.tenant_a],
            )
            .await?;
        admin
            .execute(
                "UPDATE sync_tenant_cursor SET last_seq = 5 WHERE tenant_id = $1",
                &[&ctx.tenant_a],
            )
            .await?;
        let prod_baru = Uuid::now_v7();
        ctx.store
            .catat_perubahan_sync(
                ctx.tenant_a,
                OperasiSync::Upsert,
                &PerubahanAmanKasir::Produk {
                    product_id: prod_baru,
                    sku: "SKU-TOK".to_owned(),
                    name: "Beras 5kg".to_owned(),
                    active: true,
                },
            )
            .await?;

        let req = siapkan_unduh_lanjutan(db.conn())?.ok_or("rencana unduh kosong")?;
        let (st, body) = panggil_downlink(
            &ctx,
            ctx.tenant_a,
            ctx.store_a,
            req.cursor,
            10,
            req.epoch.map(Uuid::from_bytes),
            req.cursor_token.map(Uuid::from_bytes),
        )
        .await?;
        assert_eq!(st, StatusCode::CONFLICT);
        let json: Value = serde_json::from_slice(&body)?;
        assert_eq!(json["code"], "RESYNC_REQUIRED");

        jalankan_resync_dari_server(&ctx, &mut db, ctx.epoch_awal, 3).await?;
        let ada: i64 = db.conn().query_row(
            "SELECT count(*) FROM product WHERE product_id = ?1 AND active = 1",
            [prod_baru.as_bytes().as_slice()],
            |r| r.get(0),
        )?;
        assert_eq!(ada, 1);
        Ok(())
    }
    .await;
    bersihkan_konteks(&ctx).await?;
    hasil
}

#[tokio::test]
async fn e2e_jualan_saat_resync_jumlah_dan_total_rupiah_cocok() -> TestResult {
    let ctx = siapkan_konteks().await?;
    let hasil: TestResult = async {
        let (prod_a, _prod_b) = isi_katalog_awal(&ctx).await?;
        let tmp = tempdir()?;
        let mut db = siapkan_db_hp(&tmp.path().join("hp.db"), &ctx)?;
        unduh_awal_sampai_selesai(&ctx, &mut db, 10).await?;

        let epoch_2 = buat_uuid_v4_uji()?;
        let admin = ctx.admin_pool.get().await?;
        admin
            .execute(
                "UPDATE sync_restore_epoch SET restore_epoch = $1, updated_at = now() WHERE one = 1",
                &[&epoch_2],
            )
            .await?;
        ctx.store
            .catat_perubahan_sync(
                ctx.tenant_a,
                OperasiSync::Upsert,
                &PerubahanAmanKasir::Harga {
                    store_id: ctx.store_a,
                    product_id: prod_a,
                    valid_from_ms: WAKTU_MS,
                    valid_to_ms: None,
                    amount_rp: 6_000,
                },
            )
            .await?;

        // Mulai resync dan ambil hanya halaman 1 (staging terisi sebagian).
        mulai_atau_ulang_unduh_ulang(db.conn_mut(), *epoch_2.as_bytes())?;
        let req1 = siapkan_unduh_lanjutan(db.conn())?.ok_or("rencana resync halaman 1 kosong")?;
        let (st1, b1) = panggil_downlink(
            &ctx,
            ctx.tenant_a,
            ctx.store_a,
            req1.cursor,
            2,
            Some(epoch_2),
            None,
        )
        .await?;
        assert_eq!(st1, StatusCode::OK);
        let h1 = terapkan_paket_staging_bytes(
            db.conn_mut(),
            &b1,
            SumberPaket::Online,
            None,
            WAKTU_MS,
        )?;
        assert!(
            !matches!(h1, HasilTerapStaging::SelesaiDitukar { .. }),
            "halaman 1 belum boleh langsung swap"
        );

        // Jualan terjadi tepat di tengah proses resync (2 x Rp5.000 = Rp10.000).
        let (sale_id, total_rp) = catat_buka_shift_dan_jual(&mut db, &ctx, prod_a, 2_000, 10_000)?;
        assert_eq!(total_rp, 10_000);

        // Selesaikan halaman resync tersisa sampai atomic swap selesai.
        loop {
            let req = siapkan_unduh_lanjutan(db.conn())?.ok_or("rencana resync lanjut kosong")?;
            let (st, bytes) = panggil_downlink(
                &ctx,
                ctx.tenant_a,
                ctx.store_a,
                req.cursor,
                2,
                Some(epoch_2),
                req.cursor_token.map(Uuid::from_bytes),
            )
            .await?;
            assert_eq!(st, StatusCode::OK);
            let h = terapkan_paket_staging_bytes(
                db.conn_mut(),
                &bytes,
                SumberPaket::Online,
                None,
                WAKTU_MS,
            )?;
            if matches!(h, HasilTerapStaging::SelesaiDitukar { .. }) {
                break;
            }
        }

        // Kirim seluruh antrean lokal ke server.
        kirim_semua_antrean_ke_server(&ctx, &db).await?;

        let (jml_hp, total_hp): (i64, i64) = db.conn().query_row(
            "SELECT count(*), COALESCE(sum(total), 0) FROM sale WHERE sale_id = ?1",
            [sale_id.as_bytes().as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let (jml_srv, total_srv): (i64, i64) = admin
            .query_one(
                "SELECT count(*), COALESCE(sum(total), 0)::bigint FROM sale WHERE tenant_id = $1 AND sale_id = $2",
                &[&ctx.tenant_a, &sale_id],
            )
            .await
            .map(|r| (r.get(0), r.get(1)))?;
        assert_eq!(jml_hp, 1);
        assert_eq!(total_hp, total_rp);
        assert_eq!(jml_srv, jml_hp);
        assert_eq!(total_srv, total_hp);
        Ok(())
    }
    .await;
    bersihkan_konteks(&ctx).await?;
    hasil
}

#[tokio::test]
async fn e2e_penjualan_diterima_server_lalu_hilang_karena_restore_dikirim_ulang() -> TestResult {
    let ctx = siapkan_konteks().await?;
    let hasil: TestResult = async {
        let (prod_a, _prod_b) = isi_katalog_awal(&ctx).await?;
        let tmp = tempdir()?;
        let mut db = siapkan_db_hp(&tmp.path().join("hp.db"), &ctx)?;
        unduh_awal_sampai_selesai(&ctx, &mut db, 10).await?;

        // 1) HP mencatat penjualan dan mengirim ke server -> diterima (last_seq = 2, durable_seq = 0).
        let (sale_id, total_rp) = catat_buka_shift_dan_jual(&mut db, &ctx, prod_a, 3_000, 15_000)?;
        kirim_semua_antrean_ke_server(&ctx, &db).await?;
        let st_sebelum = baca_status_sinkron_lokal(db.conn())?;
        assert_eq!(st_sebelum.sent_seq, 2);
        assert_eq!(st_sebelum.durable_seq, 0);

        // 2) Simulasi restore: penjualan yang sudah diterima server hilang (server kembali ke seq = 0).
        let admin = ctx.admin_pool.get().await?;
        for tabel in [
            "payment_event",
            "payment_ref",
            "payment",
            "sale_line",
            "sale",
            "cash_session",
            "command_log",
        ] {
            admin
                .execute(
                    &format!("DELETE FROM {tabel} WHERE tenant_id = $1"),
                    &[&ctx.tenant_a],
                )
                .await?;
        }
        admin
            .execute(
                "UPDATE device SET last_seq = 0, last_hash = NULL WHERE tenant_id = $1 AND device_id = $2",
                &[&ctx.tenant_a, &ctx.device_a],
            )
            .await?;

        let ada_setelah_restore: i64 = admin
            .query_one(
                "SELECT count(*) FROM sale WHERE tenant_id = $1 AND sale_id = $2",
                &[&ctx.tenant_a, &sale_id],
            )
            .await?
            .get(0);
        assert_eq!(
            ada_setelah_restore, 0,
            "simulasi restore harus menghapus penjualan di server"
        );

        // 3) HP bertanya status, memundurkan sent_seq karena server.last_seq (0) < lokal.sent_seq (2),
        //    lalu mengirim ulang dari antrean lokal `command` (aman selama durable_seq == 0).
        kirim_semua_antrean_ke_server(&ctx, &db).await?;

        let (jml_srv, total_srv): (i64, i64) = admin
            .query_one(
                "SELECT count(*), COALESCE(sum(total), 0)::bigint FROM sale WHERE tenant_id = $1 AND sale_id = $2",
                &[&ctx.tenant_a, &sale_id],
            )
            .await
            .map(|r| (r.get(0), r.get(1)))?;
        assert_eq!(
            jml_srv, 1,
            "penjualan yang hilang pasca-restore wajib kembali terkirim"
        );
        assert_eq!(total_srv, total_rp);
        Ok(())
    }
    .await;
    bersihkan_konteks(&ctx).await?;
    hasil
}

#[tokio::test]
async fn e2e_isolasi_tenant_dan_tanpa_bocor_harga_beli() -> TestResult {
    let ctx = siapkan_konteks().await?;
    let hasil: TestResult = async {
        isi_katalog_awal(&ctx).await?;
        let prod_b_tenant = Uuid::now_v7();
        ctx.store
            .catat_perubahan_sync(
                ctx.tenant_b,
                OperasiSync::Upsert,
                &PerubahanAmanKasir::Produk {
                    product_id: prod_b_tenant,
                    sku: "RAHASIA-TENANT-B".to_owned(),
                    name: "Barang Rahasia Toko B".to_owned(),
                    active: true,
                },
            )
            .await?;

        let (st, bytes) =
            panggil_downlink(&ctx, ctx.tenant_a, ctx.store_a, 0, 50, None, None).await?;
        assert_eq!(st, StatusCode::OK);
        let teks_lossy = String::from_utf8_lossy(&bytes);
        assert!(
            !teks_lossy.contains("RAHASIA-TENANT-B"),
            "data tenant B tidak boleh bocor ke unduhan tenant A"
        );
        assert!(
            !teks_lossy.contains("unit_cost") && !teks_lossy.contains("avg_cost"),
            "kolom harga beli tidak boleh bocor ke perangkat kasir (BUG-0007)"
        );

        let (st_b, bytes_b) =
            panggil_downlink(&ctx, ctx.tenant_b, ctx.store_b, 0, 50, None, None).await?;
        assert_eq!(st_b, StatusCode::OK);
        let teks_b = String::from_utf8_lossy(&bytes_b);
        assert!(
            teks_b.contains("RAHASIA-TENANT-B"),
            "tenant B wajib tetap bisa mengunduh datanya sendiri"
        );
        Ok(())
    }
    .await;
    bersihkan_konteks(&ctx).await?;
    hasil
}

struct KoneksiPgInfo {
    user: String,
    password: String,
    host: String,
    port: String,
    dbname: String,
}

fn urai_url_postgres(url: &str) -> Result<KoneksiPgInfo, Box<dyn std::error::Error>> {
    let tanpa_skema = url
        .strip_prefix("postgres://")
        .or_else(|| url.strip_prefix("postgresql://"))
        .ok_or("URL PostgreSQL wajib berawalan postgres:// atau postgresql://")?;
    let (utama, _) = tanpa_skema.split_once('?').unwrap_or((tanpa_skema, ""));
    let (kredensial, host_dan_db) = utama
        .split_once('@')
        .ok_or("URL PostgreSQL wajib mengandung @")?;
    let (user, password) = kredensial
        .split_once(':')
        .ok_or("URL PostgreSQL wajib mengandung user:password")?;
    let (host_port, dbname) = host_dan_db
        .split_once('/')
        .ok_or("URL PostgreSQL wajib mengandung /dbname")?;
    let (host, port) = host_port.split_once(':').unwrap_or((host_port, "5432"));
    Ok(KoneksiPgInfo {
        user: user.to_owned(),
        password: password.to_owned(),
        host: host.to_owned(),
        port: port.to_owned(),
        dbname: dbname.to_owned(),
    })
}

fn ganti_nama_db_url(url: &str, db_baru: &str) -> Result<String, Box<dyn std::error::Error>> {
    let (tanpa_query, query) = match url.split_once('?') {
        Some((a, b)) => (a, Some(b)),
        None => (url, None),
    };
    let idx_slash = tanpa_query
        .rfind('/')
        .ok_or("URL PostgreSQL tidak memiliki pemisah nama database")?;
    let mut hasil = format!("{}/{}", &tanpa_query[..idx_slash], db_baru);
    if let Some(q) = query {
        hasil.push('?');
        hasil.push_str(q);
    }
    Ok(hasil)
}

fn buat_perintah_pg(
    alat: &str,
    container: Option<&str>,
    password: Option<&str>,
) -> std::process::Command {
    let mut cmd = match container {
        Some(cid) => {
            let mut c = std::process::Command::new("docker");
            c.arg("exec").arg("-i");
            if password.is_some() {
                c.arg("-e").arg("PGPASSWORD");
            }
            c.arg(cid).arg(alat);
            c
        }
        None => std::process::Command::new(alat),
    };
    if let Some(pw) = password {
        cmd.env("PGPASSWORD", pw);
    }
    cmd
}

fn pastikan_alat_pg19(alat: &str, container: Option<&str>) -> TestResult {
    let out = buat_perintah_pg(alat, container, None)
        .arg("--version")
        .output()
        .map_err(|e| format!("{alat} tidak ditemukan / gagal dijalankan: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{alat} --version gagal: {err}").into());
    }
    let versi = String::from_utf8_lossy(&out.stdout);
    let baris = versi.trim();
    if !baris.contains(") 19.") && !baris.contains(") 19 ") && !baris.ends_with(") 19") {
        return Err(format!("{alat} wajib versi 19, ditemukan: '{baris}'").into());
    }
    Ok(())
}

fn jalankan_pg_dump_19(
    info: &KoneksiPgInfo,
    container: Option<&str>,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let host_target = if container.is_some() {
        "127.0.0.1"
    } else {
        &info.host
    };
    let out = buat_perintah_pg("pg_dump", container, Some(&info.password))
        .args([
            "-h",
            host_target,
            "-p",
            &info.port,
            "-U",
            &info.user,
            "-d",
            &info.dbname,
            "-Fc",
            "--no-comments",
        ])
        .output()
        .map_err(|e| format!("gagal menjalankan pg_dump 19: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("pg_dump 19 gagal: {err}").into());
    }
    if out.stdout.is_empty() {
        return Err("hasil pg_dump 19 kosong".into());
    }
    Ok(out.stdout)
}

fn jalankan_pg_restore_19(
    info: &KoneksiPgInfo,
    db_tujuan: &str,
    dump_bytes: &[u8],
    container: Option<&str>,
) -> TestResult {
    use std::io::Write;
    use std::process::Stdio;

    let host_target = if container.is_some() {
        "127.0.0.1"
    } else {
        &info.host
    };
    let mut child = buat_perintah_pg("pg_restore", container, Some(&info.password))
        .args([
            "-h",
            host_target,
            "-p",
            &info.port,
            "-U",
            &info.user,
            "-d",
            db_tujuan,
            "--exit-on-error",
            "--no-comments",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("gagal menjalankan pg_restore 19: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(dump_bytes)?;
    } else {
        return Err("stdin pg_restore 19 tidak tersedia".into());
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("pg_restore 19 gagal: {err}").into());
    }
    Ok(())
}

fn jual_di_shift_terbuka(
    db: &mut Database,
    ctx: &KonteksE2e,
    prod_id: Uuid,
    qty_milli: i64,
    paid_rp: i64,
    occurred_at_ms: i64,
) -> Result<(Uuid, i64), Box<dyn std::error::Error>> {
    let cart_id = *Uuid::now_v7().as_bytes();
    let sale_id = Uuid::now_v7();
    let k0 = buat_keranjang(
        db,
        &InputBuatKeranjang {
            cart_id,
            sale_id: *sale_id.as_bytes(),
        },
    )?;
    let k1 = tambah_barang(
        db,
        &InputTambahBarang {
            cart_id,
            expected_revision: k0.revision,
            product_id: *prod_id.as_bytes(),
            qty_milli,
            sekarang_ms: occurred_at_ms,
        },
    )?;
    let hasil = bayar_tunai(
        db,
        &InputBayarTunai {
            command_id: *Uuid::now_v7().as_bytes(),
            payment_id: *Uuid::now_v7().as_bytes(),
            print_job_id: *Uuid::now_v7().as_bytes(),
            cart_id,
            expected_revision: k1.revision,
            actor_user_id: *ctx.user_a.as_bytes(),
            occurred_at_ms,
            catalog_version: 1,
            paid: paid_rp,
        },
    )?;
    Ok((sale_id, hasil.total))
}

async fn verifikasi_penjualan_penuh_hp_vs_server(
    db: &Database,
    admin: &deadpool_postgres::Client,
    tenant_id: Uuid,
    device_id: Uuid,
    expected_count: usize,
) -> TestResult {
    let mut stmt = db
        .conn()
        .prepare("SELECT device_seq, receipt_no, total FROM sale ORDER BY device_seq ASC")?;
    let lokal_rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut lokal_sales = Vec::new();
    for r in lokal_rows {
        lokal_sales.push(r?);
    }
    assert_eq!(lokal_sales.len(), expected_count);

    let (lokal_paid_sum, lokal_change_sum): (i64, i64) = db.conn().query_row(
        "SELECT COALESCE(SUM(paid), 0), COALESCE(SUM(change_due), 0) FROM sale",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let srv_sales_rows = admin
        .query(
            "SELECT device_seq, receipt_no, total \
             FROM sale \
             WHERE tenant_id = $1 AND device_id = $2 \
             ORDER BY device_seq ASC",
            &[&tenant_id, &device_id],
        )
        .await?;
    let srv_sales: Vec<(i64, String, i64)> = srv_sales_rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();

    assert_eq!(
        lokal_sales, srv_sales,
        "daftar (device_seq, receipt_no, total) HP != server hasil restore"
    );

    let lokal_total_sum: i64 = lokal_sales.iter().map(|(_, _, t)| *t).sum();
    let srv_total_sum: i64 = srv_sales.iter().map(|(_, _, t)| *t).sum();
    assert_eq!(lokal_total_sum, srv_total_sum, "SUM(total) HP != server");
    assert_eq!(
        lokal_paid_sum - lokal_change_sum,
        srv_total_sum,
        "SUM(paid - change_due) HP != SUM(total) server"
    );

    let srv_pay_row = admin
        .query_one(
            "SELECT COUNT(*)::bigint, COALESCE(SUM(amount), 0)::bigint \
             FROM payment \
             WHERE tenant_id = $1 AND session_id IN ( \
               SELECT session_id FROM cash_session WHERE tenant_id = $1 AND device_id = $2 \
             )",
            &[&tenant_id, &device_id],
        )
        .await?;
    let srv_pay_count: i64 = srv_pay_row.get(0);
    let srv_pay_sum: i64 = srv_pay_row.get(1);
    assert_eq!(
        srv_pay_count,
        lokal_sales.len() as i64,
        "jumlah payment di server != jumlah sale HP"
    );
    assert_eq!(
        srv_pay_sum, lokal_total_sum,
        "SUM(payment.amount) di server != SUM(total) HP"
    );
    Ok(())
}

/// Uji end-to-end dengan **`pg_dump` dan `pg_restore` versi 19 asli** untuk tugas `4.3`:
/// jual → kirim → `pg_dump` → jual lagi & ubah harga → kirim → `pg_restore` ke DB kosong →
/// putar `ATA_RESTORE_EPOCH` → nyalakan server ke DB hasil restore → HP sinkron & jual saat
/// unduh ulang → cocokkan penuh seluruh penjualan, `payment`, dan harga aktif HP vs server.
///
/// Catatan kejujuran: tes ini **belum menguji backup produksi** (WAL/PITR/replikasi/storage luar),
/// dan **`BUG-0062` tetap terbuka** sampai tugas `5.5`.
#[tokio::test]
async fn e2e_pg_dump_dan_pg_restore_19_penuh_rekonsiliasi() -> TestResult {
    let container_env = env::var("ATA_PG_CONTAINER").ok().filter(|s| !s.is_empty());
    let container = container_env.as_deref();
    // Wajib gagal bila pg_dump / pg_restore tidak tersedia atau bukan versi 19.
    pastikan_alat_pg19("pg_dump", container)?;
    pastikan_alat_pg19("pg_restore", container)?;

    let admin_url = env::var("ATA_TEST_ADMIN_URL")
        .map_err(|_| "ATA_TEST_ADMIN_URL wajib diisi saat menjalankan pg-tests")?;
    let app_url = env::var("ATA_TEST_APP_URL")
        .map_err(|_| "ATA_TEST_APP_URL wajib diisi saat menjalankan pg-tests")?;
    let admin_info = urai_url_postgres(&admin_url)?;

    let sufiks = &Uuid::now_v7().simple().to_string()[..12];
    let db_restore_name = format!("ata_restore_e2e_{sufiks}");
    let restore_admin_url = ganti_nama_db_url(&admin_url, &db_restore_name)?;
    let restore_app_url = ganti_nama_db_url(&app_url, &db_restore_name)?;

    let ctx = siapkan_konteks().await?;
    let hasil: TestResult = async {
        // 1) Siapkan katalog awal (termasuk baris tabel price agar harga server & HP sama-sama teruji).
        let (prod_a, _prod_b) = isi_katalog_awal(&ctx).await?;
        let admin_src = ctx.admin_pool.get().await?;
        admin_src
            .execute(
                "INSERT INTO price (tenant_id, store_id, product_id, valid_at, amount) \
                 VALUES ($1, $2, $3, tstzrange(to_timestamp($4::double precision / 1000.0), NULL, '[)'), 5000)",
                &[&ctx.tenant_a, &ctx.store_a, &prod_a, &(WAKTU_MS - 1_000)],
            )
            .await?;

        let tmp = tempdir()?;
        let mut db = siapkan_db_hp(&tmp.path().join("hp_pg_restore.db"), &ctx)?;
        unduh_awal_sampai_selesai(&ctx, &mut db, 10).await?;

        // Buka 1 shift kasir lalu catat Tx 1 (Rp5.000) dan kirim ke server.
        let session_id = *Uuid::now_v7().as_bytes();
        buka_kasir(
            &mut db,
            &InputBukaKasir {
                command_id: *Uuid::now_v7().as_bytes(),
                session_id,
                actor_user_id: *ctx.user_a.as_bytes(),
                business_date: TANGGAL_BISNIS,
                occurred_at_ms: WAKTU_MS,
                catalog_version: 1,
                opening_cash: 100_000,
            },
        )?;
        let (_s1, t1) = jual_di_shift_terbuka(&mut db, &ctx, prod_a, 1_000, 5_000, WAKTU_MS + 100)?;
        assert_eq!(t1, 5_000);
        kirim_semua_antrean_ke_server(&ctx, &db).await?;

        // 2) Backup database sumber dengan pg_dump versi 19 asli.
        let dump_bytes = jalankan_pg_dump_19(&admin_info, container)?;

        // 3) Sesudah backup: catat Tx 2 (Rp10.000), kirim ke server, lalu ubah harga jadi Rp7.500.
        let (_s2, t2) = jual_di_shift_terbuka(&mut db, &ctx, prod_a, 2_000, 10_000, WAKTU_MS + 2_000)?;
        assert_eq!(t2, 10_000);
        kirim_semua_antrean_ke_server(&ctx, &db).await?;

        let waktu_ubah_harga = WAKTU_MS + 5_000;
        admin_src
            .execute(
                "UPDATE price SET valid_at = tstzrange(lower(valid_at), to_timestamp($4::double precision / 1000.0), '[)') \
                 WHERE tenant_id = $1 AND store_id = $2 AND product_id = $3 AND upper(valid_at) IS NULL",
                &[&ctx.tenant_a, &ctx.store_a, &prod_a, &waktu_ubah_harga],
            )
            .await?;
        admin_src
            .execute(
                "INSERT INTO price (tenant_id, store_id, product_id, valid_at, amount) \
                 VALUES ($1, $2, $3, tstzrange(to_timestamp($4::double precision / 1000.0), NULL, '[)'), 7500)",
                &[&ctx.tenant_a, &ctx.store_a, &prod_a, &waktu_ubah_harga],
            )
            .await?;
        ctx.store
            .catat_perubahan_sync(
                ctx.tenant_a,
                OperasiSync::Upsert,
                &PerubahanAmanKasir::Harga {
                    store_id: ctx.store_a,
                    product_id: prod_a,
                    valid_from_ms: waktu_ubah_harga,
                    valid_to_ms: None,
                    amount_rp: 7_500,
                },
            )
            .await?;

        // HP mengunduh perubahan harga pasca-backup (sekarang HP melihat Rp7.500).
        unduh_awal_sampai_selesai(&ctx, &mut db, 10).await?;
        let harga_hp_sebelum_restore: i64 = db.conn().query_row(
            "SELECT amount FROM price WHERE product_id = ?1 ORDER BY valid_from DESC LIMIT 1",
            [prod_a.as_bytes().as_slice()],
            |r| r.get(0),
        )?;
        assert_eq!(harga_hp_sebelum_restore, 7_500);

        // 4) Buat database kosong baru lalu restore dengan pg_restore versi 19 asli.
        admin_src
            .execute(
                &format!("CREATE DATABASE {db_restore_name} OWNER {}", admin_info.user),
                &[],
            )
            .await?;
        jalankan_pg_restore_19(&admin_info, &db_restore_name, &dump_bytes, container)?;

        // 5) Putar ATA_RESTORE_EPOCH dan nyalakan server baru menghadap DB hasil restore.
        let mut r_adm_cfg = Config::new();
        r_adm_cfg.url = Some(restore_admin_url);
        let restore_admin_pool = r_adm_cfg.create_pool(Some(Runtime::Tokio1), NoTls)?;

        let mut r_app_cfg = Config::new();
        r_app_cfg.url = Some(restore_app_url);
        let restore_app_pool = r_app_cfg.create_pool(Some(Runtime::Tokio1), NoTls)?;

        let epoch_2 = buat_uuid_v4_uji()?;
        let hasil_guard =
            ata_server::restore_epoch::periksa_dan_sinkronkan_restore_epoch(&restore_app_pool, epoch_2)
                .await?;
        assert_eq!(hasil_guard.epoch_aktif, epoch_2);
        assert!(hasil_guard.diperbarui);

        let restore_store = Arc::new(StorePg::baru(restore_app_pool));
        let restore_router = buat_router(Arc::clone(&restore_store));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            let _ = axum::serve(listener, restore_router).await;
        });
        let ctx_restore = KonteksE2e {
            admin_pool: restore_admin_pool,
            store: restore_store,
            base_url: format!("http://{addr}"),
            http: ctx.http.clone(),
            epoch_awal: epoch_2,
            tenant_a: ctx.tenant_a,
            store_a: ctx.store_a,
            user_a: ctx.user_a,
            device_a: ctx.device_a,
            tenant_b: ctx.tenant_b,
            store_b: ctx.store_b,
        };

        // 6) HP menghubungi server hasil restore -> wajib mendapat 409 RESYNC_REQUIRED.
        let req_cek = siapkan_unduh_lanjutan(db.conn())?.ok_or("rencana cek downlink kosong")?;
        let (st_409, body_409) = panggil_downlink(
            &ctx_restore,
            ctx_restore.tenant_a,
            ctx_restore.store_a,
            req_cek.cursor,
            10,
            req_cek.epoch.map(Uuid::from_bytes),
            req_cek.cursor_token.map(Uuid::from_bytes),
        )
        .await?;
        assert_eq!(st_409, StatusCode::CONFLICT);
        let json_409: Value = serde_json::from_slice(&body_409)?;
        assert_eq!(json_409["code"], "RESYNC_REQUIRED");
        assert_eq!(json_409["server_epoch"], epoch_2.to_string());

        // Mulai unduh ulang & ambil halaman 1 (staging terisi sebagian).
        mulai_atau_ulang_unduh_ulang(db.conn_mut(), *epoch_2.as_bytes())?;
        let req1 = siapkan_unduh_lanjutan(db.conn())?.ok_or("rencana resync 1 kosong")?;
        let (st1, b1) = panggil_downlink(
            &ctx_restore,
            ctx_restore.tenant_a,
            ctx_restore.store_a,
            req1.cursor,
            2,
            Some(epoch_2),
            None,
        )
        .await?;
        assert_eq!(st1, StatusCode::OK);
        let h1 = terapkan_paket_staging_bytes(
            db.conn_mut(),
            &b1,
            SumberPaket::Online,
            None,
            WAKTU_MS + 10_000,
        )?;
        assert!(!matches!(h1, HasilTerapStaging::SelesaiDitukar { .. }));

        // 7) Catat Tx 3 DI TENGAH unduh ulang (3 x Rp7.500 = Rp22.500; ketiga transaksi beda nominal).
        let (_s3, t3) =
            jual_di_shift_terbuka(&mut db, &ctx, prod_a, 3_000, 25_000, WAKTU_MS + 11_000)?;
        assert_eq!(t3, 22_500);

        // Selesaikan seluruh halaman unduh ulang sampai atomic swap selesai.
        loop {
            let req = siapkan_unduh_lanjutan(db.conn())?.ok_or("rencana resync lanjut kosong")?;
            let (st, bytes) = panggil_downlink(
                &ctx_restore,
                ctx_restore.tenant_a,
                ctx_restore.store_a,
                req.cursor,
                2,
                Some(epoch_2),
                req.cursor_token.map(Uuid::from_bytes),
            )
            .await?;
            assert_eq!(st, StatusCode::OK);
            let h = terapkan_paket_staging_bytes(
                db.conn_mut(),
                &bytes,
                SumberPaket::Online,
                None,
                WAKTU_MS + 12_000,
            )?;
            if matches!(h, HasilTerapStaging::SelesaiDitukar { .. }) {
                break;
            }
        }

        // 8) HP mengirim ulang antrean (Tx 2 yang hilang akibat restore + Tx 3 saat resync).
        kirim_semua_antrean_ke_server(&ctx_restore, &db).await?;

        // 9) Verifikasi penuh: seluruh penjualan (nomor struk, total, jumlah, payment) HP == server.
        let restore_admin = ctx_restore.admin_pool.get().await?;
        verifikasi_penjualan_penuh_hp_vs_server(
            &db,
            &restore_admin,
            ctx_restore.tenant_a,
            ctx_restore.device_a,
            3,
        )
        .await?;

        // 10) Verifikasi harga aktif di HP sama dengan server hasil restore (kembali ke Rp5.000).
        let harga_hp_akhir: i64 = db.conn().query_row(
            "SELECT amount FROM price WHERE product_id = ?1 ORDER BY valid_from DESC LIMIT 1",
            [prod_a.as_bytes().as_slice()],
            |r| r.get(0),
        )?;
        let harga_srv_akhir: i64 = restore_admin
            .query_one(
                "SELECT amount FROM price \
                 WHERE tenant_id = $1 AND store_id = $2 AND product_id = $3 AND upper(valid_at) IS NULL",
                &[&ctx_restore.tenant_a, &ctx_restore.store_a, &prod_a],
            )
            .await?
            .get(0);
        assert_eq!(harga_srv_akhir, 5_000);
        assert_eq!(
            harga_hp_akhir, harga_srv_akhir,
            "harga aktif di HP wajib kembali sama dengan server hasil restore"
        );

        drop(restore_admin);
        drop(ctx_restore);
        Ok(())
    }
    .await;

    // Selalu bersihkan database hasil restore sementara dan fixture sumber.
    if let Ok(adm) = ctx.admin_pool.get().await {
        let _ = adm
            .execute(
                &format!("DROP DATABASE IF EXISTS {db_restore_name} WITH (FORCE)"),
                &[],
            )
            .await;
    }
    bersihkan_konteks(&ctx).await?;
    hasil
}
