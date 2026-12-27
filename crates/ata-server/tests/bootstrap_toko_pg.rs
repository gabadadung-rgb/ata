//! Tes integrasi PostgreSQL 19 untuk bootstrap data induk toko (tugas `4.2b.0`, `ADR-0024`).

use ata_core::sesi::verifikasi_pin;
use ata_server::bootstrap::{InputBootstrapToko, validasi_dan_hash_bootstrap};
use ata_server::store::StorePg;
use deadpool_postgres::{Config, Runtime};
use tokio_postgres::NoTls;
use uuid::Uuid;

async fn buat_pools() -> Result<(deadpool_postgres::Pool, deadpool_postgres::Pool), String> {
    let admin_url = std::env::var("ATA_TEST_ADMIN_URL")
        .map_err(|_| "ATA_TEST_ADMIN_URL wajib ada".to_owned())?;
    let app_url =
        std::env::var("ATA_TEST_APP_URL").map_err(|_| "ATA_TEST_APP_URL wajib ada".to_owned())?;

    let mut admin_cfg = Config::new();
    admin_cfg.url = Some(admin_url);
    let admin_pool = admin_cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;

    let mut app_cfg = Config::new();
    app_cfg.url = Some(app_url);
    let app_pool = app_cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;

    Ok((admin_pool, app_pool))
}

#[test]
fn validasi_bootstrap_menolak_input_tidak_valid() {
    let dasar = InputBootstrapToko {
        tenant_id: None,
        shard_id: 1,
        tenant_name: "Toko Maju".to_owned(),
        store_code: "T01".to_owned(),
        timezone: "Asia/Jakarta".to_owned(),
        user_name: "Pemilik".to_owned(),
        pin: "123456".to_owned(),
        role: "owner".to_owned(),
        semua_toko: true,
    };

    let mut shard_salah = dasar.clone();
    shard_salah.shard_id = 4096;
    assert!(validasi_dan_hash_bootstrap(&shard_salah).is_err());

    let mut shard_neg = dasar.clone();
    shard_neg.shard_id = -1;
    assert!(validasi_dan_hash_bootstrap(&shard_neg).is_err());

    let mut nama_kosong = dasar.clone();
    nama_kosong.tenant_name = "   ".to_owned();
    assert!(validasi_dan_hash_bootstrap(&nama_kosong).is_err());

    let mut kode_kontrol = dasar.clone();
    kode_kontrol.store_code = "T01\nBAD".to_owned();
    assert!(validasi_dan_hash_bootstrap(&kode_kontrol).is_err());

    let mut role_salah = dasar.clone();
    role_salah.role = "superadmin".to_owned();
    assert!(validasi_dan_hash_bootstrap(&role_salah).is_err());

    let mut pin_kosong = dasar.clone();
    pin_kosong.pin = "".to_owned();
    assert!(validasi_dan_hash_bootstrap(&pin_kosong).is_err());

    // PIN wajib angka ASCII 0-9 panjang 6..=12.
    for pin_buruk in [
        "12345",
        "1234567890123",
        "12345a",
        "123 456",
        "١٢٣٤٥٦",
        "-123456",
    ] {
        let mut p = dasar.clone();
        p.pin = pin_buruk.to_owned();
        assert!(
            validasi_dan_hash_bootstrap(&p).is_err(),
            "PIN '{pin_buruk}' seharusnya ditolak"
        );
    }
    let mut pin_6 = dasar.clone();
    pin_6.pin = "123456".to_owned();
    assert!(validasi_dan_hash_bootstrap(&pin_6).is_ok());

    let mut pin_12 = dasar.clone();
    pin_12.pin = "123456789012".to_owned();
    assert!(validasi_dan_hash_bootstrap(&pin_12).is_ok());

    // store_code: 1..=32 karakter, hanya A-Z, a-z, 0-9, dan '-'.
    let mut kode_panjang = dasar.clone();
    kode_panjang.store_code = "A".repeat(33);
    assert!(validasi_dan_hash_bootstrap(&kode_panjang).is_err());

    for kode_buruk in ["T01_A", "T01 A", "T01/1", "T01@1", "TOKO.1"] {
        let mut k = dasar.clone();
        k.store_code = kode_buruk.to_owned();
        assert!(
            validasi_dan_hash_bootstrap(&k).is_err(),
            "store_code '{kode_buruk}' seharusnya ditolak"
        );
    }
    let mut kode_sah = dasar.clone();
    kode_sah.store_code = "Toko-01-A".to_owned();
    assert!(validasi_dan_hash_bootstrap(&kode_sah).is_ok());

    // Batas panjang tenant_name (120), user_name (120), dan timezone (64).
    let mut tenant_panjang = dasar.clone();
    tenant_panjang.tenant_name = "T".repeat(121);
    assert!(validasi_dan_hash_bootstrap(&tenant_panjang).is_err());

    let mut user_panjang = dasar.clone();
    user_panjang.user_name = "U".repeat(121);
    assert!(validasi_dan_hash_bootstrap(&user_panjang).is_err());

    let mut tz_panjang = dasar;
    tz_panjang.timezone = "A".repeat(65);
    assert!(validasi_dan_hash_bootstrap(&tz_panjang).is_err());
}

#[test]
fn input_bootstrap_toko_debug_menyamarkan_pin() {
    let input = InputBootstrapToko {
        tenant_id: None,
        shard_id: 1,
        tenant_name: "Toko Aman".to_owned(),
        store_code: "T01".to_owned(),
        timezone: "Asia/Jakarta".to_owned(),
        user_name: "Bu Sari".to_owned(),
        pin: "987654".to_owned(),
        role: "owner".to_owned(),
        semua_toko: true,
    };
    let teks = format!("{input:?}");
    assert!(
        !teks.contains("987654"),
        "output Debug tidak boleh membocorkan PIN mentah: {teks}"
    );
    assert!(
        teks.contains("***"),
        "output Debug harus menyamarkan PIN dengan '***': {teks}"
    );
}

#[tokio::test]
async fn bootstrap_toko_membuat_data_dan_sync_change_log() -> Result<(), String> {
    let (admin_pool, app_pool) = buat_pools().await?;
    let store = StorePg::baru(app_pool.clone());
    let kode = format!("BT{}", &Uuid::now_v7().simple().to_string()[..6]);
    let pin = "246810";

    let hasil = store
        .bootstrap_toko(&InputBootstrapToko {
            tenant_id: None,
            shard_id: 7,
            tenant_name: "Toko Uji Bootstrap".to_owned(),
            store_code: kode.clone(),
            timezone: "Asia/Jakarta".to_owned(),
            user_name: "Bu Sari".to_owned(),
            pin: pin.to_owned(),
            role: "owner".to_owned(),
            semua_toko: true,
        })
        .await
        .map_err(|e| e.to_string())?;

    assert_eq!(hasil.store_code, kode);
    assert_eq!(hasil.role, "owner");
    assert!(hasil.sync_seq_pengguna >= 1);
    assert!(hasil.sync_seq_peran > hasil.sync_seq_pengguna);

    let admin = admin_pool.get().await.map_err(|e| e.to_string())?;
    let row_user = admin
        .query_one(
            "SELECT name, pin_hash, active FROM app_user WHERE tenant_id = $1 AND user_id = $2",
            &[&hasil.tenant_id, &hasil.user_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    let nama: String = row_user.get(0);
    let pin_hash: String = row_user.get(1);
    let aktif: bool = row_user.get(2);
    assert_eq!(nama, "Bu Sari");
    assert!(aktif);
    assert_ne!(pin_hash, pin);
    assert!(
        verifikasi_pin(pin, &pin_hash).map_err(|e| format!("{e:?}"))?,
        "hash PIN Argon2id harus cocok dengan PIN awal"
    );

    let jumlah_role: i64 = admin
        .query_one(
            "SELECT COUNT(*) FROM role_assignment \
             WHERE tenant_id = $1 AND user_id = $2 AND role = 'owner' AND store_id IS NULL",
            &[&hasil.tenant_id, &hasil.user_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(jumlah_role, 1);

    let jumlah_sync: i64 = admin
        .query_one(
            "SELECT COUNT(*) FROM sync_change_log \
             WHERE tenant_id = $1 AND entity_type IN ('user', 'role')",
            &[&hasil.tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(jumlah_sync, 2);

    Ok(())
}

#[tokio::test]
async fn bootstrap_toko_terisolasi_rls_lintas_tenant() -> Result<(), String> {
    let (_admin_pool, app_pool) = buat_pools().await?;
    let store = StorePg::baru(app_pool.clone());
    let suf = &Uuid::now_v7().simple().to_string()[..6];

    let tenant_a = store
        .bootstrap_toko(&InputBootstrapToko {
            tenant_id: None,
            shard_id: 1,
            tenant_name: "Tenant A".to_owned(),
            store_code: format!("TA{suf}"),
            timezone: "Asia/Jakarta".to_owned(),
            user_name: "Owner A".to_owned(),
            pin: "112233".to_owned(),
            role: "owner".to_owned(),
            semua_toko: true,
        })
        .await
        .map_err(|e| e.to_string())?;

    let tenant_b = store
        .bootstrap_toko(&InputBootstrapToko {
            tenant_id: None,
            shard_id: 2,
            tenant_name: "Tenant B".to_owned(),
            store_code: format!("TB{suf}"),
            timezone: "Asia/Jakarta".to_owned(),
            user_name: "Owner B".to_owned(),
            pin: "445566".to_owned(),
            role: "owner".to_owned(),
            semua_toko: true,
        })
        .await
        .map_err(|e| e.to_string())?;

    let mut client = app_pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    tx.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&tenant_a.tenant_id.to_string()],
    )
    .await
    .map_err(|e| e.to_string())?;

    let terlihat: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM app_user WHERE user_id = $1",
            &[&tenant_b.user_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(terlihat, 0, "tenant A tidak boleh melihat user tenant B");

    let sync_terlihat: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM sync_change_log WHERE tenant_id = $1",
            &[&tenant_b.tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(
        sync_terlihat, 0,
        "tenant A tidak boleh melihat sync_change_log tenant B"
    );

    tx.rollback().await.map_err(|e| e.to_string())?;
    Ok(())
}

#[tokio::test]
async fn bootstrap_menolak_timezone_tidak_dikenal_tanpa_simpan_data() -> Result<(), String> {
    let (admin_pool, app_pool) = buat_pools().await?;
    let store = StorePg::baru(app_pool);
    let tenant_id = Uuid::now_v7();
    let kode = format!("TZ{}", &Uuid::now_v7().simple().to_string()[..6]);

    let hasil = store
        .bootstrap_toko(&InputBootstrapToko {
            tenant_id: Some(tenant_id),
            shard_id: 1,
            tenant_name: "Toko TZ Salah".to_owned(),
            store_code: kode,
            timezone: "Mars/Olympus".to_owned(),
            user_name: "Owner TZ".to_owned(),
            pin: "123456".to_owned(),
            role: "owner".to_owned(),
            semua_toko: true,
        })
        .await;
    assert!(hasil.is_err(), "timezone tidak dikenal harus ditolak");

    let admin = admin_pool.get().await.map_err(|e| e.to_string())?;
    for tabel in [
        "tenant",
        "store",
        "app_user",
        "role_assignment",
        "sync_change_log",
    ] {
        let jumlah: i64 = admin
            .query_one(
                &format!("SELECT COUNT(*) FROM {tabel} WHERE tenant_id = $1"),
                &[&tenant_id],
            )
            .await
            .map_err(|e| e.to_string())?
            .get(0);
        assert_eq!(
            jumlah, 0,
            "tabel {tabel} tidak boleh berisi data saat timezone ditolak"
        );
    }
    Ok(())
}

#[tokio::test]
async fn bootstrap_menolak_peran_superuser_tanpa_simpan_data() -> Result<(), String> {
    let (admin_pool, _app_pool) = buat_pools().await?;
    let admin_store = StorePg::baru(admin_pool.clone());
    let tenant_id = Uuid::now_v7();
    let kode = format!("SU{}", &Uuid::now_v7().simple().to_string()[..6]);

    let hasil = admin_store
        .bootstrap_toko(&InputBootstrapToko {
            tenant_id: Some(tenant_id),
            shard_id: 1,
            tenant_name: "Toko Superuser".to_owned(),
            store_code: kode,
            timezone: "Asia/Jakarta".to_owned(),
            user_name: "Owner Super".to_owned(),
            pin: "123456".to_owned(),
            role: "owner".to_owned(),
            semua_toko: true,
        })
        .await;
    assert!(hasil.is_err(), "peran superuser/BYPASSRLS harus ditolak");

    let admin = admin_pool.get().await.map_err(|e| e.to_string())?;
    for tabel in [
        "tenant",
        "store",
        "app_user",
        "role_assignment",
        "sync_change_log",
    ] {
        let jumlah: i64 = admin
            .query_one(
                &format!("SELECT COUNT(*) FROM {tabel} WHERE tenant_id = $1"),
                &[&tenant_id],
            )
            .await
            .map_err(|e| e.to_string())?
            .get(0);
        assert_eq!(
            jumlah, 0,
            "tabel {tabel} tidak boleh berisi data saat peran superuser ditolak"
        );
    }
    Ok(())
}
