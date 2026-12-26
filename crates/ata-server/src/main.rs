//! Binary server HTTPS `ata-server`.
//!
//! Variabel lingkungan yang dibutuhkan:
//! - `ATA_DATABASE_URL`: URL koneksi PostgreSQL (wajib memakai peran `ata_app`)
//! - `ATA_TLS_CERT_PATH`: path file sertifikat TLS PEM
//! - `ATA_TLS_KEY_PATH`: path file kunci privat TLS PEM
//! - `ATA_BIND_ADDR`: alamat listen (bawaan `127.0.0.1:8443`)

use ata_server::handler::buat_router;
use ata_server::store::StorePg;
use axum_server::tls_rustls::RustlsConfig;
use deadpool_postgres::{Config, Runtime};
use std::env;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use tokio_postgres::NoTls;

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(err) = jalankan().await {
        eprintln!("ata-server berhenti dengan kesalahan: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn jalankan() -> Result<(), String> {
    let db_url = env::var("ATA_DATABASE_URL")
        .map_err(|_| "variabel ATA_DATABASE_URL wajib diisi".to_owned())?;
    let cert_path = env::var("ATA_TLS_CERT_PATH")
        .map_err(|_| "variabel ATA_TLS_CERT_PATH wajib diisi".to_owned())?;
    let key_path = env::var("ATA_TLS_KEY_PATH")
        .map_err(|_| "variabel ATA_TLS_KEY_PATH wajib diisi".to_owned())?;
    let bind_raw = env::var("ATA_BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8443".to_owned());
    let addr: SocketAddr = bind_raw
        .parse()
        .map_err(|e| format!("ATA_BIND_ADDR '{bind_raw}' tidak valid: {e}"))?;

    let mut cfg = Config::new();
    cfg.url = Some(db_url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool PostgreSQL: {e}"))?;

    let tls_config = RustlsConfig::from_pem_file(&cert_path, &key_path)
        .await
        .map_err(|e| format!("gagal memuat sertifikat/kunci TLS: {e}"))?;

    let store = Arc::new(StorePg::baru(pool));
    let app = buat_router(store);

    let handle = axum_server::Handle::new();
    let shutdown_handle = handle.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            shutdown_handle.graceful_shutdown(Some(std::time::Duration::from_secs(10)));
        }
    });

    println!("ata-server HTTPS berjalan di https://{addr}");
    axum_server::bind_rustls(addr, tls_config)
        .handle(handle)
        .serve(app.into_make_service())
        .await
        .map_err(|e| format!("server HTTPS gagal: {e}"))?;

    Ok(())
}
