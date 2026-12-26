//! Tes integrasi HTTPS + PostgreSQL 19 untuk pendaftaran perangkat (`POST /v1/devices/enroll`).
//!
//! Dijalankan oleh job CI `skema-pg19` dengan:
//!   `cargo test -p ata-server --test daftar_perangkat_pg --features pg-tests`

use ata_core::perintah::{
    CommandHeader, CommandType, SessionOpenBody, VERSI_FORMAT_V1, buat_perintah, hash_awal,
};
use ata_server::enroll::{
    BalasanDaftarPerangkat, DaftarPerangkatRequest, MASA_BERLAKU_DEFAULT_DETIK, StatusPerangkat,
    decode_kode_daftar, hash_kode_daftar, pesan_bukti_kunci,
};
use ata_server::handler::buat_router;
use ata_server::proto_api::{BalasanPerintah, KirimPerintahRequest, StatusBalasan, encode_hex};
use ata_server::store::{ErrorDaftar, StorePg};
use aws_lc_rs::rand as aws_rand;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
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
    pool_app: deadpool_postgres::Pool,
    store: Arc<StorePg>,
    handle: axum_server::Handle<SocketAddr>,
    _tmpdir: TempDir,
}

struct FixtureToko {
    tenant_id: Uuid,
    store_id: Uuid,
    owner_id: Uuid,
    cashier_id: Uuid,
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
    let pool_app = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .expect("gagal membuat pool ata_app");

    // Pastikan pool benar-benar peran non-superuser tanpa BYPASSRLS.
    let cek_client = pool_app.get().await.expect("gagal ambil koneksi ata_app");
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
        .expect("gagal membaca alamat lokal");

    let store = Arc::new(StorePg::baru(pool_app.clone()));
    let app = buat_router(Arc::clone(&store));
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
        reqwest::Certificate::from_der(&cert_der).expect("gagal memuat sertifikat CA sementara");
    let client_http = reqwest::Client::builder()
        .add_root_certificate(req_cert)
        .build()
        .expect("gagal membuat reqwest client");

    ServerUji {
        base_url: format!("https://{addr}"),
        client_http,
        admin,
        pool_app,
        store,
        handle,
        _tmpdir: tmpdir,
    }
}

async fn siapkan_fixture(admin: &tokio_postgres::Client, label: &str) -> FixtureToko {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let owner_id = Uuid::now_v7();
    let cashier_id = Uuid::now_v7();

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 0, $2)",
            &[&tenant_id, &format!("Tenant Uji {label}")],
        )
        .await
        .expect("gagal insert tenant");

    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) \
             VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &format!("TK-{label}")],
        )
        .await
        .expect("gagal insert store");

    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Pemilik', true)",
            &[&tenant_id, &owner_id],
        )
        .await
        .expect("gagal insert owner");

    admin
        .execute(
            "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) \
             VALUES ($1, $2, 'owner', NULL)",
            &[&tenant_id, &owner_id],
        )
        .await
        .expect("gagal insert role owner");

    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Kasir', true)",
            &[&tenant_id, &cashier_id],
        )
        .await
        .expect("gagal insert cashier");

    admin
        .execute(
            "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) \
             VALUES ($1, $2, 'cashier', $3)",
            &[&tenant_id, &cashier_id, &store_id],
        )
        .await
        .expect("gagal insert role cashier");

    FixtureToko {
        tenant_id,
        store_id,
        owner_id,
        cashier_id,
    }
}

fn buat_request_enroll(tenant_id: Uuid, enrollment_code: &str) -> DaftarPerangkatRequest {
    let mut seed = [0_u8; 32];
    aws_rand::fill(&mut seed).expect("gagal bangkitkan seed Ed25519");
    let pair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("seed Ed25519 valid");
    let public_key: [u8; 32] = pair
        .public_key()
        .as_ref()
        .try_into()
        .expect("public key Ed25519 32 byte");

    let raw_kode = decode_kode_daftar(enrollment_code).expect("decode kode daftar valid");
    let code_hash = hash_kode_daftar(&raw_kode);
    let pesan = pesan_bukti_kunci(tenant_id, &code_hash, &public_key);
    let sig = pair.sign(&pesan);

    DaftarPerangkatRequest {
        tenant_id: tenant_id.to_string(),
        enrollment_code: enrollment_code.to_owned(),
        public_key: encode_hex(&public_key),
        proof_signature: encode_hex(sig.as_ref()),
    }
}

#[tokio::test]
async fn kode_daftar_sekali_pakai_dan_kasus_keamanan() {
    let srv = jalankan_server_uji().await;
    let fx_a = siapkan_fixture(&srv.admin, "33A").await;
    let fx_b = siapkan_fixture(&srv.admin, "33B").await;

    // 1) Kasir tidak boleh membuat kode daftar.
    let hasil_kasir = srv
        .store
        .buat_kode_daftar(
            fx_a.tenant_id,
            fx_a.store_id,
            "KSR-01",
            fx_a.cashier_id,
            MASA_BERLAKU_DEFAULT_DETIK,
        )
        .await;
    assert!(matches!(hasil_kasir, Err(ErrorDaftar::TidakBerwenang(_))));

    // 2) Pemilik membuat kode daftar; hanya hash 32 byte yang tersimpan di DB.
    let kode = srv
        .store
        .buat_kode_daftar(
            fx_a.tenant_id,
            fx_a.store_id,
            "KSR-01",
            fx_a.owner_id,
            MASA_BERLAKU_DEFAULT_DETIK,
        )
        .await
        .expect("pemilik harus berhasil membuat kode daftar");

    let db_hash: Vec<u8> = srv
        .admin
        .query_one(
            "SELECT code_hash FROM device_enrollment_code WHERE tenant_id = $1 AND code_id = $2",
            &[&fx_a.tenant_id, &kode.code_id],
        )
        .await
        .expect("baris kode harus ada")
        .get(0);
    assert_eq!(db_hash.as_slice(), kode.code_hash.as_slice());

    // 3) Query tanpa SET LOCAL app.tenant_id wajib gagal keras (Pilihan A fail-closed).
    let conn_tanpa_tenant = srv.pool_app.get().await.expect("gagal ambil koneksi pool");
    let hasil_tanpa_tenant = conn_tanpa_tenant
        .query("SELECT code_id FROM device_enrollment_code", &[])
        .await;
    assert!(
        hasil_tanpa_tenant.is_err(),
        "RLS fail-closed wajib menolak query tanpa app.tenant_id"
    );
    drop(conn_tanpa_tenant);

    // 4) Isolasi RLS: kode tenant A tidak bisa dipakai oleh tenant B.
    let req_tenant_b = buat_request_enroll(fx_b.tenant_id, &kode.enrollment_code);
    let resp_b = srv
        .client_http
        .post(format!("{}/v1/devices/enroll", srv.base_url))
        .json(&req_tenant_b)
        .send()
        .await
        .expect("gagal kirim enroll tenant B");
    assert_eq!(resp_b.status(), StatusCode::NOT_FOUND);

    // 5) Bukti tanda tangan Ed25519 rusak ditolak 403 dan kode belum terpakai.
    let mut req_rusak = buat_request_enroll(fx_a.tenant_id, &kode.enrollment_code);
    req_rusak.proof_signature = "00".repeat(64);
    let resp_rusak = srv
        .client_http
        .post(format!("{}/v1/devices/enroll", srv.base_url))
        .json(&req_rusak)
        .send()
        .await
        .expect("gagal kirim enroll bukti rusak");
    assert_eq!(resp_rusak.status(), StatusCode::FORBIDDEN);

    // 6) Pendaftaran sah berhasil -> 201 Created, status active.
    let req_sah = buat_request_enroll(fx_a.tenant_id, &kode.enrollment_code);
    let resp_ok = srv
        .client_http
        .post(format!("{}/v1/devices/enroll", srv.base_url))
        .json(&req_sah)
        .send()
        .await
        .expect("gagal kirim enroll sah");
    assert_eq!(resp_ok.status(), StatusCode::CREATED);
    let balasan: BalasanDaftarPerangkat = resp_ok.json().await.expect("balasan enroll valid");
    assert_eq!(balasan.store_id, fx_a.store_id.to_string());
    assert_eq!(balasan.device_code, "KSR-01");
    assert_eq!(balasan.status, StatusPerangkat::Active);
    let device_id = Uuid::parse_str(&balasan.device_id).expect("device_id harus UUID valid");

    // 7) Cek wajib ROADMAP: kode daftar TIDAK bisa dipakai dua kali (berurutan).
    let req_ulang = buat_request_enroll(fx_a.tenant_id, &kode.enrollment_code);
    let resp_ulang = srv
        .client_http
        .post(format!("{}/v1/devices/enroll", srv.base_url))
        .json(&req_ulang)
        .send()
        .await
        .expect("gagal kirim enroll ulang");
    assert_eq!(resp_ulang.status(), StatusCode::CONFLICT);

    // 8) Pilihan 3A: perangkat berstatus 'draining' tetap ditolak di /v1/commands sampai tugas 5.1.
    srv.admin
        .execute(
            "UPDATE device SET status = 'draining', drain_until = now() + interval '1 hour' \
             WHERE tenant_id = $1 AND device_id = $2",
            &[&fx_a.tenant_id, &device_id],
        )
        .await
        .expect("gagal ubah status ke draining");

    let header = CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: fx_a.tenant_id.as_bytes().to_vec(),
        store_id: fx_a.store_id.as_bytes().to_vec(),
        device_id: device_id.as_bytes().to_vec(),
        device_seq: 1,
        command_id: Uuid::now_v7().as_bytes().to_vec(),
        command_type: CommandType::SessionOpen as i32,
        occurred_at_ms: 1_766_707_200_000,
        business_date: 20_261_226,
        catalog_version: 1,
        actor_user_id: fx_a.cashier_id.as_bytes().to_vec(),
    };
    let body = SessionOpenBody {
        session_id: Uuid::now_v7().as_bytes().to_vec(),
        opening_cash_rp: 100_000,
    };
    let prev = hash_awal(fx_a.tenant_id.as_bytes(), device_id.as_bytes());
    let cmd = buat_perintah(prev, header.encode_to_vec(), body.encode_to_vec());
    let cmd_req = KirimPerintahRequest {
        header: encode_hex(&cmd.header),
        body: encode_hex(&cmd.body),
        prev_hash: encode_hex(&cmd.prev_hash),
        hash: encode_hex(&cmd.hash),
    };
    let resp_cmd = srv
        .client_http
        .post(format!("{}/v1/commands", srv.base_url))
        .json(&cmd_req)
        .send()
        .await
        .expect("gagal kirim perintah device draining");
    assert_eq!(resp_cmd.status(), StatusCode::FORBIDDEN);
    let balasan_cmd: BalasanPerintah = resp_cmd.json().await.expect("balasan command valid");
    assert_eq!(balasan_cmd.status, StatusBalasan::DeviceRejected);

    // 9) Pemakaian kode paralel serentak: tepat 1 sukses (201) dan 1 ditolak (409).
    let kode_paralel = srv
        .store
        .buat_kode_daftar(
            fx_a.tenant_id,
            fx_a.store_id,
            "KSR-02",
            fx_a.owner_id,
            MASA_BERLAKU_DEFAULT_DETIK,
        )
        .await
        .expect("gagal buat kode paralel");
    let req_p1 = buat_request_enroll(fx_a.tenant_id, &kode_paralel.enrollment_code);
    let req_p2 = buat_request_enroll(fx_a.tenant_id, &kode_paralel.enrollment_code);
    let url = format!("{}/v1/devices/enroll", srv.base_url);
    let (r1, r2) = tokio::join!(
        srv.client_http.post(&url).json(&req_p1).send(),
        srv.client_http.post(&url).json(&req_p2).send(),
    );
    let mut status_list = vec![
        r1.expect("request paralel 1 selesai").status(),
        r2.expect("request paralel 2 selesai").status(),
    ];
    status_list.sort_by_key(|s| s.as_u16());
    assert_eq!(
        status_list,
        vec![StatusCode::CREATED, StatusCode::CONFLICT],
        "pemakaian paralel harus meloloskan tepat satu request"
    );

    // 10) Kode kedaluwarsa ditolak 410 Gone.
    let kode_exp = srv
        .store
        .buat_kode_daftar(
            fx_a.tenant_id,
            fx_a.store_id,
            "KSR-03",
            fx_a.owner_id,
            MASA_BERLAKU_DEFAULT_DETIK,
        )
        .await
        .expect("gagal buat kode kedaluwarsa");
    srv.admin
        .execute(
            "UPDATE device_enrollment_code \
             SET created_at = now() - interval '2 hours', expires_at = now() - interval '1 hour' \
             WHERE tenant_id = $1 AND code_id = $2",
            &[&fx_a.tenant_id, &kode_exp.code_id],
        )
        .await
        .expect("gagal memundurkan waktu kedaluwarsa");
    let req_exp = buat_request_enroll(fx_a.tenant_id, &kode_exp.enrollment_code);
    let resp_exp = srv
        .client_http
        .post(&url)
        .json(&req_exp)
        .send()
        .await
        .expect("gagal kirim kode kedaluwarsa");
    assert_eq!(resp_exp.status(), StatusCode::GONE);

    srv.handle.shutdown();
}
