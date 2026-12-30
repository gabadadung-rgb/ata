//! Tes integrasi PostgreSQL 19 untuk `4P.2` tahap 2 (`0014_kunci_enkripsi_dan_antibocor.sql`
//! dan `ata_server::kunci_enkripsi`).
//!
//! Menguji memakai peran aplikasi non-admin (`ata_app`):
//! - Isolasi RLS lintas tenant (tenant A tidak bisa baca/tulis kunci tenant B).
//! - Tanpa `app.tenant_id`, akses SELECT dan INSERT gagal (*fail-closed*).
//! - Kunci aktif kedua untuk tenant yang sama ditolak (`server_encryption_key_one_active`).
//! - Transisi status tidak sah ditolak: `active -> purged`, `retired -> active`, `purged -> retired`.
//! - Mengubah isi kunci publik dan `DELETE` ditolak.
//! - Payload `sync_change_log` berisi `harga_setor` atau `private_key` (level atas) ditolak.
//! - Fungsi `simpan_kunci_publik_aktif`, `pensiunkan_kunci_aktif`, dan `hapus_kunci_pensiun_aman`
//!   berjalan di PostgreSQL 19 asli.
//! - Key terlarang yang bersarang di dalam objek/array JSONB **ditolak CHECK**
//!   `sync_change_log_payload_check` (memakai `jsonb_path_exists` `$.**`).

use std::env;

use ata_core::enkripsi_offline::{KunciPrivatServer, KunciPublikServerBertanda};
use ata_server::kunci_enkripsi::{
    hapus_kunci_pensiun_aman, pensiunkan_kunci_aktif, simpan_kunci_publik_aktif,
    tandatangani_kunci_publik_ed25519,
};
use deadpool_postgres::{Config, Runtime};
use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

async fn konek_direct(var_env: &str) -> Result<Client, String> {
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

async fn konek_pool_app() -> Result<deadpool_postgres::Client, String> {
    let url =
        env::var("ATA_TEST_APP_URL").map_err(|e| format!("env ATA_TEST_APP_URL wajib: {e}"))?;
    let mut cfg = Config::new();
    cfg.url = Some(url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool ata_app: {e}"))?;
    pool.get()
        .await
        .map_err(|e| format!("gagal ambil koneksi pool ata_app: {e}"))
}

async fn buat_tenant(admin: &Client, nama: &str) -> Result<Uuid, String> {
    let tenant_id = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 0, $2)",
            &[&tenant_id, &nama],
        )
        .await
        .map_err(|e| format!("gagal membuat tenant uji: {e}"))?;
    Ok(tenant_id)
}

async fn set_tenant(client: &Client, tenant_id: Uuid) -> Result<(), String> {
    client
        .execute(
            "SELECT set_config('app.tenant_id', $1, false)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| format!("gagal set app.tenant_id: {e}"))?;
    Ok(())
}

fn buat_kunci_bertanda(
    tenant_id: Uuid,
    alg_suite: u32,
    seed_id: u8,
) -> Result<(Uuid, KunciPublikServerBertanda), String> {
    let key_id_bytes = [seed_id; 16];
    let (pub_k, _priv_k) =
        KunciPrivatServer::buat_pasangan(key_id_bytes).map_err(|e| e.to_string())?;
    let seed_sig = [seed_id.wrapping_add(10); 32];
    let (bertanda, _vk) = tandatangani_kunci_publik_ed25519(tenant_id, alg_suite, pub_k, &seed_sig)
        .map_err(|e| e.to_string())?;
    Ok((Uuid::from_bytes(key_id_bytes), bertanda))
}

#[tokio::test]
async fn rls_lintas_tenant_dan_tanpa_tenant_id_gagal() -> Result<(), String> {
    let admin = konek_direct("ATA_TEST_ADMIN_URL").await?;
    let app = konek_pool_app().await?;
    let app_b = konek_pool_app().await?;
    let app_kosong = konek_pool_app().await?;

    let tenant_a = buat_tenant(&admin, "Toko A Enc").await?;
    let tenant_b = buat_tenant(&admin, "Toko B Enc").await?;
    let (key_a, bertanda_a) = buat_kunci_bertanda(tenant_a, 1, 0xA1)?;

    // Tanpa app.tenant_id -> SELECT dan INSERT wajib gagal (fail-closed).
    assert!(
        app_kosong
            .query("SELECT enc_key_id FROM server_encryption_key", &[])
            .await
            .is_err(),
        "SELECT tanpa app.tenant_id harus gagal"
    );
    assert!(
        simpan_kunci_publik_aktif(&app_kosong, tenant_a, 1, &bertanda_a)
            .await
            .is_err(),
        "INSERT tanpa app.tenant_id harus gagal"
    );

    // Tenant A menyimpan kunci miliknya.
    set_tenant(&app, tenant_a).await?;
    simpan_kunci_publik_aktif(&app, tenant_a, 1, &bertanda_a).await?;

    // Tenant B tidak boleh melihat kunci tenant A.
    set_tenant(&app_b, tenant_b).await?;
    let terlihat_b = app_b
        .query(
            "SELECT enc_key_id FROM server_encryption_key WHERE enc_key_id = $1",
            &[&key_a],
        )
        .await
        .map_err(|e| format!("query B gagal: {e}"))?;
    assert!(
        terlihat_b.is_empty(),
        "tenant B tidak boleh membaca kunci tenant A"
    );

    // Tenant B mencoba INSERT kunci untuk tenant C yang BELUM punya kunci aktif.
    // Error wajib berasal dari RLS (SQLSTATE 42501), bukan dari unique index kunci aktif.
    let tenant_c = buat_tenant(&admin, "Toko C Tanpa Kunci").await?;
    let (key_c, bertanda_c) = buat_kunci_bertanda(tenant_c, 1, 0xA2)?;
    let res_b_ke_c = app_b
        .execute(
            "INSERT INTO server_encryption_key \
             (tenant_id, enc_key_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, status) \
             VALUES ($1, $2, 1, $3, $4, $5, 'active')",
            &[
                &tenant_c,
                &key_c,
                &bertanda_c.kunci_publik.x25519_pub.as_slice(),
                &bertanda_c.kunci_publik.mlkem768_pub.as_slice(),
                &bertanda_c.tanda_tangan_ed25519.as_slice(),
            ],
        )
        .await;
    match res_b_ke_c {
        Ok(_) => return Err("tenant B tidak boleh menulis kunci milik tenant C".to_string()),
        Err(err) => {
            let kode = err.code().map(|c| c.code());
            assert_eq!(
                kode,
                Some("42501"),
                "error wajib SQLSTATE 42501 (RLS), bukan error lain: {err}"
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn satu_kunci_aktif_transisi_status_ubah_isi_dan_delete_ditolak() -> Result<(), String> {
    let admin = konek_direct("ATA_TEST_ADMIN_URL").await?;
    let app = konek_pool_app().await?;
    let tenant = buat_tenant(&admin, "Toko Rotasi Enc").await?;
    set_tenant(&app, tenant).await?;

    let (key_1, bertanda_1) = buat_kunci_bertanda(tenant, 1, 0xB1)?;
    let (key_2, bertanda_2) = buat_kunci_bertanda(tenant, 2, 0xB2)?;

    simpan_kunci_publik_aktif(&app, tenant, 1, &bertanda_1).await?;

    // Kunci aktif kedua untuk tenant yang sama wajib ditolak.
    assert!(
        simpan_kunci_publik_aktif(&app, tenant, 1, &bertanda_2)
            .await
            .is_err(),
        "kunci aktif kedua untuk tenant yang sama harus ditolak"
    );

    // Transisi tidak sah: active -> purged ditolak.
    assert!(
        app.execute(
            "UPDATE server_encryption_key SET status = 'purged', retired_at = now(), purged_at = now() \
             WHERE tenant_id = $1 AND enc_key_id = $2",
            &[&tenant, &key_1],
        )
        .await
        .is_err(),
        "transisi active -> purged harus ditolak"
    );

    // Mengubah isi kunci publik ditolak (column-level GRANT / trigger).
    let x_baru = [0xEEu8; 32];
    assert!(
        app.execute(
            "UPDATE server_encryption_key SET x25519_pub = $1 WHERE tenant_id = $2 AND enc_key_id = $3",
            &[&x_baru.as_slice(), &tenant, &key_1],
        )
        .await
        .is_err(),
        "UPDATE kolom kunci publik harus ditolak"
    );

    // DELETE oleh ata_app ditolak.
    assert!(
        app.execute(
            "DELETE FROM server_encryption_key WHERE tenant_id = $1 AND enc_key_id = $2",
            &[&tenant, &key_1],
        )
        .await
        .is_err(),
        "DELETE pada server_encryption_key harus ditolak"
    );

    // Pensiunkan kunci 1 -> kunci 2 sekarang boleh aktif.
    let pensiun = pensiunkan_kunci_aktif(&app, tenant, key_1).await?;
    assert_eq!(pensiun, 1);
    simpan_kunci_publik_aktif(&app, tenant, 2, &bertanda_2).await?;

    // Transisi tidak sah: retired -> active ditolak.
    assert!(
        app.execute(
            "UPDATE server_encryption_key SET status = 'active', retired_at = NULL \
             WHERE tenant_id = $1 AND enc_key_id = $2",
            &[&tenant, &key_1],
        )
        .await
        .is_err(),
        "transisi retired -> active harus ditolak"
    );

    // Guard hapus_kunci_pensiun_aman: masih ada HP belum rotasi -> ditolak.
    assert!(
        hapus_kunci_pensiun_aman(&app, tenant, key_1, 3)
            .await
            .is_err(),
        "hapus_kunci_pensiun_aman harus gagal bila jumlah_hp_belum_rotasi > 0"
    );

    // Setelah semua HP sudah rotasi (0) -> retired -> purged berhasil.
    let dipurge = hapus_kunci_pensiun_aman(&app, tenant, key_1, 0).await?;
    assert_eq!(dipurge, 1);

    // Transisi tidak sah: purged -> retired ditolak.
    assert!(
        app.execute(
            "UPDATE server_encryption_key SET status = 'retired', purged_at = NULL \
             WHERE tenant_id = $1 AND enc_key_id = $2",
            &[&tenant, &key_1],
        )
        .await
        .is_err(),
        "transisi purged -> retired harus ditolak"
    );

    // Pastikan kunci 2 tetap active dan kunci 1 berstatus purged.
    let status_1: String = app
        .query_one(
            "SELECT status FROM server_encryption_key WHERE tenant_id = $1 AND enc_key_id = $2",
            &[&tenant, &key_1],
        )
        .await
        .map_err(|e| format!("gagal baca status key_1: {e}"))?
        .get(0);
    let status_2: String = app
        .query_one(
            "SELECT status FROM server_encryption_key WHERE tenant_id = $1 AND enc_key_id = $2",
            &[&tenant, &key_2],
        )
        .await
        .map_err(|e| format!("gagal baca status key_2: {e}"))?
        .get(0);
    assert_eq!(status_1, "purged");
    assert_eq!(status_2, "active");

    Ok(())
}

#[tokio::test]
async fn sync_change_log_tolak_key_terlarang_semua_kedalaman_dan_terima_payload_sah()
-> Result<(), String> {
    let admin = konek_direct("ATA_TEST_ADMIN_URL").await?;
    let app = konek_pool_app().await?;
    let tenant = buat_tenant(&admin, "Toko AntiBocor Enc").await?;
    set_tenant(&app, tenant).await?;

    let key_terlarang = [
        "unit_cost",
        "avg_cost",
        "opening_unit_cost",
        "harga_setor",
        "consignment_cost",
        "supplier_cost",
        "private_key",
        "x25519_priv",
        "mlkem768_priv",
    ];

    let mut seq = 1_i64;
    for key in key_terlarang {
        let top_level = serde_json::json!({ key: 12000 });
        let nested_obj = serde_json::json!({ "meta": { "dalam": { key: 12000 } } });
        let nested_arr = serde_json::json!({ "items": [{ "sub": [{ key: "rahasia" }] }] });

        for (jenis, payload) in [
            ("top_level", top_level),
            ("nested_obj", nested_obj),
            ("nested_arr", nested_arr),
        ] {
            let res = app
                .execute(
                    "INSERT INTO sync_change_log \
                     (tenant_id, change_seq, entity_type, operation, entity_key, payload) \
                     VALUES ($1, $2, 'server_enc_key', 'upsert', 'k-tolak', $3)",
                    &[&tenant, &seq, &payload],
                )
                .await;
            assert!(
                res.is_err(),
                "payload {jenis} berisi key terlarang '{key}' seharusnya ditolak CHECK: {payload}"
            );
            seq += 1;
        }
    }

    // Payload sah (termasuk kata 'unit_cost' hanya sebagai nilai teks, bukan nama key) wajib diterima.
    let payload_sah = serde_json::json!({
        "enc_key_id": "k1",
        "alg_suite": 1,
        "meta": {
            "note": "nilai teks unit_cost dan private_key bukan nama key"
        }
    });
    app.execute(
        "INSERT INTO sync_change_log \
         (tenant_id, change_seq, entity_type, operation, entity_key, payload) \
         VALUES ($1, $2, 'server_enc_key', 'upsert', 'k-sah', $3)",
        &[&tenant, &seq, &payload_sah],
    )
    .await
    .map_err(|e| format!("payload sah seharusnya diterima CHECK: {e}"))?;

    let jumlah_masuk: i64 = app
        .query_one(
            "SELECT count(*) FROM sync_change_log WHERE tenant_id = $1",
            &[&tenant],
        )
        .await
        .map_err(|e| format!("gagal hitung baris sync_change_log: {e}"))?
        .get(0);
    assert_eq!(jumlah_masuk, 1);

    Ok(())
}

#[tokio::test]
async fn ganti_kunci_tulis_delete_sebelum_upsert_dan_update_required_and() -> Result<(), String> {
    use ata_core::sinkron_turun::{SumberPaket, verifikasi_dan_urai_amplop};
    use ata_server::downlink::{ErrorDownlink, TAG_SERVER_ENC_KEY};
    use ata_server::kunci_enkripsi::{ganti_kunci_aktif_tx, simpan_dan_siarkan_kunci_aktif_tx};
    use ata_server::store::StorePg;

    let admin = konek_direct("ATA_TEST_ADMIN_URL").await?;
    let url =
        env::var("ATA_TEST_APP_URL").map_err(|e| format!("env ATA_TEST_APP_URL wajib: {e}"))?;
    let mut cfg = Config::new();
    cfg.url = Some(url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool ata_app: {e}"))?;
    let store = StorePg::baru(pool.clone());

    let tenant_dengan_kunci = buat_tenant(&admin, "Toko Dengan Kunci").await?;
    let tenant_tanpa_kunci = buat_tenant(&admin, "Toko Tanpa Kunci").await?;
    let store_a = Uuid::now_v7();
    let store_b = Uuid::now_v7();
    for (t, s, kode) in [
        (tenant_dengan_kunci, store_a, "CA"),
        (tenant_tanpa_kunci, store_b, "CB"),
    ] {
        admin
            .execute(
                "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
                &[&t, &s, &kode],
            )
            .await
            .map_err(|e| format!("gagal membuat store uji: {e}"))?;
    }

    // 1) Tenant BELUM punya server_enc_key: HP lama (max_entity_tag = None) tetap 200 OK.
    let req_tanpa = ata_server::downlink::DownlinkRequestValid {
        tenant_id: tenant_tanpa_kunci,
        store_id: store_b,
        cursor: 0,
        limit: 10,
        epoch: None,
        cursor_token: None,
        max_entity_tag: None,
    };
    let env_tanpa = store
        .ambil_paket_unduh_req(&req_tanpa)
        .await
        .map_err(|e| format!("HP lama di tenant tanpa kunci harus lolos: {e}"))?;
    let _pkt_tanpa = verifikasi_dan_urai_amplop(&env_tanpa, SumberPaket::Online, None)
        .map_err(|e| e.to_string())?;

    // 2) Pasang kunci aktif 1 + siarkan upsert dalam satu transaksi.
    let (key_1, bertanda_1) = buat_kunci_bertanda(tenant_dengan_kunci, 1, 0xC1)?;
    let (key_2, bertanda_2) = buat_kunci_bertanda(tenant_dengan_kunci, 2, 0xC2)?;
    let mut client = pool
        .get()
        .await
        .map_err(|e| format!("gagal ambil koneksi pool: {e}"))?;
    let tx1 = client
        .transaction()
        .await
        .map_err(|e| format!("gagal buka tx1: {e}"))?;
    tx1.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&tenant_dengan_kunci.to_string()],
    )
    .await
    .map_err(|e| format!("gagal set tenant tx1: {e}"))?;
    let seq_awal =
        simpan_dan_siarkan_kunci_aktif_tx(&tx1, tenant_dengan_kunci, 1, &bertanda_1).await?;
    tx1.commit()
        .await
        .map_err(|e| format!("gagal commit tx1: {e}"))?;

    // 3) Ganti kunci aktif 1 -> 2 dalam SATU transaksi: wajib DELETE lama SEBELUM UPSERT baru.
    let tx2 = client
        .transaction()
        .await
        .map_err(|e| format!("gagal buka tx2: {e}"))?;
    tx2.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&tenant_dengan_kunci.to_string()],
    )
    .await
    .map_err(|e| format!("gagal set tenant tx2: {e}"))?;
    let (seq_delete, seq_upsert) =
        ganti_kunci_aktif_tx(&tx2, tenant_dengan_kunci, key_1, 2, &bertanda_2).await?;
    tx2.commit()
        .await
        .map_err(|e| format!("gagal commit tx2: {e}"))?;
    assert!(seq_awal < seq_delete, "upsert awal harus sebelum delete");
    assert!(
        seq_delete < seq_upsert,
        "delete kunci lama wajib ditulis SEBELUM upsert kunci baru"
    );

    // 4) Verifikasi urutan di sync_change_log: upsert(k1), delete(k1), upsert(k2).
    set_tenant(&client, tenant_dengan_kunci).await?;
    let rows = client
        .query(
            "SELECT change_seq, entity_type, operation, entity_key \
             FROM sync_change_log \
             WHERE tenant_id = $1 \
             ORDER BY change_seq ASC",
            &[&tenant_dengan_kunci],
        )
        .await
        .map_err(|e| format!("gagal baca sync_change_log: {e}"))?;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].get::<_, String>("operation"), "upsert");
    assert_eq!(rows[0].get::<_, String>("entity_key"), key_1.to_string());
    assert_eq!(rows[1].get::<_, String>("operation"), "delete");
    assert_eq!(rows[1].get::<_, String>("entity_key"), key_1.to_string());
    assert_eq!(rows[2].get::<_, String>("operation"), "upsert");
    assert_eq!(rows[2].get::<_, String>("entity_key"), key_2.to_string());

    // 5) HP lama (max_entity_tag None atau < 16) di tenant yang SUDAH punya kunci -> 409 UPDATE_REQUIRED.
    for tag_lama in [None, Some(7), Some(15)] {
        let req_lama = ata_server::downlink::DownlinkRequestValid {
            tenant_id: tenant_dengan_kunci,
            store_id: store_a,
            cursor: 0,
            limit: 10,
            epoch: None,
            cursor_token: None,
            max_entity_tag: tag_lama,
        };
        let err = store
            .ambil_paket_unduh_req(&req_lama)
            .await
            .err()
            .ok_or_else(|| format!("HP lama tag {tag_lama:?} harus ditolak UPDATE_REQUIRED"))?;
        assert!(
            matches!(err, ErrorDownlink::UpdateWajib(_)),
            "diharapkan UpdateWajib untuk tag {tag_lama:?}, dapat {err:?}"
        );
    }

    // 6) HP baru (max_entity_tag = 16) -> TIDAK kena 409 dan menerima 3 perubahan.
    let req_baru = ata_server::downlink::DownlinkRequestValid {
        tenant_id: tenant_dengan_kunci,
        store_id: store_a,
        cursor: 0,
        limit: 10,
        epoch: None,
        cursor_token: None,
        max_entity_tag: Some(TAG_SERVER_ENC_KEY),
    };
    let env_baru = store
        .ambil_paket_unduh_req(&req_baru)
        .await
        .map_err(|e| format!("HP baru harus diterima tanpa 409: {e}"))?;
    let pkt_baru = verifikasi_dan_urai_amplop(&env_baru, SumberPaket::Online, None)
        .map_err(|e| e.to_string())?;
    assert_eq!(pkt_baru.changes.len(), 3);

    Ok(())
}

#[tokio::test]
async fn enroll_dan_trust_anchor_mengembalikan_kunci_sama_tanpa_kunci_privat() -> Result<(), String>
{
    use std::sync::Arc;

    use ata_server::downlink::ke_hex;
    use ata_server::enroll::{DaftarPerangkatRequest, buat_kode_daftar_acak, pesan_bukti_kunci};
    use ata_server::handler::buat_router;
    use ata_server::kunci_file::{
        muat_konfig_kunci_dari_env, simpan_kunci_privat_baru_0600, simpan_seed_ed25519_baru_0600,
    };
    use ata_server::store::StorePg;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use tokio::net::TcpListener;

    // 1) Siapkan berkas kunci 0600 di folder sementara dan muat lewat helper startup.
    let dir = tempfile::tempdir().map_err(|e| format!("gagal buat tempdir: {e}"))?;
    let seed_path = dir.path().join("ed25519.seed");
    let keys_path = dir.path().join("enc_keys.bin");
    let seed_server = [0xD3u8; 32];
    simpan_seed_ed25519_baru_0600(&seed_path, &seed_server)?;
    let (_pub_k, priv_k) =
        KunciPrivatServer::buat_pasangan([0xD4u8; 16]).map_err(|e| e.to_string())?;
    let priv_x_hex = ke_hex(priv_k.ekspor_rahasia().x25519_priv());
    simpan_kunci_privat_baru_0600(&keys_path, &[priv_k])?;

    let konfig = muat_konfig_kunci_dari_env(keys_path.to_str(), seed_path.to_str())?
        .ok_or_else(|| "konfig kunci seharusnya Some".to_owned())?;
    let expected_vk_hex = ke_hex(&konfig.verify_key_ed25519);
    let seed_server_hex = ke_hex(&seed_server);

    // 2) Siapkan tenant, store, user pemilik, dan kode pendaftaran di PG 19.
    let admin = konek_direct("ATA_TEST_ADMIN_URL").await?;
    let url =
        env::var("ATA_TEST_APP_URL").map_err(|e| format!("env ATA_TEST_APP_URL wajib: {e}"))?;
    let mut cfg = Config::new();
    cfg.url = Some(url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool ata_app: {e}"))?;

    let tenant_id = buat_tenant(&admin, "Toko Trust Anchor").await?;
    let store_id = Uuid::now_v7();
    let owner_id = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, 'TA1', 'Asia/Jakarta')",
            &[&tenant_id, &store_id],
        )
        .await
        .map_err(|e| format!("gagal membuat store: {e}"))?;
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Owner TA', true)",
            &[&tenant_id, &owner_id],
        )
        .await
        .map_err(|e| format!("gagal membuat owner: {e}"))?;
    admin
        .execute(
            "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) VALUES ($1, $2, 'owner', NULL)",
            &[&tenant_id, &owner_id],
        )
        .await
        .map_err(|e| format!("gagal memberi peran owner: {e}"))?;

    let (kode_teks, code_hash) = buat_kode_daftar_acak().map_err(|e| e.to_string())?;
    admin
        .execute(
            "INSERT INTO device_enrollment_code \
             (tenant_id, code_hash, store_id, device_code, created_by, expires_at) \
             VALUES ($1, $2, $3, 'HP-TA1', $4, now() + interval '15 minutes')",
            &[&tenant_id, &code_hash.as_slice(), &store_id, &owner_id],
        )
        .await
        .map_err(|e| format!("gagal membuat kode daftar: {e}"))?;

    // 3) Jalankan router Axum dengan trust anchor dari file kunci.
    let store = Arc::new(StorePg::baru(pool).dengan_trust_anchor(konfig.verify_key_ed25519));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("gagal bind port uji: {e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("gagal baca local_addr: {e}"))?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, buat_router(store)).await;
    });

    // 4) Panggil POST /v1/devices/enroll dengan bukti tanda tangan Ed25519 perangkat.
    let hp_seed = [0x55u8; 32];
    let hp_kp = Ed25519KeyPair::from_seed_unchecked(&hp_seed)
        .map_err(|_| "gagal membuat keypair perangkat uji".to_owned())?;
    let mut hp_pub = [0u8; 32];
    hp_pub.copy_from_slice(hp_kp.public_key().as_ref());
    let pesan = pesan_bukti_kunci(tenant_id, &code_hash, &hp_pub);
    let sig = hp_kp.sign(&pesan);

    let http = reqwest::Client::new();
    let resp_enroll = http
        .post(format!("http://{addr}/v1/devices/enroll"))
        .json(&DaftarPerangkatRequest {
            tenant_id: tenant_id.to_string(),
            enrollment_code: kode_teks,
            public_key: ke_hex(&hp_pub),
            proof_signature: ke_hex(sig.as_ref()),
        })
        .send()
        .await
        .map_err(|e| format!("gagal panggil enroll: {e}"))?;
    assert_eq!(resp_enroll.status(), reqwest::StatusCode::CREATED);
    let body_enroll = resp_enroll
        .text()
        .await
        .map_err(|e| format!("gagal baca body enroll: {e}"))?;
    assert!(!body_enroll.contains(&seed_server_hex));
    assert!(!body_enroll.contains(&priv_x_hex));
    let json_enroll: serde_json::Value =
        serde_json::from_str(&body_enroll).map_err(|e| format!("JSON enroll rusak: {e}"))?;
    let device_id = json_enroll["device_id"]
        .as_str()
        .ok_or_else(|| "device_id kosong di balasan enroll".to_owned())?;
    let vk_enroll = json_enroll["verify_key_ed25519_hex"]
        .as_str()
        .ok_or_else(|| "verify_key_ed25519_hex kosong di balasan enroll".to_owned())?;
    assert_eq!(vk_enroll, expected_vk_hex);

    // 5) Panggil GET /v1/devices/trust-anchor -> wajib mengembalikan kunci publik yang SAMA.
    let resp_ta = http
        .get(format!(
            "http://{addr}/v1/devices/trust-anchor?tenant_id={tenant_id}&device_id={device_id}"
        ))
        .send()
        .await
        .map_err(|e| format!("gagal panggil trust-anchor: {e}"))?;
    assert_eq!(resp_ta.status(), reqwest::StatusCode::OK);
    let body_ta = resp_ta
        .text()
        .await
        .map_err(|e| format!("gagal baca body trust-anchor: {e}"))?;
    assert!(!body_ta.contains(&seed_server_hex));
    assert!(!body_ta.contains(&priv_x_hex));
    let json_ta: serde_json::Value =
        serde_json::from_str(&body_ta).map_err(|e| format!("JSON trust-anchor rusak: {e}"))?;
    assert_eq!(json_ta["verify_key_ed25519_hex"].as_str(), Some(vk_enroll));

    srv.abort();
    Ok(())
}

#[tokio::test]
async fn guard_max_entity_tag_16_17_18_dan_uplink_tetap_jalan() -> Result<(), String> {
    use std::sync::Arc;

    use ata_core::perintah::{
        CommandHeader, CommandType, SessionOpenBody, VERSI_FORMAT_V1, buat_perintah, hash_awal,
    };
    use ata_core::sinkron_turun::{SumberPaket, verifikasi_dan_urai_amplop};
    use ata_server::downlink::{
        DownlinkRequestValid, ErrorDownlink, TAG_PRODUCT_UNIT, TAG_SERVER_ENC_KEY,
        TAG_STORE_SETTING, ke_hex,
    };
    use ata_server::handler::buat_router;
    use ata_server::proto_api::KirimPerintahRequest;
    use ata_server::store::StorePg;
    use tokio::net::TcpListener;

    let admin = konek_direct("ATA_TEST_ADMIN_URL").await?;
    let url =
        env::var("ATA_TEST_APP_URL").map_err(|e| format!("env ATA_TEST_APP_URL wajib: {e}"))?;
    let mut cfg = Config::new();
    cfg.url = Some(url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool ata_app: {e}"))?;
    let store = Arc::new(StorePg::baru(pool));

    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let user_id = Uuid::now_v7();
    let product_id = Uuid::now_v7();
    let unit_id = Uuid::now_v7();

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Uji Tag 16-18')",
            &[&tenant_id],
        )
        .await
        .map_err(|e| format!("gagal insert tenant: {e}"))?;
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, 'T18', 'Asia/Jakarta')",
            &[&tenant_id, &store_id],
        )
        .await
        .map_err(|e| format!("gagal insert store: {e}"))?;
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Kasir', true)",
            &[&tenant_id, &user_id],
        )
        .await
        .map_err(|e| format!("gagal insert user: {e}"))?;
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status, last_seq) \
             VALUES ($1, $2, $3, 'KSR-18', $4, 'active', 0)",
            &[&tenant_id, &device_id, &store_id, &vec![0x12u8; 32]],
        )
        .await
        .map_err(|e| format!("gagal insert device: {e}"))?;
    admin
        .execute(
            "INSERT INTO sync_change_log (tenant_id, change_seq, entity_type, operation, entity_key, payload) \
             VALUES ($1, 1, 'product_unit', 'upsert', $2, $3)",
            &[
                &tenant_id,
                &unit_id.to_string(),
                &serde_json::json!({
                    "unit_id": unit_id.to_string(),
                    "product_id": product_id.to_string(),
                    "unit_name": "Dus 6",
                    "conversion_milli": 6000,
                    "is_base": false,
                    "active": true
                }),
            ],
        )
        .await
        .map_err(|e| format!("gagal insert log product_unit: {e}"))?;
    admin
        .execute(
            "INSERT INTO sync_tenant_cursor (tenant_id, last_seq) VALUES ($1, 1) \
             ON CONFLICT (tenant_id) DO UPDATE SET last_seq = EXCLUDED.last_seq",
            &[&tenant_id],
        )
        .await
        .map_err(|e| format!("gagal update cursor 1: {e}"))?;

    // 1) Tenant punya product_unit: tag 16 ditolak 409 UPDATE_REQUIRED, tag 17 & 18 diterima.
    let err_16 = store
        .ambil_paket_unduh_req(&DownlinkRequestValid {
            tenant_id,
            store_id,
            cursor: 0,
            limit: 10,
            epoch: None,
            cursor_token: None,
            max_entity_tag: Some(TAG_SERVER_ENC_KEY),
        })
        .await
        .err()
        .ok_or_else(|| "tag 16 harus ditolak bila tenant punya product_unit".to_owned())?;
    assert!(matches!(err_16, ErrorDownlink::UpdateWajib(_)));

    let env_17 = store
        .ambil_paket_unduh_req(&DownlinkRequestValid {
            tenant_id,
            store_id,
            cursor: 0,
            limit: 10,
            epoch: None,
            cursor_token: None,
            max_entity_tag: Some(TAG_PRODUCT_UNIT),
        })
        .await
        .map_err(|e| format!("tag 17 harus diterima saat baru ada product_unit: {e}"))?;
    let pkt_17 = verifikasi_dan_urai_amplop(&env_17, SumberPaket::Online, None)
        .map_err(|e| e.to_string())?;
    assert_eq!(pkt_17.changes.len(), 1);

    // 2) Tambah store_setting: tag 17 ditolak 409 UPDATE_REQUIRED, tag 18 diterima.
    admin
        .execute(
            "INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload) \
             VALUES ($1, 2, $2, 'store_setting', 'upsert', $3, $4)",
            &[
                &tenant_id,
                &store_id,
                &store_id.to_string(),
                &serde_json::json!({
                    "store_id": store_id.to_string(),
                    "default_max_shrink_bps": 100,
                    "receipt_print_mode": "tanya"
                }),
            ],
        )
        .await
        .map_err(|e| format!("gagal insert log store_setting: {e}"))?;
    admin
        .execute(
            "UPDATE sync_tenant_cursor SET last_seq = 2 WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .map_err(|e| format!("gagal update cursor 2: {e}"))?;

    let err_17 = store
        .ambil_paket_unduh_req(&DownlinkRequestValid {
            tenant_id,
            store_id,
            cursor: 0,
            limit: 10,
            epoch: None,
            cursor_token: None,
            max_entity_tag: Some(TAG_PRODUCT_UNIT),
        })
        .await
        .err()
        .ok_or_else(|| "tag 17 harus ditolak bila tenant punya store_setting".to_owned())?;
    assert!(matches!(err_17, ErrorDownlink::UpdateWajib(_)));

    let env_18 = store
        .ambil_paket_unduh_req(&DownlinkRequestValid {
            tenant_id,
            store_id,
            cursor: 0,
            limit: 10,
            epoch: None,
            cursor_token: None,
            max_entity_tag: Some(TAG_STORE_SETTING),
        })
        .await
        .map_err(|e| format!("tag 18 harus diterima saat ada product_unit & store_setting: {e}"))?;
    let pkt_18 = verifikasi_dan_urai_amplop(&env_18, SumberPaket::Online, None)
        .map_err(|e| e.to_string())?;
    assert_eq!(pkt_18.changes.len(), 2);

    // 3) Uplink POST /v1/commands tetap diterima saat downlink GET mengembalikan 409 UPDATE_REQUIRED.
    let app = buat_router(store);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("gagal bind listener: {e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("gagal baca local_addr: {e}"))?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let http = reqwest::Client::new();
    let resp_dl = http
        .get(format!(
            "http://{addr}/v1/sync/downlink?tenant_id={tenant_id}&store_id={store_id}&cursor=0&limit=10&max_entity_tag=17"
        ))
        .send()
        .await
        .map_err(|e| format!("gagal panggil downlink: {e}"))?;
    assert_eq!(resp_dl.status(), reqwest::StatusCode::CONFLICT);

    let now_row = admin
        .query_one(
            "SELECT (extract(epoch from now()) * 1000)::bigint, to_char(now() AT TIME ZONE 'Asia/Jakarta', 'YYYYMMDD')",
            &[],
        )
        .await
        .map_err(|e| format!("gagal baca waktu DB: {e}"))?;
    let occurred_at_ms: i64 = now_row.get(0);
    let business_date: u32 = now_row
        .get::<_, String>(1)
        .parse()
        .map_err(|e| format!("business_date rusak: {e}"))?;
    let header = CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: tenant_id.as_bytes().to_vec(),
        store_id: store_id.as_bytes().to_vec(),
        device_id: device_id.as_bytes().to_vec(),
        device_seq: 1,
        command_id: Uuid::now_v7().as_bytes().to_vec(),
        command_type: CommandType::SessionOpen as i32,
        occurred_at_ms,
        business_date,
        catalog_version: 1,
        actor_user_id: user_id.as_bytes().to_vec(),
    };
    let body = SessionOpenBody {
        session_id: Uuid::now_v7().as_bytes().to_vec(),
        opening_cash: 100_000,
    };
    let prev = hash_awal(tenant_id.as_bytes(), device_id.as_bytes());
    let tersandi =
        buat_perintah(&header, &body, prev).map_err(|e| format!("gagal bangun perintah: {e:?}"))?;
    let resp_up = http
        .post(format!("http://{addr}/v1/commands"))
        .json(&KirimPerintahRequest {
            header: ke_hex(&tersandi.header),
            body: ke_hex(&tersandi.body),
            prev_hash: ke_hex(&tersandi.prev_hash),
            hash: ke_hex(&tersandi.hash),
        })
        .send()
        .await
        .map_err(|e| format!("gagal POST /v1/commands: {e}"))?;
    assert_eq!(resp_up.status(), reqwest::StatusCode::OK);

    srv.abort();
    Ok(())
}

#[tokio::test]
async fn guard_pilihan_a_kolom_product_5_sampai_11_isolasi_tenant() -> Result<(), String> {
    use std::sync::Arc;

    use ata_core::sinkron_turun::{SumberPaket, verifikasi_dan_urai_amplop};
    use ata_server::downlink::{
        DownlinkRequestValid, ErrorDownlink, TAG_PRODUCT_UNIT, TAG_SERVER_ENC_KEY,
        TAG_STORE_SETTING,
    };
    use ata_server::store::StorePg;

    let admin = konek_direct("ATA_TEST_ADMIN_URL").await?;
    let url =
        env::var("ATA_TEST_APP_URL").map_err(|e| format!("env ATA_TEST_APP_URL wajib: {e}"))?;
    let mut cfg = Config::new();
    cfg.url = Some(url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool ata_app: {e}"))?;
    let store = Arc::new(StorePg::baru(pool));

    let tenant_baru = Uuid::now_v7();
    let store_baru = Uuid::now_v7();
    let prod_baru = Uuid::now_v7();

    let tenant_lama = Uuid::now_v7();
    let store_lama = Uuid::now_v7();
    let prod_lama = Uuid::now_v7();

    for (tid, sid, nama, kode) in [
        (tenant_baru, store_baru, "Tenant Kolom Baru", "TB"),
        (tenant_lama, store_lama, "Tenant Kolom Lama", "TL"),
    ] {
        admin
            .execute(
                "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
                &[&tid, &nama],
            )
            .await
            .map_err(|e| format!("gagal insert tenant: {e}"))?;
        admin
            .execute(
                "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
                &[&tid, &sid, &kode],
            )
            .await
            .map_err(|e| format!("gagal insert store: {e}"))?;
        admin
            .execute(
                "INSERT INTO sync_tenant_cursor (tenant_id, last_seq) VALUES ($1, 1) \
                 ON CONFLICT (tenant_id) DO UPDATE SET last_seq = EXCLUDED.last_seq",
                &[&tid],
            )
            .await
            .map_err(|e| format!("gagal insert cursor: {e}"))?;
    }

    // Tenant baru punya payload product yang memuat kolom baru (ownership_kind).
    admin
        .execute(
            "INSERT INTO sync_change_log (tenant_id, change_seq, entity_type, operation, entity_key, payload) \
             VALUES ($1, 1, 'product', 'upsert', $2, $3)",
            &[
                &tenant_baru,
                &prod_baru.to_string(),
                &serde_json::json!({
                    "product_id": prod_baru.to_string(),
                    "sku": "SKU-BARU",
                    "name": "Barang Titipan",
                    "active": true,
                    "ownership_kind": "titipan"
                }),
            ],
        )
        .await
        .map_err(|e| format!("gagal insert log tenant baru: {e}"))?;

    // Tenant lama hanya punya payload product lama (tag 1-4 saja).
    admin
        .execute(
            "INSERT INTO sync_change_log (tenant_id, change_seq, entity_type, operation, entity_key, payload) \
             VALUES ($1, 1, 'product', 'upsert', $2, $3)",
            &[
                &tenant_lama,
                &prod_lama.to_string(),
                &serde_json::json!({
                    "product_id": prod_lama.to_string(),
                    "sku": "SKU-LAMA",
                    "name": "Barang Lama",
                    "active": true
                }),
            ],
        )
        .await
        .map_err(|e| format!("gagal insert log tenant lama: {e}"))?;

    // 1) Tenant baru: max_entity_tag None, 16, dan 17 wajib ditolak 409 UPDATE_REQUIRED.
    for tag_lama in [None, Some(TAG_SERVER_ENC_KEY), Some(TAG_PRODUCT_UNIT)] {
        let err = store
            .ambil_paket_unduh_req(&DownlinkRequestValid {
                tenant_id: tenant_baru,
                store_id: store_baru,
                cursor: 0,
                limit: 10,
                epoch: None,
                cursor_token: None,
                max_entity_tag: tag_lama,
            })
            .await
            .err()
            .ok_or_else(|| {
                format!("tenant baru harus menolak tag {tag_lama:?} dengan UPDATE_REQUIRED")
            })?;
        assert!(matches!(err, ErrorDownlink::UpdateWajib(_)));
    }

    // 2) Tenant baru: max_entity_tag 18 diterima.
    let env_18 = store
        .ambil_paket_unduh_req(&DownlinkRequestValid {
            tenant_id: tenant_baru,
            store_id: store_baru,
            cursor: 0,
            limit: 10,
            epoch: None,
            cursor_token: None,
            max_entity_tag: Some(TAG_STORE_SETTING),
        })
        .await
        .map_err(|e| format!("tag 18 wajib diterima: {e}"))?;
    let pkt_18 = verifikasi_dan_urai_amplop(&env_18, SumberPaket::Online, None)
        .map_err(|e| e.to_string())?;
    assert_eq!(pkt_18.changes.len(), 1);

    // 3) Tenant lama (tanpa kolom 5-11): tetap melayani HP lama walau tenant baru memakainya.
    for tag_lama in [None, Some(TAG_SERVER_ENC_KEY), Some(TAG_PRODUCT_UNIT)] {
        let env_lama = store
            .ambil_paket_unduh_req(&DownlinkRequestValid {
                tenant_id: tenant_lama,
                store_id: store_lama,
                cursor: 0,
                limit: 10,
                epoch: None,
                cursor_token: None,
                max_entity_tag: tag_lama,
            })
            .await
            .map_err(|e| format!("tenant lama harus tetap melayani tag {tag_lama:?}: {e}"))?;
        let pkt_lama = verifikasi_dan_urai_amplop(&env_lama, SumberPaket::Online, None)
            .map_err(|e| e.to_string())?;
        assert_eq!(pkt_lama.changes.len(), 1);
    }

    Ok(())
}

#[tokio::test]
async fn pr4a_product_create_allow_fraction_dan_penjualan_v2() -> Result<(), String> {
    use std::sync::Arc;

    use ata_core::perintah::{
        CommandHeader, CommandType, PaymentMethod, ProductCreateBody, ProductUnitDraft,
        SaleCompleteBody, SaleLine, SalePayment, SessionOpenBody, VERSI_FORMAT_V1, VERSI_FORMAT_V2,
        buat_perintah, hash_awal,
    };
    use ata_core::sinkron_turun::{SumberPaket, verifikasi_dan_urai_amplop};
    use ata_server::downlink::{
        DownlinkRequestValid, ErrorDownlink, TAG_ALLOW_FRACTION_MIN, TAG_STORE_SETTING, ke_hex,
    };
    use ata_server::handler::buat_router;
    use ata_server::proto_api::KirimPerintahRequest;
    use ata_server::store::StorePg;
    use tokio::net::TcpListener;

    let admin = konek_direct("ATA_TEST_ADMIN_URL").await?;
    let url =
        env::var("ATA_TEST_APP_URL").map_err(|e| format!("env ATA_TEST_APP_URL wajib: {e}"))?;
    let mut cfg = Config::new();
    cfg.url = Some(url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool ata_app: {e}"))?;
    let store = Arc::new(StorePg::baru(pool));

    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let user_id = Uuid::now_v7();
    let session_id = Uuid::now_v7();
    let prod_lama = Uuid::now_v7();
    let prod_gula = Uuid::now_v7();
    let unit_kg = Uuid::now_v7();
    let prod_bentrok = Uuid::now_v7();
    let prod_terlarang = Uuid::now_v7();

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, 'Uji PR-4a')",
            &[&tenant_id],
        )
        .await
        .map_err(|e| format!("insert tenant: {e}"))?;
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, 'T4A', 'Asia/Jakarta')",
            &[&tenant_id, &store_id],
        )
        .await
        .map_err(|e| format!("insert store: {e}"))?;
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Kasir', true)",
            &[&tenant_id, &user_id],
        )
        .await
        .map_err(|e| format!("insert user: {e}"))?;
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status, last_seq) \
             VALUES ($1, $2, $3, 'KSR-4A', $4, 'active', 0)",
            &[&tenant_id, &device_id, &store_id, &vec![0x44u8; 32]],
        )
        .await
        .map_err(|e| format!("insert device: {e}"))?;
    admin
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name) VALUES ($1, $2, 'SKU-SAMA', 'Barang Asli')",
            &[&tenant_id, &prod_lama],
        )
        .await
        .map_err(|e| format!("insert prod_lama: {e}"))?;

    let now_row = admin
        .query_one(
            "SELECT (extract(epoch from now()) * 1000)::bigint, to_char(now() AT TIME ZONE 'Asia/Jakarta', 'YYYYMMDD')",
            &[],
        )
        .await
        .map_err(|e| format!("baca waktu DB: {e}"))?;
    let occurred_at_ms: i64 = now_row.get(0);
    let business_date: u32 = now_row
        .get::<_, String>(1)
        .parse()
        .map_err(|e| format!("business_date rusak: {e}"))?;

    let app = buat_router(store.clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("bind listener: {e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("local_addr: {e}"))?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let http = reqwest::Client::new();
    let kirim = |p: ata_core::perintah::PerintahTersandi| {
        let http = http.clone();
        async move {
            http.post(format!("http://{addr}/v1/commands"))
                .json(&KirimPerintahRequest {
                    header: ke_hex(&p.header),
                    body: ke_hex(&p.body),
                    prev_hash: ke_hex(&p.prev_hash),
                    hash: ke_hex(&p.hash),
                })
                .send()
                .await
                .map_err(|e| format!("POST /v1/commands: {e}"))
        }
    };
    let hdr = |seq: u64, ver: u32, jenis: CommandType| CommandHeader {
        format_version: ver,
        tenant_id: tenant_id.as_bytes().to_vec(),
        store_id: store_id.as_bytes().to_vec(),
        device_id: device_id.as_bytes().to_vec(),
        device_seq: seq,
        command_id: Uuid::now_v7().as_bytes().to_vec(),
        command_type: jenis as i32,
        occurred_at_ms,
        business_date,
        catalog_version: 1,
        actor_user_id: user_id.as_bytes().to_vec(),
    };

    // seq 1: SESSION_OPEN
    let p1 = buat_perintah(
        &hdr(1, VERSI_FORMAT_V1, CommandType::SessionOpen),
        &SessionOpenBody {
            session_id: session_id.as_bytes().to_vec(),
            opening_cash: 100_000,
        },
        hash_awal(tenant_id.as_bytes(), device_id.as_bytes()),
    )
    .map_err(|e| format!("p1: {e:?}"))?;
    assert_eq!(kirim(p1.clone()).await?.status(), reqwest::StatusCode::OK);

    // seq 2: PRODUCT_CREATE gula dengan allow_fraction = true (kirim 2x -> idempoten).
    let p2 = buat_perintah(
        &hdr(2, VERSI_FORMAT_V1, CommandType::ProductCreate),
        &ProductCreateBody {
            product_id: prod_gula.as_bytes().to_vec(),
            sku: "GULA-CURAH".to_owned(),
            name: "Gula Curah".to_owned(),
            active: true,
            ownership_kind: String::new(), // bawaan: tidak ditulis ke log
            primary_location: String::new(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: None,
            max_shrink_bps: None,
            min_stock_milli: 0,
            barcodes: Vec::new(),
            units: vec![ProductUnitDraft {
                unit_id: unit_kg.as_bytes().to_vec(),
                unit_name: "Kg".to_owned(),
                conversion_milli: 1_000,
                barcode: None,
                sell_price_rp: Some(18_000),
                is_base: true,
                active: true,
                allow_fraction: true,
            }],
        },
        p1.hash,
    )
    .map_err(|e| format!("p2: {e:?}"))?;
    assert_eq!(kirim(p2.clone()).await?.status(), reqwest::StatusCode::OK);
    // Kirim ulang persis perintah yang sama -> tetap OK, tidak membuat barang ganda.
    assert_eq!(kirim(p2.clone()).await?.status(), reqwest::StatusCode::OK);

    let jml_gula: i64 = admin
        .query_one(
            "SELECT count(*) FROM product WHERE tenant_id = $1 AND product_id = $2",
            &[&tenant_id, &prod_gula],
        )
        .await
        .map_err(|e| format!("cek gula: {e}"))?
        .get(0);
    assert_eq!(jml_gula, 1);

    // Guard allow_fraction: tag 18 ditolak 409 UPDATE_REQUIRED, tag 19 diterima.
    let err_18 = store
        .ambil_paket_unduh_req(&DownlinkRequestValid {
            tenant_id,
            store_id,
            cursor: 0,
            limit: 10,
            epoch: None,
            cursor_token: None,
            max_entity_tag: Some(TAG_STORE_SETTING),
        })
        .await
        .err()
        .ok_or_else(|| "tag 18 wajib ditolak bila ada product_unit allow_fraction".to_owned())?;
    assert!(matches!(err_18, ErrorDownlink::UpdateWajib(_)));
    let env_19 = store
        .ambil_paket_unduh_req(&DownlinkRequestValid {
            tenant_id,
            store_id,
            cursor: 0,
            limit: 10,
            epoch: None,
            cursor_token: None,
            max_entity_tag: Some(TAG_ALLOW_FRACTION_MIN),
        })
        .await
        .map_err(|e| format!("tag 19 wajib diterima: {e}"))?;
    let pkt_19 = verifikasi_dan_urai_amplop(&env_19, SumberPaket::Online, None)
        .map_err(|e| e.to_string())?;
    assert_eq!(pkt_19.changes.len(), 2);

    // seq 3: PRODUCT_CREATE dengan SKU bentrok ('SKU-SAMA').
    let p3 = buat_perintah(
        &hdr(3, VERSI_FORMAT_V1, CommandType::ProductCreate),
        &ProductCreateBody {
            product_id: prod_bentrok.as_bytes().to_vec(),
            sku: "SKU-SAMA".to_owned(),
            name: "Barang Offline Bentrok".to_owned(),
            active: true,
            ownership_kind: String::new(),
            primary_location: String::new(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: None,
            max_shrink_bps: None,
            min_stock_milli: 0,
            barcodes: Vec::new(),
            units: vec![ProductUnitDraft {
                unit_id: Uuid::now_v7().as_bytes().to_vec(),
                unit_name: "Pcs".to_owned(),
                conversion_milli: 1_000,
                barcode: None,
                sell_price_rp: Some(3_000),
                is_base: true,
                active: true,
                allow_fraction: false,
            }],
        },
        p2.hash,
    )
    .map_err(|e| format!("p3: {e:?}"))?;
    assert_eq!(kirim(p3.clone()).await?.status(), reqwest::StatusCode::OK);

    let jml_flag_sku: i64 = admin
        .query_one(
            "SELECT count(*) FROM product_review_flag \
             WHERE tenant_id = $1 AND product_id = $2 AND reason = 'SKU_CONFLICT' AND original_sku = 'SKU-SAMA'",
            &[&tenant_id, &prod_bentrok],
        )
        .await
        .map_err(|e| format!("cek product_review_flag: {e}"))?
        .get(0);
    assert_eq!(
        jml_flag_sku, 1,
        "bentrok SKU wajib membuat tanda periksa pemilik"
    );

    // seq 4: SALE_COMPLETE (format v2) menjual gula per nominal (278g @ Rp 18.000/kg, total Rp 5.000)
    //        DAN menjual prod_bentrok sekaligus -> penjualan TIDAK hilang dan TANPA tanda periksa palsu!
    let sale_id = Uuid::now_v7();
    let p4 = buat_perintah(
        &hdr(4, VERSI_FORMAT_V2, CommandType::SaleComplete),
        &SaleCompleteBody {
            sale_id: sale_id.as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: "STRUK-V2-001".to_owned(),
            lines: vec![
                SaleLine {
                    line_no: 1,
                    product_id: prod_gula.as_bytes().to_vec(),
                    name: "Gula Curah".to_owned(),
                    qty_milli: 278,
                    unit_price: 18_000,
                    discount: 0,
                    tax: 0,
                    locked_subtotal_rp: Some(5_000),
                    unit_id: None,
                    unit_name: None,
                    conversion_milli: None,
                },
                SaleLine {
                    line_no: 2,
                    product_id: prod_bentrok.as_bytes().to_vec(),
                    name: "Barang Offline Bentrok".to_owned(),
                    qty_milli: 1_000,
                    unit_price: 3_000,
                    discount: 0,
                    tax: 0,
                    locked_subtotal_rp: None,
                    unit_id: None,
                    unit_name: None,
                    conversion_milli: None,
                },
            ],
            payments: vec![SalePayment {
                payment_id: Uuid::now_v7().as_bytes().to_vec(),
                method: PaymentMethod::Cash as i32,
                amount: 8_000,
                provider: String::new(),
                provider_ref: String::new(),
            }],
            total: 8_000,
            paid: 8_000,
            change_due: 0,
            cart_discount: 0,
        },
        p3.hash,
    )
    .map_err(|e| format!("p4: {e:?}"))?;
    assert_eq!(kirim(p4.clone()).await?.status(), reqwest::StatusCode::OK);

    let jml_flag: i64 = admin
        .query_one(
            "SELECT count(*) FROM sale_amount_review_flag WHERE tenant_id = $1 AND sale_id = $2",
            &[&tenant_id, &sale_id],
        )
        .await
        .map_err(|e| format!("cek flag: {e}"))?
        .get(0);
    assert_eq!(
        jml_flag, 0,
        "penjualan v2 per nominal tidak boleh memicu tanda periksa palsu"
    );

    // seq 5: PRODUCT_CREATE dengan barcode bentrok -> barang tetap dibuat, barcode dilewati,
    //        dan tanda periksa BARCODE_CONFLICT tercatat untuk pemilik.
    let prod_bc_bentrok = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO product_barcode (tenant_id, code, product_id) VALUES ($1, 'BC-ASLI-4A', $2)",
            &[&tenant_id, &prod_lama],
        )
        .await
        .map_err(|e| format!("insert product_barcode asli: {e}"))?;
    let p5_bc = buat_perintah(
        &hdr(5, VERSI_FORMAT_V1, CommandType::ProductCreate),
        &ProductCreateBody {
            product_id: prod_bc_bentrok.as_bytes().to_vec(),
            sku: "SKU-BC-BARU".to_owned(),
            name: "Barang Barcode Bentrok".to_owned(),
            active: true,
            ownership_kind: String::new(),
            primary_location: String::new(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: None,
            max_shrink_bps: None,
            min_stock_milli: 0,
            barcodes: vec!["BC-ASLI-4A".to_owned()],
            units: vec![ProductUnitDraft {
                unit_id: Uuid::now_v7().as_bytes().to_vec(),
                unit_name: "Pcs".to_owned(),
                conversion_milli: 1_000,
                barcode: None,
                sell_price_rp: Some(4_000),
                is_base: true,
                active: true,
                allow_fraction: false,
            }],
        },
        p4.hash,
    )
    .map_err(|e| format!("p5_bc: {e:?}"))?;
    assert_eq!(
        kirim(p5_bc.clone()).await?.status(),
        reqwest::StatusCode::OK
    );

    let jml_flag_bc: i64 = admin
        .query_one(
            "SELECT count(*) FROM product_review_flag \
             WHERE tenant_id = $1 AND product_id = $2 AND reason = 'BARCODE_CONFLICT' AND conflict_barcode = 'BC-ASLI-4A'",
            &[&tenant_id, &prod_bc_bentrok],
        )
        .await
        .map_err(|e| format!("cek product_review_flag BARCODE_CONFLICT: {e}"))?
        .get(0);
    assert_eq!(
        jml_flag_bc, 1,
        "bentrok barcode wajib membuat tanda periksa BARCODE_CONFLICT"
    );

    let pemilik_bc: Uuid = admin
        .query_one(
            "SELECT product_id FROM product_barcode WHERE tenant_id = $1 AND code = 'BC-ASLI-4A'",
            &[&tenant_id],
        )
        .await
        .map_err(|e| format!("cek pemilik barcode asli: {e}"))?
        .get(0);
    assert_eq!(pemilik_bc, prod_lama, "barcode asli tidak boleh direbut");

    // seq 6: UNIT_NOT_FOUND -> penjualan tetap disimpan, diberi tanda periksa UNIT_NOT_FOUND.
    let kirim_cek_flag_satuan = |seq: u64,
                                 prev: [u8; 32],
                                 sale_id: Uuid,
                                 product_id: Uuid,
                                 unit_id: Uuid,
                                 unit_name: &str,
                                 conv: i64,
                                 struk: &str| {
        buat_perintah(
            &hdr(seq, VERSI_FORMAT_V2, CommandType::SaleComplete),
            &SaleCompleteBody {
                sale_id: sale_id.as_bytes().to_vec(),
                session_id: session_id.as_bytes().to_vec(),
                receipt_no: struk.to_owned(),
                lines: vec![SaleLine {
                    line_no: 1,
                    product_id: product_id.as_bytes().to_vec(),
                    name: "Uji Satuan PG".to_owned(),
                    qty_milli: 1_000,
                    unit_price: 18_000,
                    discount: 0,
                    tax: 0,
                    locked_subtotal_rp: None,
                    unit_id: Some(unit_id.as_bytes().to_vec()),
                    unit_name: Some(unit_name.to_owned()),
                    conversion_milli: Some(conv),
                }],
                payments: vec![SalePayment {
                    payment_id: Uuid::now_v7().as_bytes().to_vec(),
                    method: PaymentMethod::Cash as i32,
                    amount: 18_000,
                    provider: String::new(),
                    provider_ref: String::new(),
                }],
                total: 18_000,
                paid: 18_000,
                change_due: 0,
                cart_discount: 0,
            },
            prev,
        )
        .map_err(|e| format!("buat perintah seq {seq}: {e:?}"))
    };

    let kasus_satuan = [
        (
            6u64,
            prod_gula,
            Uuid::now_v7(),
            "Unit Hilang",
            1_000i64,
            "STRUK-UNIT-6",
            "UNIT_NOT_FOUND",
        ),
        (
            7u64,
            prod_bentrok,
            unit_kg,
            "Kg Milik Gula",
            1_000i64,
            "STRUK-UNIT-7",
            "UNIT_PRODUCT_MISMATCH",
        ),
        (
            8u64,
            prod_gula,
            unit_kg,
            "Kg Isi Beda",
            25_000i64,
            "STRUK-UNIT-8",
            "UNIT_CONVERSION_MISMATCH",
        ),
    ];
    let mut prev_hash = p5_bc.hash;
    for (seq, pid, uid, uname, conv, struk, expected_reason) in kasus_satuan {
        let sid = Uuid::now_v7();
        let cmd = kirim_cek_flag_satuan(seq, prev_hash, sid, pid, uid, uname, conv, struk)?;
        let resp = kirim(cmd.clone()).await?;
        assert_eq!(
            resp.status(),
            reqwest::StatusCode::OK,
            "penjualan {expected_reason} wajib tetap disimpan (200 OK)"
        );
        let reason: String = admin
            .query_one(
                "SELECT reason FROM sale_amount_review_flag WHERE tenant_id = $1 AND sale_id = $2",
                &[&tenant_id, &sid],
            )
            .await
            .map_err(|e| format!("cek flag {expected_reason}: {e}"))?
            .get(0);
        assert_eq!(reason, expected_reason);
        prev_hash = cmd.hash;
    }

    // seq 9: PRODUCT_CREATE memuat harga_setor -> ditolak validasi ata-core sebelum kirim.
    let bad = buat_perintah(
        &hdr(9, VERSI_FORMAT_V1, CommandType::ProductCreate),
        &ProductCreateBody {
            product_id: prod_terlarang.as_bytes().to_vec(),
            sku: "BAD-COST".to_owned(),
            name: "Barang harga_setor 5000".to_owned(),
            active: true,
            ownership_kind: String::new(),
            primary_location: String::new(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: None,
            max_shrink_bps: None,
            min_stock_milli: 0,
            barcodes: Vec::new(),
            units: Vec::new(),
        },
        prev_hash,
    );
    assert!(
        bad.is_err(),
        "PRODUCT_CREATE memuat harga_setor wajib ditolak"
    );

    srv.abort();
    Ok(())
}
