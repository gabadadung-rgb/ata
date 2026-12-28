//! Uji integrasi PostgreSQL untuk `RFC-0017` PR 2 (`server/migrations/0010_sync_restore_epoch.sql`
//! dan *startup guard* `ATA_RESTORE_EPOCH`).
//!
//! Menguji:
//! 1. Kolom `sync_change_log.change_token` otomatis terisi UUID unik dan tidak bisa diubah/dihapus `ata_app`.
//! 2. Tabel global `sync_restore_epoch` hanya satu baris (`one = 1`), tanpa data tenant,
//!    dan `ata_app` tidak bisa `DELETE`.
//! 3. Siklus *startup guard*: simpan epoch pertama, lolos saat sama, tolak bila `pg_system_identifier`
//!    berubah tanpa mengganti `ATA_RESTORE_EPOCH`, dan perbarui saat epoch baru (UUID v4) diberikan.
//! 4. *Startup guard* menolak menyala bila database berasal dari backup sebelum migrasi `0010`
//!    (tabel `sync_restore_epoch` belum ada).

use std::env;

use ata_server::restore_epoch::{
    ErrorRestoreEpoch, baca_restore_epoch, periksa_dan_sinkronkan_restore_epoch,
};
use deadpool_postgres::{Config, Pool, Runtime};
use tokio_postgres::NoTls;
use uuid::Uuid;

fn buat_pool(url: String) -> Pool {
    let mut cfg = Config::new();
    cfg.url = Some(url);
    cfg.create_pool(Some(Runtime::Tokio1), NoTls).unwrap()
}

fn ambil_url_test() -> (String, String) {
    let admin_url = env::var("ATA_TEST_ADMIN_URL")
        .expect("ATA_TEST_ADMIN_URL wajib diisi saat menjalankan pg-tests");
    let app_url = env::var("ATA_TEST_APP_URL")
        .expect("ATA_TEST_APP_URL wajib diisi saat menjalankan pg-tests");
    (admin_url, app_url)
}

#[tokio::test]
async fn migrasi_0010_change_token_dan_batas_hak_akses() {
    let (admin_url, app_url) = ambil_url_test();
    let admin_pool = buat_pool(admin_url);
    let app_pool = buat_pool(app_url);

    let tenant_id = Uuid::now_v7();
    let admin = admin_pool.get().await.unwrap();
    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Toko Epoch')",
            &[&tenant_id],
        )
        .await
        .unwrap();

    // Sisipkan 2 baris sync_change_log tanpa mengisi change_token -> DEFAULT gen_random_uuid().
    let mut app = app_pool.get().await.unwrap();
    let tx = app.transaction().await.unwrap();
    tx.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&tenant_id.to_string()],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload)
         VALUES ($1, 1, NULL, 'product', 'upsert', 'k1', '{\"sku\":\"A\"}'::jsonb)",
        &[&tenant_id],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload)
         VALUES ($1, 2, NULL, 'product', 'upsert', 'k2', '{\"sku\":\"B\"}'::jsonb)",
        &[&tenant_id],
    )
    .await
    .unwrap();

    let rows = tx
        .query(
            "SELECT change_token FROM sync_change_log WHERE tenant_id = $1 ORDER BY change_seq",
            &[&tenant_id],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    let t1: Uuid = rows[0].get(0);
    let t2: Uuid = rows[1].get(0);
    assert!(!t1.is_nil());
    assert!(!t2.is_nil());
    assert_ne!(
        t1, t2,
        "setiap baris sync_change_log harus punya change_token unik"
    );
    tx.commit().await.unwrap();

    // ata_app tetap ditolak UPDATE / DELETE pada sync_change_log.
    let err_upd = app
        .execute(
            "UPDATE sync_change_log SET change_token = gen_random_uuid() WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await;
    assert!(
        err_upd.is_err(),
        "ata_app tidak boleh UPDATE sync_change_log"
    );

    let err_del = app
        .execute(
            "DELETE FROM sync_change_log WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await;
    assert!(
        err_del.is_err(),
        "ata_app tidak boleh DELETE sync_change_log"
    );

    // sync_restore_epoch tidak punya kolom tenant_id dan menolak DELETE oleh ata_app.
    let ada_tenant_id: i64 = admin
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public' AND table_name = 'sync_restore_epoch' AND column_name = 'tenant_id'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        ada_tenant_id, 0,
        "sync_restore_epoch adalah tabel global tanpa tenant_id"
    );

    let err_del_epoch = app
        .execute("DELETE FROM sync_restore_epoch WHERE one = 1", &[])
        .await;
    assert!(
        err_del_epoch.is_err(),
        "ata_app tidak boleh DELETE sync_restore_epoch"
    );

    // CHECK (one = 1) menolak baris kedua.
    let err_baris_kedua = admin
        .execute(
            "INSERT INTO sync_restore_epoch (one, restore_epoch) VALUES (2, gen_random_uuid())",
            &[],
        )
        .await;
    assert!(
        err_baris_kedua.is_err(),
        "sync_restore_epoch hanya boleh memiliki satu baris (one = 1)"
    );

    // Bersihkan data uji.
    admin
        .execute(
            "DELETE FROM sync_change_log WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .unwrap();
    admin
        .execute("DELETE FROM tenant WHERE tenant_id = $1", &[&tenant_id])
        .await
        .unwrap();
}

#[tokio::test]
async fn startup_guard_siklus_epoch_dan_system_identifier() {
    let (admin_url, app_url) = ambil_url_test();
    let admin_pool = buat_pool(admin_url);
    let app_pool = buat_pool(app_url);

    let admin = admin_pool.get().await.unwrap();
    admin
        .execute("DELETE FROM sync_restore_epoch", &[])
        .await
        .unwrap();

    let epoch_1 = baca_restore_epoch(Some("550e8400-e29b-41d4-a716-446655440000")).unwrap();
    let epoch_2 = baca_restore_epoch(Some("f47ac10b-58cc-4372-a567-0e02b2c3d479")).unwrap();

    // 1) Startup pertama pada tabel kosong -> menyimpan epoch_1.
    let h1 = periksa_dan_sinkronkan_restore_epoch(&app_pool, epoch_1)
        .await
        .unwrap();
    assert_eq!(h1.epoch_aktif, epoch_1);
    assert!(h1.diperbarui);

    // 2) Startup ulang dengan epoch sama -> lolos tanpa memperbarui.
    let h2 = periksa_dan_sinkronkan_restore_epoch(&app_pool, epoch_1)
        .await
        .unwrap();
    assert_eq!(h2.epoch_aktif, epoch_1);
    assert!(!h2.diperbarui);

    // 3) Simulasi restore ke cluster PostgreSQL baru: ubah pg_system_identifier yang tercatat
    //    di DB sambil operator lupa mengganti ATA_RESTORE_EPOCH (masih epoch_1).
    let sys_id_tersimpan: Option<i64> = admin
        .query_one(
            "SELECT pg_system_identifier FROM sync_restore_epoch WHERE one = 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    if let Some(asli) = sys_id_tersimpan {
        admin
            .execute(
                "UPDATE sync_restore_epoch SET pg_system_identifier = $1 WHERE one = 1",
                &[&(asli + 1)],
            )
            .await
            .unwrap();
        let err = periksa_dan_sinkronkan_restore_epoch(&app_pool, epoch_1).await;
        assert!(
            matches!(err, Err(ErrorRestoreEpoch::SystemIdentifierBerubah { .. })),
            "startup guard wajib menolak menyala saat system_identifier berubah tanpa rotasi epoch (dapat: {err:?})"
        );
    }

    // 4) Operator memutar ATA_RESTORE_EPOCH ke epoch_2 -> startup lolos & menyimpan epoch_2.
    let h3 = periksa_dan_sinkronkan_restore_epoch(&app_pool, epoch_2)
        .await
        .unwrap();
    assert_eq!(h3.epoch_aktif, epoch_2);
    assert!(h3.diperbarui);

    let row_akhir = admin
        .query_one(
            "SELECT restore_epoch, pg_system_identifier FROM sync_restore_epoch WHERE one = 1",
            &[],
        )
        .await
        .unwrap();
    let epoch_db: Uuid = row_akhir.get(0);
    let sys_kini: Option<i64> = row_akhir.get(1);
    assert_eq!(epoch_db, epoch_2);
    assert_eq!(sys_kini, sys_id_tersimpan);

    // Bersihkan tabel agar tes tidak meninggalkan state kotor.
    admin
        .execute("DELETE FROM sync_restore_epoch", &[])
        .await
        .unwrap();
}

#[tokio::test]
async fn startup_guard_menolak_db_hasil_restore_sebelum_migrasi_0010() {
    let (admin_url, app_url) = ambil_url_test();
    let admin_pool = buat_pool(admin_url);
    let schema_lama = "ata_pra_0010_test";

    // Buat schema kosong (tanpa tabel sync_restore_epoch) untuk mensimulasikan
    // database yang dipulihkan dari backup sebelum migrasi 0010 diterapkan.
    let admin = admin_pool.get().await.unwrap();
    admin
        .execute(&format!("DROP SCHEMA IF EXISTS {schema_lama} CASCADE"), &[])
        .await
        .unwrap();
    admin
        .execute(&format!("CREATE SCHEMA {schema_lama}"), &[])
        .await
        .unwrap();
    admin
        .execute(
            &format!("GRANT USAGE ON SCHEMA {schema_lama} TO ata_app"),
            &[],
        )
        .await
        .unwrap();

    // Sambungkan pool ata_app dengan search_path hanya ke schema lama.
    let sep = if app_url.contains('?') { "&" } else { "?" };
    let url_pra_0010 = format!("{app_url}{sep}options=-c%20search_path%3D{schema_lama}");
    let app_pool_lama = buat_pool(url_pra_0010);

    let epoch = baca_restore_epoch(Some("550e8400-e29b-41d4-a716-446655440000")).unwrap();
    let err = periksa_dan_sinkronkan_restore_epoch(&app_pool_lama, epoch).await;

    // Bersihkan schema sementara sebelum assert.
    admin
        .execute(&format!("DROP SCHEMA IF EXISTS {schema_lama} CASCADE"), &[])
        .await
        .unwrap();

    assert!(
        err.is_err(),
        "startup guard wajib menolak menyala saat DB belum punya tabel sync_restore_epoch (sebelum migrasi 0010)"
    );
}

fn ganti_nama_db_url(url: &str, db_baru: &str) -> String {
    let (tanpa_query, query) = match url.split_once('?') {
        Some((awal, q)) => (awal, Some(q)),
        None => (url, None),
    };
    let pos_slash = tanpa_query
        .rfind('/')
        .expect("URL PostgreSQL harus memuat nama database setelah '/'");
    let mut hasil = format!("{}/{db_baru}", &tanpa_query[..pos_slash]);
    if let Some(q) = query {
        hasil.push('?');
        hasil.push_str(q);
    }
    hasil
}

#[tokio::test]
async fn startup_guard_tetap_berhasil_saat_pg_control_system_dicabut() {
    let (admin_url, app_url) = ambil_url_test();
    let admin_pool = buat_pool(admin_url.clone());
    let db_uji = "ata_no_sysid_test";

    // Siapkan database uji terpisah agar REVOKE tidak memengaruhi tes lain di DB utama.
    let admin = admin_pool.get().await.unwrap();
    admin
        .execute(
            &format!("DROP DATABASE IF EXISTS {db_uji} WITH (FORCE)"),
            &[],
        )
        .await
        .unwrap();
    admin
        .execute(&format!("CREATE DATABASE {db_uji}"), &[])
        .await
        .unwrap();

    let admin_iso_pool = buat_pool(ganti_nama_db_url(&admin_url, db_uji));
    let app_iso_pool = buat_pool(ganti_nama_db_url(&app_url, db_uji));

    let admin_iso = admin_iso_pool.get().await.unwrap();
    admin_iso
        .execute(
            "CREATE TABLE sync_restore_epoch (
                one                  smallint PRIMARY KEY CHECK (one = 1),
                restore_epoch        uuid NOT NULL,
                pg_system_identifier bigint,
                updated_at           timestamptz NOT NULL DEFAULT now()
            )",
            &[],
        )
        .await
        .unwrap();
    admin_iso
        .execute(
            "GRANT SELECT, INSERT, UPDATE ON TABLE sync_restore_epoch TO ata_app",
            &[],
        )
        .await
        .unwrap();
    admin_iso
        .execute(
            "REVOKE EXECUTE ON FUNCTION pg_catalog.pg_control_system() FROM PUBLIC",
            &[],
        )
        .await
        .unwrap();
    drop(admin_iso);
    drop(admin_iso_pool);

    let epoch = baca_restore_epoch(Some("550e8400-e29b-41d4-a716-446655440000")).unwrap();
    let hasil = periksa_dan_sinkronkan_restore_epoch(&app_iso_pool, epoch).await;

    // Bersihkan pool dan database uji sebelum assert.
    drop(app_iso_pool);
    admin
        .execute(
            &format!("DROP DATABASE IF EXISTS {db_uji} WITH (FORCE)"),
            &[],
        )
        .await
        .unwrap();

    let ok = hasil.unwrap_or_else(|e| {
        panic!("startup guard harus tetap berhasil saat pg_control_system() ditolak (42501), tetapi gagal: {e}")
    });
    assert_eq!(ok.epoch_aktif, epoch);
    assert!(ok.diperbarui);
    assert_eq!(ok.pg_system_identifier, None);
    assert!(
        ok.peringatan.is_some(),
        "peringatan wajib dicatat saat pg_control_system() dilewati"
    );
}
