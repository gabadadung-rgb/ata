//! Binary server HTTPS `ata-server`.
//!
//! Variabel lingkungan yang dibutuhkan:
//! - `ATA_DATABASE_URL`: URL koneksi PostgreSQL (wajib memakai peran `ata_app`)
//! - `ATA_MAINT_DATABASE_URL`: URL koneksi PostgreSQL akun `ata_maint_worker` (wajib, kecuali `ATA_DISABLE_PARTITION_SCHEDULER=1` khusus dev/tes)
//! - `ATA_RESTORE_EPOCH`: UUID v4 acak di luar backup PostgreSQL (wajib; ganti setiap kali database dipulihkan dari backup)
//! - `ATA_TLS_CERT_PATH`: path file sertifikat TLS PEM
//! - `ATA_TLS_KEY_PATH`: path file kunci privat TLS PEM
//! - `ATA_BIND_ADDR`: alamat listen (bawaan `127.0.0.1:8443`)
//! - `ATA_SERVER_ENC_KEYS_FILE`: path file kunci privat `X25519`/`ML-KEM-768` berizin `0600` (opsional, wajib berpasangan dengan `ATA_SERVER_ED25519_SEED_FILE`)
//! - `ATA_SERVER_ED25519_SEED_FILE`: path file *seed* Ed25519 (32 byte) berizin `0600` (opsional, wajib berpasangan dengan `ATA_SERVER_ENC_KEYS_FILE`)

use ata_server::akuntansi::jalankan_pekerja_jurnal;
use ata_server::handler::buat_router;
use ata_server::partisi::{
    KonfigPartisi, baca_konfig_partisi, jalankan_penjadwal_partisi, pastikan_partisi_rutin,
};
use ata_server::restore_epoch::{baca_restore_epoch, periksa_dan_sinkronkan_restore_epoch};
use ata_server::store::StorePg;
use axum_server::tls_rustls::RustlsConfig;
use deadpool_postgres::{Config, Runtime};
use std::env;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use tokio::sync::watch;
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
    let restore_epoch_raw = env::var("ATA_RESTORE_EPOCH").ok();
    let restore_epoch =
        baca_restore_epoch(restore_epoch_raw.as_deref()).map_err(|e| e.to_string())?;
    let maint_url = env::var("ATA_MAINT_DATABASE_URL").ok();
    let disable_sched = env::var("ATA_DISABLE_PARTITION_SCHEDULER").ok();
    let konfig_partisi = baca_konfig_partisi(maint_url.as_deref(), disable_sched.as_deref())
        .map_err(|e| e.to_string())?;

    let cert_path = env::var("ATA_TLS_CERT_PATH")
        .map_err(|_| "variabel ATA_TLS_CERT_PATH wajib diisi".to_owned())?;
    let key_path = env::var("ATA_TLS_KEY_PATH")
        .map_err(|_| "variabel ATA_TLS_KEY_PATH wajib diisi".to_owned())?;
    let bind_raw = env::var("ATA_BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8443".to_owned());
    let addr: SocketAddr = bind_raw
        .parse()
        .map_err(|e| format!("ATA_BIND_ADDR '{bind_raw}' tidak valid: {e}"))?;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Pastikan partisi rutin tersedia SEBELUM server menerima kiriman HTTP.
    match konfig_partisi {
        KonfigPartisi::Aktif(url) => {
            let mut maint_cfg = Config::new();
            maint_cfg.url = Some(url);
            let maint_pool = maint_cfg
                .create_pool(Some(Runtime::Tokio1), NoTls)
                .map_err(|e| format!("gagal membuat pool pemeliharaan partisi: {e}"))?;

            pastikan_partisi_rutin(&maint_pool)
                .await
                .map_err(|e| format!("gagal menyiapkan partisi awal saat startup: {e}"))?;
            println!("ata-server: partisi awal siap, penjadwal partisi aktif (tiap 6 jam)");
            tokio::spawn(jalankan_penjadwal_partisi(maint_pool, shutdown_rx.clone()));
        }
        KonfigPartisi::NonaktifDevTes => {
            eprintln!(
                "PERINGATAN: penjadwal partisi otomatis dimatikan (ATA_DISABLE_PARTITION_SCHEDULER=1); hanya untuk dev/tes!"
            );
        }
    }

    let mut cfg = Config::new();
    cfg.url = Some(db_url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool PostgreSQL: {e}"))?;

    // Periksa dan sinkronkan ATA_RESTORE_EPOCH SEBELUM server menerima kiriman HTTP.
    let hasil_epoch = periksa_dan_sinkronkan_restore_epoch(&pool, restore_epoch)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(peringatan) = hasil_epoch.peringatan {
        eprintln!("{peringatan}");
    }
    if hasil_epoch.diperbarui {
        println!(
            "ata-server: ATA_RESTORE_EPOCH baru dicatat aktif ({})",
            hasil_epoch.epoch_aktif
        );
    } else {
        println!(
            "ata-server: ATA_RESTORE_EPOCH cocok ({})",
            hasil_epoch.epoch_aktif
        );
    }

    match env::var("ATA_OUTBOX_DATABASE_URL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        Some(outbox_url) => {
            let mut outbox_cfg = Config::new();
            outbox_cfg.url = Some(outbox_url);
            let outbox_pool = outbox_cfg
                .create_pool(Some(Runtime::Tokio1), NoTls)
                .map_err(|e| format!("gagal membuat pool ata_outbox: {e}"))?;
            println!("ata-server: pekerja jurnal otomatis 4B.2a aktif (tiap 10 detik)");
            tokio::spawn(jalankan_pekerja_jurnal(
                pool.clone(),
                outbox_pool,
                std::time::Duration::from_secs(10),
                shutdown_rx,
            ));
        }
        None => {
            eprintln!(
                "PERINGATAN: pekerja jurnal otomatis 4B.2a TIDAK aktif karena ATA_OUTBOX_DATABASE_URL kosong/tidak diset. Transaksi tetap tersimpan di outbox tetapi jurnal belum dibuat otomatis."
            );
        }
    }

    let enc_keys_raw = env::var(ata_server::kunci_file::ENV_ENC_KEYS_FILE).ok();
    let ed25519_seed_raw = env::var(ata_server::kunci_file::ENV_ED25519_SEED_FILE).ok();
    let konfig_kunci = ata_server::kunci_file::muat_konfig_kunci_dari_env(
        enc_keys_raw.as_deref(),
        ed25519_seed_raw.as_deref(),
    )?;

    let tls_config = RustlsConfig::from_pem_file(&cert_path, &key_path)
        .await
        .map_err(|e| format!("gagal memuat sertifikat/kunci TLS: {e}"))?;

    let mut store_pg = StorePg::baru(pool);
    if let Some(konfig) = &konfig_kunci {
        store_pg = store_pg.dengan_trust_anchor(konfig.verify_key_ed25519);
        println!(
            "ata-server: fitur enkripsi offline aktif ({} kunci privat dimuat, trust anchor Ed25519 terpasang)",
            konfig.kunci_privat.len()
        );
    } else {
        println!(
            "ata-server: fitur enkripsi offline nonaktif ({} dan {} tidak diisi)",
            ata_server::kunci_file::ENV_ENC_KEYS_FILE,
            ata_server::kunci_file::ENV_ED25519_SEED_FILE
        );
    }
    let store = Arc::new(store_pg);
    let app = buat_router(store);

    let handle = axum_server::Handle::new();
    let shutdown_handle = handle.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = shutdown_tx.send(true);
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
