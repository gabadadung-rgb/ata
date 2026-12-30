//! Tes sinkronisasi arah turun `4C.1 PR-2`:
//! - Kolom baru `ProductChange` (kepemilikan, rak utama/cadangan, kedaluwarsa, batas susut, stok minimum).
//! - `ProductUnitChange` (satuan dasar 1000 + beberapa ukuran dus 6/12/24/48 + hapus/nonaktifkan).
//! - `StoreSettingChange` (toko cocok diterapkan, toko lain diabaikan).
//! - Unduh ulang penuh (`terapkan_unduh_ulang_penuh`) membawa `product`, `product_unit`, dan `store_setting`.
//! - Uji negatif masukan rusak ditolak sebelum transaksi berubah.

use ata_core::db::{Database, KunciDb, buka_db_memori};
use ata_core::perintah::hash_awal;
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    ChangeOperation, DownlinkChange, DownlinkEnvelope, DownlinkPacket, ProductChange,
    ProductUnitChange, RoleChange, StoreSettingChange, UserChange, UserRole,
};
use ata_core::sinkron_turun::{
    ALG_TANPA_TANDA_TANGAN, HasilTerapStaging, SumberPaket, VERSI_FORMAT_UNDUH, hitung_hash_paket,
    mulai_atau_ulang_unduh_ulang, terapkan_paket_staging, terapkan_paket_unduh,
};
use prost::Message;
use rusqlite::params;

const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const STORE_LAIN: [u8; 16] = [0x29; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const EPOCH_1: [u8; 16] = [0x44; 16];
const EPOCH_2: [u8; 16] = [0x45; 16];
const PRODUCT_ID: [u8; 16] = [0x55; 16];
const UNIT_BASE: [u8; 16] = [0x61; 16];
const UNIT_DUS_6: [u8; 16] = [0x62; 16];
const UNIT_DUS_24: [u8; 16] = [0x63; 16];
const KUNCI_DB: [u8; 32] = [0x77; 32];

fn siapkan_db() -> Result<Database, String> {
    let db = buka_db_memori(&KunciDb::dari_bytes(KUNCI_DB)).map_err(|e| format!("{e:?}"))?;
    let head = hash_awal(&TENANT_ID, &DEVICE_ID);
    db.conn()
        .execute(
            "INSERT INTO device_state \
             (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor, server_restore_epoch) \
             VALUES (1, ?1, ?2, ?3, 'TOKO-1', 'KSR-01', 1, ?4, 0, 0, 0, ?5)",
            params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..], &EPOCH_1[..]],
        )
        .map_err(|e| e.to_string())?;
    Ok(db)
}

fn bungkus_paket(
    from_cursor: i64,
    next_cursor: i64,
    epoch: [u8; 16],
    changes: Vec<DownlinkChange>,
) -> DownlinkEnvelope {
    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor,
        next_cursor,
        has_more: false,
        generated_at_ms: 1_700_000_000_000,
        changes,
        restore_epoch: epoch.to_vec(),
        last_change_token: vec![0xAB; 16],
    };
    let payload = paket.encode_to_vec();
    let payload_hash = hitung_hash_paket(VERSI_FORMAT_UNDUH, &payload).to_vec();
    DownlinkEnvelope {
        format_version: VERSI_FORMAT_UNDUH,
        payload,
        payload_hash,
        alg_suite: ALG_TANPA_TANDA_TANGAN,
        key_id: Vec::new(),
        signature: Vec::new(),
    }
}

#[test]
fn downlink_bertahap_menerapkan_kolom_produk_unit_dan_store_setting() {
    let mut db = siapkan_db().unwrap();
    let amplop = bungkus_paket(
        0,
        5,
        EPOCH_1,
        vec![
            DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PRODUCT_ID.to_vec(),
                    sku: "MI-001".to_owned(),
                    name: "Mi Instan".to_owned(),
                    active: true,
                    ownership_kind: "titipan".to_owned(),
                    primary_location: "RAK-A1".to_owned(),
                    backup_location: "GUDANG-B2".to_owned(),
                    track_expiry: true,
                    expiry_alert_days: 14,
                    max_shrink_bps: Some(250),
                    min_stock_milli: 5_000,
                })),
            },
            DownlinkChange {
                change_seq: 2,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::ProductUnit(ProductUnitChange {
                    unit_id: UNIT_BASE.to_vec(),
                    product_id: PRODUCT_ID.to_vec(),
                    unit_name: "Biji".to_owned(),
                    conversion_milli: 1_000,
                    barcode: None,
                    sell_price_rp: Some(3_500),
                    is_base: true,
                    active: true,
                    allow_fraction: false,
                })),
            },
            DownlinkChange {
                change_seq: 3,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::ProductUnit(ProductUnitChange {
                    unit_id: UNIT_DUS_6.to_vec(),
                    product_id: PRODUCT_ID.to_vec(),
                    unit_name: "Dus 6".to_owned(),
                    conversion_milli: 6_000,
                    barcode: Some("DUS-6".to_owned()),
                    sell_price_rp: Some(20_000),
                    is_base: false,
                    active: true,
                    allow_fraction: false,
                })),
            },
            DownlinkChange {
                change_seq: 4,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::StoreSetting(StoreSettingChange {
                    store_id: STORE_ID.to_vec(),
                    default_max_shrink_bps: 150,
                    receipt_print_mode: "otomatis".to_owned(),
                })),
            },
            // Perubahan toko lain wajib diabaikan.
            DownlinkChange {
                change_seq: 5,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::StoreSetting(StoreSettingChange {
                    store_id: STORE_LAIN.to_vec(),
                    default_max_shrink_bps: 999,
                    receipt_print_mode: "diminta".to_owned(),
                })),
            },
        ],
    );

    terapkan_paket_unduh(db.conn_mut(), &amplop, SumberPaket::Online, None).unwrap();

    let (ownership, loc1, loc2, track, alert, shrink, min_stock): (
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
            "SELECT ownership_kind, primary_location, backup_location, track_expiry, \
             expiry_alert_days, max_shrink_bps, min_stock_milli FROM product WHERE product_id = ?1",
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
                ))
            },
        )
        .unwrap();
    assert_eq!(ownership, "titipan");
    assert_eq!(loc1, "RAK-A1");
    assert_eq!(loc2, "GUDANG-B2");
    assert_eq!(track, 1);
    assert_eq!(alert, 14);
    assert_eq!(shrink, Some(250));
    assert_eq!(min_stock, 5_000);

    let jumlah_unit: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM product_unit WHERE active = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(jumlah_unit, 2);

    let (default_shrink, mode): (i64, String) = db
        .conn()
        .query_row(
            "SELECT default_max_shrink_bps, receipt_print_mode FROM store_setting WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(default_shrink, 150);
    assert_eq!(mode, "otomatis");
}

#[test]
fn unduh_ulang_penuh_membawa_satuan_dan_pengaturan_toko() {
    let mut db = siapkan_db().unwrap();
    // Isi awal bertahap agar ada satuan lama (UNIT_DUS_6) yang tidak ada di snapshot baru.
    let awal = bungkus_paket(
        0,
        2,
        EPOCH_1,
        vec![
            DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PRODUCT_ID.to_vec(),
                    sku: "MI-001".to_owned(),
                    name: "Mi Lama".to_owned(),
                    active: true,
                    ..Default::default()
                })),
            },
            DownlinkChange {
                change_seq: 2,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::ProductUnit(ProductUnitChange {
                    unit_id: UNIT_DUS_6.to_vec(),
                    product_id: PRODUCT_ID.to_vec(),
                    unit_name: "Dus 6 Lama".to_owned(),
                    conversion_milli: 6_000,
                    barcode: Some("DUS-6".to_owned()),
                    sell_price_rp: Some(20_000),
                    is_base: false,
                    active: true,
                    allow_fraction: false,
                })),
            },
        ],
    );
    terapkan_paket_unduh(db.conn_mut(), &awal, SumberPaket::Online, None).unwrap();

    // Unduh ulang penuh dengan epoch baru: hanya membawa UNIT_DUS_24 dan setting 'diminta'.
    let user_id = [0x81u8; 16];
    let ulang = bungkus_paket(
        0,
        5,
        EPOCH_2,
        vec![
            DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PRODUCT_ID.to_vec(),
                    sku: "MI-001".to_owned(),
                    name: "Mi Baru".to_owned(),
                    active: true,
                    ownership_kind: "milik_sendiri".to_owned(),
                    primary_location: "RAK-C3".to_owned(),
                    expiry_alert_days: 30,
                    min_stock_milli: 2_000,
                    ..Default::default()
                })),
            },
            DownlinkChange {
                change_seq: 2,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::ProductUnit(ProductUnitChange {
                    unit_id: UNIT_DUS_24.to_vec(),
                    product_id: PRODUCT_ID.to_vec(),
                    unit_name: "Dus 24".to_owned(),
                    conversion_milli: 24_000,
                    barcode: Some("DUS-24".to_owned()),
                    sell_price_rp: Some(76_000),
                    is_base: false,
                    active: true,
                    allow_fraction: false,
                })),
            },
            DownlinkChange {
                change_seq: 3,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::StoreSetting(StoreSettingChange {
                    store_id: STORE_ID.to_vec(),
                    default_max_shrink_bps: 75,
                    receipt_print_mode: "diminta".to_owned(),
                })),
            },
            DownlinkChange {
                change_seq: 4,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::User(UserChange {
                    user_id: user_id.to_vec(),
                    name: "Kasir Uji".to_owned(),
                    pin_hash: "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$aGFzaA".to_owned(),
                    active: true,
                })),
            },
            DownlinkChange {
                change_seq: 5,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Role(RoleChange {
                    user_id: user_id.to_vec(),
                    role: UserRole::Cashier as i32,
                    store_id: STORE_ID.to_vec(),
                })),
            },
        ],
    );

    mulai_atau_ulang_unduh_ulang(db.conn_mut(), EPOCH_2).unwrap();
    let hasil = terapkan_paket_staging(
        db.conn_mut(),
        &ulang,
        SumberPaket::Online,
        None,
        1_700_000_001_000,
    )
    .unwrap();
    assert!(
        matches!(hasil, HasilTerapStaging::SelesaiDitukar { .. }),
        "diharapkan SelesaiDitukar, dapat {hasil:?}"
    );

    // UNIT_DUS_6 dinonaktifkan (bukan dihapus), UNIT_DUS_24 aktif.
    let aktif_lama: i64 = db
        .conn()
        .query_row(
            "SELECT active FROM product_unit WHERE unit_id = ?1",
            params![&UNIT_DUS_6[..]],
            |r| r.get(0),
        )
        .unwrap();
    let aktif_baru: i64 = db
        .conn()
        .query_row(
            "SELECT active FROM product_unit WHERE unit_id = ?1",
            params![&UNIT_DUS_24[..]],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(aktif_lama, 0);
    assert_eq!(aktif_baru, 1);

    let (loc1, min_stock): (String, i64) = db
        .conn()
        .query_row(
            "SELECT primary_location, min_stock_milli FROM product WHERE product_id = ?1",
            params![&PRODUCT_ID[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(loc1, "RAK-C3");
    assert_eq!(min_stock, 2_000);

    let (default_shrink, mode): (i64, String) = db
        .conn()
        .query_row(
            "SELECT default_max_shrink_bps, receipt_print_mode FROM store_setting WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(default_shrink, 75);
    assert_eq!(mode, "diminta");
}

#[test]
fn masukan_rusak_ditolak_sebelum_database_berubah() {
    let mut db = siapkan_db().unwrap();
    let rusak = [
        bungkus_paket(
            0,
            1,
            EPOCH_1,
            vec![DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PRODUCT_ID.to_vec(),
                    sku: "MI-001".to_owned(),
                    name: "Mi".to_owned(),
                    active: true,
                    ownership_kind: "asing".to_owned(),
                    ..Default::default()
                })),
            }],
        ),
        bungkus_paket(
            0,
            1,
            EPOCH_1,
            vec![DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::ProductUnit(ProductUnitChange {
                    unit_id: UNIT_BASE.to_vec(),
                    product_id: PRODUCT_ID.to_vec(),
                    unit_name: "Dasar Salah".to_owned(),
                    conversion_milli: 2_000,
                    barcode: None,
                    sell_price_rp: None,
                    is_base: true,
                    active: true,
                    allow_fraction: false,
                })),
            }],
        ),
        bungkus_paket(
            0,
            1,
            EPOCH_1,
            vec![DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::StoreSetting(StoreSettingChange {
                    store_id: STORE_ID.to_vec(),
                    default_max_shrink_bps: 100,
                    receipt_print_mode: "selalu".to_owned(),
                })),
            }],
        ),
    ];

    for paket in rusak {
        assert!(terapkan_paket_unduh(db.conn_mut(), &paket, SumberPaket::Online, None).is_err());
    }
    let cursor: i64 = db
        .conn()
        .query_row(
            "SELECT sync_cursor FROM device_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cursor, 0);
}

#[test]
fn hp_lama_menerima_product_kolom_baru_lalu_upgrade_ke_v10_kehilangan_kolom_5_sampai_11() {
    use ata_core::db::buka_db;
    use rusqlite::Connection;
    use tempfile::tempdir;

    // 1) Bentuk database versi 9 (HP lama sebelum migrasi 0010).
    let dir = tempdir().unwrap();
    let path = dir.path().join("hp_lama_v9.db");
    let _ = buka_db_memori(&KunciDb::dari_bytes(KUNCI_DB)).unwrap();
    {
        let conn = Connection::open(&path).unwrap();
        let mut hex = String::with_capacity(64);
        for b in KUNCI_DB {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))
            .unwrap();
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
            conn.execute_batch(sql).unwrap();
            conn.pragma_update(None, "user_version", v).unwrap();
        }
        let head = hash_awal(&TENANT_ID, &DEVICE_ID);
        conn.execute(
            "INSERT INTO device_state \
             (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor, server_restore_epoch) \
             VALUES (1, ?1, ?2, ?3, 'TOKO-1', 'KSR-01', 1, ?4, 0, 0, 0, ?5)",
            params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..], &EPOCH_1[..]],
        )
        .unwrap();

        // 2) Server mengirim ProductChange lengkap berisi kolom 5-11.
        //    HP lama hanya mengenal tag 1-4: mengabaikan field 5-11 (sifat proto3)
        //    dan MEMAJUKAN sync_cursor ke 1.
        let amplop = bungkus_paket(
            0,
            1,
            EPOCH_1,
            vec![DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PRODUCT_ID.to_vec(),
                    sku: "MI-001".to_owned(),
                    name: "Mi Titipan".to_owned(),
                    active: true,
                    ownership_kind: "titipan".to_owned(),
                    primary_location: "RAK-A1".to_owned(),
                    backup_location: "GUDANG-B2".to_owned(),
                    track_expiry: true,
                    expiry_alert_days: 14,
                    max_shrink_bps: Some(250),
                    min_stock_milli: 5_000,
                })),
            }],
        );
        let paket = DownlinkPacket::decode(amplop.payload.as_slice()).unwrap();
        let Some(Entity::Product(p)) = paket.changes[0].entity.as_ref() else {
            panic!("seharusnya ProductChange");
        };
        conn.execute(
            "INSERT INTO product (product_id, sku, name, active) VALUES (?1, ?2, ?3, ?4)",
            params![p.product_id, p.sku, p.name, i64::from(p.active)],
        )
        .unwrap();
        conn.execute(
            "UPDATE device_state SET sync_cursor = ?1 WHERE one = 1",
            params![paket.next_cursor],
        )
        .unwrap();
    }

    // 3) Aplikasi di-update ke versi 10 (buka_db menjalankan migrasi 0010).
    let db = buka_db(&path, &KunciDb::dari_bytes(KUNCI_DB)).unwrap();
    let cursor_sesudah: i64 = db
        .conn()
        .query_row(
            "SELECT sync_cursor FROM device_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cursor_sesudah, 1, "cursor sudah melewati perubahan produk");

    let (ownership, loc1, loc2, track, alert, shrink, min_stock): (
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
            "SELECT ownership_kind, primary_location, backup_location, track_expiry, \
             expiry_alert_days, max_shrink_bps, min_stock_milli FROM product WHERE product_id = ?1",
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
                ))
            },
        )
        .unwrap();

    // BUKTI CELAH: karena cursor sudah maju saat HP lama mengabaikan field 5-11,
    // seluruh kolom baru tertahan di nilai DEFAULT, BUKAN nilai dari server.
    assert_eq!(ownership, "milik_sendiri"); // seharusnya "titipan"
    assert_eq!(loc1, ""); // seharusnya "RAK-A1"
    assert_eq!(loc2, ""); // seharusnya "GUDANG-B2"
    assert_eq!(track, 0); // seharusnya 1
    assert_eq!(alert, 30); // seharusnya 14
    assert_eq!(shrink, None); // seharusnya Some(250)
    assert_eq!(min_stock, 0); // seharusnya 5_000
}
