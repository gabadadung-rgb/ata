//! CLI operator untuk menyiapkan bagan akun awal (13 akun) dan periode bulanan
//! pada satu tenant lama secara idempoten.
//!
//! Aturan keamanan:
//! - Hanya menerima `--tenant-id <uuid>` (tidak menyediakan `--semua-tenant`).
//! - Koneksi database wajib memakai peran non-admin (`ata_app`).
//! - RLS *fail-closed* tetap aktif lewat `app.tenant_id` lokal transaksi.
//! - Aman diulang dan tidak pernah membuka kembali periode yang sudah ditutup.
//!
//! Contoh:
//! `ATA_DATABASE_URL=postgres://ata_app:***@127.0.0.1:5432/ata`
//! `ata-siapkan-buku-besar --tenant-id <uuid> [--bulan 2026-12] [--jumlah-bulan 2]`

use std::env;
use std::process::ExitCode;

use ata_server::akuntansi::{MAKS_JUMLAH_BULAN, siapkan_buku_besar_tenant};
use ata_server::bootstrap::pastikan_peran_bukan_admin;
use deadpool_postgres::{Config, Runtime};
use tokio_postgres::NoTls;
use uuid::Uuid;

#[derive(Debug)]
struct ArgumenCli {
    tenant_id: Uuid,
    bulan_awal: Option<(i32, u32)>,
    jumlah_bulan: u32,
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(err) = jalankan().await {
        eprintln!("ata-siapkan-buku-besar gagal: {err}");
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

    let mut client = pool
        .get()
        .await
        .map_err(|e| format!("gagal mengambil koneksi PostgreSQL: {e}"))?;
    pastikan_peran_bukan_admin(&client)
        .await
        .map_err(|e| e.to_string())?;

    let hasil = siapkan_buku_besar_tenant(
        &mut client,
        args.tenant_id,
        args.bulan_awal,
        args.jumlah_bulan,
    )
    .await
    .map_err(|e| e.to_string())?;

    println!("Penyiapan buku besar selesai:");
    println!("  tenant_id={}", hasil.tenant_id);
    println!("  akun_ditambah={}", hasil.akun_ditambah);
    println!("  periode_ditambah={}", hasil.periode_ditambah);
    Ok(())
}

fn parse_bulan(teks: &str) -> Result<(i32, u32), String> {
    let (tahun_s, bulan_s) = teks
        .trim()
        .split_once('-')
        .ok_or_else(|| format!("format --bulan harus YYYY-MM, diterima: '{teks}'"))?;
    let tahun = tahun_s
        .parse::<i32>()
        .map_err(|e| format!("tahun --bulan tidak valid: {e}"))?;
    let bulan = bulan_s
        .parse::<u32>()
        .map_err(|e| format!("bulan --bulan tidak valid: {e}"))?;
    if !(1..=12).contains(&bulan) {
        return Err(format!("bulan --bulan harus 1..=12, diterima: {bulan}"));
    }
    Ok((tahun, bulan))
}

fn parse_argumen<I>(mut iter: I) -> Result<ArgumenCli, String>
where
    I: Iterator<Item = String>,
{
    let mut tenant_id: Option<Uuid> = None;
    let mut bulan_awal: Option<(i32, u32)> = None;
    let mut jumlah_bulan: u32 = 2;

    while let Some(flag) = iter.next() {
        if flag == "--semua-tenant" {
            return Err(
                "opsi --semua-tenant tidak didukung; gunakan --tenant-id untuk satu tenant"
                    .to_owned(),
            );
        }
        let nilai = iter
            .next()
            .ok_or_else(|| format!("argumen '{flag}' membutuhkan nilai"))?;
        match flag.as_str() {
            "--tenant-id" => {
                let id = Uuid::parse_str(nilai.trim())
                    .map_err(|e| format!("--tenant-id bukan UUID valid: {e}"))?;
                tenant_id = Some(id);
            }
            "--bulan" => {
                bulan_awal = Some(parse_bulan(&nilai)?);
            }
            "--jumlah-bulan" => {
                let n = nilai
                    .parse::<u32>()
                    .map_err(|e| format!("--jumlah-bulan tidak valid: {e}"))?;
                if n == 0 || n > MAKS_JUMLAH_BULAN {
                    return Err(format!(
                        "--jumlah-bulan harus di rentang 1..={MAKS_JUMLAH_BULAN}, diterima: {n}"
                    ));
                }
                jumlah_bulan = n;
            }
            lain => return Err(format!("argumen tidak dikenal: '{lain}'")),
        }
    }

    let tenant_id = tenant_id.ok_or_else(|| "argumen --tenant-id wajib diisi".to_owned())?;
    Ok(ArgumenCli {
        tenant_id,
        bulan_awal,
        jumlah_bulan,
    })
}

#[cfg(test)]
mod tests {
    use super::parse_argumen;
    use uuid::Uuid;

    #[test]
    fn tolak_semua_tenant_dan_terima_tenant_id_valid() {
        let err = parse_argumen(["--semua-tenant".to_owned()].into_iter());
        assert!(err.is_err());

        let id = Uuid::now_v7();
        let ok = parse_argumen(
            [
                "--tenant-id".to_owned(),
                id.to_string(),
                "--bulan".to_owned(),
                "2026-12".to_owned(),
                "--jumlah-bulan".to_owned(),
                "2".to_owned(),
            ]
            .into_iter(),
        );
        assert!(ok.is_ok());
    }
}
