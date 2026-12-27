//! CLI internal untuk membuat data awal toko (`tenant`, `store`, `app_user`, `role_assignment`).
//!
//! Mengikuti `docs/adr/ADR-0024-sambungan-android-ke-server.md` (tugas `4.2b.0`):
//! - Tidak membuka endpoint HTTP admin tanpa login.
//! - Koneksi database wajib memakai peran `ata_app`.
//! - PIN dibaca dari variabel lingkungan (bawaan `ATA_BOOTSTRAP_PIN`), bukan argumen baris perintah.
//!
//! Contoh penggunaan:
//! `ATA_DATABASE_URL=postgres://ata_app:***@127.0.0.1:5432/ata`
//! `ATA_BOOTSTRAP_PIN=123456`
//! `ata-bootstrap-toko --tenant-name "Toko Maju" --store-code T01 --user-name "Bu Sari"`

use std::env;
use std::process::ExitCode;

use ata_server::bootstrap::{InputBootstrapToko, pastikan_peran_bukan_admin};
use ata_server::store::StorePg;
use deadpool_postgres::{Config, Runtime};
use tokio_postgres::NoTls;

#[derive(Debug)]
struct ArgumenCli {
    shard_id: i32,
    tenant_name: String,
    store_code: String,
    timezone: String,
    user_name: String,
    role: String,
    pin_env: String,
    semua_toko: Option<bool>,
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(err) = jalankan().await {
        eprintln!("ata-bootstrap-toko gagal: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn jalankan() -> Result<(), String> {
    let args = parse_argumen(env::args().skip(1))?;
    let db_url = env::var("ATA_DATABASE_URL")
        .map_err(|_| "variabel ATA_DATABASE_URL wajib diisi (peran ata_app)".to_owned())?;
    let pin = env::var(&args.pin_env).map_err(|_| {
        format!(
            "variabel lingkungan '{}' wajib diisi dengan PIN awal pengguna",
            args.pin_env
        )
    })?;

    let semua_toko = args.semua_toko.unwrap_or_else(|| args.role == "owner");

    let mut cfg = Config::new();
    cfg.url = Some(db_url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool PostgreSQL: {e}"))?;

    let client_cek = pool
        .get()
        .await
        .map_err(|e| format!("gagal mengambil koneksi PostgreSQL: {e}"))?;
    pastikan_peran_bukan_admin(&client_cek)
        .await
        .map_err(|e| e.to_string())?;
    drop(client_cek);

    let store = StorePg::baru(pool);
    let hasil = store
        .bootstrap_toko(&InputBootstrapToko {
            tenant_id: None,
            shard_id: args.shard_id,
            tenant_name: args.tenant_name,
            store_code: args.store_code,
            timezone: args.timezone,
            user_name: args.user_name,
            pin,
            role: args.role,
            semua_toko,
        })
        .await
        .map_err(|e| e.to_string())?;

    // PIN sengaja tidak pernah dicetak ke stdout atau stderr.
    println!("Bootstrap toko berhasil:");
    println!("  tenant_id={}", hasil.tenant_id);
    println!("  store_id={}", hasil.store_id);
    println!("  store_code={}", hasil.store_code);
    println!("  user_id={}", hasil.user_id);
    println!("  role={}", hasil.role);
    println!("  sync_seq_pengguna={}", hasil.sync_seq_pengguna);
    println!("  sync_seq_peran={}", hasil.sync_seq_peran);

    Ok(())
}

fn parse_argumen<I>(mut iter: I) -> Result<ArgumenCli, String>
where
    I: Iterator<Item = String>,
{
    let mut shard_id: i32 = 1;
    let mut tenant_name: Option<String> = None;
    let mut store_code: Option<String> = None;
    let mut timezone = "Asia/Jakarta".to_owned();
    let mut user_name: Option<String> = None;
    let mut role = "owner".to_owned();
    let mut pin_env = "ATA_BOOTSTRAP_PIN".to_owned();
    let mut semua_toko: Option<bool> = None;

    while let Some(flag) = iter.next() {
        let nilai = iter
            .next()
            .ok_or_else(|| format!("argumen '{flag}' membutuhkan nilai"))?;
        match flag.as_str() {
            "--shard-id" => {
                shard_id = nilai
                    .parse::<i32>()
                    .map_err(|e| format!("--shard-id tidak valid: {e}"))?;
            }
            "--tenant-name" => tenant_name = Some(nilai),
            "--store-code" => store_code = Some(nilai),
            "--timezone" => timezone = nilai,
            "--user-name" => user_name = Some(nilai),
            "--role" => role = nilai.to_ascii_lowercase(),
            "--pin-env" => pin_env = nilai,
            "--store-scope" => {
                semua_toko = match nilai.as_str() {
                    "all" => Some(true),
                    "store" => Some(false),
                    _ => {
                        return Err(format!(
                            "--store-scope tidak dikenal '{nilai}'. Gunakan: all atau store"
                        ));
                    }
                };
            }
            _ => {
                return Err(format!(
                    "argumen tidak dikenal '{flag}'. Gunakan: --tenant-name, --store-code, --user-name, --shard-id, --timezone, --role, --pin-env, --store-scope"
                ));
            }
        }
    }

    Ok(ArgumenCli {
        shard_id,
        tenant_name: tenant_name.ok_or_else(|| "wajib mengisi --tenant-name".to_owned())?,
        store_code: store_code.ok_or_else(|| "wajib mengisi --store-code".to_owned())?,
        timezone,
        user_name: user_name.ok_or_else(|| "wajib mengisi --user-name".to_owned())?,
        role,
        pin_env,
        semua_toko,
    })
}
