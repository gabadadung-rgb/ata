//! Tes integrasi HTTPS + PostgreSQL 19 untuk API `POST /v1/commands`.
//!
//! Dijalankan oleh job CI `skema-pg19` dengan:
//!   `cargo test -p ata-server --test terima_perintah_pg --features pg-tests`
//!
//! Variabel lingkungan wajib:
//! - `ATA_TEST_ADMIN_URL`: koneksi admin untuk menyiapkan fixture tenant/toko/perangkat
//! - `ATA_TEST_APP_URL`: koneksi peran aplikasi (`ata_app`, bukan superuser/pemilik tabel)

use ata_core::perintah::{
    CashMoveBody, CashMoveCategory, CommandHeader, CommandType, PaymentMethod, PerintahTersandi,
    SaleCompleteBody, SaleLine, SalePayment, SessionCloseBody, SessionOpenBody, VERSI_FORMAT_V1,
    buat_perintah, hash_awal,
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

    // Buat sertifikat TLS self-signed sementara (tidak disimpan ke repo).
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

    // Pastikan pool benar-benar bukan superuser dan tidak punya BYPASSRLS.
    let cek_client = pool.get().await.expect("gagal ambil koneksi pool ata_app");
    let cek_row = cek_client
        .query_one(
            "SELECT r.rolsuper, r.rolbypassrls, current_user \
             FROM pg_roles r WHERE r.rolname = current_user",
            &[],
        )
        .await
        .expect("gagal cek atribut peran aplikasi");
    let is_super: bool = cek_row.get(0);
    let is_bypass: bool = cek_row.get(1);
    let nama_user: String = cek_row.get(2);
    assert!(!is_super, "peran {nama_user} tidak boleh superuser");
    assert!(!is_bypass, "peran {nama_user} tidak boleh BYPASSRLS");
    drop(cek_client);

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

    // Verifikasi sertifikat TLS server memakai CA sementara (tanpa danger_accept_invalid_certs).
    let req_cert =
        reqwest::Certificate::from_der(&cert_der).expect("gagal parse DER sertifikat uji");
    let client_http = reqwest::Client::builder()
        .add_root_certificate(req_cert)
        .build()
        .expect("gagal membangun reqwest client HTTPS");

    let base_url = format!("https://{addr}");

    // Tunggu sampai /healthz siap.
    let mut siap = false;
    for _ in 0..40 {
        if let Ok(resp) = client_http.get(format!("{base_url}/healthz")).send().await
            && resp.status() == StatusCode::OK
        {
            siap = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(siap, "server HTTPS uji tidak kunjung siap");

    ServerUji {
        base_url,
        client_http,
        admin,
        handle,
        _tmpdir: tmpdir,
    }
}

struct FixturePerangkat {
    tenant_id: Uuid,
    store_id: Uuid,
    device_id: Uuid,
    user_id: Uuid,
    product_id: Uuid,
}

async fn siapkan_fixture(admin: &tokio_postgres::Client, suffix: &str) -> FixturePerangkat {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let user_id = Uuid::now_v7();
    let product_id = Uuid::now_v7();
    let pubkey: &[u8] = &[1u8; 32];
    let store_code = format!("TK-{suffix}");
    let device_code = format!("DV-{suffix}");
    let sku = format!("SKU-{suffix}");

    let client_tx = admin;
    client_tx
        .batch_execute("BEGIN")
        .await
        .expect("gagal BEGIN fixture");
    client_tx
        .execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .expect("gagal set tenant_id fixture");
    client_tx
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
            &[&tenant_id, &format!("Toko Uji {suffix}")],
        )
        .await
        .expect("gagal insert tenant");
    client_tx
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) \
             VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &store_code],
        )
        .await
        .expect("gagal insert store");
    client_tx
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status) \
             VALUES ($1, $2, $3, $4, $5, 'active')",
            &[&tenant_id, &device_id, &store_id, &device_code, &pubkey],
        )
        .await
        .expect("gagal insert device");
    client_tx
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name) VALUES ($1, $2, 'Kasir Uji')",
            &[&tenant_id, &user_id],
        )
        .await
        .expect("gagal insert app_user");
    client_tx
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name) \
             VALUES ($1, $2, $3, 'Kopi Bubuk')",
            &[&tenant_id, &product_id, &sku],
        )
        .await
        .expect("gagal insert product");
    // Pastikan partisi hari ini tersedia untuk command_log, outbox, dan buku besar.
    client_tx
        .batch_execute(
            "SELECT ata_buat_partisi_bulan(CURRENT_DATE); \
             SELECT ata_buat_partisi_minggu_command_log(now()); \
             SELECT ata_buat_partisi_hari_outbox(now());",
        )
        .await
        .expect("gagal memastikan partisi tersedia");
    client_tx
        .batch_execute("COMMIT")
        .await
        .expect("gagal COMMIT fixture");

    FixturePerangkat {
        tenant_id,
        store_id,
        device_id,
        user_id,
        product_id,
    }
}

fn tanggal_bisnis_hari_ini() -> u32 {
    // Ambil YYYYMMDD dari jam UTC saat ini memakai perhitungan sederhana melalui chrono?
    // Tidak perlu crate baru: pakai nilai tetap yang selalu punya partisi?
    // Kita akan meminta CURRENT_DATE dari PostgreSQL di fungsi tes agar selalu cocok!
    20261226
}

async fn ambil_tanggal_bisnis_db(admin: &tokio_postgres::Client) -> u32 {
    let row = admin
        .query_one("SELECT to_char(CURRENT_DATE, 'YYYYMMDD')", &[])
        .await
        .expect("gagal membaca CURRENT_DATE dari DB");
    let teks: String = row.get(0);
    teks.parse::<u32>().expect("gagal parse YYYYMMDD")
}

async fn ambil_occurred_at_ms_db(admin: &tokio_postgres::Client) -> i64 {
    let row = admin
        .query_one("SELECT (extract(epoch from now()) * 1000)::bigint", &[])
        .await
        .expect("gagal membaca waktu DB");
    row.get(0)
}

fn buat_header(
    f: &FixturePerangkat,
    seq: u64,
    jenis: CommandType,
    business_date: u32,
    occurred_at_ms: i64,
) -> CommandHeader {
    CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: f.tenant_id.as_bytes().to_vec(),
        store_id: f.store_id.as_bytes().to_vec(),
        device_id: f.device_id.as_bytes().to_vec(),
        device_seq: seq,
        command_id: Uuid::now_v7().as_bytes().to_vec(),
        command_type: jenis as i32,
        occurred_at_ms,
        business_date,
        catalog_version: 1,
        actor_user_id: f.user_id.as_bytes().to_vec(),
    }
}

fn ke_request(p: &PerintahTersandi) -> KirimPerintahRequest {
    KirimPerintahRequest {
        header: encode_hex(&p.header),
        body: encode_hex(&p.body),
        prev_hash: encode_hex(&p.prev_hash),
        hash: encode_hex(&p.hash),
    }
}

async fn kirim_cmd(srv: &ServerUji, p: &PerintahTersandi) -> (StatusCode, BalasanPerintah) {
    let resp = srv
        .client_http
        .post(format!("{}/v1/commands", srv.base_url))
        .json(&ke_request(p))
        .send()
        .await
        .expect("gagal kirim POST /v1/commands lewat HTTPS");
    let status = resp.status();
    let body: BalasanPerintah = resp
        .json()
        .await
        .expect("gagal decode JSON BalasanPerintah");
    (status, body)
}

#[tokio::test]
async fn alur_lengkap_duplikat_gap_hash_salah_dan_isolasi_tenant() {
    let srv = jalankan_server_uji().await;
    let f_a = siapkan_fixture(&srv.admin, "A32").await;
    let f_b = siapkan_fixture(&srv.admin, "B32").await;
    let tgl = ambil_tanggal_bisnis_db(&srv.admin).await;
    let now_ms = ambil_occurred_at_ms_db(&srv.admin).await;

    let genesis_a = hash_awal(f_a.tenant_id.as_bytes(), f_a.device_id.as_bytes());
    let session_id = Uuid::now_v7();
    let sale_id = Uuid::now_v7();
    let movement_id = Uuid::now_v7();

    // 1) Kirim seq=1: SESSION_OPEN -> ACCEPTED, last_seq=1, durable_seq=0
    let cmd1 = buat_perintah(
        &buat_header(&f_a, 1, CommandType::SessionOpen, tgl, now_ms),
        &SessionOpenBody {
            session_id: session_id.as_bytes().to_vec(),
            opening_cash: 100_000,
        },
        genesis_a,
    )
    .expect("gagal membuat cmd1");
    let (st, bal) = kirim_cmd(&srv, &cmd1).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bal.status, StatusBalasan::Accepted);
    assert_eq!(bal.last_seq, 1);
    assert_eq!(bal.durable_seq, 0);

    // 2) Kirim ganda seq=1 (hash sama) -> DUPLICATE, last_seq=1
    let (st, bal) = kirim_cmd(&srv, &cmd1).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bal.status, StatusBalasan::Duplicate);
    assert_eq!(bal.last_seq, 1);
    assert_eq!(bal.durable_seq, 0);

    // 3) Nomor melompat seq=3 (padahal last_seq=1) -> GAP, last_seq=1
    let cmd3_lompat = buat_perintah(
        &buat_header(&f_a, 3, CommandType::CashMove, tgl, now_ms + 2_000),
        &CashMoveBody {
            movement_id: movement_id.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            amount: -10_000,
            category: CashMoveCategory::Perlengkapan as i32,
            reason: "beli kantong".to_owned(),
        },
        cmd1.hash,
    )
    .expect("gagal membuat cmd3");
    let (st, bal) = kirim_cmd(&srv, &cmd3_lompat).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(bal.status, StatusBalasan::Gap);
    assert_eq!(bal.last_seq, 1);

    // 4) Hash salah pada seq=2 -> HASH_MISMATCH, masuk quarantined_command, last_seq tetap 1
    let cmd2 = buat_perintah(
        &buat_header(&f_a, 2, CommandType::SaleComplete, tgl, now_ms + 1_000),
        &SaleCompleteBody {
            sale_id: sale_id.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: "TK-A32-DV-A32-001".to_owned(),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: f_a.product_id.as_bytes().to_vec(),
                name: "Kopi Bubuk".to_owned(),
                qty_milli: 1_500,
                unit_price: 3_333,
                discount: 0,
                tax: 0,
            }],
            payments: vec![SalePayment {
                payment_id: Uuid::now_v7().as_bytes().to_vec(),
                method: PaymentMethod::Cash as i32,
                amount: 5_000,
                provider: String::new(),
                provider_ref: String::new(),
            }],
            total: 5_000,
            paid: 5_000,
            change_due: 0,
        },
        cmd1.hash,
    )
    .expect("gagal membuat cmd2");

    let mut cmd2_rusak = cmd2.clone();
    cmd2_rusak.hash[0] ^= 0xff;
    let (st, bal) = kirim_cmd(&srv, &cmd2_rusak).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bal.status, StatusBalasan::HashMismatch);
    assert_eq!(bal.last_seq, 1);

    // 5) Kirim seq=2 yang benar -> ACCEPTED, last_seq=2
    let (st, bal) = kirim_cmd(&srv, &cmd2).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bal.status, StatusBalasan::Accepted);
    assert_eq!(bal.last_seq, 2);

    // 6) Kirim ulang seq=2 dengan hash BERBEDA -> HASH_MISMATCH
    let (st, bal) = kirim_cmd(&srv, &cmd2_rusak).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bal.status, StatusBalasan::HashMismatch);
    assert_eq!(bal.last_seq, 2);

    // 7) Lanjutkan seq=3 (CASH_MOVE) dan seq=4 (SESSION_CLOSE) -> ACCEPTED
    let cmd3 = buat_perintah(
        &buat_header(&f_a, 3, CommandType::CashMove, tgl, now_ms + 2_000),
        &CashMoveBody {
            movement_id: movement_id.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            amount: -10_000,
            category: CashMoveCategory::Perlengkapan as i32,
            reason: "beli kantong".to_owned(),
        },
        cmd2.hash,
    )
    .expect("gagal membuat cmd3 valid");
    let (st, bal) = kirim_cmd(&srv, &cmd3).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bal.status, StatusBalasan::Accepted);
    assert_eq!(bal.last_seq, 3);

    let cmd4 = buat_perintah(
        &buat_header(&f_a, 4, CommandType::SessionClose, tgl, now_ms + 3_000),
        &SessionCloseBody {
            session_id: session_id.as_bytes().to_vec(),
            counted_cash: 95_000,
            difference: 0,
            deposited_cash: 0,
        },
        cmd3.hash,
    )
    .expect("gagal membuat cmd4");
    let (st, bal) = kirim_cmd(&srv, &cmd4).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bal.status, StatusBalasan::Accepted);
    assert_eq!(bal.last_seq, 4);

    // 8) Periksa format_version tidak didukung -> UNSUPPORTED_VERSION
    let mut header_v99 = buat_header(&f_a, 5, CommandType::CashMove, tgl, now_ms + 4_000);
    header_v99.format_version = 99;
    let cmd_v99 = PerintahTersandi {
        header: header_v99.encode_to_vec(),
        body: Vec::new(),
        prev_hash: cmd4.hash,
        hash: [0u8; 32],
    };
    let (st, bal) = kirim_cmd(&srv, &cmd_v99).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(bal.status, StatusBalasan::UnsupportedVersion);

    // 9) Perangkat tenant B tidak boleh mengirim memakai store_id tenant A -> DEVICE_REJECTED
    let genesis_b = hash_awal(f_b.tenant_id.as_bytes(), f_b.device_id.as_bytes());
    let mut header_silang = buat_header(&f_b, 1, CommandType::SessionOpen, tgl, now_ms);
    header_silang.store_id = f_a.store_id.as_bytes().to_vec();
    let cmd_silang = buat_perintah(
        &header_silang,
        &SessionOpenBody {
            session_id: Uuid::now_v7().as_bytes().to_vec(),
            opening_cash: 50_000,
        },
        genesis_b,
    )
    .expect("gagal membuat cmd silang");
    let (st, bal) = kirim_cmd(&srv, &cmd_silang).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(bal.status, StatusBalasan::DeviceRejected);

    // 10) Verifikasi isi database dengan admin (set app.tenant_id A).
    srv.admin
        .batch_execute("BEGIN")
        .await
        .expect("gagal BEGIN verifikasi");
    srv.admin
        .execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&f_a.tenant_id.to_string()],
        )
        .await
        .expect("gagal set tenant_id verifikasi");

    let jml_sale: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM sale WHERE tenant_id = $1",
            &[&f_a.tenant_id],
        )
        .await
        .expect("gagal hitung sale")
        .get(0);
    assert_eq!(jml_sale, 1);

    let jml_cmd_log: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM command_log WHERE tenant_id = $1 AND device_id = $2",
            &[&f_a.tenant_id, &f_a.device_id],
        )
        .await
        .expect("gagal hitung command_log")
        .get(0);
    assert_eq!(jml_cmd_log, 4);

    let jml_karantina: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM quarantined_command WHERE tenant_id = $1 AND device_id = $2",
            &[&f_a.tenant_id, &f_a.device_id],
        )
        .await
        .expect("gagal hitung quarantined_command")
        .get(0);
    assert_eq!(jml_karantina, 1);

    let on_hand: String = srv
        .admin
        .query_one(
            "SELECT on_hand::text FROM stock_balance \
             WHERE tenant_id = $1 AND store_id = $2 AND product_id = $3",
            &[&f_a.tenant_id, &f_a.store_id, &f_a.product_id],
        )
        .await
        .expect("gagal baca stock_balance")
        .get(0);
    assert_eq!(on_hand, "-1.500");

    let jml_outbox: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM outbox WHERE tenant_id = $1",
            &[&f_a.tenant_id],
        )
        .await
        .expect("gagal hitung outbox")
        .get(0);
    assert_eq!(jml_outbox, 4);

    srv.admin
        .batch_execute("COMMIT")
        .await
        .expect("gagal COMMIT verifikasi");

    srv.handle.graceful_shutdown(None);
}
