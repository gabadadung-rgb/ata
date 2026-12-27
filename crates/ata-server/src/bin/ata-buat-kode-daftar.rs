//! CLI internal untuk membuat kode daftar perangkat sekali pakai (`device_enrollment_code`).
//!
//! Mengikuti `docs/adr/ADR-0017-daftar-perangkat.md`,
//! `docs/adr/ADR-0025-validasi-bootstrap-toko.md`, dan
//! `docs/adr/ADR-0026-kode-daftar-dan-device-code.md` (tugas `4.2b.1`):
//! - Tidak membuka endpoint HTTP admin tanpa login.
//! - Koneksi database wajib memakai peran `ata_app` (menolak `superuser` dan `BYPASSRLS`).
//! - Kode daftar mentah hanya dicetak ke stdout sekali pakai; database hanya menyimpan hash BLAKE3.
//!
//! Contoh penggunaan:
//! `ATA_DATABASE_URL=postgres://ata_app:***@127.0.0.1:5432/ata`
//! `ata-buat-kode-daftar --tenant-id <uuid> --store-id <uuid> --device-code KSR-01 --created-by <uuid>`

use std::env;
use std::process::ExitCode;

use ata_server::bootstrap::pastikan_peran_bukan_admin;
use ata_server::enroll::MASA_BERLAKU_DEFAULT_DETIK;
use ata_server::store::StorePg;
use deadpool_postgres::{Config, Runtime};
use tokio_postgres::NoTls;
use uuid::Uuid;

#[derive(Debug)]
struct ArgumenCli {
    tenant_id: Uuid,
    store_id: Uuid,
    device_code: String,
    created_by: Uuid,
    ttl_seconds: i64,
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(err) = jalankan().await {
        eprintln!("ata-buat-kode-daftar gagal: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn jalankan() -> Result<(), String> {
    let args = parse_argumen(env::args().skip(1))?;
    let db_url = env::var("ATA_DATABASE_URL")
        .map_err(|_| "variabel ATA_DATABASE_URL wajib diisi (peran ata_app)".to_owned())?;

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
    let kode = store
        .buat_kode_daftar(
            args.tenant_id,
            args.store_id,
            &args.device_code,
            args.created_by,
            args.ttl_seconds,
        )
        .await
        .map_err(|e| e.to_string())?;

    println!("Kode daftar perangkat berhasil dibuat:");
    println!("  tenant_id={}", args.tenant_id);
    println!("  store_id={}", args.store_id);
    println!("  code_id={}", kode.code_id);
    println!("  device_code={}", args.device_code);
    println!("  ttl_seconds={}", args.ttl_seconds);
    println!("  enrollment_code={}", kode.enrollment_code);

    Ok(())
}

fn parse_argumen<I>(mut iter: I) -> Result<ArgumenCli, String>
where
    I: Iterator<Item = String>,
{
    let mut tenant_id = None;
    let mut store_id = None;
    let mut device_code = None;
    let mut created_by = None;
    let mut ttl_seconds = MASA_BERLAKU_DEFAULT_DETIK;

    while let Some(flag) = iter.next() {
        let nilai = iter
            .next()
            .ok_or_else(|| format!("argumen '{flag}' membutuhkan nilai"))?;
        match flag.as_str() {
            "--tenant-id" => {
                tenant_id = Some(
                    Uuid::parse_str(&nilai).map_err(|e| format!("--tenant-id tidak valid: {e}"))?,
                );
            }
            "--store-id" => {
                store_id = Some(
                    Uuid::parse_str(&nilai).map_err(|e| format!("--store-id tidak valid: {e}"))?,
                );
            }
            "--device-code" => device_code = Some(nilai),
            "--created-by" => {
                created_by = Some(
                    Uuid::parse_str(&nilai)
                        .map_err(|e| format!("--created-by tidak valid: {e}"))?,
                );
            }
            "--ttl-seconds" => {
                ttl_seconds = nilai
                    .parse::<i64>()
                    .map_err(|e| format!("--ttl-seconds tidak valid: {e}"))?;
            }
            _ => {
                return Err(format!(
                    "argumen tidak dikenal '{flag}'. Gunakan: --tenant-id, --store-id, --device-code, --created-by, --ttl-seconds"
                ));
            }
        }
    }

    Ok(ArgumenCli {
        tenant_id: tenant_id.ok_or_else(|| "wajib mengisi --tenant-id".to_owned())?,
        store_id: store_id.ok_or_else(|| "wajib mengisi --store-id".to_owned())?,
        device_code: device_code.ok_or_else(|| "wajib mengisi --device-code".to_owned())?,
        created_by: created_by.ok_or_else(|| "wajib mengisi --created-by".to_owned())?,
        ttl_seconds,
    })
}
