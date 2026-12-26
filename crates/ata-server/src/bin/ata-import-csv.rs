//! CLI internal untuk mengimpor katalog produk dan stok awal dari file CSV.
//!
//! Mengikuti `docs/Rancangan_Ata_revisi.md` bagian 4.4 dan `ADR-0019`:
//! - Tidak membuka endpoint HTTP tanpa login.
//! - Koneksi database wajib memakai peran `ata_app`.
//! - Membaca file dengan batas ukuran 16 MiB sebelum parsing.
//!
//! Contoh penggunaan:
//! `ATA_DATABASE_URL=postgres://ata_app:***@127.0.0.1:5432/ata`
//! `ata-import-csv --tenant-id <uuid> --store-id <uuid> --imported-by <uuid> --business-date 2026-12-26 --file produk.csv`

use ata_server::csv_import::MAKS_UKURAN_FILE_BYTE;
use ata_server::store::StorePg;
use deadpool_postgres::{Config, Runtime};
use std::env;
use std::fs::File;
use std::io::Read;
use std::process::ExitCode;
use tokio_postgres::NoTls;
use uuid::Uuid;

#[derive(Debug)]
struct ArgumenCli {
    tenant_id: Uuid,
    store_id: Uuid,
    imported_by: Uuid,
    business_date: String,
    file_path: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(err) = jalankan().await {
        eprintln!("ata-import-csv gagal: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn jalankan() -> Result<(), String> {
    let args = parse_argumen(env::args().skip(1))?;
    let db_url = env::var("ATA_DATABASE_URL")
        .map_err(|_| "variabel ATA_DATABASE_URL wajib diisi (peran ata_app)".to_owned())?;

    let bytes = baca_file_terbatas(&args.file_path)?;

    let mut cfg = Config::new();
    cfg.url = Some(db_url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool PostgreSQL: {e}"))?;

    let store = StorePg::baru(pool);
    let hasil = store
        .impor_produk_csv(
            args.tenant_id,
            args.store_id,
            args.imported_by,
            &args.business_date,
            &bytes,
        )
        .await
        .map_err(|e| e.to_string())?;

    println!("Impor CSV berhasil:");
    println!("  total_baris={}", hasil.total_baris);
    println!("  produk_baru={}", hasil.produk_baru);
    println!("  produk_tetap={}", hasil.produk_tetap);
    println!("  barcode_ditambahkan={}", hasil.barcode_ditambahkan);
    println!("  harga_ditulis={}", hasil.harga_ditulis);
    println!("  stok_awal_dicatat={}", hasil.stok_awal_dicatat);
    println!(
        "  stok_awal_dilewati_idempoten={}",
        hasil.stok_awal_dilewati_idempoten
    );

    Ok(())
}

fn baca_file_terbatas(path: &str) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("gagal membuka file '{path}': {e}"))?;
    let batas_baca = (MAKS_UKURAN_FILE_BYTE as u64).saturating_add(1);
    let mut buf = Vec::new();
    file.take(batas_baca)
        .read_to_end(&mut buf)
        .map_err(|e| format!("gagal membaca file '{path}': {e}"))?;
    if buf.len() > MAKS_UKURAN_FILE_BYTE {
        return Err(format!(
            "ukuran file '{path}' melebihi batas maksimal {MAKS_UKURAN_FILE_BYTE} byte"
        ));
    }
    Ok(buf)
}

fn parse_argumen<I>(mut iter: I) -> Result<ArgumenCli, String>
where
    I: Iterator<Item = String>,
{
    let mut tenant_id = None;
    let mut store_id = None;
    let mut imported_by = None;
    let mut business_date = None;
    let mut file_path = None;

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
            "--imported-by" => {
                imported_by = Some(
                    Uuid::parse_str(&nilai)
                        .map_err(|e| format!("--imported-by tidak valid: {e}"))?,
                );
            }
            "--business-date" => business_date = Some(nilai),
            "--file" => file_path = Some(nilai),
            _ => {
                return Err(format!(
                    "argumen tidak dikenal '{flag}'. Gunakan: --tenant-id, --store-id, --imported-by, --business-date, --file"
                ));
            }
        }
    }

    Ok(ArgumenCli {
        tenant_id: tenant_id.ok_or_else(|| "wajib mengisi --tenant-id".to_owned())?,
        store_id: store_id.ok_or_else(|| "wajib mengisi --store-id".to_owned())?,
        imported_by: imported_by.ok_or_else(|| "wajib mengisi --imported-by".to_owned())?,
        business_date: business_date.ok_or_else(|| "wajib mengisi --business-date".to_owned())?,
        file_path: file_path.ok_or_else(|| "wajib mengisi --file".to_owned())?,
    })
}
