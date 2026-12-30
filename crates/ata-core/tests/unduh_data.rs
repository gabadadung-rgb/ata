//! Tes unit dan adversarial lokal untuk sinkronisasi arah turun (`ata-core`).
//!
//! Acuan: `docs/rfc/RFC-0011-unduh-data-kasir.md`, `docs/adr/ADR-0020-unduh-data-kasir.md`,
//! dan `docs/adr/ADR-0018-kewajiban-tes-adversarial.md`.

use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    BarcodeChange, ChangeOperation, DownlinkChange, DownlinkEnvelope, DownlinkPacket, PriceChange,
    ProductChange, RoleChange, UserChange, UserRole,
};
use ata_core::sinkron_turun::{
    ALG_ED25519, BATAS_MAKS_PERUBAHAN_PAKET, ErrorUnduh, HasilTerapUnduh, PemverifikasiTandaTangan,
    SumberPaket, VERSI_FORMAT_UNDUH, bungkus_paket_online, hitung_hash_paket, terapkan_paket_unduh,
    terapkan_paket_unduh_bytes,
};
use prost::Message;
use rusqlite::params;
use tempfile::tempdir;

const TENANT_A: [u8; 16] = [1u8; 16];
const TENANT_B: [u8; 16] = [2u8; 16];
const STORE_A: [u8; 16] = [10u8; 16];
const STORE_B: [u8; 16] = [20u8; 16];
const DEVICE_A: [u8; 16] = [30u8; 16];
const PROD_1: [u8; 16] = [40u8; 16];
const USER_1: [u8; 16] = [50u8; 16];
const KEY_1: [u8; 16] = [60u8; 16];

struct VerifierTes {
    terima: bool,
}

impl PemverifikasiTandaTangan for VerifierTes {
    fn verifikasi_ed25519(
        &self,
        key_id: &[u8; 16],
        _pesan_hash: &[u8; 32],
        signature: &[u8; 64],
    ) -> bool {
        self.terima && key_id == &KEY_1 && signature == &[0xAAu8; 64]
    }
}

fn siapkan_db() -> Result<(tempfile::TempDir, Database), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("kasir.db");
    let kunci = KunciDb::dari_bytes([0x42u8; 32]);
    let db = buka_db(&path, &kunci)?;
    db.conn().execute(
        "INSERT INTO device_state \
           (one, tenant_id, store_id, device_id, device_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor, store_code) \
         VALUES (1, ?1, ?2, ?3, 'K01', 1, X'00', 0, 0, 0, 'T01')",
        params![TENANT_A.as_slice(), STORE_A.as_slice(), DEVICE_A.as_slice()],
    )?;
    Ok((dir, db))
}

fn baca_cursor(db: &Database) -> Result<i64, Box<dyn std::error::Error>> {
    let cursor = db.conn().query_row(
        "SELECT sync_cursor FROM device_state WHERE one = 1",
        [],
        |r| r.get(0),
    )?;
    Ok(cursor)
}

fn buat_paket_awal() -> DownlinkPacket {
    DownlinkPacket {
        tenant_id: TENANT_A.to_vec(),
        store_id: STORE_A.to_vec(),
        from_cursor: 0,
        next_cursor: 5,
        has_more: false,
        generated_at_ms: 1_766_700_000_000,
        restore_epoch: vec![0x11; 16],
        last_change_token: vec![0xA1; 16],
        changes: vec![
            DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PROD_1.to_vec(),
                    sku: "SKU-001".to_owned(),
                    name: "Beras 5kg".to_owned(),
                    active: true,
                    ..Default::default()
                })),
            },
            DownlinkChange {
                change_seq: 2,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Barcode(BarcodeChange {
                    code: "8991234567890".to_owned(),
                    product_id: PROD_1.to_vec(),
                })),
            },
            DownlinkChange {
                change_seq: 3,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Price(PriceChange {
                    product_id: PROD_1.to_vec(),
                    valid_from_ms: 1_766_700_000_000,
                    valid_to_ms: None,
                    amount_rp: 75_000,
                })),
            },
            DownlinkChange {
                change_seq: 4,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::User(UserChange {
                    user_id: USER_1.to_vec(),
                    name: "Budi".to_owned(),
                    pin_hash: "$argon2id$v=19$m=19456,t=2,p=1$dummy$dummy".to_owned(),
                    active: true,
                })),
            },
            DownlinkChange {
                change_seq: 5,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Role(RoleChange {
                    user_id: USER_1.to_vec(),
                    role: UserRole::Supervisor as i32,
                    store_id: STORE_A.to_vec(),
                })),
            },
        ],
    }
}

#[test]
fn terapkan_paket_online_dan_idempoten() {
    let (_dir, mut db) = siapkan_db().unwrap();
    let paket = buat_paket_awal();
    let amplop = bungkus_paket_online(&paket).unwrap();

    let hasil = terapkan_paket_unduh(db.conn_mut(), &amplop, SumberPaket::Online, None).unwrap();
    assert_eq!(
        hasil,
        HasilTerapUnduh::Diterapkan {
            jumlah_perubahan: 5,
            sync_cursor: 5,
            has_more: false,
        }
    );
    assert_eq!(baca_cursor(&db).unwrap(), 5);

    let (sku, nama, aktif): (String, String, i64) = db
        .conn()
        .query_row(
            "SELECT sku, name, active FROM product WHERE product_id = ?1",
            params![PROD_1.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(sku, "SKU-001");
    assert_eq!(nama, "Beras 5kg");
    assert_eq!(aktif, 1);

    let harga: i64 = db
        .conn()
        .query_row(
            "SELECT amount FROM price WHERE product_id = ?1",
            params![PROD_1.as_slice()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(harga, 75_000);

    let peran: String = db
        .conn()
        .query_row(
            "SELECT role FROM app_user WHERE user_id = ?1",
            params![USER_1.as_slice()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(peran, "supervisor");

    // Terapkan ulang paket yang sama harus idempoten (tidak error, tidak menggandakan).
    let hasil2 = terapkan_paket_unduh(db.conn_mut(), &amplop, SumberPaket::Online, None).unwrap();
    assert_eq!(hasil2, HasilTerapUnduh::SudahDiterapkan { sync_cursor: 5 });
    assert_eq!(baca_cursor(&db).unwrap(), 5);
}

#[test]
fn gagal_satu_baris_rollback_semua_dan_cursor_tidak_maju() {
    let (_dir, mut db) = siapkan_db().unwrap();
    let mut paket = buat_paket_awal();
    // Sisipkan harga negatif di perubahan ke-6 -> wajib rollback seluruh transaksi!
    paket.next_cursor = 6;
    paket.changes.push(DownlinkChange {
        change_seq: 6,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::Price(PriceChange {
            product_id: PROD_1.to_vec(),
            valid_from_ms: 1_766_700_000_001,
            valid_to_ms: None,
            amount_rp: -500,
        })),
    });
    let amplop = bungkus_paket_online(&paket).unwrap();

    let err = terapkan_paket_unduh(db.conn_mut(), &amplop, SumberPaket::Online, None).unwrap_err();
    assert!(matches!(err, ErrorUnduh::PaketTidakKonsisten(_)));
    assert_eq!(baca_cursor(&db).unwrap(), 0);

    let jumlah_produk: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM product", [], |r| r.get(0))
        .unwrap();
    assert_eq!(jumlah_produk, 0);
}

#[test]
fn tolak_cursor_melompat_dan_lintas_tenant_atau_toko() {
    let (_dir, mut db) = siapkan_db().unwrap();

    let mut lompat = buat_paket_awal();
    lompat.from_cursor = 10;
    lompat.next_cursor = 15;
    for (i, c) in lompat.changes.iter_mut().enumerate() {
        c.change_seq = 11 + i as i64;
    }
    let err = terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&lompat).unwrap(),
        SumberPaket::Online,
        None,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ErrorUnduh::CursorMelompat {
            lokal: 0,
            diterima: 10
        }
    ));

    let mut beda_tenant = buat_paket_awal();
    beda_tenant.tenant_id = TENANT_B.to_vec();
    let err = terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&beda_tenant).unwrap(),
        SumberPaket::Online,
        None,
    )
    .unwrap_err();
    assert_eq!(err, ErrorUnduh::TenantTidakCocok);

    let mut beda_toko = buat_paket_awal();
    beda_toko.store_id = STORE_B.to_vec();
    let err = terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&beda_toko).unwrap(),
        SumberPaket::Online,
        None,
    )
    .unwrap_err();
    assert_eq!(err, ErrorUnduh::TokoTidakCocok);
}

#[test]
fn paket_usb_fail_closed_tanpa_tanda_tangan_atau_hash_rusak() {
    let (_dir, mut db) = siapkan_db().unwrap();
    let paket = buat_paket_awal();
    let amplop_online = bungkus_paket_online(&paket).unwrap();

    // Tanpa tanda tangan harus ditolak untuk sumber USB.
    let err =
        terapkan_paket_unduh(db.conn_mut(), &amplop_online, SumberPaket::Usb, None).unwrap_err();
    assert_eq!(err, ErrorUnduh::TandaTanganWajib);

    // Buat amplop bertanda tangan valid (mock verifier).
    let payload = paket.encode_to_vec();
    let hash = hitung_hash_paket(VERSI_FORMAT_UNDUH, &payload);
    let mut amplop_usb = DownlinkEnvelope {
        format_version: VERSI_FORMAT_UNDUH,
        payload,
        payload_hash: hash.to_vec(),
        alg_suite: ALG_ED25519,
        key_id: KEY_1.to_vec(),
        signature: vec![0xAAu8; 64],
    };

    // Tanpa verifier tetap ditolak.
    let err = terapkan_paket_unduh(db.conn_mut(), &amplop_usb, SumberPaket::Usb, None).unwrap_err();
    assert_eq!(err, ErrorUnduh::TandaTanganWajib);

    // Verifier menolak tanda tangan.
    let err = terapkan_paket_unduh(
        db.conn_mut(),
        &amplop_usb,
        SumberPaket::Usb,
        Some(&VerifierTes { terima: false }),
    )
    .unwrap_err();
    assert_eq!(err, ErrorUnduh::TandaTanganTidakValid);

    // Ubah satu byte payload -> hash tidak cocok.
    amplop_usb.payload[0] ^= 0x01;
    let err = terapkan_paket_unduh(
        db.conn_mut(),
        &amplop_usb,
        SumberPaket::Usb,
        Some(&VerifierTes { terima: true }),
    )
    .unwrap_err();
    assert_eq!(err, ErrorUnduh::HashTidakCocok);

    // Kembalikan byte -> diterima.
    amplop_usb.payload[0] ^= 0x01;
    let hasil = terapkan_paket_unduh(
        db.conn_mut(),
        &amplop_usb,
        SumberPaket::Usb,
        Some(&VerifierTes { terima: true }),
    )
    .unwrap();
    assert!(matches!(hasil, HasilTerapUnduh::Diterapkan { .. }));
    assert_eq!(baca_cursor(&db).unwrap(), 5);
}

#[test]
fn update_pengguna_tidak_mereset_failed_tries_dan_pencabutan_peran_akurat() {
    let (_dir, mut db) = siapkan_db().unwrap();
    let amplop1 = bungkus_paket_online(&buat_paket_awal()).unwrap();
    terapkan_paket_unduh(db.conn_mut(), &amplop1, SumberPaket::Online, None).unwrap();

    // Simulasikan PIN salah 3 kali & terkunci lokal.
    db.conn()
        .execute(
            "UPDATE app_user SET failed_tries = 3, locked_until = 9999999 WHERE user_id = ?1",
            params![USER_1.as_slice()],
        )
        .unwrap();

    // Tambah peran manager (lebih tinggi) + update nama pengguna.
    let paket2 = DownlinkPacket {
        tenant_id: TENANT_A.to_vec(),
        store_id: STORE_A.to_vec(),
        from_cursor: 5,
        next_cursor: 7,
        has_more: false,
        generated_at_ms: 1_766_700_000_010,
        restore_epoch: vec![0x11; 16],
        last_change_token: vec![0xA1; 16],
        changes: vec![
            DownlinkChange {
                change_seq: 6,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::User(UserChange {
                    user_id: USER_1.to_vec(),
                    name: "Budi Santoso".to_owned(),
                    pin_hash: "$argon2id$v=19$m=19456,t=2,p=1$dummy$dummy".to_owned(),
                    active: true,
                })),
            },
            DownlinkChange {
                change_seq: 7,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Role(RoleChange {
                    user_id: USER_1.to_vec(),
                    role: UserRole::Manager as i32,
                    store_id: Vec::new(), // semua toko
                })),
            },
        ],
    };
    terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&paket2).unwrap(),
        SumberPaket::Online,
        None,
    )
    .unwrap();

    let (nama, peran, tries, locked): (String, String, i64, Option<i64>) = db
        .conn()
        .query_row(
            "SELECT name, role, failed_tries, locked_until FROM app_user WHERE user_id = ?1",
            params![USER_1.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(nama, "Budi Santoso");
    assert_eq!(peran, "manager");
    assert_eq!(tries, 3);
    assert_eq!(locked, Some(9999999));

    // Cabut peran manager -> otomatis turun kembali ke supervisor.
    let paket3 = DownlinkPacket {
        tenant_id: TENANT_A.to_vec(),
        store_id: STORE_A.to_vec(),
        from_cursor: 7,
        next_cursor: 8,
        has_more: false,
        generated_at_ms: 1_766_700_000_020,
        restore_epoch: vec![0x11; 16],
        last_change_token: vec![0xA1; 16],
        changes: vec![DownlinkChange {
            change_seq: 8,
            operation: ChangeOperation::ChangeOpDelete as i32,
            entity: Some(Entity::Role(RoleChange {
                user_id: USER_1.to_vec(),
                role: UserRole::Manager as i32,
                store_id: Vec::new(),
            })),
        }],
    };
    terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&paket3).unwrap(),
        SumberPaket::Online,
        None,
    )
    .unwrap();
    let peran_setelah: String = db
        .conn()
        .query_row(
            "SELECT role FROM app_user WHERE user_id = ?1",
            params![USER_1.as_slice()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(peran_setelah, "supervisor");
}

#[test]
fn tolak_masukan_rusak_ekstrem_dan_batas_jumlah_perubahan() {
    let (_dir, mut db) = siapkan_db().unwrap();

    // Byte Protobuf acak / terpotong.
    let err = terapkan_paket_unduh_bytes(
        db.conn_mut(),
        &[0xFF, 0xFF, 0x01, 0x02],
        SumberPaket::Online,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, ErrorUnduh::FormatRusak(_)));

    // Versi tidak didukung.
    let mut amplop = bungkus_paket_online(&buat_paket_awal()).unwrap();
    amplop.format_version = 99;
    let err = terapkan_paket_unduh(db.conn_mut(), &amplop, SumberPaket::Online, None).unwrap_err();
    assert_eq!(err, ErrorUnduh::VersiTidakDidukung(99));

    // Lebih dari BATAS_MAKS_PERUBAHAN_PAKET perubahan.
    let mut changes = Vec::with_capacity(BATAS_MAKS_PERUBAHAN_PAKET + 1);
    for i in 1..=(BATAS_MAKS_PERUBAHAN_PAKET + 1) {
        changes.push(DownlinkChange {
            change_seq: i as i64,
            operation: ChangeOperation::ChangeOpDelete as i32,
            entity: Some(Entity::Barcode(BarcodeChange {
                code: format!("BC-{i}"),
                product_id: PROD_1.to_vec(),
            })),
        });
    }
    let paket_besar = DownlinkPacket {
        tenant_id: TENANT_A.to_vec(),
        store_id: STORE_A.to_vec(),
        from_cursor: 0,
        next_cursor: (BATAS_MAKS_PERUBAHAN_PAKET + 1) as i64,
        has_more: false,
        generated_at_ms: 1_766_700_000_000,
        restore_epoch: vec![0x11; 16],
        last_change_token: vec![0xA1; 16],
        changes,
    };
    let err = terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&paket_besar).unwrap(),
        SumberPaket::Online,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, ErrorUnduh::UkuranMelebihiBatas { .. }));
}

#[test]
fn tombstone_produk_dan_harga_i64_max() {
    let (_dir, mut db) = siapkan_db().unwrap();
    terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&buat_paket_awal()).unwrap(),
        SumberPaket::Online,
        None,
    )
    .unwrap();

    let paket2 = DownlinkPacket {
        tenant_id: TENANT_A.to_vec(),
        store_id: STORE_A.to_vec(),
        from_cursor: 5,
        next_cursor: 7,
        has_more: false,
        generated_at_ms: 1_766_700_000_100,
        restore_epoch: vec![0x11; 16],
        last_change_token: vec![0xA1; 16],
        changes: vec![
            DownlinkChange {
                change_seq: 6,
                operation: ChangeOperation::ChangeOpDelete as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PROD_1.to_vec(),
                    sku: "SKU-001".to_owned(),
                    name: "Beras 5kg".to_owned(),
                    active: false,
                    ..Default::default()
                })),
            },
            DownlinkChange {
                change_seq: 7,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Price(PriceChange {
                    product_id: PROD_1.to_vec(),
                    valid_from_ms: 1_766_700_000_200,
                    valid_to_ms: None,
                    amount_rp: i64::MAX,
                })),
            },
        ],
    };
    terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&paket2).unwrap(),
        SumberPaket::Online,
        None,
    )
    .unwrap();

    let aktif: i64 = db
        .conn()
        .query_row(
            "SELECT active FROM product WHERE product_id = ?1",
            params![PROD_1.as_slice()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(aktif, 0);

    let max_price: i64 = db
        .conn()
        .query_row(
            "SELECT amount FROM price WHERE valid_from = 1766700000200",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(max_price, i64::MAX);
}
