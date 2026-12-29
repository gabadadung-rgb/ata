//! Tes integrasi PostgreSQL 19 untuk penyiapan otomatis buku besar:
//! - Toko baru lewat `bootstrap_toko` otomatis mendapat 13 akun awal + 2 periode bulanan terbuka.
//! - Toko lama lewat fungsi operator `siapkan_buku_besar_tenant` aman diulang,
//!   memakai peran non-admin + RLS *fail-closed*, dan tidak membuka kembali periode tertutup.

use ata_server::akuntansi::{HasilSiapkanBukuBesar, siapkan_buku_besar_tenant, tutup_periode};
use ata_server::bootstrap::InputBootstrapToko;
use ata_server::store::StorePg;
use deadpool_postgres::{Config, Runtime};
use std::env;
use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

async fn konek(var_env: &str) -> Result<Client, String> {
    let url = env::var(var_env).map_err(|e| format!("env {var_env} wajib diset: {e}"))?;
    let (client, conn) = tokio_postgres::connect(&url, NoTls)
        .await
        .map_err(|e| format!("gagal konek PostgreSQL uji: {e}"))?;
    tokio::spawn(async move {
        if let Err(err) = conn.await {
            eprintln!("koneksi PG terputus: {err}");
        }
    });
    Ok(client)
}

#[tokio::test]
async fn bootstrap_toko_otomatis_menanam_13_akun_dan_2_periode_bulanan() -> Result<(), String> {
    let app_url = env::var("ATA_TEST_APP_URL").map_err(|e| e.to_string())?;
    let mut cfg = Config::new();
    cfg.url = Some(app_url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;
    let store = StorePg::baru(pool);

    let kode_toko = format!("BB{}", &Uuid::now_v7().simple().to_string()[..6]);
    let hasil = store
        .bootstrap_toko(&InputBootstrapToko {
            tenant_id: None,
            shard_id: 1,
            tenant_name: "Toko Baru Buku Besar".to_owned(),
            store_code: kode_toko,
            timezone: "Asia/Jakarta".to_owned(),
            user_name: "Bu Sari".to_owned(),
            pin: "123456".to_owned(),
            role: "owner".to_owned(),
            semua_toko: true,
        })
        .await
        .map_err(|e| e.to_string())?;

    let mut app = konek("ATA_TEST_APP_URL").await?;
    app.execute(
        "SELECT set_config('app.tenant_id', $1, false)",
        &[&hasil.tenant_id.to_string()],
    )
    .await
    .map_err(|e| e.to_string())?;

    let jumlah_akun: i64 = app
        .query_one("SELECT count(*) FROM account", &[])
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(jumlah_akun, 13, "bootstrap_toko wajib menanam 13 akun");

    let jumlah_periode: i64 = app
        .query_one(
            "SELECT count(*) FROM accounting_period WHERE closed_at IS NULL",
            &[],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(
        jumlah_periode, 2,
        "bootstrap_toko wajib membuat 2 periode bulanan terbuka (bulan ini + bulan depan)"
    );

    // Pastikan bulan pertama sama dengan bulan berjalan di zona waktu toko.
    let cocok_bulan_awal: bool = app
        .query_one(
            "SELECT EXISTS(
                SELECT 1 FROM accounting_period
                 WHERE start_date = date_trunc('month', now() AT TIME ZONE 'Asia/Jakarta')::date
                   AND closed_at IS NULL
             )",
            &[],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert!(
        cocok_bulan_awal,
        "periode bulan berjalan wajib ada dan terbuka"
    );

    // Pastikan menjalankan ulang siapkan_buku_besar_tenant pada toko yang sama idempoten.
    let ulang: HasilSiapkanBukuBesar =
        siapkan_buku_besar_tenant(&mut app, hasil.tenant_id, None, 2)
            .await
            .map_err(|e| e.to_string())?;
    assert_eq!(ulang.akun_ditambah, 0);
    assert_eq!(ulang.periode_ditambah, 0);

    Ok(())
}

#[tokio::test]
async fn siapkan_buku_besar_toko_lama_idempoten_dan_tidak_buka_periode_tertutup()
-> Result<(), String> {
    let admin = konek("ATA_TEST_ADMIN_URL").await?;
    let mut app = konek("ATA_TEST_APP_URL").await?;

    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Toko Lama')",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, 'TLAMA', 'Asia/Jakarta')",
            &[&tenant_id, &store_id],
        )
        .await
        .map_err(|e| e.to_string())?;

    // Pertama kali menyiapkan dengan bulan tetap (Desember 2026 + Januari 2027).
    let pertama = siapkan_buku_besar_tenant(&mut app, tenant_id, Some((2026, 12)), 2)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(pertama.akun_ditambah, 13);
    assert_eq!(pertama.periode_ditambah, 2);

    // Tutup periode Desember 2026.
    tutup_periode(&mut app, tenant_id, "2026-12-01")
        .await
        .map_err(|e| e.to_string())?;

    // Jalankan ulang: aman, 0 ditambah, dan periode Desember 2026 tetap tertutup.
    let kedua = siapkan_buku_besar_tenant(&mut app, tenant_id, Some((2026, 12)), 2)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(kedua.akun_ditambah, 0);
    assert_eq!(kedua.periode_ditambah, 0);

    app.execute(
        "SELECT set_config('app.tenant_id', $1, false)",
        &[&tenant_id.to_string()],
    )
    .await
    .map_err(|e| e.to_string())?;
    let desember_masih_tutup: bool = app
        .query_one(
            "SELECT closed_at IS NOT NULL FROM accounting_period WHERE start_date = '2026-12-01'::text::date",
            &[],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert!(
        desember_masih_tutup,
        "periode tertutup tidak boleh dibuka kembali saat siapkan_buku_besar_tenant diulang"
    );

    // Menjalankan dengan peran admin wajib ditolak!
    let mut admin_mut = konek("ATA_TEST_ADMIN_URL").await?;
    let err_admin = siapkan_buku_besar_tenant(&mut admin_mut, tenant_id, Some((2026, 12)), 2).await;
    assert!(err_admin.is_err(), "peran admin wajib ditolak");

    Ok(())
}
