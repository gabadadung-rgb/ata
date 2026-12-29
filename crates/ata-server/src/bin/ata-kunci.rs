//! CLI operator internal `ata-kunci` untuk mengelola kunci enkripsi server (`PR-3b`).
//!
//! Subperintah sesuai `docs/runbook/rotasi-dan-pemulihan-kunci.md`:
//! - `buat-seed --out <path>`
//! - `buat-kunci --out <path>`
//! - `pasang --tenant-id <uuid> --alg-suite <1|2> --keys-file <path> --seed-file <path> --key-id <uuid> [--expected-verify-key <hex>] [--ya]`
//! - `rotasi --tenant-id <uuid> --alg-suite <1|2> --keys-file <path> --seed-file <path> --kunci-lama-id <uuid> [--expected-verify-key <hex>] [--use-existing-key-id <uuid>] [--ya]`
//! - `cek --keys-file <path> --seed-file <path> [--tenant-id <uuid>]`
//!
//! Catatan keamanan:
//! - Koneksi PostgreSQL wajib memakai peran `ata_app` (menolak `superuser` dan `BYPASSRLS`).
//! - Tidak pernah mencetak *seed* Ed25519 atau kunci privat ke stdout/stderr.
//! - Jangan menjalankan ini untuk membuat/memasang kunci produksi tanpa persetujuan pemilik.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use ata_server::bootstrap::pastikan_peran_bukan_admin;
use ata_server::operator_kunci::{
    ParamPasang, ParamRotasi, buat_kunci_pertama_ke_file, buat_seed_ke_file,
    cek_kunci_lokal_dan_db, pasang_kunci_ke_db, rotasi_kunci_di_file_dan_db,
};
use deadpool_postgres::{Config, Pool, Runtime};
use tokio_postgres::NoTls;
use uuid::Uuid;

#[derive(Debug)]
enum Perintah {
    BuatSeed {
        out: PathBuf,
    },
    BuatKunci {
        out: PathBuf,
    },
    Pasang(ParamPasang),
    Rotasi(ParamRotasi),
    Cek {
        keys_file: PathBuf,
        seed_file: PathBuf,
        tenant_id: Option<Uuid>,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(err) = jalankan().await {
        eprintln!("ata-kunci gagal: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn jalankan() -> Result<(), String> {
    let perintah = parse_argumen(env::args().skip(1))?;
    match perintah {
        Perintah::BuatSeed { out } => {
            let hasil = buat_seed_ke_file(&out)?;
            println!("Seed Ed25519 baru berhasil dibuat (izin 0600):");
            println!("  path={}", hasil.path.display());
            println!("  verify_key_ed25519_hex={}", hasil.verify_key_ed25519_hex);
            println!(
                "Catat verify_key_ed25519_hex di tempat aman pemilik sebagai --expected-verify-key."
            );
        }
        Perintah::BuatKunci { out } => {
            let hasil = buat_kunci_pertama_ke_file(&out)?;
            println!("Pasangan kunci enkripsi server pertama berhasil dibuat (izin 0600):");
            println!("  path={}", hasil.path.display());
            println!("  enc_key_id={}", hasil.enc_key_id);
            println!("  x25519_pub_hex={}", hasil.x25519_pub_hex);
            println!("  mlkem768_pub_len={}", hasil.mlkem768_pub_len);
        }
        Perintah::Pasang(param) => {
            let pool = buat_pool_non_admin().await?;
            let hasil = pasang_kunci_ke_db(&pool, &param).await?;
            if hasil.diterapkan {
                println!("Kunci aktif pertama berhasil dipasang dan disiarkan:");
            } else {
                println!(
                    "Pratinjau pasang kunci (belum diterapkan; tambahkan --ya untuk menerapkan):"
                );
            }
            println!("  tenant_id={}", hasil.tenant_id);
            println!("  alg_suite={}", hasil.alg_suite);
            println!("  enc_key_id={}", hasil.enc_key_id);
            println!("  verify_key_ed25519_hex={}", hasil.verify_key_ed25519_hex);
            if let Some(seq) = hasil.seq_upsert {
                println!("  seq_upsert={seq}");
            }
        }
        Perintah::Rotasi(param) => {
            let pool = buat_pool_non_admin().await?;
            let hasil = rotasi_kunci_di_file_dan_db(&pool, &param).await?;
            if hasil.diterapkan {
                println!("Rotasi kunci enkripsi server berhasil:");
            } else {
                println!(
                    "Pratinjau rotasi kunci (belum diterapkan; tambahkan --ya untuk menerapkan):"
                );
            }
            println!("  tenant_id={}", hasil.tenant_id);
            println!("  alg_suite={}", hasil.alg_suite);
            println!("  kunci_lama_id={}", hasil.kunci_lama_id);
            println!("  kunci_baru_id={}", hasil.kunci_baru_id);
            println!("  verify_key_ed25519_hex={}", hasil.verify_key_ed25519_hex);
            println!("  jumlah_kunci_di_berkas={}", hasil.jumlah_kunci_di_berkas);
            if let Some(bak) = hasil.backup_path {
                println!("  backup_path={}", bak.display());
            }
            if let (Some(sd), Some(su)) = (hasil.seq_delete, hasil.seq_upsert) {
                println!("  seq_delete={sd}");
                println!("  seq_upsert={su}");
            }
            if hasil.diterapkan {
                println!(
                    "Pengingat: restart ata-server agar kunci privat baru ikut dimuat, lalu buat backup terenkripsi."
                );
            }
        }
        Perintah::Cek {
            keys_file,
            seed_file,
            tenant_id,
        } => {
            let pool_opt = if tenant_id.is_some() {
                Some(buat_pool_non_admin().await?)
            } else {
                None
            };
            let hasil =
                cek_kunci_lokal_dan_db(&keys_file, &seed_file, pool_opt.as_ref(), tenant_id)
                    .await?;
            println!("Pemeriksaan berkas kunci OK:");
            println!("  jumlah_kunci_di_berkas={}", hasil.jumlah_kunci_di_berkas);
            println!("  verify_key_ed25519_hex={}", hasil.verify_key_ed25519_hex);
            for id in &hasil.enc_key_ids_berkas {
                println!("  enc_key_id={id}");
            }
            if let Some(jml) = hasil.jumlah_baris_db_diverifikasi {
                println!("  baris_db_diverifikasi={jml}");
            }
        }
    }
    Ok(())
}

async fn buat_pool_non_admin() -> Result<Pool, String> {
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
    Ok(pool)
}

fn parse_argumen<I>(mut iter: I) -> Result<Perintah, String>
where
    I: Iterator<Item = String>,
{
    let sub = iter.next().ok_or_else(|| {
        "subperintah wajib diisi: buat-seed | buat-kunci | pasang | rotasi | cek".to_owned()
    })?;

    match sub.as_str() {
        "buat-seed" => Ok(Perintah::BuatSeed {
            out: ambil_satu_path(&mut iter, "--out")?,
        }),
        "buat-kunci" => Ok(Perintah::BuatKunci {
            out: ambil_satu_path(&mut iter, "--out")?,
        }),
        "pasang" => parse_pasang(&mut iter),
        "rotasi" => parse_rotasi(&mut iter),
        "cek" => parse_cek(&mut iter),
        _ => Err(format!(
            "subperintah tidak dikenal '{sub}'. Gunakan: buat-seed | buat-kunci | pasang | rotasi | cek"
        )),
    }
}

fn ambil_satu_path<I>(iter: &mut I, nama_flag: &str) -> Result<PathBuf, String>
where
    I: Iterator<Item = String>,
{
    let flag = iter
        .next()
        .ok_or_else(|| format!("wajib mengisi {nama_flag} <path>"))?;
    if flag != nama_flag {
        return Err(format!(
            "argumen tidak dikenal '{flag}'; diharapkan '{nama_flag}'"
        ));
    }
    let val = iter
        .next()
        .ok_or_else(|| format!("argumen '{nama_flag}' membutuhkan nilai"))?;
    if let Some(extra) = iter.next() {
        return Err(format!("argumen tambahan tidak dikenal: '{extra}'"));
    }
    Ok(PathBuf::from(val))
}

fn parse_uuid(flag: &str, nilai: &str) -> Result<Uuid, String> {
    Uuid::parse_str(nilai).map_err(|e| format!("{flag} tidak valid: {e}"))
}

fn parse_pasang<I>(iter: &mut I) -> Result<Perintah, String>
where
    I: Iterator<Item = String>,
{
    let mut tenant_id = None;
    let mut alg_suite = None;
    let mut keys_file = None;
    let mut seed_file = None;
    let mut key_id = None;
    let mut expected_verify_key_hex = None;
    let mut ya = false;

    while let Some(flag) = iter.next() {
        if flag == "--ya" {
            ya = true;
            continue;
        }
        let val = iter
            .next()
            .ok_or_else(|| format!("argumen '{flag}' membutuhkan nilai"))?;
        match flag.as_str() {
            "--tenant-id" => tenant_id = Some(parse_uuid("--tenant-id", &val)?),
            "--alg-suite" => {
                alg_suite = Some(
                    val.parse::<i32>()
                        .map_err(|e| format!("--alg-suite tidak valid: {e}"))?,
                );
            }
            "--keys-file" => keys_file = Some(PathBuf::from(val)),
            "--seed-file" => seed_file = Some(PathBuf::from(val)),
            "--key-id" => key_id = Some(parse_uuid("--key-id", &val)?),
            "--expected-verify-key" => expected_verify_key_hex = Some(val),
            _ => return Err(format!("argumen tidak dikenal pada pasang: '{flag}'")),
        }
    }

    Ok(Perintah::Pasang(ParamPasang {
        tenant_id: tenant_id.ok_or_else(|| "wajib mengisi --tenant-id".to_owned())?,
        alg_suite: alg_suite.ok_or_else(|| "wajib mengisi --alg-suite".to_owned())?,
        keys_file: keys_file.ok_or_else(|| "wajib mengisi --keys-file".to_owned())?,
        seed_file: seed_file.ok_or_else(|| "wajib mengisi --seed-file".to_owned())?,
        key_id: key_id.ok_or_else(|| "wajib mengisi --key-id".to_owned())?,
        expected_verify_key_hex,
        ya,
    }))
}

fn parse_rotasi<I>(iter: &mut I) -> Result<Perintah, String>
where
    I: Iterator<Item = String>,
{
    let mut tenant_id = None;
    let mut alg_suite = None;
    let mut keys_file = None;
    let mut seed_file = None;
    let mut kunci_lama_id = None;
    let mut expected_verify_key_hex = None;
    let mut use_existing_key_id = None;
    let mut ya = false;

    while let Some(flag) = iter.next() {
        if flag == "--ya" {
            ya = true;
            continue;
        }
        let val = iter
            .next()
            .ok_or_else(|| format!("argumen '{flag}' membutuhkan nilai"))?;
        match flag.as_str() {
            "--tenant-id" => tenant_id = Some(parse_uuid("--tenant-id", &val)?),
            "--alg-suite" => {
                alg_suite = Some(
                    val.parse::<i32>()
                        .map_err(|e| format!("--alg-suite tidak valid: {e}"))?,
                );
            }
            "--keys-file" => keys_file = Some(PathBuf::from(val)),
            "--seed-file" => seed_file = Some(PathBuf::from(val)),
            "--kunci-lama-id" => kunci_lama_id = Some(parse_uuid("--kunci-lama-id", &val)?),
            "--expected-verify-key" => expected_verify_key_hex = Some(val),
            "--use-existing-key-id" => {
                use_existing_key_id = Some(parse_uuid("--use-existing-key-id", &val)?)
            }
            _ => return Err(format!("argumen tidak dikenal pada rotasi: '{flag}'")),
        }
    }

    Ok(Perintah::Rotasi(ParamRotasi {
        tenant_id: tenant_id.ok_or_else(|| "wajib mengisi --tenant-id".to_owned())?,
        alg_suite: alg_suite.ok_or_else(|| "wajib mengisi --alg-suite".to_owned())?,
        keys_file: keys_file.ok_or_else(|| "wajib mengisi --keys-file".to_owned())?,
        seed_file: seed_file.ok_or_else(|| "wajib mengisi --seed-file".to_owned())?,
        kunci_lama_id: kunci_lama_id.ok_or_else(|| "wajib mengisi --kunci-lama-id".to_owned())?,
        expected_verify_key_hex,
        use_existing_key_id,
        ya,
    }))
}

fn parse_cek<I>(iter: &mut I) -> Result<Perintah, String>
where
    I: Iterator<Item = String>,
{
    let mut keys_file = None;
    let mut seed_file = None;
    let mut tenant_id = None;

    while let Some(flag) = iter.next() {
        let val = iter
            .next()
            .ok_or_else(|| format!("argumen '{flag}' membutuhkan nilai"))?;
        match flag.as_str() {
            "--keys-file" => keys_file = Some(PathBuf::from(val)),
            "--seed-file" => seed_file = Some(PathBuf::from(val)),
            "--tenant-id" => tenant_id = Some(parse_uuid("--tenant-id", &val)?),
            _ => return Err(format!("argumen tidak dikenal pada cek: '{flag}'")),
        }
    }

    Ok(Perintah::Cek {
        keys_file: keys_file.ok_or_else(|| "wajib mengisi --keys-file".to_owned())?,
        seed_file: seed_file.ok_or_else(|| "wajib mengisi --seed-file".to_owned())?,
        tenant_id,
    })
}
