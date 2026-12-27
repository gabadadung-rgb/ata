//! Tes integrasi PostgreSQL 19 untuk CLI `ata-buat-kode-daftar` dengan `--server-url` & QR
//! (tugas `4.2b.5b`, `ADR-0029`).

use std::process::Command;

use ata_server::qr_daftar::{PERINGATAN_TANPA_SERVER_URL, render_qr_terminal};
use deadpool_postgres::{Config, Runtime};
use serde_json::Value;
use tokio_postgres::NoTls;
use uuid::Uuid;

async fn buat_pools() -> Result<(deadpool_postgres::Pool, String), String> {
    let admin_url = std::env::var("ATA_TEST_ADMIN_URL")
        .map_err(|_| "ATA_TEST_ADMIN_URL wajib ada".to_owned())?;
    let app_url =
        std::env::var("ATA_TEST_APP_URL").map_err(|_| "ATA_TEST_APP_URL wajib ada".to_owned())?;

    let mut admin_cfg = Config::new();
    admin_cfg.url = Some(admin_url);
    let admin_pool = admin_cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;

    Ok((admin_pool, app_url))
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
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Toko QR CLI')",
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
             VALUES ($1, $2, 'Pemilik QR', true)",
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

fn ambil_nilai_baris(stdout: &str, prefix: &str) -> Option<String> {
    stdout
        .lines()
        .find_map(|baris| baris.trim().strip_prefix(prefix).map(str::to_owned))
}

#[tokio::test]
async fn cli_qr_https_valid_tanpa_url_dan_tolak_url_salah() -> Result<(), String> {
    let (admin_pool, app_url) = buat_pools().await?;
    let store_code = format!("QR-{}", &Uuid::now_v7().simple().to_string()[..6]);
    let (tenant_id, store_id, owner_id) = siapkan_fixture_toko(&admin_pool, &store_code).await?;
    let bin = env!("CARGO_BIN_EXE_ata-buat-kode-daftar");

    // 1) Jalankan dengan --server-url https:// valid.
    let out_qr = Command::new(bin)
        .env("ATA_DATABASE_URL", &app_url)
        .args([
            "--tenant-id",
            &tenant_id.to_string(),
            "--store-id",
            &store_id.to_string(),
            "--device-code",
            "KSR-QR-01",
            "--created-by",
            &owner_id.to_string(),
            "--server-url",
            "https://toko.contoh.id/ata/",
        ])
        .output()
        .map_err(|e| format!("gagal menjalankan CLI dengan QR: {e}"))?;

    let stdout_qr = String::from_utf8_lossy(&out_qr.stdout);
    let stderr_qr = String::from_utf8_lossy(&out_qr.stderr);
    assert!(
        out_qr.status.success(),
        "CLI QR gagal: stdout={stdout_qr} stderr={stderr_qr}"
    );

    let enrollment_code = ambil_nilai_baris(&stdout_qr, "enrollment_code=")
        .ok_or_else(|| format!("enrollment_code tidak ditemukan: {stdout_qr}"))?;
    let qr_text = ambil_nilai_baris(&stdout_qr, "qr_text=")
        .ok_or_else(|| format!("qr_text tidak ditemukan: {stdout_qr}"))?;

    let obj: Value =
        serde_json::from_str(&qr_text).map_err(|e| format!("qr_text bukan JSON valid: {e}"))?;
    assert_eq!(obj.get("v").and_then(Value::as_u64), Some(1));
    assert_eq!(
        obj.get("url").and_then(Value::as_str),
        Some("https://toko.contoh.id/ata")
    );
    assert_eq!(
        obj.get("tenant_id").and_then(Value::as_str),
        Some(tenant_id.to_string().as_str())
    );
    assert_eq!(
        obj.get("code").and_then(Value::as_str),
        Some(enrollment_code.as_str())
    );

    let qr_diharapkan =
        render_qr_terminal(&qr_text, false).map_err(|e| format!("render gagal: {e}"))?;
    assert!(
        stdout_qr.contains(&qr_diharapkan),
        "QR yang tercetak di stdout harus identik dengan render qr_text"
    );

    // 2) Jalankan tanpa --server-url -> harus berhasil dan menampilkan peringatan QR tidak dibuat.
    let out_tanpa_url = Command::new(bin)
        .env("ATA_DATABASE_URL", &app_url)
        .args([
            "--tenant-id",
            &tenant_id.to_string(),
            "--store-id",
            &store_id.to_string(),
            "--device-code",
            "KSR-QR-02",
            "--created-by",
            &owner_id.to_string(),
        ])
        .output()
        .map_err(|e| format!("gagal menjalankan CLI tanpa --server-url: {e}"))?;

    let stdout_tanpa = String::from_utf8_lossy(&out_tanpa_url.stdout);
    let stderr_tanpa = String::from_utf8_lossy(&out_tanpa_url.stderr);
    assert!(
        out_tanpa_url.status.success(),
        "CLI tanpa --server-url gagal: stdout={stdout_tanpa} stderr={stderr_tanpa}"
    );
    let gabungan = format!("{stdout_tanpa}\n{stderr_tanpa}");
    assert!(
        gabungan.contains(PERINGATAN_TANPA_SERVER_URL),
        "peringatan QR tidak dibuat harus muncul: {gabungan}"
    );

    // 3) Jalankan dengan URL non-HTTPS -> harus gagal dan tidak menambah baris kode di DB.
    let out_salah = Command::new(bin)
        .env("ATA_DATABASE_URL", &app_url)
        .args([
            "--tenant-id",
            &tenant_id.to_string(),
            "--store-id",
            &store_id.to_string(),
            "--device-code",
            "KSR-QR-03",
            "--created-by",
            &owner_id.to_string(),
            "--server-url",
            "http://toko.contoh.id",
        ])
        .output()
        .map_err(|e| format!("gagal menjalankan CLI dengan URL http: {e}"))?;
    assert!(
        !out_salah.status.success(),
        "CLI harus menolak --server-url non-HTTPS"
    );

    // 4) Jalankan dengan URL valid tetapi panjang JSON QR > 1.024 byte -> harus gagal tanpa menambah baris.
    let url_panjang = format!("https://toko.contoh.id/{}", "a".repeat(1_000));
    let out_panjang = Command::new(bin)
        .env("ATA_DATABASE_URL", &app_url)
        .args([
            "--tenant-id",
            &tenant_id.to_string(),
            "--store-id",
            &store_id.to_string(),
            "--device-code",
            "KSR-QR-04",
            "--created-by",
            &owner_id.to_string(),
            "--server-url",
            &url_panjang,
        ])
        .output()
        .map_err(|e| format!("gagal menjalankan CLI dengan URL panjang: {e}"))?;
    assert!(
        !out_panjang.status.success(),
        "CLI harus menolak URL yang membuat teks QR melebihi batas 1024 byte"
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
    assert_eq!(
        jumlah, 2,
        "hanya 2 panggilan valid yang boleh tersimpan; URL salah maupun terlalu panjang tidak boleh menambah baris"
    );

    Ok(())
}
