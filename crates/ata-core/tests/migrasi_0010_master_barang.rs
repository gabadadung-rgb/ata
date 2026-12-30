//! Tes migrasi lokal `0009 -> 0010` (`4C.1 PR-1`):
//! - Upgrade database versi 9 yang sudah berisi data lama ke versi 10 tanpa kehilangan data.
//! - Default aman kolom baru pada barang lama dan `store_setting` (`100 bps`, `'tanya'`).
//! - Satu barang boleh punya banyak ukuran dus (`6`, `12`, `24`, `48`).
//! - Hanya satu satuan dasar aktif per barang, dan satuan dasar wajib `conversion_milli = 1000`.
//! - Di HP, indeks `barcode` pada `product_unit` adalah indeks biasa (tidak unik).
//! - Kolom baru `sync_staging_product` serta tabel `sync_staging_product_unit` dan
//!   `sync_staging_store_setting` tersedia untuk unduh ulang penuh.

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
fn upgrade_0009_ke_0010_menjaga_data_lama_aturan_satuan_dan_staging() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let path = dir.path().join("lama_v9.db");
    buat_db_versi_9_dengan_data_lama(&path)?;

    let db = buka_db(&path, &KunciDb::dari_bytes(KUNCI_UJI)).map_err(|e| format!("{e:?}"))?;
    assert_eq!(db.versi_skema().map_err(|e| format!("{e:?}"))?, 10);
    assert_eq!(VERSI_SKEMA_TERBARU, 10);

    // Data produk lama tetap utuh dengan default aman.
    let (name, ownership, alert_days, max_shrink, min_stock): (
        String,
        String,
        i64,
        Option<i64>,
        i64,
    ) = db
        .conn()
        .query_row(
            "SELECT name, ownership_kind, expiry_alert_days, max_shrink_bps, min_stock_milli \
             FROM product WHERE product_id = ?1",
            params![&PRODUCT_ID[..]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(name, "Mi Instan Goreng");
    assert_eq!(ownership, "milik_sendiri");
    assert_eq!(alert_days, 30);
    assert_eq!(max_shrink, None);
    assert_eq!(min_stock, 0);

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

    // 1 satuan dasar (conversion_milli = 1000) + banyak ukuran dus (6, 12, 24, 48).
    let mut base1_id = [0xA0u8; 16];
    base1_id[15] = 0;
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

    // Uji negatif: satuan dasar kedua aktif ditolak.
    let mut base2_id = [0xB1u8; 16];
    base2_id[15] = 1;
    assert!(
        db.conn()
            .execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, is_base, active) \
                 VALUES (?1, ?2, 'Pcs Dasar', 1000, 1, 1)",
                params![&base2_id[..], &PRODUCT_ID[..]],
            )
            .is_err(),
        "satuan dasar aktif kedua wajib ditolak"
    );

    // Setelah satuan dasar pertama dinonaktifkan, satuan dasar kedua aktif diterima.
    db.conn()
        .execute(
            "UPDATE product_unit SET active = 0 WHERE unit_id = ?1",
            params![&base1_id[..]],
        )
        .map_err(|e| e.to_string())?;
    db.conn()
        .execute(
            "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, is_base, active) \
             VALUES (?1, ?2, 'Pcs Dasar', 1000, 1, 1)",
            params![&base2_id[..], &PRODUCT_ID[..]],
        )
        .map_err(|e| e.to_string())?;

    // Uji negatif: satuan dasar dengan conversion_milli != 1000 ditolak.
    let mut base_salah = [0xB2u8; 16];
    base_salah[15] = 2;
    assert!(
        db.conn()
            .execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, is_base, active) \
                 VALUES (?1, ?2, 'Dasar Salah', 2000, 1, 0)",
                params![&base_salah[..], &PRODUCT_ID[..]],
            )
            .is_err(),
        "satuan dasar dengan conversion_milli != 1000 wajib ditolak"
    );

    // Di HP, indeks barcode adalah indeks biasa (tidak unik), jadi tidak memblokir saat sinkron.
    let mut dup_bc_id = [0xB3u8; 16];
    dup_bc_id[15] = 3;
    db.conn()
        .execute(
            "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active) \
             VALUES (?1, ?2, 'Dus 24 Alt', 24000, 'DUS-MI-24', 0, 1)",
            params![&dup_bc_id[..], &PRODUCT_ID[..]],
        )
        .map_err(|e| e.to_string())?;

    // Uji negatif lain: konversi <= 0, harga negatif, enum salah ditolak.
    let mut id_bad = [0xB4u8; 16];
    id_bad[15] = 4;
    assert!(
        db.conn()
            .execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, is_base) \
                 VALUES (?1, ?2, 'Nol', 0, 0)",
                params![&id_bad[..], &PRODUCT_ID[..]],
            )
            .is_err()
    );
    assert!(
        db.conn()
            .execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, sell_price_rp, is_base) \
                 VALUES (?1, ?2, 'Negatif', 1000, -1, 0)",
                params![&id_bad[..], &PRODUCT_ID[..]],
            )
            .is_err()
    );
    assert!(
        db.conn()
            .execute(
                "UPDATE product SET ownership_kind = 'asing' WHERE product_id = ?1",
                params![&PRODUCT_ID[..]],
            )
            .is_err()
    );
    assert!(
        db.conn()
            .execute(
                "UPDATE store_setting SET receipt_print_mode = 'selalu' WHERE one = 1",
                [],
            )
            .is_err()
    );

    // Pastikan kolom baru sync_staging_product dan dua tabel staging baru siap dipakai.
    db.conn()
        .execute(
            "INSERT INTO sync_staging_product \
             (product_id, sku, name, active, ownership_kind, primary_location, backup_location, \
              track_expiry, expiry_alert_days, max_shrink_bps, min_stock_milli) \
             VALUES (?1, 'MI-001', 'Mi Instan', 1, 'milik_sendiri', 'A1', 'G1', 1, 14, 150, 5000)",
            params![&PRODUCT_ID[..]],
        )
        .map_err(|e| e.to_string())?;
    db.conn()
        .execute(
            "INSERT INTO sync_staging_product_unit \
             (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, is_base, active) \
             VALUES (?1, ?2, 'Biji', 1000, NULL, 3500, 1, 1)",
            params![&base1_id[..], &PRODUCT_ID[..]],
        )
        .map_err(|e| e.to_string())?;
    db.conn()
        .execute(
            "INSERT INTO sync_staging_store_setting (one, default_max_shrink_bps, receipt_print_mode) \
             VALUES (1, 100, 'tanya')",
            [],
        )
        .map_err(|e| e.to_string())?;

    Ok(())
}
