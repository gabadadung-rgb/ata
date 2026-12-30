//! Tes migrasi lokal `0009_server_enc_public_key.sql` dan Protobuf `ServerEncKeyChange` (`4P.2` PR-2).
//!
//! Menguji:
//! - Upgrade database lokal dari versi 8 ke versi 9 tanpa mengubah data lama.
//! - `server_enc_verify_key` TIDAK BISA ditimpa di level database:
//!   - `INSERT` kedua ditolak,
//!   - `INSERT OR REPLACE` ditolak (bahkan bila `PRAGMA recursive_triggers = OFF`),
//!   - `UPDATE` ditolak,
//!   - `DELETE` ditolak.
//! - Tabel `server_enc_public_key` dan `sync_staging_server_enc_key` menyimpan
//!   `tenant_id`, `alg_suite`, dan `signature_ed25519` dengan constraint panjang ketat.
//! - Encode/decode bolak-balik Protobuf `DownlinkChange` dengan `ServerEncKeyChange` (tag 16).

use ata_core::db::{KunciDb, buka_db};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{ChangeOperation, DownlinkChange, ServerEncKeyChange};
use prost::Message;
use rusqlite::{Connection, params};

fn kunci_uji() -> KunciDb {
    KunciDb::dari_bytes([0x5Au8; 32])
}

#[test]
fn upgrade_db_lokal_v8_ke_v9_menjaga_data_lama() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("toko_v8.db");

    // Buat DB seolah berhenti di versi 8 dengan satu produk lama.
    {
        let conn = Connection::open(&path).unwrap();
        let hex = "5a".repeat(32);
        conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))
            .unwrap();
        for sql in [
            include_str!("../migrations/0001_skema_awal.sql"),
            include_str!("../migrations/0002_batasi_peran_pengguna.sql"),
            include_str!("../migrations/0003_kode_toko_dan_diskon_keranjang.sql"),
            include_str!("../migrations/0004_role_assignment.sql"),
            include_str!("../migrations/0005_jenis_diskon_keranjang.sql"),
            include_str!("../migrations/0006_status_sinkron.sql"),
            include_str!("../migrations/0007_initial_sync_done.sql"),
            include_str!("../migrations/0008_restore_epoch_dan_staging.sql"),
        ] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute(
            "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'SKU-1', 'Gula', 1)",
            params![vec![1u8; 16]],
        )
        .unwrap();
        conn.execute_batch("PRAGMA user_version = 8;").unwrap();
    }

    // Buka lewat DbLokal -> otomatis naik ke versi 9 dan data lama utuh.
    let db = buka_db(&path, &kunci_uji()).unwrap();
    let versi: u32 = db
        .conn()
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(versi, ata_core::db::VERSI_SKEMA_TERBARU);

    let nama: String = db
        .conn()
        .query_row("SELECT name FROM product WHERE sku = 'SKU-1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(nama, "Gula");
}

#[test]
fn server_enc_verify_key_tidak_bisa_ditimpa_di_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("verify_key.db");
    let db = buka_db(&path, &kunci_uji()).unwrap();
    let conn = db.conn();

    // Pastikan bahkan tanpa recursive_triggers pun INSERT OR REPLACE tetap ditolak.
    conn.execute_batch("PRAGMA recursive_triggers = OFF;")
        .unwrap();

    let tenant_a = vec![0x11u8; 16];
    let vk_a = vec![0x22u8; 32];
    let vk_palsu = vec![0x99u8; 32];

    // Panjang salah wajib ditolak CHECK.
    assert!(
        conn.execute(
            "INSERT INTO server_enc_verify_key (one, tenant_id, verify_key_ed25519, installed_at_ms) \
             VALUES (1, ?1, ?2, 1000)",
            params![vec![0x11u8; 15], vk_a],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO server_enc_verify_key (one, tenant_id, verify_key_ed25519, installed_at_ms) \
             VALUES (1, ?1, ?2, 1000)",
            params![tenant_a, vec![0x22u8; 31]],
        )
        .is_err()
    );

    // Pemasangan pertama sah berhasil.
    conn.execute(
        "INSERT INTO server_enc_verify_key (one, tenant_id, verify_key_ed25519, installed_at_ms) \
         VALUES (1, ?1, ?2, 1000)",
        params![tenant_a, vk_a],
    )
    .unwrap();

    // 1) INSERT kedua ditolak.
    assert!(
        conn.execute(
            "INSERT INTO server_enc_verify_key (one, tenant_id, verify_key_ed25519, installed_at_ms) \
             VALUES (1, ?1, ?2, 2000)",
            params![tenant_a, vk_palsu],
        )
        .is_err()
    );

    // 2) INSERT OR REPLACE ditolak oleh trigger BEFORE INSERT.
    assert!(
        conn.execute(
            "INSERT OR REPLACE INTO server_enc_verify_key (one, tenant_id, verify_key_ed25519, installed_at_ms) \
             VALUES (1, ?1, ?2, 2000)",
            params![tenant_a, vk_palsu],
        )
        .is_err()
    );

    // 3) UPDATE ditolak oleh trigger BEFORE UPDATE.
    assert!(
        conn.execute(
            "UPDATE server_enc_verify_key SET verify_key_ed25519 = ?1 WHERE one = 1",
            params![vk_palsu],
        )
        .is_err()
    );

    // 4) DELETE ditolak oleh trigger BEFORE DELETE.
    assert!(
        conn.execute("DELETE FROM server_enc_verify_key", [])
            .is_err()
    );

    // Pastikan isi tetap kunci asli.
    let tersimpan: Vec<u8> = conn
        .query_row(
            "SELECT verify_key_ed25519 FROM server_enc_verify_key WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tersimpan, vk_a);
}

#[test]
fn tabel_kunci_publik_menyimpan_tenant_alg_dan_tanda_tangan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pub_key.db");
    let db = buka_db(&path, &kunci_uji()).unwrap();
    let conn = db.conn();

    let key_id = vec![0x31u8; 16];
    let tenant_id = vec![0x41u8; 16];
    let x_pub = vec![0x51u8; 32];
    let kem_pub = vec![0x61u8; 1184];
    let sig = vec![0x71u8; 64];

    for tabel in ["server_enc_public_key", "sync_staging_server_enc_key"] {
        // alg_suite di luar (1, 2) wajib ditolak.
        assert!(
            conn.execute(
                &format!(
                    "INSERT INTO {tabel} \
                     (enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, active) \
                     VALUES (?1, ?2, 99, ?3, ?4, ?5, 1)"
                ),
                params![key_id, tenant_id, x_pub, kem_pub, sig],
            )
            .is_err()
        );

        // Simpan sah berhasil dan seluruh kolom untuk verifikasi ulang terbaca kembali.
        conn.execute(
            &format!(
                "INSERT INTO {tabel} \
                 (enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, active) \
                 VALUES (?1, ?2, 1, ?3, ?4, ?5, 1)"
            ),
            params![key_id, tenant_id, x_pub, kem_pub, sig],
        )
        .unwrap();

        let (t_id, alg, sig_baca): (Vec<u8>, i64, Vec<u8>) = conn
            .query_row(
                &format!(
                    "SELECT tenant_id, alg_suite, signature_ed25519 FROM {tabel} WHERE enc_key_id = ?1"
                ),
                params![key_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(t_id, tenant_id);
        assert_eq!(alg, 1);
        assert_eq!(sig_baca, sig);
    }
}

#[test]
fn hanya_satu_kunci_publik_aktif_yang_diizinkan() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("satu_aktif.db");
    let db = buka_db(&path, &kunci_uji()).unwrap();
    let conn = db.conn();

    let tenant_id = vec![0x41u8; 16];
    let x_pub = vec![0x51u8; 32];
    let kem_pub = vec![0x61u8; 1184];
    let sig = vec![0x71u8; 64];
    let key_1 = vec![0x11u8; 16];
    let key_2 = vec![0x22u8; 16];

    // Kunci aktif pertama diterima.
    conn.execute(
        "INSERT INTO server_enc_public_key \
         (enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, active) \
         VALUES (?1, ?2, 1, ?3, ?4, ?5, 1)",
        params![key_1, tenant_id, x_pub, kem_pub, sig],
    )
    .unwrap();

    // Kunci aktif kedua wajib ditolak oleh unique index parsial.
    assert!(
        conn.execute(
            "INSERT INTO server_enc_public_key \
             (enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, active) \
             VALUES (?1, ?2, 2, ?3, ?4, ?5, 1)",
            params![key_2, tenant_id, x_pub, kem_pub, sig],
        )
        .is_err(),
        "kunci aktif kedua wajib ditolak"
    );

    // Setelah kunci lama dinonaktifkan (active = 0), kunci aktif baru diterima.
    conn.execute(
        "UPDATE server_enc_public_key SET active = 0 WHERE enc_key_id = ?1",
        params![key_1],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO server_enc_public_key \
         (enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, active) \
         VALUES (?1, ?2, 2, ?3, ?4, ?5, 1)",
        params![key_2, tenant_id, x_pub, kem_pub, sig],
    )
    .unwrap();

    let jumlah_aktif: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM server_enc_public_key WHERE active = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(jumlah_aktif, 1);
}

#[test]
fn proto_server_enc_key_change_roundtrip() {
    let asli = DownlinkChange {
        change_seq: 42,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::ServerEncKey(ServerEncKeyChange {
            enc_key_id: vec![0xAAu8; 16],
            alg_suite: 2,
            x25519_pub: vec![0xBBu8; 32],
            mlkem768_pub: vec![0xCCu8; 1184],
            signature_ed25519: vec![0xDDu8; 64],
        })),
    };
    let bytes = asli.encode_to_vec();
    let hasil = DownlinkChange::decode(bytes.as_slice()).unwrap();
    assert_eq!(hasil, asli);
}
