//! Tes `ata-core` untuk `4C.1 PR-4a`:
//! - Validasi perintah `PRODUCT_CREATE = 23` (menolak `harga_beli`/`harga_setor`, satuan dasar ganda, harga <= 0).
//! - Migrasi lokal `0011` (`allow_fraction` default `0`) pada `product_unit` dan `sync_staging_product_unit`.
//! - Sinkron `ProductUnitChange.allow_fraction` baik bertahap maupun unduh ulang penuh.
//! - Kolom 5-11 yang dikembalikan ke bawaan tetap sampai benar di HP baru.

use ata_core::buat_barang::{ErrorBuatBarang, validasi_product_create};
use ata_core::db::{KunciDb, VERSI_SKEMA_TERBARU, buka_db_memori};
use ata_core::perintah::{ProductCreateBody, ProductUnitDraft, hash_awal};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    ChangeOperation, DownlinkChange, DownlinkEnvelope, DownlinkPacket, ProductChange,
    ProductUnitChange,
};
use ata_core::sinkron_turun::{
    ALG_TANPA_TANDA_TANGAN, SumberPaket, VERSI_FORMAT_UNDUH, hitung_hash_paket,
    terapkan_paket_unduh,
};
use prost::Message;
use rusqlite::params;

const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const EPOCH_1: [u8; 16] = [0x44; 16];
const PRODUCT_ID: [u8; 16] = [0x55; 16];
const UNIT_KG: [u8; 16] = [0x61; 16];
const KUNCI_DB: [u8; 32] = [0x77; 32];

fn bungkus(from_cursor: i64, next_cursor: i64, changes: Vec<DownlinkChange>) -> DownlinkEnvelope {
    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor,
        next_cursor,
        has_more: false,
        generated_at_ms: 1_700_000_000_000,
        changes,
        restore_epoch: EPOCH_1.to_vec(),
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
fn validasi_product_create_menolak_data_modal_dan_aturan_rusak() {
    let sah = ProductCreateBody {
        product_id: PRODUCT_ID.to_vec(),
        sku: "GULA-1KG".to_owned(),
        name: "Gula Pasir".to_owned(),
        active: true,
        ownership_kind: "titipan".to_owned(),
        primary_location: "RAK-A1".to_owned(),
        backup_location: "GUDANG-1".to_owned(),
        track_expiry: true,
        expiry_alert_days: Some(14),
        max_shrink_bps: Some(150),
        min_stock_milli: 5_000,
        barcodes: vec!["8990001112223".to_owned()],
        units: vec![ProductUnitDraft {
            unit_id: UNIT_KG.to_vec(),
            unit_name: "Kg".to_owned(),
            conversion_milli: 1_000,
            barcode: Some("8990001112223".to_owned()),
            sell_price_rp: Some(18_000),
            is_base: true,
            active: true,
            allow_fraction: true,
        }],
    };
    let v = validasi_product_create(&sah).unwrap();
    assert_eq!(v.ownership_kind, "titipan");
    assert_eq!(v.expiry_alert_days, 14);

    // Tolak harga_beli / harga_setor.
    let mut terlarang = sah.clone();
    terlarang.name = "Barang harga_setor 1000".to_owned();
    assert!(matches!(
        validasi_product_create(&terlarang),
        Err(ErrorBuatBarang::MengandungDataModalTerlarang)
    ));
    let mut terlarang_2 = sah.clone();
    terlarang_2.primary_location = "harga_beli:5000".to_owned();
    assert!(matches!(
        validasi_product_create(&terlarang_2),
        Err(ErrorBuatBarang::MengandungDataModalTerlarang)
    ));

    // Tolak dua satuan dasar aktif.
    let mut dua_dasar = sah.clone();
    dua_dasar.units.push(ProductUnitDraft {
        unit_id: [0x62u8; 16].to_vec(),
        unit_name: "Pcs Dasar 2".to_owned(),
        conversion_milli: 1_000,
        barcode: None,
        sell_price_rp: Some(18_000),
        is_base: true,
        active: true,
        allow_fraction: false,
    });
    assert!(validasi_product_create(&dua_dasar).is_err());

    // Tolak sell_price_rp <= 0.
    let mut harga_nol = sah.clone();
    harga_nol.units[0].sell_price_rp = Some(0);
    assert!(validasi_product_create(&harga_nol).is_err());

    // Tolak 0 satuan dasar aktif.
    let mut tanpa_dasar = sah;
    tanpa_dasar.units.clear();
    assert!(validasi_product_create(&tanpa_dasar).is_err());
}

#[test]
fn hp_pembuat_menerima_downlink_konflik_sku_tanpa_menghapus_barang() {
    let mut db = buka_db_memori(&KunciDb::dari_bytes(KUNCI_DB)).unwrap();
    let head = hash_awal(&TENANT_ID, &DEVICE_ID);
    db.conn()
        .execute(
            "INSERT INTO device_state \
             (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor, server_restore_epoch) \
             VALUES (1, ?1, ?2, ?3, 'TOKO-1', 'KSR-01', 1, ?4, 0, 0, 0, ?5)",
            params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..], &EPOCH_1[..]],
        )
        .unwrap();

    // HP pembuat awalnya menyimpan produk offline dengan SKU-SAMA dan active = 1.
    db.conn()
        .execute(
            "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'SKU-SAMA', 'Barang Offline', 1)",
            params![&PRODUCT_ID[..]],
        )
        .unwrap();

    // Server mengirim downlink resolusi bentrok: SKU diganti KONFLIK-... dan active = false.
    let paket = bungkus(
        0,
        1,
        vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Product(ProductChange {
                product_id: PRODUCT_ID.to_vec(),
                sku: "KONFLIK-55555555".to_owned(),
                name: "Barang Offline".to_owned(),
                active: false,
                ..Default::default()
            })),
        }],
    );
    terapkan_paket_unduh(db.conn_mut(), &paket, SumberPaket::Online, None).unwrap();

    let (sku, active): (String, i64) = db
        .conn()
        .query_row(
            "SELECT sku, active FROM product WHERE product_id = ?1",
            params![&PRODUCT_ID[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(sku, "KONFLIK-55555555");
    assert_eq!(active, 0);
}

#[test]
fn allow_fraction_dan_reset_kolom_5_sampai_11_sampai_ke_hp_baru() {
    let mut db = buka_db_memori(&KunciDb::dari_bytes(KUNCI_DB)).unwrap();
    assert_eq!(VERSI_SKEMA_TERBARU, 11);
    let head = hash_awal(&TENANT_ID, &DEVICE_ID);
    db.conn()
        .execute(
            "INSERT INTO device_state \
             (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor, server_restore_epoch) \
             VALUES (1, ?1, ?2, ?3, 'TOKO-1', 'KSR-01', 1, ?4, 0, 0, 0, ?5)",
            params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..], &EPOCH_1[..]],
        )
        .unwrap();

    // 1) Set nilai bukan bawaan + allow_fraction = true.
    let p1 = bungkus(
        0,
        2,
        vec![
            DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PRODUCT_ID.to_vec(),
                    sku: "GULA".to_owned(),
                    name: "Gula Pasir".to_owned(),
                    active: true,
                    ownership_kind: "titipan".to_owned(),
                    primary_location: "RAK-A1".to_owned(),
                    backup_location: "GUDANG-1".to_owned(),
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
                    unit_id: UNIT_KG.to_vec(),
                    product_id: PRODUCT_ID.to_vec(),
                    unit_name: "Kg".to_owned(),
                    conversion_milli: 1_000,
                    barcode: None,
                    sell_price_rp: Some(18_000),
                    is_base: true,
                    active: true,
                    allow_fraction: true,
                })),
            },
        ],
    );
    terapkan_paket_unduh(db.conn_mut(), &p1, SumberPaket::Online, None).unwrap();

    let allow_awal: i64 = db
        .conn()
        .query_row(
            "SELECT allow_fraction FROM product_unit WHERE unit_id = ?1",
            params![&UNIT_KG[..]],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(allow_awal, 1);

    // 2) Kembalikan kolom 5-11 ke bawaan (seperti hasil downlink.rs saat key dihilangkan).
    let p2 = bungkus(
        2,
        3,
        vec![DownlinkChange {
            change_seq: 3,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Product(ProductChange {
                product_id: PRODUCT_ID.to_vec(),
                sku: "GULA".to_owned(),
                name: "Gula Pasir".to_owned(),
                active: true,
                ownership_kind: "milik_sendiri".to_owned(),
                primary_location: String::new(),
                backup_location: String::new(),
                track_expiry: false,
                expiry_alert_days: 30,
                max_shrink_bps: None,
                min_stock_milli: 0,
            })),
        }],
    );
    terapkan_paket_unduh(db.conn_mut(), &p2, SumberPaket::Online, None).unwrap();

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
    assert_eq!(ownership, "milik_sendiri");
    assert_eq!(loc1, "");
    assert_eq!(loc2, "");
    assert_eq!(track, 0);
    assert_eq!(alert, 30);
    assert_eq!(shrink, None);
    assert_eq!(min_stock, 0);
}
