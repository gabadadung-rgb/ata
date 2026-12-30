//! Tes integrasi PostgreSQL 19 untuk CLI operator `ata-kunci` (`PR-3b`).
//!
//! Menguji dengan peran aplikasi non-admin (`ata_app`):
//! - `pasang` menolak bila DB kosong dan `--expected-verify-key` tidak diisi.
//! - `pasang` menolak bila `--expected-verify-key` tidak cocok dengan seed.
//! - `pasang` tanpa `--ya` hanya pratinjau (DB tidak berubah); dengan `--ya` berhasil.
//! - `rotasi` menolak seed yang salah.
//! - Dua proses/task `rotasi` berjalan bersamaan: kunci file eksklusif mencegah saling timpa,
//!   tepat 1 berhasil dan 1 ditolak, seluruh kunci lama/pensiun & baru tetap utuh di berkas.
//! - Simulasi DB gagal setelah file ditulis (via trigger PG sementara): kunci lama tetap aktif
//!   di DB, seluruh kunci tetap utuh di berkas & `.bak.*`, lalu `--use-existing-key-id` berhasil
//!   setelah gangguan DB hilang.
//! - `cek` memverifikasi ulang seluruh baris `active`/`retired` dan mencocokkannya dengan berkas.

use std::env;
use std::fs;
use std::sync::Arc;

use ata_core::enkripsi_offline::{
    KonteksAad, dekripsi_nominal_rupiah, enkripsi_nominal_rupiah_terverifikasi,
};
use ata_server::kunci_enkripsi::tandatangani_kunci_publik_ed25519;
use ata_server::kunci_file::{muat_kunci_privat_dari_file, muat_seed_ed25519_dari_file};
use ata_server::operator_kunci::{
    ParamPasang, ParamRotasi, buat_kunci_pertama_ke_file, buat_seed_ke_file,
    cek_kunci_lokal_dan_db, pasang_kunci_ke_db, rotasi_kunci_di_file_dan_db,
};
use deadpool_postgres::{Config, Pool, Runtime};
use tempfile::tempdir;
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

fn buat_pool_app() -> Result<Pool, String> {
    let url =
        env::var("ATA_TEST_APP_URL").map_err(|e| format!("env ATA_TEST_APP_URL wajib: {e}"))?;
    let mut cfg = Config::new();
    cfg.url = Some(url);
    cfg.create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool ata_app: {e}"))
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

#[tokio::test]
async fn pasang_wajib_expected_verify_key_dan_rotasi_seed_salah_ditolak() {
    let admin = konek_direct("ATA_TEST_ADMIN_URL").await.unwrap();
    let pool = buat_pool_app().unwrap();
    let tenant_id = buat_tenant(&admin, "Toko Uji PR3b Pasang").await.unwrap();

    let dir = tempdir().unwrap();
    let seed_path = dir.path().join("ed25519.seed");
    let seed_salah_path = dir.path().join("ed25519_salah.seed");
    let keys_path = dir.path().join("enc_keys.bin");

    let hasil_seed = buat_seed_ke_file(&seed_path).unwrap();
    let hasil_seed_salah = buat_seed_ke_file(&seed_salah_path).unwrap();
    let hasil_kunci = buat_kunci_pertama_ke_file(&keys_path).unwrap();

    // 1. DB kosong tanpa --expected-verify-key WAJIB ditolak.
    let err_kosong = pasang_kunci_ke_db(
        &pool,
        &ParamPasang {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_path.clone(),
            key_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: None,
            ya: true,
        },
    )
    .await
    .unwrap_err();
    assert!(
        err_kosong.contains("--expected-verify-key"),
        "pesan error: {err_kosong}"
    );

    // 2. --expected-verify-key tidak cocok WAJIB ditolak.
    let err_tidak_cocok = pasang_kunci_ke_db(
        &pool,
        &ParamPasang {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_path.clone(),
            key_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: Some(hasil_seed_salah.verify_key_ed25519_hex.clone()),
            ya: true,
        },
    )
    .await
    .unwrap_err();
    assert!(
        err_tidak_cocok.contains("TIDAK cocok"),
        "pesan error: {err_tidak_cocok}"
    );

    // 3. Tanpa --ya hanya pratinjau; tidak ada baris DB yang ditulis.
    let preview = pasang_kunci_ke_db(
        &pool,
        &ParamPasang {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_path.clone(),
            key_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: Some(hasil_seed.verify_key_ed25519_hex.clone()),
            ya: false,
        },
    )
    .await
    .unwrap();
    assert!(!preview.diterapkan);
    assert!(preview.seq_upsert.is_none());

    // 4. Dengan --ya berhasil memasang dan menyiarkan kunci aktif pertama.
    let pasang = pasang_kunci_ke_db(
        &pool,
        &ParamPasang {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_path.clone(),
            key_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: Some(hasil_seed.verify_key_ed25519_hex.clone()),
            ya: true,
        },
    )
    .await
    .unwrap();
    assert!(pasang.diterapkan);
    assert!(pasang.seq_upsert.is_some());

    // 5. Rotasi memakai seed salah WAJIB ditolak (berkas kunci tetap 1 kunci).
    let err_rotasi_seed = rotasi_kunci_di_file_dan_db(
        &pool,
        &ParamRotasi {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_salah_path,
            kunci_lama_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: None,
            use_existing_key_id: None,
            ya: true,
        },
    )
    .await
    .unwrap_err();
    assert!(
        err_rotasi_seed.contains("tidak cocok"),
        "pesan error: {err_rotasi_seed}"
    );
    assert_eq!(muat_kunci_privat_dari_file(&keys_path).unwrap().len(), 1);

    // 6. Cek lokal + DB lulus.
    let cek = cek_kunci_lokal_dan_db(&keys_path, &seed_path, Some(&pool), Some(tenant_id))
        .await
        .unwrap();
    assert_eq!(cek.jumlah_baris_db_diverifikasi, Some(1));
}

#[tokio::test]
async fn dua_rotasi_bersamaan_hanya_satu_menang_dan_semua_kunci_utuh() {
    let admin = konek_direct("ATA_TEST_ADMIN_URL").await.unwrap();
    let pool = buat_pool_app().unwrap();
    let tenant_id = buat_tenant(&admin, "Toko Uji PR3b Konkuren").await.unwrap();

    let dir = tempdir().unwrap();
    let seed_path = dir.path().join("ed25519.seed");
    let keys_path = dir.path().join("enc_keys.bin");

    let hasil_seed = buat_seed_ke_file(&seed_path).unwrap();
    let hasil_kunci = buat_kunci_pertama_ke_file(&keys_path).unwrap();

    pasang_kunci_ke_db(
        &pool,
        &ParamPasang {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_path.clone(),
            key_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: Some(hasil_seed.verify_key_ed25519_hex),
            ya: true,
        },
    )
    .await
    .unwrap();

    let p1 = Arc::new(pool.clone());
    let p2 = Arc::new(pool.clone());
    let kp1 = keys_path.clone();
    let kp2 = keys_path.clone();
    let sp1 = seed_path.clone();
    let sp2 = seed_path.clone();
    let lama_id = hasil_kunci.enc_key_id;

    let (r1, r2) = tokio::join!(
        tokio::spawn(async move {
            rotasi_kunci_di_file_dan_db(
                &p1,
                &ParamRotasi {
                    tenant_id,
                    alg_suite: 1,
                    keys_file: kp1,
                    seed_file: sp1,
                    kunci_lama_id: lama_id,
                    expected_verify_key_hex: None,
                    use_existing_key_id: None,
                    ya: true,
                },
            )
            .await
        }),
        tokio::spawn(async move {
            rotasi_kunci_di_file_dan_db(
                &p2,
                &ParamRotasi {
                    tenant_id,
                    alg_suite: 1,
                    keys_file: kp2,
                    seed_file: sp2,
                    kunci_lama_id: lama_id,
                    expected_verify_key_hex: None,
                    use_existing_key_id: None,
                    ya: true,
                },
            )
            .await
        }),
    );

    let h1 = r1.unwrap();
    let h2 = r2.unwrap();
    let sukses = usize::from(h1.is_ok()) + usize::from(h2.is_ok());
    let gagal = usize::from(h1.is_err()) + usize::from(h2.is_err());
    assert_eq!(sukses, 1, "r1={h1:?}, r2={h2:?}");
    assert_eq!(gagal, 1, "r1={h1:?}, r2={h2:?}");

    let menang = h1.or(h2).unwrap();
    assert!(menang.seq_delete.unwrap() < menang.seq_upsert.unwrap());

    // Berkas kunci harus tetap memuat kunci lama (pensiun) DAN kunci baru.
    let daftar = muat_kunci_privat_dari_file(&keys_path).unwrap();
    assert_eq!(daftar.len(), 2);
    assert!(
        daftar
            .iter()
            .any(|k| k.kunci_publik().enc_key_id == *lama_id.as_bytes())
    );
    assert!(
        daftar
            .iter()
            .any(|k| k.kunci_publik().enc_key_id == *menang.kunci_baru_id.as_bytes())
    );

    let cek = cek_kunci_lokal_dan_db(&keys_path, &seed_path, Some(&pool), Some(tenant_id))
        .await
        .unwrap();
    assert_eq!(cek.jumlah_baris_db_diverifikasi, Some(2));
}

#[tokio::test]
async fn db_gagal_setelah_file_ditulis_kunci_lama_tetap_utuh_dan_bisa_pulih() {
    let admin = konek_direct("ATA_TEST_ADMIN_URL").await.unwrap();
    let pool = buat_pool_app().unwrap();
    let tenant_id = buat_tenant(&admin, "Toko Uji PR3b Gagal DB").await.unwrap();

    let dir = tempdir().unwrap();
    let seed_path = dir.path().join("ed25519.seed");
    let keys_path = dir.path().join("enc_keys.bin");

    let hasil_seed = buat_seed_ke_file(&seed_path).unwrap();
    let hasil_kunci = buat_kunci_pertama_ke_file(&keys_path).unwrap();

    pasang_kunci_ke_db(
        &pool,
        &ParamPasang {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_path.clone(),
            key_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: Some(hasil_seed.verify_key_ed25519_hex),
            ya: true,
        },
    )
    .await
    .unwrap();

    // Pasang trigger gagal sementara hanya untuk tenant uji ini.
    let fn_name = format!("fn_gagal_uji_{}", tenant_id.simple());
    let trg_name = format!("trg_gagal_uji_{}", tenant_id.simple());
    let sql_fn = format!(
        "CREATE OR REPLACE FUNCTION {fn_name}() RETURNS trigger AS $$ \
         BEGIN \
           IF NEW.tenant_id = '{tenant_id}'::uuid THEN \
             RAISE EXCEPTION 'simulasi gagal DB setelah file ditulis'; \
           END IF; \
           RETURN NEW; \
         END; $$ LANGUAGE plpgsql"
    );
    let sql_trg = format!(
        "CREATE TRIGGER {trg_name} BEFORE INSERT ON server_encryption_key \
         FOR EACH ROW EXECUTE FUNCTION {fn_name}()"
    );
    admin.batch_execute(&sql_fn).await.unwrap();
    admin.batch_execute(&sql_trg).await.unwrap();

    let err_db = rotasi_kunci_di_file_dan_db(
        &pool,
        &ParamRotasi {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_path.clone(),
            kunci_lama_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: None,
            use_existing_key_id: None,
            ya: true,
        },
    )
    .await
    .unwrap_err();

    // Hapus trigger sementara segera setelah uji gagal agar tidak mengganggu tes lain.
    admin
        .batch_execute(&format!(
            "DROP TRIGGER IF EXISTS {trg_name} ON server_encryption_key; DROP FUNCTION IF EXISTS {fn_name}();"
        ))
        .await
        .unwrap();

    assert!(
        err_db.contains("--use-existing-key-id"),
        "pesan error harus menyebut --use-existing-key-id: {err_db}"
    );

    // Di DB, kunci lama masih 'active'.
    let status_lama: String = admin
        .query_one(
            "SELECT status FROM server_encryption_key WHERE tenant_id = $1 AND enc_key_id = $2",
            &[&tenant_id, &hasil_kunci.enc_key_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(status_lama, "active");

    // Di berkas, kunci lama tetap utuh DAN kunci baru sudah tersimpan + ada backup .bak.*.
    let daftar = muat_kunci_privat_dari_file(&keys_path).unwrap();
    assert_eq!(daftar.len(), 2);
    let kunci_baru_id = daftar
        .iter()
        .map(|k| Uuid::from_bytes(k.kunci_publik().enc_key_id))
        .find(|id| *id != hasil_kunci.enc_key_id)
        .unwrap();
    let ada_bak = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().contains(".bak."));
    assert!(ada_bak, "berkas cadangan .bak.* wajib ada");

    // Pulihkan dengan --use-existing-key-id (tanpa membuat kunci ketiga).
    let pulih = rotasi_kunci_di_file_dan_db(
        &pool,
        &ParamRotasi {
            tenant_id,
            alg_suite: 1,
            keys_file: keys_path.clone(),
            seed_file: seed_path.clone(),
            kunci_lama_id: hasil_kunci.enc_key_id,
            expected_verify_key_hex: None,
            use_existing_key_id: Some(kunci_baru_id),
            ya: true,
        },
    )
    .await
    .unwrap();
    assert!(pulih.diterapkan);
    assert_eq!(pulih.kunci_baru_id, kunci_baru_id);
    assert_eq!(muat_kunci_privat_dari_file(&keys_path).unwrap().len(), 2);

    // Latihan dekripsi amplop yang dibuat memakai kunci pensiun (kunci lama).
    let daftar_final = muat_kunci_privat_dari_file(&keys_path).unwrap();
    let kunci_pensiun = daftar_final
        .iter()
        .find(|k| k.kunci_publik().enc_key_id == *hasil_kunci.enc_key_id.as_bytes())
        .unwrap();
    let aad = KonteksAad {
        tenant_id: *tenant_id.as_bytes(),
        device_id: *Uuid::now_v7().as_bytes(),
        command_id: *Uuid::now_v7().as_bytes(),
        enc_key_id: *hasil_kunci.enc_key_id.as_bytes(),
        line_no: 1,
        product_id: *Uuid::now_v7().as_bytes(),
    };
    let seed = muat_seed_ed25519_dari_file(&seed_path).unwrap();
    let pub_pensiun = kunci_pensiun.kunci_publik();
    let (bertanda_pensiun, vk) =
        tandatangani_kunci_publik_ed25519(tenant_id, 1, pub_pensiun, &seed).unwrap();
    let amplop =
        enkripsi_nominal_rupiah_terverifikasi(&bertanda_pensiun, &vk, 1, &aad, 15_500).unwrap();
    let nominal = dekripsi_nominal_rupiah(kunci_pensiun, &amplop, &aad).unwrap();
    assert_eq!(nominal, 15_500);
}
