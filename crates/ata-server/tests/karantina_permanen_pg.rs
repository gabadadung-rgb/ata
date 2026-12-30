//! Tes integrasi PostgreSQL 19 untuk `BUG-0013` (karantina error permanen,
//! `SAVEPOINT`, `UNSUPPORTED_VERSION`, deteksi partisi hilang lintas bahasa,
//! dan pengiriman ulang nomor yang sudah dilewati).
//!
//! Dijalankan dengan `--test-threads=1` karena salah satu tes melepas dan
//! memasang kembali partisi `command_log` atau `outbox` sementara:
//!   `cargo test -p ata-server --test karantina_permanen_pg --features pg-tests -- --test-threads=1`

use ata_core::perintah::{
    CommandHeader, CommandType, PaymentMethod, PerintahTersandi, SaleCompleteBody, SaleLine,
    SalePayment, SessionCloseBody, SessionOpenBody, VERSI_FORMAT_V1, buat_perintah, hash_awal,
    hitung_hash,
};
use ata_server::handler::buat_router;
use ata_server::proto_api::{BalasanPerintah, KirimPerintahRequest, StatusBalasan, encode_hex};
use ata_server::store::StorePg;
use axum_server::tls_rustls::RustlsConfig;
use deadpool_postgres::{Config, Runtime};
use prost::Message;
use reqwest::StatusCode;
use std::env;
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_postgres::NoTls;
use uuid::Uuid;

struct ServerUji {
    base_url: String,
    client_http: reqwest::Client,
    admin: tokio_postgres::Client,
    handle: axum_server::Handle<SocketAddr>,
    _tmpdir: TempDir,
}

async fn jalankan_server_uji() -> ServerUji {
    let admin_url = env::var("ATA_TEST_ADMIN_URL")
        .expect("ATA_TEST_ADMIN_URL wajib diset untuk tes integrasi PG 19");
    let app_url = env::var("ATA_TEST_APP_URL")
        .expect("ATA_TEST_APP_URL wajib diset untuk tes integrasi PG 19");

    let (admin, admin_conn) = tokio_postgres::connect(&admin_url, NoTls)
        .await
        .expect("gagal konek admin ke PostgreSQL 19");
    tokio::spawn(async move {
        if let Err(err) = admin_conn.await {
            eprintln!("koneksi admin terputus: {err}");
        }
    });

    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])
        .expect("gagal membuat sertifikat TLS uji");
    let cert_pem = cert.cert.pem();
    let key_pem = cert.signing_key.serialize_pem();
    let cert_der = cert.cert.der().to_vec();

    let tmpdir = tempfile::tempdir().expect("gagal membuat tempdir TLS");
    let cert_path = tmpdir.path().join("cert.pem");
    let key_path = tmpdir.path().join("key.pem");
    std::fs::write(&cert_path, &cert_pem).expect("gagal menulis cert.pem");
    std::fs::write(&key_path, &key_pem).expect("gagal menulis key.pem");

    let mut cfg = Config::new();
    cfg.url = Some(app_url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .expect("gagal membuat pool ata_app");

    let tls_config = RustlsConfig::from_pem_file(&cert_path, &key_path)
        .await
        .expect("gagal memuat RustlsConfig");

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("gagal bind port acak");
    let std_listener = listener
        .into_std()
        .expect("gagal konversi listener ke std::net::TcpListener");
    let addr = std_listener
        .local_addr()
        .expect("gagal membaca alamat lokal listener");

    let store = Arc::new(StorePg::baru(pool));
    let app = buat_router(store);
    let handle = axum_server::Handle::new();
    let handle_srv = handle.clone();

    tokio::spawn(async move {
        if let Err(err) = axum_server::from_tcp_rustls(std_listener, tls_config)
            .expect("gagal membuat server TLS")
            .handle(handle_srv)
            .serve(app.into_make_service())
            .await
        {
            eprintln!("server HTTPS uji berhenti: {err}");
        }
    });

    let req_cert =
        reqwest::Certificate::from_der(&cert_der).expect("gagal membuat reqwest::Certificate");
    let client_http = reqwest::Client::builder()
        .add_root_certificate(req_cert)
        .build()
        .expect("gagal membuat HTTP client TLS");

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    ServerUji {
        base_url: format!("https://{addr}"),
        client_http,
        admin,
        handle,
        _tmpdir: tmpdir,
    }
}

struct Fixture {
    tenant_id: Uuid,
    store_id: Uuid,
    device_id: Uuid,
    user_id: Uuid,
    product_id: Uuid,
    tgl_yyyymmdd: u32,
    tgl_iso: String,
    now_ms: i64,
}

async fn siapkan_fixture(admin: &tokio_postgres::Client, suffix: &str) -> Fixture {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let user_id = Uuid::now_v7();
    let product_id = Uuid::now_v7();
    let pubkey: Vec<u8> = vec![0x42; 32];

    let row_tgl = admin
        .query_one(
            "SELECT to_char(now() AT TIME ZONE 'UTC', 'YYYYMMDD')::int, \
                    to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD'), \
                    (extract(epoch from now()) * 1000)::bigint",
            &[],
        )
        .await
        .expect("gagal membaca tanggal UTC dari PG");
    let tgl_i32: i32 = row_tgl.get(0);
    let tgl_iso: String = row_tgl.get(1);
    let now_ms: i64 = row_tgl.get(2);
    let tgl_yyyymmdd = u32::try_from(tgl_i32).expect("tanggal UTC negatif");

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
            &[&tenant_id, &format!("Toko Karantina {suffix}")],
        )
        .await
        .expect("gagal insert tenant");
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &format!("KRN{suffix}")],
        )
        .await
        .expect("gagal insert store");
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status) \
             VALUES ($1, $2, $3, $4, $5, 'active')",
            &[
                &tenant_id,
                &device_id,
                &store_id,
                &format!("D{suffix}"),
                &pubkey,
            ],
        )
        .await
        .expect("gagal insert device");
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Kasir Uji', true)",
            &[&tenant_id, &user_id],
        )
        .await
        .expect("gagal insert app_user");
    admin
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name) VALUES ($1, $2, $3, 'Kopi Uji')",
            &[&tenant_id, &product_id, &format!("SKU-{suffix}")],
        )
        .await
        .expect("gagal insert product");

    Fixture {
        tenant_id,
        store_id,
        device_id,
        user_id,
        product_id,
        tgl_yyyymmdd,
        tgl_iso,
        now_ms,
    }
}

fn buat_header(
    fx: &Fixture,
    seq: u64,
    cmd_type: i32,
    tgl: u32,
    format_version: u32,
) -> CommandHeader {
    CommandHeader {
        format_version,
        tenant_id: fx.tenant_id.as_bytes().to_vec(),
        store_id: fx.store_id.as_bytes().to_vec(),
        device_id: fx.device_id.as_bytes().to_vec(),
        device_seq: seq,
        command_id: Uuid::now_v7().as_bytes().to_vec(),
        command_type: cmd_type,
        occurred_at_ms: fx.now_ms,
        business_date: tgl,
        catalog_version: 1,
        actor_user_id: fx.user_id.as_bytes().to_vec(),
    }
}

fn ke_req(p: &PerintahTersandi) -> KirimPerintahRequest {
    KirimPerintahRequest {
        header: encode_hex(&p.header),
        body: encode_hex(&p.body),
        prev_hash: encode_hex(&p.prev_hash),
        hash: encode_hex(&p.hash),
    }
}

fn buat_perintah_mentah(
    header: &CommandHeader,
    body_bytes: Vec<u8>,
    prev: [u8; 32],
) -> PerintahTersandi {
    let header_bytes = header.encode_to_vec();
    let hash = hitung_hash(&prev, &header_bytes, &body_bytes).expect("hitung hash gagal");
    PerintahTersandi {
        header: header_bytes,
        body: body_bytes,
        prev_hash: prev,
        hash,
    }
}

async fn kirim_cmd(srv: &ServerUji, p: &PerintahTersandi) -> (StatusCode, serde_json::Value) {
    let res = srv
        .client_http
        .post(format!("{}/v1/commands", srv.base_url))
        .json(&ke_req(p))
        .send()
        .await
        .expect("gagal POST /v1/commands");
    let status = res.status();
    let val: serde_json::Value = res.json().await.expect("balasan bukan JSON valid");
    (status, val)
}

fn parse_balasan(val: &serde_json::Value) -> BalasanPerintah {
    serde_json::from_value(val.clone()).expect("balasan bukan BalasanPerintah valid")
}

#[tokio::test]
async fn bug0013_provider_ref_ganda_savepoint_dan_antrean_jalan_lagi() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "DUP1").await;
    let session_id = Uuid::now_v7();
    let prev0 = hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes());

    // 1) SESSION_OPEN
    let p1 = buat_perintah(
        &buat_header(
            &fx,
            1,
            CommandType::SessionOpen as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        &SessionOpenBody {
            session_id: session_id.as_bytes().to_vec(),
            opening_cash: 100_000,
        },
        prev0,
    )
    .expect("buat SESSION_OPEN gagal");
    let (st, v) = kirim_cmd(&srv, &p1).await;
    assert_eq!(st, StatusCode::OK, "balasan: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Accepted);

    // 2) SALE_COMPLETE QRIS pertama (provider_ref = "REF-DUP-001")
    let sale1_id = Uuid::now_v7();
    let p2 = buat_perintah(
        &buat_header(
            &fx,
            2,
            CommandType::SaleComplete as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        &SaleCompleteBody {
            sale_id: sale1_id.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: "KRN-01".to_owned(),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: fx.product_id.as_bytes().to_vec(),
                name: "Kopi Uji".to_owned(),
                qty_milli: 1_000,
                unit_price: 20_000,
                discount: 0,
                tax: 0,
                locked_subtotal_rp: None,
                unit_id: None,
                unit_name: None,
                conversion_milli: None,
            }],
            payments: vec![SalePayment {
                payment_id: Uuid::now_v7().as_bytes().to_vec(),
                method: PaymentMethod::Qris as i32,
                amount: 20_000,
                provider: "QRIS_UJI".to_owned(),
                provider_ref: "REF-DUP-001".to_owned(),
            }],
            total: 20_000,
            paid: 20_000,
            change_due: 0,
            cart_discount: 0,
        },
        p1.hash,
    )
    .expect("buat SALE 1 gagal");
    let (st, v) = kirim_cmd(&srv, &p2).await;
    assert_eq!(st, StatusCode::OK, "balasan: {v}");

    // 3) SALE_COMPLETE QRIS kedua dengan provider_ref ganda -> WAJIB 422 QUARANTINED tanpa data setengah jadi.
    let sale2_id = Uuid::now_v7();
    let p3 = buat_perintah(
        &buat_header(
            &fx,
            3,
            CommandType::SaleComplete as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        &SaleCompleteBody {
            sale_id: sale2_id.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: "KRN-02".to_owned(),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: fx.product_id.as_bytes().to_vec(),
                name: "Kopi Uji".to_owned(),
                qty_milli: 2_000,
                unit_price: 20_000,
                discount: 0,
                tax: 0,
                locked_subtotal_rp: None,
                unit_id: None,
                unit_name: None,
                conversion_milli: None,
            }],
            payments: vec![SalePayment {
                payment_id: Uuid::now_v7().as_bytes().to_vec(),
                method: PaymentMethod::Qris as i32,
                amount: 40_000,
                provider: "QRIS_UJI".to_owned(),
                provider_ref: "REF-DUP-001".to_owned(),
            }],
            total: 40_000,
            paid: 40_000,
            change_due: 0,
            cart_discount: 0,
        },
        p2.hash,
    )
    .expect("buat SALE 2 gagal");
    let (st, v) = kirim_cmd(&srv, &p3).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    let bal3 = parse_balasan(&v);
    assert_eq!(bal3.status, StatusBalasan::Quarantined);
    assert_eq!(bal3.last_seq, 2);

    // Pastikan tidak ada data setengah tersimpan untuk sale2_id dan command_log seq=3.
    let c_sale: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM sale WHERE tenant_id = $1 AND sale_id = $2",
            &[&fx.tenant_id, &sale2_id],
        )
        .await
        .expect("query sale")
        .get(0);
    let c_line: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM sale_line WHERE tenant_id = $1 AND sale_id = $2",
            &[&fx.tenant_id, &sale2_id],
        )
        .await
        .expect("query sale_line")
        .get(0);
    let c_pay: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM payment WHERE tenant_id = $1 AND sale_id = $2",
            &[&fx.tenant_id, &sale2_id],
        )
        .await
        .expect("query payment")
        .get(0);
    let c_mov: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM stock_movement WHERE tenant_id = $1 AND source_id = $2",
            &[&fx.tenant_id, &sale2_id],
        )
        .await
        .expect("query stock_movement")
        .get(0);
    let c_log: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM command_log WHERE tenant_id = $1 AND device_id = $2 AND device_seq = 3",
            &[&fx.tenant_id, &fx.device_id],
        )
        .await
        .expect("query command_log")
        .get(0);
    let c_outbox: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM outbox WHERE tenant_id = $1 AND payload->>'sale_id' = $2",
            &[&fx.tenant_id, &sale2_id.to_string()],
        )
        .await
        .expect("query outbox")
        .get(0);
    let on_hand: String = srv
        .admin
        .query_one(
            "SELECT on_hand::text FROM stock_balance WHERE tenant_id = $1 AND store_id = $2 AND product_id = $3",
            &[&fx.tenant_id, &fx.store_id, &fx.product_id],
        )
        .await
        .expect("query stock_balance")
        .get(0);
    assert_eq!(
        (c_sale, c_line, c_pay, c_mov, c_log, c_outbox),
        (0, 0, 0, 0, 0, 0)
    );
    assert_eq!(
        on_hand, "-1.000",
        "stok hanya boleh berkurang dari penjualan 1"
    );

    // Pastikan tepat 1 baris karantina tersimpan.
    let c_q: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM quarantined_command WHERE tenant_id = $1 AND device_id = $2 AND device_seq = 3",
            &[&fx.tenant_id, &fx.device_id],
        )
        .await
        .expect("query quarantined_command")
        .get(0);
    assert_eq!(c_q, 1);

    // Kirim ulang perintah rusak yang sama -> tetap idempoten 422 QUARANTINED.
    let (st, v) = kirim_cmd(&srv, &p3).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Quarantined);

    // 4) Perintah berikutnya (seq=4) sebelum tombstone -> 409 GAP.
    let sale3_id = Uuid::now_v7();
    let p4 = buat_perintah(
        &buat_header(
            &fx,
            4,
            CommandType::SaleComplete as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        &SaleCompleteBody {
            sale_id: sale3_id.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: "KRN-03".to_owned(),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: fx.product_id.as_bytes().to_vec(),
                name: "Kopi Uji".to_owned(),
                qty_milli: 1_000,
                unit_price: 20_000,
                discount: 0,
                tax: 0,
                locked_subtotal_rp: None,
                unit_id: None,
                unit_name: None,
                conversion_milli: None,
            }],
            payments: vec![SalePayment {
                payment_id: Uuid::now_v7().as_bytes().to_vec(),
                method: PaymentMethod::Cash as i32,
                amount: 20_000,
                provider: String::new(),
                provider_ref: String::new(),
            }],
            total: 20_000,
            paid: 20_000,
            change_due: 0,
            cart_discount: 0,
        },
        p3.hash,
    )
    .expect("buat SALE 3 gagal");
    let (st, v) = kirim_cmd(&srv, &p4).await;
    assert_eq!(st, StatusCode::CONFLICT, "balasan: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Gap);

    // 5) Simulasi tombstone operator (tugas 4.4)
    let operator_id = Uuid::now_v7();
    srv.admin
        .execute(
            "UPDATE quarantined_command SET skipped_by = $4, skipped_at = now() \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3",
            &[&fx.tenant_id, &fx.device_id, &3i64, &operator_id],
        )
        .await
        .expect("gagal update tombstone");
    srv.admin
        .execute(
            "UPDATE device SET last_seq = 3, last_hash = $3 WHERE tenant_id = $1 AND device_id = $2",
            &[&fx.tenant_id, &fx.device_id, &p3.hash.as_slice()],
        )
        .await
        .expect("gagal memajukan device.last_seq simulasi tombstone");

    // 6) Kirim ulang nomor yang sudah dilewati (seq=3):
    //    - hash sama -> 200 DUPLICATE agar antrean HP tetap maju.
    let (st, v) = kirim_cmd(&srv, &p3).await;
    assert_eq!(st, StatusCode::OK, "balasan: {v}");
    let bal_skip = parse_balasan(&v);
    assert_eq!(bal_skip.status, StatusBalasan::Duplicate);
    assert_eq!(bal_skip.last_seq, 3);

    //    - hash berbeda -> 422 HASH_MISMATCH.
    let mut p3_beda = p3.clone();
    p3_beda.hash[0] ^= 0xff;
    let (st, v) = kirim_cmd(&srv, &p3_beda).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::HashMismatch);

    // 7) Kirim seq=4 -> 200 ACCEPTED, antrean jalan lagi!
    let (st, v) = kirim_cmd(&srv, &p4).await;
    assert_eq!(st, StatusCode::OK, "balasan: {v}");
    let bal4 = parse_balasan(&v);
    assert_eq!(bal4.status, StatusBalasan::Accepted);
    assert_eq!(bal4.last_seq, 4);

    // Pastikan tanggal fixture tidak unused
    assert!(!fx.tgl_iso.is_empty());
    srv.handle.shutdown();
}

#[tokio::test]
async fn bug0013_format_version_dan_command_type_pilot_membawa_last_seq_asli() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "VER1").await;
    let session_id = Uuid::now_v7();
    let prev0 = hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes());

    let p1 = buat_perintah(
        &buat_header(
            &fx,
            1,
            CommandType::SessionOpen as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        &SessionOpenBody {
            session_id: session_id.as_bytes().to_vec(),
            opening_cash: 50_000,
        },
        prev0,
    )
    .expect("buat SESSION_OPEN gagal");
    let (st, v) = kirim_cmd(&srv, &p1).await;
    assert_eq!(st, StatusCode::OK, "balasan: {v}");

    // 1) format_version = 99 (bukan 1) -> 400 UNSUPPORTED_VERSION dengan last_seq = 1 (bukan 0!)
    let p_ver = buat_perintah_mentah(
        &buat_header(&fx, 2, CommandType::SessionOpen as i32, fx.tgl_yyyymmdd, 99),
        vec![],
        p1.hash,
    );
    let (st, v) = kirim_cmd(&srv, &p_ver).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "balasan: {v}");
    let bal_ver = parse_balasan(&v);
    assert_eq!(bal_ver.status, StatusBalasan::UnsupportedVersion);
    assert_eq!(
        bal_ver.last_seq, 1,
        "last_seq wajib nilai asli perangkat, bukan 0"
    );

    // 2) command_type tahap pilot (6 = PaymentRecord) dengan hash sah -> 400 UNSUPPORTED_VERSION, TANPA karantina.
    let p_pilot = buat_perintah_mentah(
        &buat_header(
            &fx,
            2,
            CommandType::PaymentRecord as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        vec![1, 2, 3],
        p1.hash,
    );
    let (st, v) = kirim_cmd(&srv, &p_pilot).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "balasan: {v}");
    let bal_pilot = parse_balasan(&v);
    assert_eq!(bal_pilot.status, StatusBalasan::UnsupportedVersion);
    assert_eq!(bal_pilot.last_seq, 1);

    let c_q_pilot: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM quarantined_command WHERE tenant_id = $1 AND device_id = $2",
            &[&fx.tenant_id, &fx.device_id],
        )
        .await
        .expect("query quarantined_command")
        .get(0);
    assert_eq!(c_q_pilot, 0, "command_type 6-11 tidak boleh dikarantina");

    // 3) command_type tahap pilot tetapi HASH rusak -> 422 HASH_MISMATCH (bukan UNSUPPORTED_VERSION!)
    let mut p_pilot_rusak = p_pilot.clone();
    p_pilot_rusak.hash[0] ^= 0x55;
    let (st, v) = kirim_cmd(&srv, &p_pilot_rusak).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::HashMismatch);

    // 4) command_type tidak dikenal (99) dengan hash sah -> 422 QUARANTINED.
    let p_unk = buat_perintah_mentah(
        &buat_header(&fx, 2, 99, fx.tgl_yyyymmdd, VERSI_FORMAT_V1),
        vec![],
        p1.hash,
    );
    let (st, v) = kirim_cmd(&srv, &p_unk).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    let bal_unk = parse_balasan(&v);
    assert_eq!(bal_unk.status, StatusBalasan::Quarantined);
    assert_eq!(bal_unk.last_seq, 1);

    srv.handle.shutdown();
}

#[tokio::test]
async fn bug0013_body_rusak_business_date_session_close_dan_efek_berantai() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "BDY1").await;
    let prev0 = hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes());

    // 1) Body rusak pada seq=1 (hash sah) -> 422 QUARANTINED (bukan HASH_MISMATCH!)
    let p_bad_body = buat_perintah_mentah(
        &buat_header(
            &fx,
            1,
            CommandType::SessionOpen as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        vec![0xff, 0xff, 0xff],
        prev0,
    );
    let (st, v) = kirim_cmd(&srv, &p_bad_body).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Quarantined);

    // 2) business_date di luar batas (2019-12-31) dengan seq=2 (melompat) -> 409 GAP, tidak mengotori karantina.
    let p_tgl_gap = buat_perintah(
        &buat_header(
            &fx,
            2,
            CommandType::SessionOpen as i32,
            2019_12_31,
            VERSI_FORMAT_V1,
        ),
        &SessionOpenBody {
            session_id: Uuid::now_v7().as_bytes().to_vec(),
            opening_cash: 0,
        },
        p_bad_body.hash,
    )
    .expect("buat perintah tgl gap gagal");
    let (st, v) = kirim_cmd(&srv, &p_tgl_gap).await;
    assert_eq!(st, StatusCode::CONFLICT, "balasan: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Gap);

    // Lewati seq=1 agar bisa menguji seq=2 (business_date < 2020-01-01) dengan rantai sah.
    let op = Uuid::now_v7();
    srv.admin
        .execute(
            "UPDATE quarantined_command SET skipped_by = $3, skipped_at = now(), \
             executed_by_operator = 'ops-uji@ata', skip_reason = 'simulasi tombstone uji 1', \
             approval_note = 'uji otomatis lokal' \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = 1",
            &[&fx.tenant_id, &fx.device_id, &op],
        )
        .await
        .expect("update tombstone 1");
    srv.admin
        .execute(
            "UPDATE device SET last_seq = 1, last_hash = $3 WHERE tenant_id = $1 AND device_id = $2",
            &[&fx.tenant_id, &fx.device_id, &p_bad_body.hash.as_slice()],
        )
        .await
        .expect("update device 1");

    let p_tgl_lama = buat_perintah(
        &buat_header(
            &fx,
            2,
            CommandType::SessionOpen as i32,
            2019_12_31,
            VERSI_FORMAT_V1,
        ),
        &SessionOpenBody {
            session_id: Uuid::now_v7().as_bytes().to_vec(),
            opening_cash: 0,
        },
        p_bad_body.hash,
    )
    .expect("buat perintah tgl lama gagal");
    let (st, v) = kirim_cmd(&srv, &p_tgl_lama).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    let bal_lama = parse_balasan(&v);
    assert_eq!(bal_lama.status, StatusBalasan::Quarantined);
    assert!(
        bal_lama
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("INVALID_BUSINESS_DATE"),
        "detail harus menyebut INVALID_BUSINESS_DATE: {v}"
    );

    // Lewati seq=2 (simulasi SESSION_OPEN dilewati) -> uji seq=3 SALE_COMPLETE (23503 FK session_id)
    srv.admin
        .execute(
            "UPDATE quarantined_command SET skipped_by = $3, skipped_at = now(), \
             executed_by_operator = 'ops-uji@ata', skip_reason = 'simulasi tombstone uji 2', \
             approval_note = 'uji otomatis lokal' \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = 2",
            &[&fx.tenant_id, &fx.device_id, &op],
        )
        .await
        .expect("update tombstone 2");
    srv.admin
        .execute(
            "UPDATE device SET last_seq = 2, last_hash = $3 WHERE tenant_id = $1 AND device_id = $2",
            &[&fx.tenant_id, &fx.device_id, &p_tgl_lama.hash.as_slice()],
        )
        .await
        .expect("update device 2");

    let missing_session = Uuid::now_v7();
    let p_sale_no_sess = buat_perintah(
        &buat_header(
            &fx,
            3,
            CommandType::SaleComplete as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        &SaleCompleteBody {
            sale_id: Uuid::now_v7().as_bytes().to_vec(),
            session_id: missing_session.as_bytes().to_vec(),
            receipt_no: "KRN-FK1".to_owned(),
            lines: vec![],
            payments: vec![],
            total: 0,
            paid: 0,
            change_due: 0,
            cart_discount: 0,
        },
        p_tgl_lama.hash,
    )
    .expect("buat sale tanpa session gagal");
    let (st, v) = kirim_cmd(&srv, &p_sale_no_sess).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    let bal_fk = parse_balasan(&v);
    assert_eq!(bal_fk.status, StatusBalasan::Quarantined);
    assert!(
        bal_fk
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("FK_SESSION_NOT_FOUND"),
        "detail harus menyebut FK_SESSION_NOT_FOUND: {v}"
    );

    // Lewati seq=3 -> uji seq=4 SESSION_CLOSE tanpa sesi (3A -> 422 QUARANTINED)
    srv.admin
        .execute(
            "UPDATE quarantined_command SET skipped_by = $3, skipped_at = now(), \
             executed_by_operator = 'ops-uji@ata', skip_reason = 'simulasi tombstone uji 3', \
             approval_note = 'uji otomatis lokal' \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = 3",
            &[&fx.tenant_id, &fx.device_id, &op],
        )
        .await
        .expect("update tombstone 3");
    srv.admin
        .execute(
            "UPDATE device SET last_seq = 3, last_hash = $3 WHERE tenant_id = $1 AND device_id = $2",
            &[&fx.tenant_id, &fx.device_id, &p_sale_no_sess.hash.as_slice()],
        )
        .await
        .expect("update device 3");

    let p_close_no_sess = buat_perintah(
        &buat_header(
            &fx,
            4,
            CommandType::SessionClose as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        &SessionCloseBody {
            session_id: missing_session.as_bytes().to_vec(),
            counted_cash: 0,
            difference: 0,
            deposited_cash: 0,
        },
        p_sale_no_sess.hash,
    )
    .expect("buat session close gagal");
    let (st, v) = kirim_cmd(&srv, &p_close_no_sess).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "balasan: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Quarantined);

    srv.handle.shutdown();
}

#[tokio::test]
async fn bug0013_partisi_command_log_hilang_sementara_503_lalu_berhasil() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "PRT1").await;
    let prev0 = hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes());

    let nama_partisi: String = srv
        .admin
        .query_one(
            "SELECT c.relname \
             FROM pg_inherits i \
             JOIN pg_class c ON c.oid = i.inhrelid \
             JOIN pg_class p ON p.oid = i.inhparent \
             WHERE p.relname = 'command_log' \
               AND pg_get_expr(c.relpartbound, c.oid) IS NOT NULL \
               AND c.relname = format('command_log_%s', to_char(now() AT TIME ZONE 'UTC', 'IYYY_\"w\"IW'))",
            &[],
        )
        .await
        .expect("partisi command_log minggu ini harus ada")
        .get(0);

    let batas_sql = format!(
        "SELECT pg_get_expr(relpartbound, oid) FROM pg_class WHERE relname = '{nama_partisi}'"
    );
    let batas_expr: String = srv
        .admin
        .query_one(&batas_sql, &[])
        .await
        .expect("baca batas partisi")
        .get(0);

    // Lepas partisi command_log minggu ini sementara (simulasi penjadwal partisi terlambat).
    srv.admin
        .batch_execute(&format!(
            "ALTER TABLE public.command_log DETACH PARTITION public.{nama_partisi};"
        ))
        .await
        .expect("gagal detach partisi command_log");

    let p1 = buat_perintah(
        &buat_header(
            &fx,
            1,
            CommandType::SessionOpen as i32,
            fx.tgl_yyyymmdd,
            VERSI_FORMAT_V1,
        ),
        &SessionOpenBody {
            session_id: Uuid::now_v7().as_bytes().to_vec(),
            opening_cash: 10_000,
        },
        prev0,
    )
    .expect("buat SESSION_OPEN gagal");

    let (st, v) = kirim_cmd(&srv, &p1).await;

    // Pasang kembali partisi SEBELUM assert agar tes gagal tidak meninggalkan DB kotor.
    srv.admin
        .batch_execute(&format!(
            "ALTER TABLE public.command_log ATTACH PARTITION public.{nama_partisi} {batas_expr};"
        ))
        .await
        .expect("gagal attach kembali partisi command_log");

    assert_eq!(
        st,
        StatusCode::SERVICE_UNAVAILABLE,
        "partisi hilang wajib 503 TEMPORARY_UNAVAILABLE, bukan karantina: {v}"
    );
    assert_eq!(v["error"], "TEMPORARY_UNAVAILABLE");

    let c_q: i64 = srv
        .admin
        .query_one(
            "SELECT count(*)::bigint FROM quarantined_command WHERE tenant_id = $1 AND device_id = $2",
            &[&fx.tenant_id, &fx.device_id],
        )
        .await
        .expect("query quarantined_command")
        .get(0);
    assert_eq!(c_q, 0, "partisi hilang tidak boleh masuk karantina");

    // Setelah partisi dipasang kembali, kirim ulang -> 200 ACCEPTED.
    let (st2, v2) = kirim_cmd(&srv, &p1).await;
    assert_eq!(st2, StatusCode::OK, "balasan setelah partisi kembali: {v2}");
    assert_eq!(parse_balasan(&v2).status, StatusBalasan::Accepted);

    srv.handle.shutdown();
}
