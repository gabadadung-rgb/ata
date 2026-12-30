//! Tes integrasi PostgreSQL 19 untuk `BUG-0015` (validasi ulang total penjualan
//! memakai `ata_core::uang::hitung_total_keranjang` dan `hitung_kembalian`,
//! kolom `sale.cart_discount`, tabel `sale_amount_review_flag`, dan tes
//! ujung-ke-ujung dari SQLite `ata-core` ke `POST /v1/commands`).
//!
//! Dijalankan dengan:
//!   `cargo test -p ata-server --test validasi_uang_sale_pg --features pg-tests -- --nocapture`

use ata_core::db::{KunciDb, buka_db_memori};
use ata_core::penjualan::{
    InputAturDiskonBaris, InputAturDiskonKeranjang, InputBayarTunai, InputBuatKeranjang,
    InputTambahBarang, atur_diskon_baris, atur_diskon_keranjang, bayar_tunai, buat_keranjang,
    tambah_barang,
};
use ata_core::perintah::{
    CommandHeader, CommandType, PaymentMethod, PerintahTersandi, SaleCompleteBody, SaleLine,
    SalePayment, SessionOpenBody, VERSI_FORMAT_V1, buat_perintah, hash_awal, hitung_hash,
};
use ata_core::sesi::{InputBukaKasir, buat_hash_pin, buka_kasir};
use ata_core::uang::{Diskon, Rupiah};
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
    let tmpdir = TempDir::new().expect("gagal membuat tmpdir");
    let cert_path = tmpdir.path().join("cert.pem");
    let key_path = tmpdir.path().join("key.pem");
    std::fs::write(&cert_path, cert.cert.pem().as_bytes()).expect("gagal menulis cert");
    std::fs::write(&key_path, cert.signing_key.serialize_pem().as_bytes())
        .expect("gagal menulis key");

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
    device_id: Uuid,
    user_id: Uuid,
    product_id: Uuid,
    tgl_yyyymmdd: u32,
    now_ms: i64,
}

async fn siapkan_fixture(admin: &tokio_postgres::Client, suffix: &str) -> Fixture {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let user_id = Uuid::now_v7();
    let product_id = Uuid::now_v7();
    let pubkey: Vec<u8> = vec![0x33; 32];

    let row_tgl = admin
        .query_one(
            "SELECT to_char(now() AT TIME ZONE 'UTC', 'YYYYMMDD')::int, \
                    (extract(epoch from now()) * 1000)::bigint",
            &[],
        )
        .await
        .expect("gagal membaca tanggal UTC dari PG");
    let tgl_i32: i32 = row_tgl.get(0);
    let now_ms: i64 = row_tgl.get(1);
    let tgl_yyyymmdd = u32::try_from(tgl_i32).expect("tanggal UTC negatif");

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
            &[&tenant_id, &format!("Toko Uang {suffix}")],
        )
        .await
        .expect("gagal insert tenant");
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &format!("UG{suffix}")],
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
                &format!("U{suffix}"),
                &pubkey,
            ],
        )
        .await
        .expect("gagal insert device");
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Kasir Uang', true)",
            &[&tenant_id, &user_id],
        )
        .await
        .expect("gagal insert app_user");
    admin
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name) VALUES ($1, $2, $3, 'Kopi Uji')",
            &[&tenant_id, &product_id, &format!("SKU-UG-{suffix}")],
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
        now_ms,
    }
}

fn buat_header(fx: &Fixture, seq: u64, cmd_type: i32) -> CommandHeader {
    CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: fx.tenant_id.as_bytes().to_vec(),
        store_id: fx.store_id.as_bytes().to_vec(),
        device_id: fx.device_id.as_bytes().to_vec(),
        device_seq: seq,
        command_id: Uuid::now_v7().as_bytes().to_vec(),
        command_type: cmd_type,
        occurred_at_ms: fx.now_ms,
        business_date: fx.tgl_yyyymmdd,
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
async fn bug0015_e2e_ata_core_diskon_baris_dan_diskon_keranjang_diterima_bersih() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "01").await;

    let mut db = buka_db_memori(&KunciDb::dari_bytes([0x55; 32])).expect("buka db memori gagal");
    let awal = hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes());
    db.conn()
        .execute(
            "INSERT INTO device_state \
             (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash) \
             VALUES (1, ?1, ?2, ?3, 'U01', 'UG01', 1, ?4)",
            (
                fx.tenant_id.as_bytes().as_slice(),
                fx.store_id.as_bytes().as_slice(),
                fx.device_id.as_bytes().as_slice(),
                awal.as_slice(),
            ),
        )
        .expect("insert device_state gagal");

    let hash_pin = buat_hash_pin("123456").expect("hash pin gagal");
    db.conn()
        .execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash) VALUES (?1, 'Kasir E2E', 'cashier', ?2)",
            (fx.user_id.as_bytes().as_slice(), &hash_pin),
        )
        .expect("insert app_user lokal gagal");
    db.conn()
        .execute(
            "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'SKU-UG-01', 'Kopi Uji', 1)",
            [fx.product_id.as_bytes().as_slice()],
        )
        .expect("insert product lokal gagal");
    db.conn()
        .execute(
            "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 1000, NULL, 12000)",
            [fx.product_id.as_bytes().as_slice()],
        )
        .expect("insert price lokal gagal");

    // 1) Buka sesi di ata-core.
    buka_kasir(
        &mut db,
        &InputBukaKasir {
            command_id: *Uuid::now_v7().as_bytes(),
            session_id: *Uuid::now_v7().as_bytes(),
            business_date: fx.tgl_yyyymmdd,
            actor_user_id: *fx.user_id.as_bytes(),
            occurred_at_ms: fx.now_ms,
            catalog_version: 1,
            opening_cash: 100_000,
        },
    )
    .expect("buka_kasir ata-core gagal");

    // 2) Keranjang: 2 x 12.000 = 24.000, diskon baris 4.000 (sisa 20.000), diskon keranjang 10% = 2.000 -> total 18.000.
    let cart_id = *Uuid::now_v7().as_bytes();
    let sale_id = *Uuid::now_v7().as_bytes();
    let c = buat_keranjang(&mut db, &InputBuatKeranjang { cart_id, sale_id })
        .expect("buat_keranjang gagal");
    let c = tambah_barang(
        &mut db,
        &InputTambahBarang {
            cart_id,
            expected_revision: c.revision,
            product_id: *fx.product_id.as_bytes(),
            qty_milli: 2_000,
            sekarang_ms: fx.now_ms + 1_000,
        },
    )
    .expect("tambah_barang gagal");
    let c = atur_diskon_baris(
        &mut db,
        &InputAturDiskonBaris {
            cart_id,
            expected_revision: c.revision,
            line_no: 1,
            diskon: Diskon::Nominal(Rupiah::dari_i64(4_000)),
        },
    )
    .expect("atur_diskon_baris gagal");
    let c = atur_diskon_keranjang(
        &mut db,
        &InputAturDiskonKeranjang {
            cart_id,
            expected_revision: c.revision,
            diskon: Diskon::PersenBps(1_000),
        },
    )
    .expect("atur_diskon_keranjang gagal");
    assert_eq!(c.discount, 2_000);
    assert_eq!(c.ringkasan.total.nilai(), 18_000);

    bayar_tunai(
        &mut db,
        &InputBayarTunai {
            command_id: *Uuid::now_v7().as_bytes(),
            payment_id: *Uuid::now_v7().as_bytes(),
            print_job_id: *Uuid::now_v7().as_bytes(),
            cart_id,
            expected_revision: c.revision,
            actor_user_id: *fx.user_id.as_bytes(),
            occurred_at_ms: fx.now_ms + 2_000,
            catalog_version: 1,
            paid: 20_000,
        },
    )
    .expect("bayar_tunai gagal");

    // 3) Ambil semua perintah dari SQLite ata-core dan kirim langsung ke server PG 19.
    let perintah_mentah: Vec<(Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>)> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT header, body, prev_hash, hash FROM command ORDER BY device_seq ASC")
            .expect("prepare command gagal");
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .expect("query command gagal");
        rows.collect::<Result<Vec<_>, _>>()
            .expect("collect command gagal")
    };
    let perintah_lokal: Vec<PerintahTersandi> = perintah_mentah
        .into_iter()
        .map(|(header, body, prev_vec, hash_vec)| PerintahTersandi {
            header,
            body,
            prev_hash: prev_vec.try_into().expect("prev_hash bukan 32 byte"),
            hash: hash_vec.try_into().expect("hash bukan 32 byte"),
        })
        .collect();
    assert_eq!(perintah_lokal.len(), 2);

    for p in &perintah_lokal {
        let (st, v) = kirim_cmd(&srv, p).await;
        assert_eq!(
            st,
            StatusCode::OK,
            "perintah dari ata-core harus ACCEPTED: {v}"
        );
        assert_eq!(parse_balasan(&v).status, StatusBalasan::Accepted);
    }

    // 4) Pastikan sale.total = 18.000, sale.cart_discount = 2.000, outbox cocok, dan 0 tanda periksa.
    let sale_uuid = Uuid::from_bytes(sale_id);
    let sale_row = srv
        .admin
        .query_one(
            "SELECT total, cart_discount FROM sale WHERE tenant_id = $1 AND sale_id = $2",
            &[&fx.tenant_id, &sale_uuid],
        )
        .await
        .expect("query sale e2e gagal");
    let total_db: i64 = sale_row.get(0);
    let cart_disc_db: i64 = sale_row.get(1);
    assert_eq!(total_db, 18_000);
    assert_eq!(cart_disc_db, 2_000);

    let outbox_payload: serde_json::Value = srv
        .admin
        .query_one(
            "SELECT payload FROM outbox WHERE tenant_id = $1 AND event_type = 'sale_completed'",
            &[&fx.tenant_id],
        )
        .await
        .expect("query outbox e2e gagal")
        .get(0);
    assert_eq!(outbox_payload["cart_discount"], 2_000);
    assert_eq!(outbox_payload["needs_amount_review"], false);

    let jml_flag: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM sale_amount_review_flag WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect("query flag e2e gagal")
        .get(0);
    assert_eq!(
        jml_flag, 0,
        "e2e diskon keranjang tidak boleh membuat tanda periksa"
    );

    srv.handle.shutdown();
}

#[tokio::test]
async fn bug0015_selisih_angka_paid_kurang_rollback_dan_isolasi_tenant() {
    let srv = jalankan_server_uji().await;
    let fx_a = siapkan_fixture(&srv.admin, "02").await;
    let fx_b = siapkan_fixture(&srv.admin, "03").await;

    let session_id = Uuid::now_v7();
    let p_open = buat_perintah(
        &buat_header(&fx_a, 1, CommandType::SessionOpen as i32),
        &SessionOpenBody {
            session_id: session_id.as_bytes().to_vec(),
            opening_cash: 100_000,
        },
        hash_awal(fx_a.tenant_id.as_bytes(), fx_a.device_id.as_bytes()),
    )
    .expect("buat open gagal");
    assert_eq!(kirim_cmd(&srv, &p_open).await.0, StatusCode::OK);

    // 1) Sale QRIS dengan total tidak cocok (seq=2) -> 200 ACCEPTED + TOTAL_MISMATCH.
    let pref_ref = format!("REF-UANG-{}", Uuid::now_v7().simple());
    let sale_total_salah = Uuid::now_v7();
    let p_total_salah = buat_perintah_mentah(
        &buat_header(&fx_a, 2, CommandType::SaleComplete as i32),
        SaleCompleteBody {
            sale_id: sale_total_salah.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: format!("UG02-1-{}", Uuid::now_v7().simple()),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: fx_a.product_id.as_bytes().to_vec(),
                name: "Kopi Uji".to_owned(),
                qty_milli: 1_500,
                unit_price: 3_333,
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
                amount: 4_500,
                provider: "qris-uji".to_owned(),
                provider_ref: pref_ref.clone(),
            }],
            total: 4_500,
            paid: 4_500,
            change_due: 0,
            cart_discount: 0,
        }
        .encode_to_vec(),
        p_open.hash,
    );
    let (st, v) = kirim_cmd(&srv, &p_total_salah).await;
    assert_eq!(st, StatusCode::OK, "total salah tetap diterima: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Accepted);

    // Kirim ulang identik -> DUPLICATE, tanda periksa tidak ganda.
    assert_eq!(kirim_cmd(&srv, &p_total_salah).await.0, StatusCode::OK);

    // 2) Khusus paid < total (keduanya >= 0) -> 200 ACCEPTED + PAID_LESS_THAN_TOTAL (seq=3).
    let sale_kurang_bayar = Uuid::now_v7();
    let p_kurang_bayar = buat_perintah_mentah(
        &buat_header(&fx_a, 3, CommandType::SaleComplete as i32),
        SaleCompleteBody {
            sale_id: sale_kurang_bayar.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: format!("UG02-2-{}", Uuid::now_v7().simple()),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: fx_a.product_id.as_bytes().to_vec(),
                name: "Kopi Uji".to_owned(),
                qty_milli: 1_000,
                unit_price: 10_000,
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
                amount: 10_000,
                provider: String::new(),
                provider_ref: String::new(),
            }],
            total: 10_000,
            paid: 7_000,
            change_due: 0,
            cart_discount: 0,
        }
        .encode_to_vec(),
        p_total_salah.hash,
    );
    let (st, v) = kirim_cmd(&srv, &p_kurang_bayar).await;
    assert_eq!(st, StatusCode::OK, "paid < total wajib 200 ACCEPTED: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Accepted);

    // 3) Rollback atomik: sale berselisih dengan provider_ref ganda -> 422 QUARANTINED, tanpa tanda baru.
    let p_rollback = buat_perintah_mentah(
        &buat_header(&fx_a, 4, CommandType::SaleComplete as i32),
        SaleCompleteBody {
            sale_id: Uuid::now_v7().as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: format!("UG02-3-{}", Uuid::now_v7().simple()),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: fx_a.product_id.as_bytes().to_vec(),
                name: "Kopi Uji".to_owned(),
                qty_milli: 1_000,
                unit_price: 10_000,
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
                amount: 8_000,
                provider: "qris-uji".to_owned(),
                provider_ref: pref_ref,
            }],
            total: 9_000,
            paid: 9_000,
            change_due: 0,
            cart_discount: 0,
        }
        .encode_to_vec(),
        p_kurang_bayar.hash,
    );
    let (st, v) = kirim_cmd(&srv, &p_rollback).await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "provider_ref ganda: {v}"
    );

    let flags = srv
        .admin
        .query(
            "SELECT device_seq, reported_total, expected_total, reported_paid, \
                    expected_change_due, reason \
             FROM sale_amount_review_flag \
             WHERE tenant_id = $1 ORDER BY device_seq ASC",
            &[&fx_a.tenant_id],
        )
        .await
        .expect("query flag gagal");
    assert_eq!(flags.len(), 2, "harus tepat 2 tanda periksa");

    assert_eq!(flags[0].get::<_, i64>(0), 2);
    assert_eq!(flags[0].get::<_, i64>(1), 4_500);
    assert_eq!(flags[0].get::<_, i64>(2), 5_000);
    assert_eq!(flags[0].get::<_, String>(5), "TOTAL_MISMATCH");

    assert_eq!(flags[1].get::<_, i64>(0), 3);
    assert_eq!(flags[1].get::<_, i64>(1), 10_000);
    assert_eq!(flags[1].get::<_, i64>(2), 10_000);
    assert_eq!(flags[1].get::<_, i64>(3), 7_000);
    assert_eq!(flags[1].get::<_, Option<i64>>(4), None);
    assert_eq!(flags[1].get::<_, String>(5), "PAID_LESS_THAN_TOTAL");

    // 4) Isolasi tenant RLS & hak ata_app (hanya SELECT & INSERT).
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
        .query_one("SELECT count(*) FROM sale_amount_review_flag", &[])
        .await
        .expect("query tenant_b gagal")
        .get(0);
    assert_eq!(terlihat_b, 0);

    app_client
        .execute(
            "SELECT set_config('app.tenant_id', $1, false)",
            &[&fx_a.tenant_id.to_string()],
        )
        .await
        .expect("set tenant_a gagal");
    let err_upd = app_client
        .execute(
            "UPDATE sale_amount_review_flag SET reason = 'ubah' WHERE tenant_id = $1",
            &[&fx_a.tenant_id],
        )
        .await
        .expect_err("ata_app tidak boleh UPDATE sale_amount_review_flag");
    assert_eq!(err_upd.code().map(|c| c.code()), Some("42501"));
    let err_del = app_client
        .execute(
            "DELETE FROM sale_amount_review_flag WHERE tenant_id = $1",
            &[&fx_a.tenant_id],
        )
        .await
        .expect_err("ata_app tidak boleh DELETE sale_amount_review_flag");
    assert_eq!(err_del.code().map(|c| c.code()), Some("42501"));

    srv.handle.shutdown();
}

#[tokio::test]
async fn bug0015_data_mustahil_dikarantina() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "04").await;

    let session_id = Uuid::now_v7();
    let p_open = buat_perintah(
        &buat_header(&fx, 1, CommandType::SessionOpen as i32),
        &SessionOpenBody {
            session_id: session_id.as_bytes().to_vec(),
            opening_cash: 50_000,
        },
        hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes()),
    )
    .expect("buat open gagal");
    assert_eq!(kirim_cmd(&srv, &p_open).await.0, StatusCode::OK);

    // payment.amount negatif -> 422 QUARANTINED tanpa masuk ke sale maupun flag.
    let p_bad_pay = buat_perintah_mentah(
        &buat_header(&fx, 2, CommandType::SaleComplete as i32),
        SaleCompleteBody {
            sale_id: Uuid::now_v7().as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: format!("UG04-BAD-{}", Uuid::now_v7().simple()),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: fx.product_id.as_bytes().to_vec(),
                name: "Kopi Uji".to_owned(),
                qty_milli: 1_000,
                unit_price: 10_000,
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
                amount: -500,
                provider: String::new(),
                provider_ref: String::new(),
            }],
            total: 10_000,
            paid: 10_000,
            change_due: 0,
            cart_discount: 0,
        }
        .encode_to_vec(),
        p_open.hash,
    );
    let (st, v) = kirim_cmd(&srv, &p_bad_pay).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "payment negatif: {v}");
    assert_eq!(parse_balasan(&v).status, StatusBalasan::Quarantined);

    let jml_sale: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM sale WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect("query sale gagal")
        .get(0);
    assert_eq!(jml_sale, 0);

    let jml_flag: i64 = srv
        .admin
        .query_one(
            "SELECT count(*) FROM sale_amount_review_flag WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect("query flag gagal")
        .get(0);
    assert_eq!(jml_flag, 0);

    srv.handle.shutdown();
}
