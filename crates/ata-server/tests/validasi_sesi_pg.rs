//! Tes integrasi PostgreSQL 19 untuk `BUG-0014` (validasi kepemilikan perangkat,
//! status buka/tutup sesi kasir, kecocokan `business_date`, tabel tanda periksa
//! `session_review_flag`, paralelisme, dan isolasi tenant).
//!
//! Dijalankan dengan:
//!   `cargo test -p ata-server --test validasi_sesi_pg --features pg-tests -- --nocapture`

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
    app_url: String,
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
        let _ = admin_conn.await;
    });

    let mut cfg = Config::new();
    cfg.url = Some(app_url.clone());
    cfg.pool = Some(deadpool_postgres::PoolConfig::new(8));
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .expect("gagal membuat pool ata_app");

    let store = StorePg::baru(pool);
    let router = buat_router(Arc::new(store));

    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])
        .expect("gagal membuat sertifikat uji");
    let cert_pem = cert.cert.pem();
    let key_pem = cert.signing_key.serialize_pem();

    let tmpdir = TempDir::new().expect("gagal membuat tmpdir");
    let cert_path = tmpdir.path().join("cert.pem");
    let key_path = tmpdir.path().join("key.pem");
    std::fs::write(&cert_path, cert_pem.as_bytes()).expect("gagal menulis cert");
    std::fs::write(&key_path, key_pem.as_bytes()).expect("gagal menulis key");

    let tls = RustlsConfig::from_pem_file(&cert_path, &key_path)
        .await
        .expect("gagal memuat TLS");

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("gagal bind port acak");
    let addr = listener.local_addr().expect("gagal membaca local_addr");
    drop(listener);

    let handle = axum_server::Handle::new();
    let handle_clone = handle.clone();
    tokio::spawn(async move {
        let _ = axum_server::bind_rustls(addr, tls)
            .handle(handle_clone)
            .serve(router.into_make_service())
            .await;
    });

    let client_http = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .build()
        .expect("gagal membuat client HTTP");

    let base_url = format!("https://127.0.0.1:{}", addr.port());
    for _ in 0..50 {
        if client_http
            .get(format!("{base_url}/healthz"))
            .send()
            .await
            .is_ok()
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    ServerUji {
        base_url,
        client_http,
        admin,
        app_url,
        handle,
        _tmpdir: tmpdir,
    }
}

struct Fixture {
    tenant_id: Uuid,
    store_id: Uuid,
    device_a: Uuid,
    device_b: Uuid,
    user_id: Uuid,
    product_id: Uuid,
    tgl_yyyymmdd: u32,
    tgl_kemarin_yyyymmdd: u32,
    tgl_kemarin_iso: String,
    now_ms: i64,
}

async fn siapkan_fixture(admin: &tokio_postgres::Client, suffix: &str) -> Fixture {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_a = Uuid::now_v7();
    let device_b = Uuid::now_v7();
    let user_id = Uuid::now_v7();
    let product_id = Uuid::now_v7();
    let pubkey_a: Vec<u8> = vec![0x11; 32];
    let pubkey_b: Vec<u8> = vec![0x22; 32];

    let row_tgl = admin
        .query_one(
            "SELECT to_char(now() AT TIME ZONE 'UTC', 'YYYYMMDD')::int, \
                    to_char((now() AT TIME ZONE 'UTC')::date - 1, 'YYYYMMDD')::int, \
                    to_char((now() AT TIME ZONE 'UTC')::date - 1, 'YYYY-MM-DD'), \
                    (extract(epoch from now()) * 1000)::bigint",
            &[],
        )
        .await
        .expect("gagal membaca tanggal UTC dari PG");
    let tgl_i32: i32 = row_tgl.get(0);
    let tgl_kemarin_i32: i32 = row_tgl.get(1);
    let tgl_kemarin_iso: String = row_tgl.get(2);
    let now_ms: i64 = row_tgl.get(3);
    let tgl_yyyymmdd = u32::try_from(tgl_i32).expect("tanggal UTC negatif");
    let tgl_kemarin_yyyymmdd = u32::try_from(tgl_kemarin_i32).expect("tanggal kemarin negatif");

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
            &[&tenant_id, &format!("Toko Sesi {suffix}")],
        )
        .await
        .expect("gagal insert tenant");
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &format!("SS{suffix}")],
        )
        .await
        .expect("gagal insert store");
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status) \
             VALUES ($1, $2, $3, $4, $5, 'active')",
            &[
                &tenant_id,
                &device_a,
                &store_id,
                &format!("A{suffix}"),
                &pubkey_a,
            ],
        )
        .await
        .expect("gagal insert device_a");
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status) \
             VALUES ($1, $2, $3, $4, $5, 'active')",
            &[
                &tenant_id,
                &device_b,
                &store_id,
                &format!("B{suffix}"),
                &pubkey_b,
            ],
        )
        .await
        .expect("gagal insert device_b");
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Kasir Sesi', true)",
            &[&tenant_id, &user_id],
        )
        .await
        .expect("gagal insert app_user");
    admin
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name) VALUES ($1, $2, $3, 'Teh Uji')",
            &[&tenant_id, &product_id, &format!("SKU-SS-{suffix}")],
        )
        .await
        .expect("gagal insert product");

    Fixture {
        tenant_id,
        store_id,
        device_a,
        device_b,
        user_id,
        product_id,
        tgl_yyyymmdd,
        tgl_kemarin_yyyymmdd,
        tgl_kemarin_iso,
        now_ms,
    }
}

fn buat_header(
    fx: &Fixture,
    device_id: Uuid,
    seq: u64,
    cmd_type: i32,
    tgl: u32,
    occurred_at_ms: i64,
) -> CommandHeader {
    CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: fx.tenant_id.as_bytes().to_vec(),
        store_id: fx.store_id.as_bytes().to_vec(),
        device_id: device_id.as_bytes().to_vec(),
        device_seq: seq,
        command_id: Uuid::now_v7().as_bytes().to_vec(),
        command_type: cmd_type,
        occurred_at_ms,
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

fn detail_mengandung(bal: &BalasanPerintah, potongan: &str) -> bool {
    bal.detail.as_deref().is_some_and(|d| d.contains(potongan))
}

fn buat_sale_tunai(
    fx: &Fixture,
    device_id: Uuid,
    seq: u64,
    prev: [u8; 32],
    tgl: u32,
    occurred_at_ms: i64,
    session_id: Uuid,
    sale_id: Uuid,
    receipt_no: &str,
    total: i64,
) -> PerintahTersandi {
    let hdr = buat_header(
        fx,
        device_id,
        seq,
        CommandType::SaleComplete as i32,
        tgl,
        occurred_at_ms,
    );
    let body = SaleCompleteBody {
        sale_id: sale_id.as_bytes().to_vec(),
        session_id: session_id.as_bytes().to_vec(),
        receipt_no: receipt_no.to_owned(),
        total,
        paid: total,
        change_due: 0,
        cart_discount: 0,
        lines: vec![SaleLine {
            line_no: 1,
            product_id: fx.product_id.as_bytes().to_vec(),
            name: "Teh Uji".to_owned(),
            qty_milli: 1000,
            unit_price: total,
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
            amount: total,
            provider: String::new(),
            provider_ref: String::new(),
        }],
    };
    buat_perintah(&hdr, &body, prev).expect("buat_perintah sale gagal")
}

fn buat_sale_qris(
    fx: &Fixture,
    device_id: Uuid,
    seq: u64,
    prev: [u8; 32],
    tgl: u32,
    occurred_at_ms: i64,
    session_id: Uuid,
    sale_id: Uuid,
    receipt_no: &str,
    total: i64,
    provider_ref: &str,
) -> PerintahTersandi {
    let hdr = buat_header(
        fx,
        device_id,
        seq,
        CommandType::SaleComplete as i32,
        tgl,
        occurred_at_ms,
    );
    let body = SaleCompleteBody {
        sale_id: sale_id.as_bytes().to_vec(),
        session_id: session_id.as_bytes().to_vec(),
        receipt_no: receipt_no.to_owned(),
        total,
        paid: total,
        change_due: 0,
        cart_discount: 0,
        lines: vec![SaleLine {
            line_no: 1,
            product_id: fx.product_id.as_bytes().to_vec(),
            name: "Teh Uji".to_owned(),
            qty_milli: 1000,
            unit_price: total,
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
            amount: total,
            provider: "qris-uji".to_owned(),
            provider_ref: provider_ref.to_owned(),
        }],
    };
    buat_perintah(&hdr, &body, prev).expect("buat_perintah qris gagal")
}

fn buat_cash_move(
    fx: &Fixture,
    device_id: Uuid,
    seq: u64,
    prev: [u8; 32],
    tgl: u32,
    occurred_at_ms: i64,
    session_id: Uuid,
    movement_id: Uuid,
    amount: i64,
    reason: &str,
) -> PerintahTersandi {
    let hdr = buat_header(
        fx,
        device_id,
        seq,
        CommandType::CashMove as i32,
        tgl,
        occurred_at_ms,
    );
    let body = CashMoveBody {
        movement_id: movement_id.as_bytes().to_vec(),
        session_id: session_id.as_bytes().to_vec(),
        amount,
        category: CashMoveCategory::Perlengkapan as i32,
        reason: reason.to_owned(),
    };
    buat_perintah(&hdr, &body, prev).expect("buat_perintah cash_move gagal")
}

fn buat_session_open(
    fx: &Fixture,
    device_id: Uuid,
    seq: u64,
    prev: [u8; 32],
    tgl: u32,
    occurred_at_ms: i64,
    session_id: Uuid,
    opening_cash: i64,
) -> PerintahTersandi {
    let hdr = buat_header(
        fx,
        device_id,
        seq,
        CommandType::SessionOpen as i32,
        tgl,
        occurred_at_ms,
    );
    let body = SessionOpenBody {
        session_id: session_id.as_bytes().to_vec(),
        opening_cash,
    };
    buat_perintah(&hdr, &body, prev).expect("buat_perintah session_open gagal")
}

fn buat_session_close(
    fx: &Fixture,
    device_id: Uuid,
    seq: u64,
    prev: [u8; 32],
    tgl: u32,
    occurred_at_ms: i64,
    session_id: Uuid,
    counted_cash: i64,
    difference: i64,
) -> PerintahTersandi {
    let hdr = buat_header(
        fx,
        device_id,
        seq,
        CommandType::SessionClose as i32,
        tgl,
        occurred_at_ms,
    );
    let body = SessionCloseBody {
        session_id: session_id.as_bytes().to_vec(),
        counted_cash,
        difference,
        deposited_cash: 0,
    };
    buat_perintah(&hdr, &body, prev).expect("buat_perintah session_close gagal")
}

#[tokio::test]
async fn bug0014_session_close_tidak_menimpa_dan_validasi_perangkat() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "01").await;

    let session_a = Uuid::now_v7();
    let p_open_a = buat_session_open(
        &fx,
        fx.device_a,
        1,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_a.as_bytes()),
        fx.tgl_yyyymmdd,
        fx.now_ms,
        session_a,
        100_000,
    );
    let (st, v) = kirim_cmd(&srv, &p_open_a).await;
    assert_eq!(st, StatusCode::OK, "open A: {v}");

    // 1) Device B mencoba SESSION_CLOSE pada sesi milik Device A -> 422 QUARANTINED (SESSION_DEVICE_MISMATCH).
    let p_close_b_wrong = buat_session_close(
        &fx,
        fx.device_b,
        1,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_b.as_bytes()),
        fx.tgl_yyyymmdd,
        fx.now_ms + 1_000,
        session_a,
        999_999,
        899_999,
    );
    let (st, v) = kirim_cmd(&srv, &p_close_b_wrong).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "close B salah: {v}");
    let bal = parse_balasan(&v);
    assert_eq!(bal.status, StatusBalasan::Quarantined);
    assert_eq!(bal.last_seq, 0);
    assert!(
        detail_mengandung(&bal, "SESSION_DEVICE_MISMATCH"),
        "harus SESSION_DEVICE_MISMATCH: {v}"
    );

    // 2) Device A menutup sesi miliknya -> 200 ACCEPTED.
    let p_close_a = buat_session_close(
        &fx,
        fx.device_a,
        2,
        p_open_a.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 2_000,
        session_a,
        150_000,
        5_000,
    );
    let (st, v) = kirim_cmd(&srv, &p_close_a).await;
    assert_eq!(st, StatusCode::OK, "close A normal: {v}");

    // 3) Kiriman ulang identik p_close_a -> 200 DUPLICATE, angka hitung uang utuh.
    let (st, v) = kirim_cmd(&srv, &p_close_a).await;
    assert_eq!(st, StatusCode::OK, "close A ulang: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Duplicate);

    // 4) Device A mengirim SESSION_CLOSE kedua (seq=3) ke sesi yang sama -> 422 QUARANTINED (SESSION_ALREADY_CLOSED).
    let p_close_a2 = buat_session_close(
        &fx,
        fx.device_a,
        3,
        p_close_a.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 9_000,
        session_a,
        1_234_567,
        999,
    );
    let (st, v) = kirim_cmd(&srv, &p_close_a2).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "close A kedua: {v}");
    let bal = parse_balasan(&v);
    assert_eq!(bal.status, StatusBalasan::Quarantined);
    assert_eq!(bal.last_seq, 2);
    assert!(
        detail_mengandung(&bal, "SESSION_ALREADY_CLOSED"),
        "harus SESSION_ALREADY_CLOSED: {v}"
    );

    // Pastikan hasil hitung uang pertama TIDAK tertimpa.
    let row = srv
        .admin
        .query_one(
            "SELECT counted_cash, difference, (extract(epoch from closed_at) * 1000)::bigint \
             FROM cash_session WHERE tenant_id = $1 AND session_id = $2",
            &[&fx.tenant_id, &session_a],
        )
        .await
        .expect("gagal baca cash_session");
    let counted: i64 = row.get(0);
    let diff: i64 = row.get(1);
    let closed_ms: i64 = row.get(2);
    assert_eq!(counted, 150_000);
    assert_eq!(diff, 5_000);
    assert_eq!(closed_ms, fx.now_ms + 2_000);

    srv.handle.shutdown();
}

#[tokio::test]
async fn bug0014_sale_dan_cash_move_sesi_perangkat_lain_sudah_tutup_dan_rollback() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "02").await;

    let session_a = Uuid::now_v7();
    let p_open_a = buat_session_open(
        &fx,
        fx.device_a,
        1,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_a.as_bytes()),
        fx.tgl_yyyymmdd,
        fx.now_ms,
        session_a,
        50_000,
    );
    assert_eq!(kirim_cmd(&srv, &p_open_a).await.0, StatusCode::OK);

    // 1) Device B mencoba SALE_COMPLETE ke sesi milik Device A -> 422 QUARANTINED.
    let sale_b_wrong = Uuid::now_v7();
    let p_sale_b = buat_sale_tunai(
        &fx,
        fx.device_b,
        1,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_b.as_bytes()),
        fx.tgl_yyyymmdd,
        fx.now_ms + 500,
        session_a,
        sale_b_wrong,
        &format!("SS02-B-{}", Uuid::now_v7().simple()),
        10_000,
    );
    let (st, v) = kirim_cmd(&srv, &p_sale_b).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "sale B salah: {v}");
    let bal = parse_balasan(&v);
    assert_eq!(bal.status, StatusBalasan::Quarantined);
    assert!(
        detail_mengandung(&bal, "SESSION_DEVICE_MISMATCH"),
        "detail: {v}"
    );

    // Tidak ada sale atau tanda periksa dari kiriman yang dikarantina.
    let jml_sale_b: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM sale WHERE tenant_id = $1 AND sale_id = $2",
            &[&fx.tenant_id, &sale_b_wrong],
        )
        .await
        .expect("query sale_b gagal")
        .get(0);
    assert_eq!(jml_sale_b, 0);

    // Lewati karantina seq=1 device_b via tombstone lalu coba CASH_MOVE ke sesi Device A.
    srv.admin
        .execute(
            "UPDATE quarantined_command SET skipped_by = $4, skipped_at = now(), \
             executed_by_operator = 'ops-uji@ata', skip_reason = 'simulasi tombstone uji', \
             approval_note = 'uji otomatis lokal' \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3",
            &[&fx.tenant_id, &fx.device_b, &1i64, &fx.user_id],
        )
        .await
        .expect("tombstone gagal");
    srv.admin
        .execute(
            "UPDATE device SET last_seq = 1, last_hash = $3 WHERE tenant_id = $1 AND device_id = $2",
            &[&fx.tenant_id, &fx.device_b, &p_sale_b.hash.as_slice()],
        )
        .await
        .expect("update device_b gagal");

    let move_b_wrong = Uuid::now_v7();
    let p_move_b = buat_cash_move(
        &fx,
        fx.device_b,
        2,
        p_sale_b.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 700,
        session_a,
        move_b_wrong,
        -5_000,
        "beli kantong",
    );
    let (st, v) = kirim_cmd(&srv, &p_move_b).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "cash move B salah: {v}"
    );
    assert!(detail_mengandung(
        &parse_balasan(&v),
        "SESSION_DEVICE_MISMATCH"
    ));

    // 2) Device A: SALE_COMPLETE normal (seq=2) sebelum sesi ditutup -> TIDAK membuat tanda periksa.
    let sale_normal = Uuid::now_v7();
    let p_sale_normal = buat_sale_qris(
        &fx,
        fx.device_a,
        2,
        p_open_a.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 1_000,
        session_a,
        sale_normal,
        &format!("SS02-A-1-{}", Uuid::now_v7().simple()),
        25_000,
        &format!("REF-NORMAL-{}", Uuid::now_v7().simple()),
    );
    let pref_sudah_ada = match SaleCompleteBody::decode(p_sale_normal.body.as_slice()) {
        Ok(b) => b.payments[0].provider_ref.clone(),
        Err(e) => panic!("decode gagal: {e}"),
    };
    assert_eq!(kirim_cmd(&srv, &p_sale_normal).await.0, StatusCode::OK);

    // 3) Device A menutup sesi (seq=3).
    let p_close_a = buat_session_close(
        &fx,
        fx.device_a,
        3,
        p_sale_normal.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 2_000,
        session_a,
        75_000,
        0,
    );
    assert_eq!(kirim_cmd(&srv, &p_close_a).await.0, StatusCode::OK);

    // Tidak ada tanda periksa sebelum transaksi susulan.
    let jml_flag_awal: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM session_review_flag WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect("query flag awal gagal")
        .get(0);
    assert_eq!(jml_flag_awal, 0);

    // 4) Device A: SALE_COMPLETE susulan setelah sesi ditutup (seq=4) -> 200 ACCEPTED + tanda periksa.
    let sale_late = Uuid::now_v7();
    let p_sale_late = buat_sale_tunai(
        &fx,
        fx.device_a,
        4,
        p_close_a.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 3_000,
        session_a,
        sale_late,
        &format!("SS02-A-2-{}", Uuid::now_v7().simple()),
        12_000,
    );
    let (st, v) = kirim_cmd(&srv, &p_sale_late).await;
    assert_eq!(st, StatusCode::OK, "sale susulan harus diterima: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Accepted);

    // Kiriman ulang identik -> 200 DUPLICATE, tanda periksa tidak ganda.
    let (st, v) = kirim_cmd(&srv, &p_sale_late).await;
    assert_eq!(st, StatusCode::OK, "sale susulan ulang: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Duplicate);

    // 5) Device A: CASH_MOVE susulan setelah sesi ditutup (seq=5) -> 200 ACCEPTED + tanda periksa.
    let move_late = Uuid::now_v7();
    let p_move_late = buat_cash_move(
        &fx,
        fx.device_a,
        5,
        p_sale_late.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 4_000,
        session_a,
        move_late,
        -3_000,
        "bayar galon",
    );
    let (st, v) = kirim_cmd(&srv, &p_move_late).await;
    assert_eq!(st, StatusCode::OK, "cash move susulan harus diterima: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Accepted);

    // Kiriman ulang identik -> 200 DUPLICATE, tanda periksa tidak ganda.
    assert_eq!(kirim_cmd(&srv, &p_move_late).await.0, StatusCode::OK);

    // Pastikan tepat 2 baris tanda periksa tersimpan dengan data lengkap.
    let flags = srv
        .admin
        .query(
            "SELECT device_seq, sale_id, movement_id, amount, reason, \
                    (extract(epoch from session_closed_at) * 1000)::bigint, \
                    received_at IS NOT NULL \
             FROM session_review_flag \
             WHERE tenant_id = $1 AND session_id = $2 \
             ORDER BY device_seq ASC",
            &[&fx.tenant_id, &session_a],
        )
        .await
        .expect("query session_review_flag gagal");
    assert_eq!(flags.len(), 2, "harus tepat 2 tanda periksa");

    let seq0: i64 = flags[0].get(0);
    let sid0: Option<Uuid> = flags[0].get(1);
    let mid0: Option<Uuid> = flags[0].get(2);
    let amt0: i64 = flags[0].get(3);
    let rsn0: String = flags[0].get(4);
    let cls0: i64 = flags[0].get(5);
    let has_recv0: bool = flags[0].get(6);
    assert_eq!(seq0, 4);
    assert_eq!(sid0, Some(sale_late));
    assert_eq!(mid0, None);
    assert_eq!(amt0, 12_000);
    assert_eq!(rsn0, "SESSION_ALREADY_CLOSED");
    assert_eq!(cls0, fx.now_ms + 2_000);
    assert!(has_recv0);

    let seq1: i64 = flags[1].get(0);
    let sid1: Option<Uuid> = flags[1].get(1);
    let mid1: Option<Uuid> = flags[1].get(2);
    let amt1: i64 = flags[1].get(3);
    let rsn1: String = flags[1].get(4);
    let cls1: i64 = flags[1].get(5);
    let has_recv1: bool = flags[1].get(6);
    assert_eq!(seq1, 5);
    assert_eq!(sid1, None);
    assert_eq!(mid1, Some(move_late));
    assert_eq!(amt1, -3_000);
    assert_eq!(rsn1, "SESSION_ALREADY_CLOSED");
    assert_eq!(cls1, fx.now_ms + 2_000);
    assert!(has_recv1);

    // 6) Rollback atomik: SALE_COMPLETE susulan pada sesi tertutup dengan provider_ref ganda
    //    -> 422 QUARANTINED; baik sale maupun session_review_flag TIDAK boleh tersimpan.
    let sale_rollback = Uuid::now_v7();
    let p_sale_rb = buat_sale_qris(
        &fx,
        fx.device_a,
        6,
        p_move_late.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 5_000,
        session_a,
        sale_rollback,
        &format!("SS02-A-RB-{}", Uuid::now_v7().simple()),
        15_000,
        &pref_sudah_ada,
    );
    let (st, v) = kirim_cmd(&srv, &p_sale_rb).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "sale rollback: {v}");
    assert!(detail_mengandung(
        &parse_balasan(&v),
        "DUPLICATE_PROVIDER_REF"
    ));

    let jml_flag_akhir: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM session_review_flag WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect("query flag akhir gagal")
        .get(0);
    assert_eq!(
        jml_flag_akhir, 2,
        "tanda periksa harus hilang bersama rollback"
    );

    // 7) Hak ata_app: hanya SELECT dan INSERT (UPDATE/DELETE wajib ditolak).
    let (app_client, app_conn) = tokio_postgres::connect(&srv.app_url, NoTls)
        .await
        .expect("gagal konek ata_app");
    tokio::spawn(async move {
        let _ = app_conn.await;
    });
    app_client
        .execute(
            "SELECT set_config('app.tenant_id', $1, false)",
            &[&fx.tenant_id.to_string()],
        )
        .await
        .expect("set tenant_id gagal");
    let err_upd = app_client
        .execute(
            "UPDATE session_review_flag SET reason = 'diubah' WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect_err("ata_app tidak boleh UPDATE session_review_flag");
    assert_eq!(err_upd.code().map(|c| c.code()), Some("42501"));
    let err_del = app_client
        .execute(
            "DELETE FROM session_review_flag WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect_err("ata_app tidak boleh DELETE session_review_flag");
    assert_eq!(err_del.code().map(|c| c.code()), Some("42501"));

    srv.handle.shutdown();
}

#[tokio::test]
async fn bug0014_business_date_mengikuti_sesi_dan_beda_tanggal_dikarantina() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "03").await;

    // Buka sesi dengan business_date = kemarin (simulasi shift lewat tengah malam).
    let session_a = Uuid::now_v7();
    let p_open = buat_session_open(
        &fx,
        fx.device_a,
        1,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_a.as_bytes()),
        fx.tgl_kemarin_yyyymmdd,
        fx.now_ms - 3_600_000,
        session_a,
        100_000,
    );
    assert_eq!(kirim_cmd(&srv, &p_open).await.0, StatusCode::OK);

    // 1) Lewat tengah malam: occurred_at_ms hari ini, tapi business_date tetap kemarin mengikuti sesi -> 200 OK.
    let sale_midnight = Uuid::now_v7();
    let p_sale_ok = buat_sale_tunai(
        &fx,
        fx.device_a,
        2,
        p_open.hash,
        fx.tgl_kemarin_yyyymmdd,
        fx.now_ms,
        session_a,
        sale_midnight,
        &format!("SS03-MID-{}", Uuid::now_v7().simple()),
        20_000,
    );
    let (st, v) = kirim_cmd(&srv, &p_sale_ok).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "sale lewat tengah malam harus diterima: {v}"
    );

    let tgl_sale: String = srv
        .admin
        .query_one(
            "SELECT business_date::text FROM sale WHERE tenant_id = $1 AND sale_id = $2",
            &[&fx.tenant_id, &sale_midnight],
        )
        .await
        .expect("query sale midnight gagal")
        .get(0);
    let tgl_pay: String = srv
        .admin
        .query_one(
            "SELECT business_date::text FROM payment WHERE tenant_id = $1 AND sale_id = $2",
            &[&fx.tenant_id, &sale_midnight],
        )
        .await
        .expect("query payment midnight gagal")
        .get(0);
    assert_eq!(tgl_sale, fx.tgl_kemarin_iso);
    assert_eq!(tgl_pay, fx.tgl_kemarin_iso);

    // 2) Keputusan 3A: SALE_COMPLETE dengan business_date berbeda -> 422 QUARANTINED (BUSINESS_DATE_MISMATCH).
    let p_sale_beda = buat_sale_tunai(
        &fx,
        fx.device_a,
        3,
        p_sale_ok.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms + 1_000,
        session_a,
        Uuid::now_v7(),
        &format!("SS03-BEDA-{}", Uuid::now_v7().simple()),
        5_000,
    );
    let (st, v) = kirim_cmd(&srv, &p_sale_beda).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "sale beda tanggal: {v}"
    );
    assert!(
        detail_mengandung(&parse_balasan(&v), "BUSINESS_DATE_MISMATCH"),
        "detail: {v}"
    );

    // 3) CASH_MOVE dengan business_date berbeda pada device_b (sesi baru B).
    let session_b = Uuid::now_v7();
    let p_open_b = buat_session_open(
        &fx,
        fx.device_b,
        1,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_b.as_bytes()),
        fx.tgl_kemarin_yyyymmdd,
        fx.now_ms - 1_000,
        session_b,
        50_000,
    );
    assert_eq!(kirim_cmd(&srv, &p_open_b).await.0, StatusCode::OK);

    let p_move_beda = buat_cash_move(
        &fx,
        fx.device_b,
        2,
        p_open_b.hash,
        fx.tgl_yyyymmdd,
        fx.now_ms,
        session_b,
        Uuid::now_v7(),
        -1_000,
        "beda tgl",
    );
    let (st, v) = kirim_cmd(&srv, &p_move_beda).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "move beda tanggal: {v}"
    );
    assert!(detail_mengandung(
        &parse_balasan(&v),
        "BUSINESS_DATE_MISMATCH"
    ));

    srv.handle.shutdown();
}

#[tokio::test]
async fn bug0014_paralel_dan_isolasi_tenant() {
    let srv = jalankan_server_uji().await;
    let fx_a = siapkan_fixture(&srv.admin, "04").await;
    let fx_b = siapkan_fixture(&srv.admin, "05").await;

    let session_a = Uuid::now_v7();
    let p_open_a = buat_session_open(
        &fx_a,
        fx_a.device_a,
        1,
        hash_awal(fx_a.tenant_id.as_bytes(), fx_a.device_a.as_bytes()),
        fx_a.tgl_yyyymmdd,
        fx_a.now_ms,
        session_a,
        100_000,
    );
    assert_eq!(kirim_cmd(&srv, &p_open_a).await.0, StatusCode::OK);

    // 1) Kiriman paralel: device_a menutup sesi, device_b mencoba menutup sesi yang sama.
    let p_close_a = buat_session_close(
        &fx_a,
        fx_a.device_a,
        2,
        p_open_a.hash,
        fx_a.tgl_yyyymmdd,
        fx_a.now_ms + 1_000,
        session_a,
        120_000,
        2_000,
    );
    let p_close_b = buat_session_close(
        &fx_a,
        fx_a.device_b,
        1,
        hash_awal(fx_a.tenant_id.as_bytes(), fx_a.device_b.as_bytes()),
        fx_a.tgl_yyyymmdd,
        fx_a.now_ms + 1_000,
        session_a,
        888_888,
        777,
    );
    let (res_a, res_b) = tokio::join!(kirim_cmd(&srv, &p_close_a), kirim_cmd(&srv, &p_close_b));
    assert_eq!(
        res_a.0,
        StatusCode::OK,
        "close pemilik gagal: {:?}",
        res_a.1
    );
    assert_eq!(
        res_b.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "close perangkat lain harus dikarantina: {:?}",
        res_b.1
    );
    assert!(detail_mengandung(
        &parse_balasan(&res_b.1),
        "SESSION_DEVICE_MISMATCH"
    ));

    // Tambah satu penjualan susulan pada Tenant A agar ada tanda periksa.
    let p_late_a = buat_sale_tunai(
        &fx_a,
        fx_a.device_a,
        3,
        p_close_a.hash,
        fx_a.tgl_yyyymmdd,
        fx_a.now_ms + 2_000,
        session_a,
        Uuid::now_v7(),
        &format!("SS04-LATE-{}", Uuid::now_v7().simple()),
        7_000,
    );
    assert_eq!(kirim_cmd(&srv, &p_late_a).await.0, StatusCode::OK);

    // 2) Isolasi tenant: Tenant B mencoba menutup sesi milik Tenant A -> SESSION_NOT_FOUND.
    let p_cross_close = buat_session_close(
        &fx_b,
        fx_b.device_a,
        1,
        hash_awal(fx_b.tenant_id.as_bytes(), fx_b.device_a.as_bytes()),
        fx_b.tgl_yyyymmdd,
        fx_b.now_ms + 3_000,
        session_a,
        1,
        1,
    );
    let (st, v) = kirim_cmd(&srv, &p_cross_close).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "cross tenant: {v}");
    assert!(detail_mengandung(&parse_balasan(&v), "SESSION_NOT_FOUND"));

    // 3) Isolasi tenant RLS pada session_review_flag: Tenant B tidak boleh melihat tanda milik Tenant A.
    let (app_client, app_conn) = tokio_postgres::connect(&srv.app_url, NoTls)
        .await
        .expect("gagal konek ata_app");
    tokio::spawn(async move {
        let _ = app_conn.await;
    });
    app_client
        .execute(
            "SELECT set_config('app.tenant_id', $1, false)",
            &[&fx_b.tenant_id.to_string()],
        )
        .await
        .expect("set tenant_b gagal");
    let terlihat_b: i64 = app_client
        .query_one("SELECT count(*) FROM session_review_flag", &[])
        .await
        .expect("query tenant_b gagal")
        .get(0);
    assert_eq!(terlihat_b, 0, "Tenant B tidak boleh melihat tanda Tenant A");

    app_client
        .execute(
            "SELECT set_config('app.tenant_id', $1, false)",
            &[&fx_a.tenant_id.to_string()],
        )
        .await
        .expect("set tenant_a gagal");
    let terlihat_a: i64 = app_client
        .query_one("SELECT count(*) FROM session_review_flag", &[])
        .await
        .expect("query tenant_a gagal")
        .get(0);
    assert_eq!(
        terlihat_a, 1,
        "Tenant A harus melihat tepat 1 tanda miliknya"
    );

    srv.handle.shutdown();
}
