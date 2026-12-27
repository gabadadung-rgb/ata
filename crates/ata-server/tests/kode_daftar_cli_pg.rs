//! Tes integrasi PostgreSQL 19 untuk tugas `4.2b.1` (`ADR-0026`):
//! - validasi `device_code` (`1..=16`, hanya `A-Z`, `a-z`, `0-9`, `-`),
//! - `store_code` pada `BalasanDaftarPerangkat`,
//! - penolakan peran `superuser` dan non-superuser `BYPASSRLS` tanpa menyimpan data,
//! - menjalankan binary CLI `ata-buat-kode-daftar` langsung ke PostgreSQL 19.

use std::net::SocketAddr;
use std::process::Command;
use std::sync::Arc;

use ata_server::enroll::{
    BalasanDaftarPerangkat, DaftarPerangkatRequest, MASA_BERLAKU_DEFAULT_DETIK,
    PANJANG_KUNCI_PUBLIK_ED25519, pesan_bukti_kunci, validasi_device_code,
};
use ata_server::handler::buat_router;
use ata_server::proto_api::encode_hex;
use ata_server::store::StorePg;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use axum_server::tls_rustls::RustlsConfig;
use deadpool_postgres::{Config, Runtime};
use tokio::net::TcpListener;
use tokio_postgres::NoTls;
use uuid::Uuid;

async fn buat_pools() -> Result<
    (
        deadpool_postgres::Pool,
        deadpool_postgres::Pool,
        String,
        String,
    ),
    String,
> {
    let admin_url = std::env::var("ATA_TEST_ADMIN_URL")
        .map_err(|_| "ATA_TEST_ADMIN_URL wajib ada".to_owned())?;
    let app_url =
        std::env::var("ATA_TEST_APP_URL").map_err(|_| "ATA_TEST_APP_URL wajib ada".to_owned())?;

    let mut admin_cfg = Config::new();
    admin_cfg.url = Some(admin_url.clone());
    let admin_pool = admin_cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;

    let mut app_cfg = Config::new();
    app_cfg.url = Some(app_url.clone());
    let app_pool = app_cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;

    Ok((admin_pool, app_pool, admin_url, app_url))
}

async fn siapkan_fixture_toko(
    admin_pool: &deadpool_postgres::Pool,
    store_code: &str,
) -> Result<(Uuid, Uuid, Uuid), String> {
    let admin = admin_pool.get().await.map_err(|e| e.to_string())?;
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let owner_id = Uuid::now_v7();

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Toko Kode Daftar')",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) \
             VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &store_code],
        )
        .await
        .map_err(|e| e.to_string())?;
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) \
             VALUES ($1, $2, 'Pemilik Uji', true)",
            &[&tenant_id, &owner_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    admin
        .execute(
            "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) \
             VALUES ($1, $2, 'owner', NULL)",
            &[&tenant_id, &owner_id],
        )
        .await
        .map_err(|e| e.to_string())?;

    Ok((tenant_id, store_id, owner_id))
}

#[test]
fn validasi_device_code_sesuai_adr_0026() {
    for buruk in [
        "",
        "   ",
        "12345678901234567",
        "KSR_01",
        "KSR 01",
        "KSR/01",
        "KSR@01",
        "KSR.01",
        "KSR\n01",
    ] {
        assert!(
            validasi_device_code(buruk).is_err(),
            "device_code '{buruk}' seharusnya ditolak"
        );
    }

    assert_eq!(validasi_device_code("A").ok().as_deref(), Some("A"));
    assert_eq!(
        validasi_device_code("KSR-01").ok().as_deref(),
        Some("KSR-01")
    );
    assert_eq!(
        validasi_device_code("Kasir-Utama-1234").ok().as_deref(),
        Some("Kasir-Utama-1234")
    );
}

#[tokio::test]
async fn enroll_mengembalikan_store_code_toko() -> Result<(), String> {
    let (admin_pool, app_pool, _admin_url, _app_url) = buat_pools().await?;
    let store_code = format!("SC-{}", &Uuid::now_v7().simple().to_string()[..6]);
    let (tenant_id, store_id, owner_id) = siapkan_fixture_toko(&admin_pool, &store_code).await?;

    let store = Arc::new(StorePg::baru(app_pool));
    let kode = store
        .buat_kode_daftar(
            tenant_id,
            store_id,
            "KSR-SC-01",
            owner_id,
            MASA_BERLAKU_DEFAULT_DETIK,
        )
        .await
        .map_err(|e| e.to_string())?;

    let cert =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned(), "127.0.0.1".to_owned()])
            .map_err(|e| e.to_string())?;
    let cert_pem = cert.cert.pem();
    let key_pem = cert.signing_key.serialize_pem();
    let tls = RustlsConfig::from_pem(cert_pem.as_bytes().to_vec(), key_pem.as_bytes().to_vec())
        .await
        .map_err(|e| e.to_string())?;

    let app = buat_router(store);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let addr: SocketAddr = listener.local_addr().map_err(|e| e.to_string())?;
    let std_listener = listener.into_std().map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        if let Ok(server) = axum_server::from_tcp_rustls(std_listener, tls) {
            let _ = server.serve(app.into_make_service()).await;
        }
    });

    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|e| format!("{e:?}"))?;
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|e| format!("{e:?}"))?;
    let pub_arr: [u8; PANJANG_KUNCI_PUBLIK_ED25519] = kp
        .public_key()
        .as_ref()
        .try_into()
        .map_err(|_| "panjang public key Ed25519 bukan 32 byte".to_owned())?;
    let pesan_bukti = pesan_bukti_kunci(tenant_id, &kode.code_hash, &pub_arr);
    let bukti = kp.sign(&pesan_bukti);
    let req = DaftarPerangkatRequest {
        tenant_id: tenant_id.to_string(),
        enrollment_code: kode.enrollment_code,
        public_key: encode_hex(&pub_arr),
        proof_signature: encode_hex(bukti.as_ref()),
    };

    let req_cert =
        reqwest::Certificate::from_pem(cert_pem.as_bytes()).map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder()
        .add_root_certificate(req_cert)
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(format!(
            "https://127.0.0.1:{}/v1/devices/enroll",
            addr.port()
        ))
        .json(&req)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(resp.status().as_u16(), 201);

    let balasan: BalasanDaftarPerangkat = resp.json().await.map_err(|e| e.to_string())?;
    assert_eq!(balasan.store_code, store_code);
    assert_eq!(balasan.store_id, store_id.to_string());
    Ok(())
}

#[tokio::test]
async fn buat_kode_daftar_menolak_superuser_dan_bypassrls_tanpa_simpan_data() -> Result<(), String>
{
    let (admin_pool, _app_pool, _admin_url, app_url) = buat_pools().await?;
    let store_code = format!("BP-{}", &Uuid::now_v7().simple().to_string()[..6]);
    let (tenant_id, store_id, owner_id) = siapkan_fixture_toko(&admin_pool, &store_code).await?;

    // 1) Peran superuser (admin_pool) harus ditolak.
    let admin_store = StorePg::baru(admin_pool.clone());
    let err_super = admin_store
        .buat_kode_daftar(
            tenant_id,
            store_id,
            "KSR-SUP-01",
            owner_id,
            MASA_BERLAKU_DEFAULT_DETIK,
        )
        .await;
    assert!(err_super.is_err(), "peran superuser harus ditolak");

    // 2) Peran non-superuser dengan BYPASSRLS harus ditolak.
    let admin = admin_pool.get().await.map_err(|e| e.to_string())?;
    let suf = &Uuid::now_v7().simple().to_string()[..8];
    let role_name = format!("ata_bypass_{suf}");
    let role_pw = format!("pw_{suf}_bypass");

    admin
        .batch_execute(&format!(
            "CREATE ROLE {role_name} LOGIN NOSUPERUSER BYPASSRLS NOINHERIT NOCREATEDB NOCREATEROLE PASSWORD '{role_pw}'; \
             GRANT ata_app TO {role_name}; \
             GRANT USAGE ON SCHEMA public TO {role_name}; \
             GRANT SELECT, INSERT ON TABLE device_enrollment_code TO {role_name}; \
             GRANT SELECT ON TABLE app_user, role_assignment, device TO {role_name};"
        ))
        .await
        .map_err(|e| e.to_string())?;

    let bypass_url = ganti_user_password_url(&app_url, &role_name, &role_pw)?;
    let mut bypass_cfg = Config::new();
    bypass_cfg.url = Some(bypass_url);
    let bypass_pool = bypass_cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;
    let bypass_store = StorePg::baru(bypass_pool);

    let err_bypass = bypass_store
        .buat_kode_daftar(
            tenant_id,
            store_id,
            "KSR-BYP-01",
            owner_id,
            MASA_BERLAKU_DEFAULT_DETIK,
        )
        .await;

    // Bersihkan peran uji terlebih dulu sebelum assert.
    let _ = admin
        .batch_execute(&format!(
            "REVOKE ALL ON TABLE device_enrollment_code, app_user, role_assignment, device FROM {role_name}; \
             REVOKE USAGE ON SCHEMA public FROM {role_name}; \
             REVOKE ata_app FROM {role_name}; \
             DROP ROLE {role_name};"
        ))
        .await;

    assert!(
        err_bypass.is_err(),
        "peran non-superuser dengan BYPASSRLS harus ditolak"
    );

    let jumlah: i64 = admin
        .query_one(
            "SELECT COUNT(*) FROM device_enrollment_code WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(
        jumlah, 0,
        "tidak boleh ada kode daftar tersimpan saat superuser atau BYPASSRLS ditolak"
    );
    Ok(())
}

#[tokio::test]
async fn cli_ata_buat_kode_daftar_langsung_ke_pg19() -> Result<(), String> {
    let (admin_pool, _app_pool, admin_url, app_url) = buat_pools().await?;
    let store_code = format!("CL-{}", &Uuid::now_v7().simple().to_string()[..6]);
    let (tenant_id, store_id, owner_id) = siapkan_fixture_toko(&admin_pool, &store_code).await?;

    let bin = env!("CARGO_BIN_EXE_ata-buat-kode-daftar");

    // 1) Jalankan dengan peran ata_app -> harus berhasil dan mencetak tenant_id + kode.
    let out_ok = Command::new(bin)
        .env("ATA_DATABASE_URL", &app_url)
        .args([
            "--tenant-id",
            &tenant_id.to_string(),
            "--store-id",
            &store_id.to_string(),
            "--device-code",
            "KSR-CLI-01",
            "--created-by",
            &owner_id.to_string(),
        ])
        .output()
        .map_err(|e| format!("gagal menjalankan binary CLI: {e}"))?;

    let stdout_ok = String::from_utf8_lossy(&out_ok.stdout);
    let stderr_ok = String::from_utf8_lossy(&out_ok.stderr);
    assert!(
        out_ok.status.success(),
        "CLI ata-buat-kode-daftar gagal: stdout={stdout_ok} stderr={stderr_ok}"
    );
    assert!(
        stdout_ok.contains(&format!("tenant_id={tenant_id}")),
        "stdout harus memuat tenant_id: {stdout_ok}"
    );
    assert!(
        stdout_ok.contains("device_code=KSR-CLI-01"),
        "stdout harus memuat device_code: {stdout_ok}"
    );
    assert!(
        stdout_ok.contains("enrollment_code="),
        "stdout harus memuat enrollment_code: {stdout_ok}"
    );

    // 2) Jalankan dengan peran superuser -> harus gagal dan tidak menambah baris.
    let out_fail = Command::new(bin)
        .env("ATA_DATABASE_URL", &admin_url)
        .args([
            "--tenant-id",
            &tenant_id.to_string(),
            "--store-id",
            &store_id.to_string(),
            "--device-code",
            "KSR-CLI-02",
            "--created-by",
            &owner_id.to_string(),
        ])
        .output()
        .map_err(|e| format!("gagal menjalankan binary CLI (superuser): {e}"))?;
    assert!(
        !out_fail.status.success(),
        "CLI harus menolak peran superuser"
    );

    let admin = admin_pool.get().await.map_err(|e| e.to_string())?;
    let jumlah: i64 = admin
        .query_one(
            "SELECT COUNT(*) FROM device_enrollment_code WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(jumlah, 1, "hanya panggilan ata_app yang boleh tersimpan");
    Ok(())
}

fn ganti_user_password_url(url: &str, user: &str, password: &str) -> Result<String, String> {
    let (skema, sisa) = url
        .split_once("://")
        .ok_or_else(|| "URL database tidak valid".to_owned())?;
    let (_kred, host_dan_db) = sisa
        .split_once('@')
        .ok_or_else(|| "URL database tidak memiliki kredensial".to_owned())?;
    Ok(format!("{skema}://{user}:{password}@{host_dan_db}"))
}
