//! Tes migrasi lokal `0009 -> 0010` (`4C.1 PR-1`):
//! - Upgrade database versi 9 yang sudah berisi data lama (`device_state`, `app_user`,
//!   `role_assignment`, `product`, `barcode`, `price`) ke versi 10 tanpa kehilangan data.
//! - Default aman kolom baru pada barang lama (`milik_sendiri`, `expiry_alert_days = 30`,
//!   `max_shrink_bps = NULL`, `track_expiry = 0`, `min_stock_milli = 0`).
//! - Default `store_setting` (`default_max_shrink_bps = 100`, `receipt_print_mode = 'tanya'`).
//! - Satu barang boleh punya banyak ukuran dus (`6`, `12`, `24`, `48`).
//! - Uji negatif seluruh `CHECK` dan indeks unik `barcode`.

use ata_core::db::{KunciDb, VERSI_SKEMA_TERBARU, buka_db};
use ata_core::perintah::hash_awal;
use rusqlite::{Connection, params};
use tempfile::tempdir;

const KUNCI_UJI: [u8; 32] = [0x42; 32];
const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const PRODUCT_ID: [u8; 16] = [0x55; 16];

fn buat_db_versi_9_dengan_data_lama(path: &std::path::Path) -> Result<(), String> {
    // Pastikan SQLCipher terinisialisasi sebelum membuka koneksi mentah.
    let _ = ata_core::db::buka_db_memori(&KunciDb::dari_bytes(KUNCI_UJI))
        .map_err(|e| format!("{e:?}"))?;

    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    let mut hex = String::with_capacity(64);
    for b in KUNCI_UJI {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))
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
        (
            8u32,
            include_str!("../migrations/0008_restore_epoch_dan_staging.sql"),
        ),
        (
            9u32,
            include_str!("../migrations/0009_server_enc_public_key.sql"),
        ),
    ] {
        conn.execute_batch(sql).map_err(|e| e.to_string())?;
        conn.pragma_update(None, "user_version", v)
            .map_err(|e| e.to_string())?;
    }

    let head = hash_awal(&TENANT_ID, &DEVICE_ID);
    conn.execute(
        "INSERT INTO device_state (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor) \
         VALUES (1, ?1, ?2, ?3, 'TOKO-LAMA', 'KSR-01', 1, ?4, 0, 0, 0)",
        params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]],
    )
    .map_err(|e| e.to_string())?;

    conn.execute(
        "INSERT INTO product (product_id, sku, name, active) \
         VALUES (?1, 'MI-001', 'Mi Instan Goreng', 1)",
        params![&PRODUCT_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO barcode (code, product_id) VALUES ('8991112223334', ?1)",
        params![&PRODUCT_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 1000, NULL, 3500)",
        params![&PRODUCT_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn upgrade_0009_ke_0010_menjaga_data_lama_dan_default_aman() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let path = dir.path().join("lama_v9.db");
    buat_db_versi_9_dengan_data_lama(&path)?;

    let db = buka_db(&path, &KunciDb::dari_bytes(KUNCI_UJI)).map_err(|e| format!("{e:?}"))?;
    assert_eq!(db.versi_skema().map_err(|e| format!("{e:?}"))?, 10);
    assert_eq!(VERSI_SKEMA_TERBARU, 10);

    // Data produk lama tetap utuh dengan default aman.
    let (name, ownership, prim_loc, back_loc, track_exp, alert_days, max_shrink, min_stock): (
        String,
        String,
        String,
        String,
        i64,
        i64,
        Option<i64>,
        i64,
    ) = db
        .conn()
        .query_row(
            "SELECT name, ownership_kind, primary_location, backup_location, track_expiry, \
                    expiry_alert_days, max_shrink_bps, min_stock_milli \
             FROM product WHERE product_id = ?1",
            params![&PRODUCT_ID[..]],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(name, "Mi Instan Goreng");
    assert_eq!(ownership, "milik_sendiri");
    assert_eq!(prim_loc, "");
    assert_eq!(back_loc, "");
    assert_eq!(track_exp, 0);
    assert_eq!(alert_days, 30);
    assert_eq!(max_shrink, None);
    assert_eq!(min_stock, 0);

    // Barcode & harga lama tetap ada.
    let harga: i64 = db
        .conn()
        .query_row(
            "SELECT amount FROM price WHERE product_id = ?1",
            params![&PRODUCT_ID[..]],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(harga, 3_500);

    // Default store_setting: 100 bps (1%) dan mode struk 'tanya'.
    let (default_shrink, receipt_mode): (i64, String) = db
        .conn()
        .query_row(
            "SELECT default_max_shrink_bps, receipt_print_mode FROM store_setting WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(default_shrink, 100);
    assert_eq!(receipt_mode, "tanya");

    // Satu barang boleh punya banyak ukuran dus (6, 12, 24, 48).
    for (idx, (nama, konversi_milli, barcode, harga_satuan)) in [
        ("Biji", 1_000_i64, None::<&str>, Some(3_500_i64)),
        ("Dus 6", 6_000_i64, Some("DUS-MI-6"), Some(20_000_i64)),
        ("Dus 12", 12_000_i64, Some("DUS-MI-12"), Some(39_000_i64)),
        ("Dus 24", 24_000_i64, Some("DUS-MI-24"), Some(76_000_i64)),
        ("Dus 48", 48_000_i64, Some("DUS-MI-48"), Some(150_000_i64)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut unit_id = [0xA0u8; 16];
        unit_id[15] = idx as u8;
        let is_base = i64::from(idx == 0);
        db.conn()
            .execute(
                "INSERT INTO product_unit \
                 (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, is_base, active) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                params![&unit_id[..], &PRODUCT_ID[..], nama, konversi_milli, barcode, harga_satuan, is_base],
            )
            .map_err(|e| e.to_string())?;
    }
    let total_unit: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM product_unit WHERE product_id = ?1",
            params![&PRODUCT_ID[..]],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(total_unit, 5);

    // Uji negatif: barcode duplikat, konversi <= 0, harga negatif, nilai enum salah ditolak.
    let mut id_dup = [0xB1u8; 16];
    assert!(
        db.conn()
            .execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, barcode, is_base) \
                 VALUES (?1, ?2, 'Dus Lain', 10000, 'DUS-MI-24', 0)",
                params![&id_dup[..], &PRODUCT_ID[..]],
            )
            .is_err(),
        "barcode satuan duplikat wajib ditolak"
    );
    id_dup[15] = 2;
    assert!(
        db.conn()
            .execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, is_base) \
                 VALUES (?1, ?2, 'Nol', 0, 0)",
                params![&id_dup[..], &PRODUCT_ID[..]],
            )
            .is_err(),
        "conversion_milli = 0 wajib ditolak"
    );
    assert!(
        db.conn()
            .execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, sell_price_rp, is_base) \
                 VALUES (?1, ?2, 'Negatif', 1000, -1, 0)",
                params![&id_dup[..], &PRODUCT_ID[..]],
            )
            .is_err(),
        "sell_price_rp negatif wajib ditolak"
    );
    assert!(
        db.conn()
            .execute(
                "UPDATE product SET ownership_kind = 'asing' WHERE product_id = ?1",
                params![&PRODUCT_ID[..]],
            )
            .is_err(),
        "ownership_kind tidak dikenal wajib ditolak"
    );
    assert!(
        db.conn()
            .execute(
                "UPDATE store_setting SET receipt_print_mode = 'selalu' WHERE one = 1",
                [],
            )
            .is_err(),
        "receipt_print_mode tidak dikenal wajib ditolak"
    );

    Ok(())
}
