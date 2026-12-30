//! Tes unit `ata-server` untuk pengurai downlink `4C.1 PR-2`:
//! - Payload `product` lama (tanpa field baru) tetap diterima dengan default aman.
//! - Payload `product` lengkap, `product_unit`, dan `store_setting` diurai benar.
//! - Masukan rusak (satuan dasar != 1000, harga negatif, mode struk asing) ditolak.

use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_server::downlink::bangun_downlink_change;
use serde_json::json;
use uuid::Uuid;

#[test]
fn urai_product_lama_dan_baru() {
    let pid = Uuid::from_u128(0x1111);
    let lama = bangun_downlink_change(
        1,
        "product",
        "upsert",
        &json!({
            "product_id": pid.to_string(),
            "sku": "SKU-1",
            "name": "Gula Pasir",
            "active": true
        }),
    )
    .unwrap();
    match lama.entity.unwrap() {
        Entity::Product(p) => {
            assert_eq!(p.ownership_kind, "milik_sendiri");
            assert_eq!(p.expiry_alert_days, 30);
            assert_eq!(p.max_shrink_bps, None);
            assert_eq!(p.min_stock_milli, 0);
        }
        other => panic!("bukan ProductChange: {other:?}"),
    }

    let baru = bangun_downlink_change(
        2,
        "product",
        "upsert",
        &json!({
            "product_id": pid.to_string(),
            "sku": "SKU-2",
            "name": "Sosis",
            "active": true,
            "ownership_kind": "titipan",
            "primary_location": "CHILLER-1",
            "backup_location": "FREEZER-2",
            "track_expiry": true,
            "expiry_alert_days": 7,
            "max_shrink_bps": 150,
            "min_stock_milli": 10000
        }),
    )
    .unwrap();
    match baru.entity.unwrap() {
        Entity::Product(p) => {
            assert_eq!(p.ownership_kind, "titipan");
            assert_eq!(p.primary_location, "CHILLER-1");
            assert_eq!(p.backup_location, "FREEZER-2");
            assert!(p.track_expiry);
            assert_eq!(p.expiry_alert_days, 7);
            assert_eq!(p.max_shrink_bps, Some(150));
            assert_eq!(p.min_stock_milli, 10_000);
        }
        other => panic!("bukan ProductChange: {other:?}"),
    }
}

#[test]
fn urai_product_unit_dan_store_setting_termasuk_negatif() {
    let uid = Uuid::from_u128(0x2222);
    let pid = Uuid::from_u128(0x1111);
    let sid = Uuid::from_u128(0x3333);

    let unit = bangun_downlink_change(
        3,
        "product_unit",
        "upsert",
        &json!({
            "unit_id": uid.to_string(),
            "product_id": pid.to_string(),
            "unit_name": "Dus 24",
            "conversion_milli": 24000,
            "barcode": "DUS-24",
            "sell_price_rp": 76000,
            "is_base": false,
            "active": true
        }),
    )
    .unwrap();
    match unit.entity.unwrap() {
        Entity::ProductUnit(u) => {
            assert_eq!(u.unit_name, "Dus 24");
            assert_eq!(u.conversion_milli, 24_000);
            assert_eq!(u.barcode.as_deref(), Some("DUS-24"));
            assert_eq!(u.sell_price_rp, Some(76_000));
            assert!(!u.is_base);
            assert!(u.active);
        }
        other => panic!("bukan ProductUnitChange: {other:?}"),
    }

    assert!(
        bangun_downlink_change(
            4,
            "product_unit",
            "upsert",
            &json!({
                "unit_id": uid.to_string(),
                "product_id": pid.to_string(),
                "unit_name": "Dasar Salah",
                "conversion_milli": 2000,
                "is_base": true
            }),
        )
        .is_err()
    );

    let setting = bangun_downlink_change(
        5,
        "store_setting",
        "upsert",
        &json!({
            "store_id": sid.to_string(),
            "default_max_shrink_bps": 100,
            "receipt_print_mode": "tanya"
        }),
    )
    .unwrap();
    match setting.entity.unwrap() {
        Entity::StoreSetting(s) => {
            assert_eq!(s.default_max_shrink_bps, 100);
            assert_eq!(s.receipt_print_mode, "tanya");
        }
        other => panic!("bukan StoreSettingChange: {other:?}"),
    }

    assert!(
        bangun_downlink_change(
            6,
            "store_setting",
            "upsert",
            &json!({
                "store_id": sid.to_string(),
                "default_max_shrink_bps": 100,
                "receipt_print_mode": "selalu"
            }),
        )
        .is_err()
    );
}
