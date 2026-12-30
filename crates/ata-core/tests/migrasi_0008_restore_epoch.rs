//! Tes migrasi lokal 0008 (`RFC-0017` PR 2) dan kompatibilitas proto `DownlinkPacket`.
//!
//! Membuktikan:
//! 1. Upgrade dari database versi 0007 yang sudah berisi katalog, penjualan, dan antrean
//!    kirim berjalan aman tanpa mengubah/menghapus satu pun data lama.
//! 2. Lima kolom baru `device_state` memiliki nilai bawaan yang benar.
//! 3. Lima tabel `sync_staging_*` terbuat dalam keadaan kosong.
//! 4. Encode/decode `DownlinkPacket` dengan `restore_epoch` dan `last_change_token`
//!    kosong maupun 16 byte tetap kompatibel.

use ata_core::db::{KunciDb, buka_db};
use ata_core::perintah::hash_awal;
use ata_core::sesi::buat_hash_pin;
use ata_core::sinkron_turun::proto::{
    ChangeOperation, DownlinkChange, DownlinkPacket, ProductChange, downlink_change,
};
use prost::Message;
use rusqlite::{Connection, params};

const KUNCI_UJI: [u8; 32] = [0x42; 32];
const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const USER_ID: [u8; 16] = [0x44; 16];
const PRODUCT_ID: [u8; 16] = [0x55; 16];
const SESSION_ID: [u8; 16] = [0x66; 16];
const SALE_ID: [u8; 16] = [0x77; 16];
const CMD_ID: [u8; 16] = [0x88; 16];

fn buat_db_versi_7(path: &std::path::Path) -> Result<(), String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    let mut hex = String::with_capacity(64);
    for b in KUNCI_UJI {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))
        .map_err(|e| e.to_string())?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| e.to_string())?;

    for (v, sql) in [
        (1u32, include_str!("../migrations/0001_skema_awal.sql")),
        (
            2u32,
            include_str!("../migrations/0002_batasi_peran_pengguna.sql"),
        ),
        (
            3u32,
            include_str!("../migrations/0003_kode_toko_dan_diskon_keranjang.sql"),
        ),
        (4u32, include_str!("../migrations/0004_role_assignment.sql")),
        (
            5u32,
            include_str!("../migrations/0005_jenis_diskon_keranjang.sql"),
        ),
        (6u32, include_str!("../migrations/0006_status_sinkron.sql")),
        (
            7u32,
            include_str!("../migrations/0007_initial_sync_done.sql"),
        ),
    ] {
        conn.execute_batch(sql).map_err(|e| e.to_string())?;
        conn.pragma_update(None, "user_version", v)
            .map_err(|e| e.to_string())?;
    }

    let pin_hash = buat_hash_pin("123456").map_err(|e| format!("{e:?}"))?;
    let head = hash_awal(&TENANT_ID, &DEVICE_ID);
    conn.execute(
        "INSERT INTO device_state (
            one, tenant_id, store_id, device_id, store_code, device_code,
            next_seq, head_hash, sent_seq, durable_seq, sync_cursor, initial_sync_done
         ) VALUES (1, ?1, ?2, ?3, 'TOKO-A', 'KSR-01', 2, ?4, 1, 0, 12, 1)",
        params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'SKU-1', 'Kopi Sachet', 1)",
        params![&PRODUCT_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO barcode (code, product_id) VALUES ('8991001001001', ?1)",
        params![&PRODUCT_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 1700000000000, NULL, 3500)",
        params![&PRODUCT_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, failed_tries, active) VALUES (?1, 'Siti', 'cashier', ?2, 2, 1)",
        params![&USER_ID[..], pin_hash],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO role_assignment (user_id, role, store_id) VALUES (?1, 'cashier', ?2)",
        params![&USER_ID[..], &STORE_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO command (device_seq, command_id, header, body, prev_hash, hash)
         VALUES (1, ?1, X'01', X'02', ?2, ?3)",
        params![&CMD_ID[..], &head[..], &[0x99u8; 32][..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO cash_session (session_id, business_date, cashier_id, opened_at, opening_cash)
         VALUES (?1, 20261228, ?2, 1700000000000, 100000)",
        params![&SESSION_ID[..], &USER_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO sale (sale_id, session_id, device_seq, receipt_no, total, paid, change_due, created_at)
         VALUES (?1, ?2, 1, 'TOKO-A-KSR-01-1', 3500, 5000, 1500, 1700000005000)",
        params![&SALE_ID[..], &SESSION_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn upgrade_dari_v7_ke_v8_menjaga_seluruh_data_lama_dan_membuat_tabel_staging() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kasir_v7.db");
    buat_db_versi_7(&path).unwrap();

    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let db = buka_db(&path, &kunci).unwrap();
    assert!(
        db.versi_skema().unwrap() >= 8,
        "user_version harus naik minimal ke 8"
    );
    drop(db);

    let conn = Connection::open(&path).unwrap();
    let mut hex = String::with_capacity(64);
    for b in KUNCI_UJI {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))
        .unwrap();

    let versi: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert!(versi >= 8, "user_version harus tersimpan permanen di disk");

    struct StatusPerangkatLokal {
        server_restore_epoch: Option<Vec<u8>>,
        sync_cursor_token: Option<Vec<u8>>,
        resync_target_epoch: Option<Vec<u8>>,
        resync_cursor: i64,
        resync_cursor_token: Option<Vec<u8>>,
        sync_cursor: i64,
        next_seq: i64,
        sent_seq: i64,
        durable_seq: i64,
        initial_sync_done: i64,
    }

    // Lima kolom baru device_state sesuai nilai bawaan.
    let status = conn
        .query_row(
            "SELECT server_restore_epoch, sync_cursor_token, resync_target_epoch,
                    resync_cursor, resync_cursor_token,
                    sync_cursor, next_seq, sent_seq, durable_seq, initial_sync_done
             FROM device_state WHERE one = 1",
            [],
            |r| {
                Ok(StatusPerangkatLokal {
                    server_restore_epoch: r.get(0)?,
                    sync_cursor_token: r.get(1)?,
                    resync_target_epoch: r.get(2)?,
                    resync_cursor: r.get(3)?,
                    resync_cursor_token: r.get(4)?,
                    sync_cursor: r.get(5)?,
                    next_seq: r.get(6)?,
                    sent_seq: r.get(7)?,
                    durable_seq: r.get(8)?,
                    initial_sync_done: r.get(9)?,
                })
            },
        )
        .unwrap();

    assert_eq!(status.server_restore_epoch, None);
    assert_eq!(status.sync_cursor_token, None);
    assert_eq!(status.resync_target_epoch, None);
    assert_eq!(status.resync_cursor, 0);
    assert_eq!(status.resync_cursor_token, None);
    // Nilai lama tidak berubah.
    assert_eq!(status.sync_cursor, 12);
    assert_eq!(status.next_seq, 2);
    assert_eq!(status.sent_seq, 1);
    assert_eq!(status.durable_seq, 0);
    assert_eq!(status.initial_sync_done, 1);

    // Data transaksi dan katalog lama tetap utuh.
    for (tabel, harap) in [
        ("product", 1i64),
        ("barcode", 1),
        ("price", 1),
        ("app_user", 1),
        ("role_assignment", 1),
        ("command", 1),
        ("cash_session", 1),
        ("sale", 1),
    ] {
        let jml: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {tabel}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(jml, harap, "jumlah baris {tabel} tidak boleh berubah");
    }

    let failed_tries: i64 = conn
        .query_row("SELECT failed_tries FROM app_user", [], |r| r.get(0))
        .unwrap();
    assert_eq!(failed_tries, 2, "failed_tries lokal harus tetap terjaga");

    // Lima tabel sync_staging_* terbuat dalam keadaan kosong.
    for tabel in [
        "sync_staging_product",
        "sync_staging_barcode",
        "sync_staging_price",
        "sync_staging_user",
        "sync_staging_role",
    ] {
        let jml: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {tabel}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(jml, 0, "tabel {tabel} harus kosong saat migrasi");
    }
}

#[test]
fn proto_downlink_packet_restore_epoch_dan_last_change_token_roundtrip() {
    let epoch = vec![0xAA; 16];
    let token = vec![0xBB; 16];

    let paket_terisi = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor: 0,
        next_cursor: 1,
        has_more: false,
        generated_at_ms: 1_700_000_000_000,
        changes: vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(downlink_change::Entity::Product(ProductChange {
                product_id: PRODUCT_ID.to_vec(),
                sku: "SKU-1".to_owned(),
                name: "Kopi".to_owned(),
                active: true,
                ..Default::default()
            })),
        }],
        restore_epoch: epoch.clone(),
        last_change_token: token.clone(),
    };

    let bytes = paket_terisi.encode_to_vec();
    let hasil = DownlinkPacket::decode(bytes.as_slice()).unwrap();
    assert_eq!(hasil.restore_epoch, epoch);
    assert_eq!(hasil.last_change_token, token);

    let paket_kosong = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor: 0,
        next_cursor: 0,
        has_more: false,
        generated_at_ms: 1_700_000_000_000,
        changes: Vec::new(),
        restore_epoch: Vec::new(),
        last_change_token: Vec::new(),
    };
    let bytes_kosong = paket_kosong.encode_to_vec();
    let hasil_kosong = DownlinkPacket::decode(bytes_kosong.as_slice()).unwrap();
    assert!(hasil_kosong.restore_epoch.is_empty());
    assert!(hasil_kosong.last_change_token.is_empty());
}
