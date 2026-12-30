//! Tes PR 4a RFC-0017: `restore_epoch`, `change_token`, staging + atomic swap (`4B`),
//! guard data kosong (`ADR-0035`), dan izin tutup kasir pengguna nonaktif.

use ata_core::db::{Database, KunciDb, buka_db_memori};
use ata_core::penjualan::{
    ErrorPenjualan, InputBayarTunai, InputBuatKeranjang, InputTambahBarang, bayar_tunai,
    buat_keranjang, tambah_barang,
};
use ata_core::perintah::CashMoveCategory;
use ata_core::sesi::{
    ErrorSesi, InputBukaKasir, InputKasGerak, InputTutupKasir, buka_kasir, catat_kas, tutup_kasir,
};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    BarcodeChange, ChangeOperation, DownlinkChange, DownlinkPacket, PriceChange, ProductChange,
    RoleChange, UserChange, UserRole,
};
use ata_core::sinkron_turun::{
    ALG_ED25519, ErrorUnduh, HasilTerapStaging, HasilTerapUnduh, KODE_ERROR_RESYNC_KOSONG,
    PemverifikasiTandaTangan, SumberPaket, bungkus_paket_online, mulai_atau_ulang_unduh_ulang,
    siapkan_unduh_lanjutan, terapkan_paket_staging, terapkan_paket_unduh,
};
use rusqlite::params;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const TENANT_ID: [u8; 16] = [1; 16];
const STORE_ID: [u8; 16] = [2; 16];
const DEVICE_ID: [u8; 16] = [3; 16];
const EPOCH_1: [u8; 16] = [0x11; 16];
const EPOCH_2: [u8; 16] = [0x22; 16];
const EPOCH_3: [u8; 16] = [0x33; 16];
const TOKEN_1: [u8; 16] = [0xA1; 16];
const TOKEN_2: [u8; 16] = [0xA2; 16];
const TOKEN_3: [u8; 16] = [0xA3; 16];
const TOKEN_4: [u8; 16] = [0xA4; 16];
const USER_KASIR_1: [u8; 16] = [0x41; 16];
const USER_KASIR_2: [u8; 16] = [0x42; 16];
const PROD_1: [u8; 16] = [0x51; 16];
const PROD_2: [u8; 16] = [0x52; 16];
const WAKTU_MS: i64 = 1_760_000_000_000;

fn buka_db_siap() -> Result<Database, Box<dyn std::error::Error>> {
    let db = buka_db_memori(&KunciDb::dari_bytes([7; 32]))?;
    let head = ata_core::perintah::hash_awal(&TENANT_ID, &DEVICE_ID);
    db.conn().execute(
        "INSERT INTO device_state \
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, \
          sent_seq, durable_seq, sync_cursor, initial_sync_done) \
         VALUES (1, ?1, ?2, ?3, 'TKO01', 'KSR1', 1, ?4, 0, 0, 0, 0)",
        params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]],
    )?;
    Ok(db)
}

fn buat_paket(
    from_cursor: i64,
    next_cursor: i64,
    has_more: bool,
    epoch: &[u8],
    token: &[u8],
    changes: Vec<DownlinkChange>,
) -> DownlinkPacket {
    DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor,
        next_cursor,
        has_more,
        generated_at_ms: WAKTU_MS,
        changes,
        restore_epoch: epoch.to_vec(),
        last_change_token: token.to_vec(),
    }
}

fn ubah_produk(
    seq: i64,
    op: ChangeOperation,
    id: [u8; 16],
    sku: &str,
    name: &str,
    active: bool,
) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: op as i32,
        entity: Some(Entity::Product(ProductChange {
            product_id: id.to_vec(),
            sku: sku.to_owned(),
            name: name.to_owned(),
            active,
            ..Default::default()
        })),
    }
}

fn ubah_barcode(seq: i64, op: ChangeOperation, code: &str, product_id: [u8; 16]) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: op as i32,
        entity: Some(Entity::Barcode(BarcodeChange {
            code: code.to_owned(),
            product_id: product_id.to_vec(),
        })),
    }
}

fn ubah_harga(
    seq: i64,
    op: ChangeOperation,
    product_id: [u8; 16],
    amount_rp: i64,
) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: op as i32,
        entity: Some(Entity::Price(PriceChange {
            product_id: product_id.to_vec(),
            valid_from_ms: WAKTU_MS - 1_000,
            valid_to_ms: None,
            amount_rp,
        })),
    }
}

fn ubah_user(
    seq: i64,
    op: ChangeOperation,
    id: [u8; 16],
    name: &str,
    active: bool,
) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: op as i32,
        entity: Some(Entity::User(UserChange {
            user_id: id.to_vec(),
            name: name.to_owned(),
            pin_hash: "$argon2id$hash-uji".to_owned(),
            active,
        })),
    }
}

fn ubah_role(
    seq: i64,
    op: ChangeOperation,
    user_id: [u8; 16],
    role: UserRole,
    store_id: Vec<u8>,
) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: op as i32,
        entity: Some(Entity::Role(RoleChange {
            user_id: user_id.to_vec(),
            role: role as i32,
            store_id,
        })),
    }
}

fn buat_data_awal_lengkap(db: &mut Database) -> TestResult {
    let paket = buat_paket(
        0,
        5,
        false,
        &EPOCH_1,
        &TOKEN_1,
        vec![
            ubah_produk(
                1,
                ChangeOperation::ChangeOpUpsert,
                PROD_1,
                "SKU1",
                "Kopi Lama",
                true,
            ),
            ubah_barcode(2, ChangeOperation::ChangeOpUpsert, "8991", PROD_1),
            ubah_harga(3, ChangeOperation::ChangeOpUpsert, PROD_1, 10_000),
            ubah_user(
                4,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_1,
                "Budi",
                true,
            ),
            ubah_role(
                5,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_1,
                UserRole::Cashier,
                STORE_ID.to_vec(),
            ),
        ],
    );
    let env = bungkus_paket_online(&paket)?;
    let res = terapkan_paket_unduh(db.conn_mut(), &env, SumberPaket::Online, None)?;
    assert_eq!(
        res,
        HasilTerapUnduh::Diterapkan {
            jumlah_perubahan: 5,
            sync_cursor: 5,
            has_more: false
        }
    );
    Ok(())
}

#[test]
fn simpan_epoch_dan_token_di_setiap_halaman() -> TestResult {
    let mut db = buka_db_siap()?;
    let p1 = buat_paket(
        0,
        2,
        true,
        &EPOCH_1,
        &TOKEN_1,
        vec![
            ubah_produk(
                1,
                ChangeOperation::ChangeOpUpsert,
                PROD_1,
                "SKU1",
                "Teh",
                true,
            ),
            ubah_harga(2, ChangeOperation::ChangeOpUpsert, PROD_1, 5_000),
        ],
    );
    let env1 = bungkus_paket_online(&p1)?;
    terapkan_paket_unduh(db.conn_mut(), &env1, SumberPaket::Online, None)?;

    let req1 = siapkan_unduh_lanjutan(db.conn())?.ok_or("permintaan 1 kosong")?;
    assert_eq!(req1.cursor, 2);
    assert_eq!(req1.epoch, Some(EPOCH_1));
    assert_eq!(req1.cursor_token, Some(TOKEN_1));
    assert!(!req1.sedang_unduh_ulang);

    let p2 = buat_paket(
        2,
        3,
        false,
        &EPOCH_1,
        &TOKEN_2,
        vec![ubah_user(
            3,
            ChangeOperation::ChangeOpUpsert,
            USER_KASIR_1,
            "Budi",
            true,
        )],
    );
    let env2 = bungkus_paket_online(&p2)?;
    terapkan_paket_unduh(db.conn_mut(), &env2, SumberPaket::Online, None)?;

    let req2 = siapkan_unduh_lanjutan(db.conn())?.ok_or("permintaan 2 kosong")?;
    assert_eq!(req2.cursor, 3);
    assert_eq!(req2.epoch, Some(EPOCH_1));
    assert_eq!(req2.cursor_token, Some(TOKEN_2));
    assert!(req2.initial_sync_done);
    Ok(())
}

#[test]
fn epoch_kosong_ditolak_di_online_dan_usb() -> TestResult {
    struct VerifierUji;
    impl PemverifikasiTandaTangan for VerifierUji {
        fn verifikasi_ed25519(
            &self,
            _key_id: &[u8; 16],
            _pesan_hash: &[u8; 32],
            _signature: &[u8; 64],
        ) -> bool {
            true
        }
    }

    let mut db = buka_db_siap()?;
    let p_kosong = buat_paket(
        0,
        1,
        false,
        &[],
        &TOKEN_1,
        vec![ubah_produk(
            1,
            ChangeOperation::ChangeOpUpsert,
            PROD_1,
            "S1",
            "Air",
            true,
        )],
    );
    let env = bungkus_paket_online(&p_kosong)?;
    assert_eq!(
        terapkan_paket_unduh(db.conn_mut(), &env, SumberPaket::Online, None),
        Err(ErrorUnduh::EpochWajib)
    );

    let mut env_usb = env.clone();
    env_usb.alg_suite = ALG_ED25519;
    env_usb.key_id = vec![0x99; 16];
    env_usb.signature = vec![0x88; 64];
    assert_eq!(
        terapkan_paket_unduh(
            db.conn_mut(),
            &env_usb,
            SumberPaket::Usb,
            Some(&VerifierUji),
        ),
        Err(ErrorUnduh::EpochWajib)
    );

    let p_nol = buat_paket(
        0,
        1,
        false,
        &[0; 16],
        &TOKEN_1,
        vec![ubah_produk(
            1,
            ChangeOperation::ChangeOpUpsert,
            PROD_1,
            "S1",
            "Air",
            true,
        )],
    );
    let env_nol = bungkus_paket_online(&p_nol)?;
    assert_eq!(
        terapkan_paket_unduh(db.conn_mut(), &env_nol, SumberPaket::Online, None),
        Err(ErrorUnduh::EpochWajib)
    );
    Ok(())
}

#[test]
fn hp_lama_tanpa_epoch_memulai_unduh_ulang_dari_nol() -> TestResult {
    let db = buka_db_siap()?;
    db.conn().execute(
        "UPDATE device_state SET sync_cursor = 7, initial_sync_done = 1 WHERE one = 1",
        [],
    )?;

    let req = siapkan_unduh_lanjutan(db.conn())?.ok_or("permintaan kosong")?;
    assert!(req.sedang_unduh_ulang);
    assert_eq!(req.cursor, 0);
    assert_eq!(req.epoch, None);
    assert_eq!(req.cursor_token, None);
    Ok(())
}

#[test]
fn unduh_biasa_menolak_jika_cursor_positif_tanpa_epoch_lokal() -> TestResult {
    let mut db = buka_db_siap()?;
    db.conn().execute(
        "UPDATE device_state SET sync_cursor = 7, server_restore_epoch = NULL, initial_sync_done = 1 WHERE one = 1",
        [],
    )?;

    let p = buat_paket(
        7,
        8,
        false,
        &EPOCH_1,
        &TOKEN_1,
        vec![ubah_produk(
            8,
            ChangeOperation::ChangeOpUpsert,
            PROD_1,
            "SKU1",
            "Kopi",
            true,
        )],
    );
    let env = bungkus_paket_online(&p)?;
    assert_eq!(
        terapkan_paket_unduh(db.conn_mut(), &env, SumberPaket::Online, None),
        Err(ErrorUnduh::EpochLokalKosong)
    );

    // Pastikan cursor, epoch, dan cursor_token lokal tidak berubah, serta produk tidak masuk.
    let (cursor, epoch, token): (i64, Option<Vec<u8>>, Option<Vec<u8>>) = db.conn().query_row(
        "SELECT sync_cursor, server_restore_epoch, sync_cursor_token FROM device_state WHERE one = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    assert_eq!(cursor, 7);
    assert_eq!(epoch, None);
    assert_eq!(token, None);
    let jml_produk: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0))?;
    assert_eq!(jml_produk, 0);
    Ok(())
}

#[test]
fn unduh_biasa_menolak_epoch_berbeda() -> TestResult {
    let mut db = buka_db_siap()?;
    buat_data_awal_lengkap(&mut db)?;

    let p_beda = buat_paket(
        5,
        6,
        false,
        &EPOCH_2,
        &TOKEN_2,
        vec![ubah_produk(
            6,
            ChangeOperation::ChangeOpUpsert,
            PROD_2,
            "SKU2",
            "Gula",
            true,
        )],
    );
    let env = bungkus_paket_online(&p_beda)?;
    assert_eq!(
        terapkan_paket_unduh(db.conn_mut(), &env, SumberPaket::Online, None),
        Err(ErrorUnduh::EpochTidakCocok {
            lokal: EPOCH_1,
            diterima: EPOCH_2,
        })
    );
    Ok(())
}

#[test]
fn staging_atomic_swap_nonaktifkan_produk_dan_user_serta_jaga_transaksi() -> TestResult {
    let mut db = buka_db_siap()?;
    buat_data_awal_lengkap(&mut db)?;

    db.conn().execute(
        "UPDATE app_user SET failed_tries = 3, locked_until = ?1 WHERE user_id = ?2",
        params![WAKTU_MS + 60_000, &USER_KASIR_1[..]],
    )?;

    let buka = buka_kasir(
        &mut db,
        &InputBukaKasir {
            command_id: [0x61; 16],
            session_id: [0x60; 16],
            actor_user_id: USER_KASIR_1,
            business_date: 20261228,
            opening_cash: 100_000,
            occurred_at_ms: WAKTU_MS,
            catalog_version: 1,
        },
    )?;
    let cart_id = [0x62; 16];
    buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id,
            sale_id: [0x63; 16],
        },
    )?;
    tambah_barang(
        &mut db,
        &InputTambahBarang {
            cart_id,
            expected_revision: 1,
            product_id: PROD_1,
            qty_milli: 1_000,
            sekarang_ms: WAKTU_MS,
        },
    )?;
    let jml_cmd_awal: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM command", [], |r| r.get(0))?;

    mulai_atau_ulang_unduh_ulang(db.conn_mut(), EPOCH_2)?;

    let p1 = buat_paket(
        0,
        4,
        true,
        &EPOCH_2,
        &TOKEN_2,
        vec![
            ubah_produk(
                1,
                ChangeOperation::ChangeOpUpsert,
                PROD_2,
                "SKU2",
                "Kopi Baru",
                true,
            ),
            ubah_barcode(2, ChangeOperation::ChangeOpUpsert, "8992", PROD_2),
            ubah_barcode(3, ChangeOperation::ChangeOpUpsert, "TEMP", PROD_2),
            ubah_harga(4, ChangeOperation::ChangeOpUpsert, PROD_2, 12_000),
        ],
    );
    let env1 = bungkus_paket_online(&p1)?;
    let h1 = terapkan_paket_staging(db.conn_mut(), &env1, SumberPaket::Online, None, WAKTU_MS)?;
    assert_eq!(
        h1,
        HasilTerapStaging::HalamanDisimpan {
            jumlah_perubahan: 4,
            resync_cursor: 4,
        }
    );

    let nama_prod1: String = db.conn().query_row(
        "SELECT name FROM product WHERE product_id = ?1",
        [&PROD_1[..]],
        |r| r.get(0),
    )?;
    assert_eq!(nama_prod1, "Kopi Lama");

    let p2 = buat_paket(
        4,
        7,
        false,
        &EPOCH_2,
        &TOKEN_3,
        vec![
            ubah_barcode(5, ChangeOperation::ChangeOpDelete, "TEMP", PROD_2),
            ubah_user(
                6,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_2,
                "Siti",
                true,
            ),
            ubah_role(
                7,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_2,
                UserRole::Owner,
                Vec::new(),
            ),
        ],
    );
    let env2 = bungkus_paket_online(&p2)?;
    let h2 = terapkan_paket_staging(
        db.conn_mut(),
        &env2,
        SumberPaket::Online,
        None,
        WAKTU_MS + 100,
    )?;
    assert_eq!(
        h2,
        HasilTerapStaging::SelesaiDitukar {
            jumlah_perubahan: 3,
            sync_cursor: 7,
            server_restore_epoch: EPOCH_2,
        }
    );

    let prod1_active: i64 = db.conn().query_row(
        "SELECT active FROM product WHERE product_id = ?1",
        [&PROD_1[..]],
        |r| r.get(0),
    )?;
    assert_eq!(prod1_active, 0);

    let temp_ada: i64 = db.conn().query_row(
        "SELECT COUNT(*) FROM barcode WHERE code = 'TEMP'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(temp_ada, 0);

    let (u1_active, u1_tries, u1_lock): (i64, i64, Option<i64>) = db.conn().query_row(
        "SELECT active, failed_tries, locked_until FROM app_user WHERE user_id = ?1",
        [&USER_KASIR_1[..]],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    assert_eq!(u1_active, 0);
    assert_eq!(u1_tries, 3);
    assert_eq!(u1_lock, Some(WAKTU_MS + 60_000));

    let u2_role: String = db.conn().query_row(
        "SELECT role FROM app_user WHERE user_id = ?1",
        [&USER_KASIR_2[..]],
        |r| r.get(0),
    )?;
    assert_eq!(u2_role, "owner");

    let jml_cmd_akhir: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM command", [], |r| r.get(0))?;
    assert_eq!(jml_cmd_akhir, jml_cmd_awal);
    let req_akhir = siapkan_unduh_lanjutan(db.conn())?.ok_or("req akhir kosong")?;
    assert!(!req_akhir.sedang_unduh_ulang);
    assert_eq!(req_akhir.cursor, 7);
    assert_eq!(req_akhir.epoch, Some(EPOCH_2));
    assert_eq!(req_akhir.cursor_token, Some(TOKEN_3));

    let staging_produk: i64 =
        db.conn()
            .query_row("SELECT COUNT(*) FROM sync_staging_product", [], |r| {
                r.get(0)
            })?;
    assert_eq!(staging_produk, 0);

    let pemilik_shift: Vec<u8> = db.conn().query_row(
        "SELECT cashier_id FROM cash_session WHERE session_id = ?1",
        [&buka.session_id[..]],
        |r| r.get(0),
    )?;
    assert_eq!(pemilik_shift, USER_KASIR_1.to_vec());
    Ok(())
}

#[test]
fn restore_dua_kali_di_tengah_staging_ulang_bersih_dari_nol() -> TestResult {
    let mut db = buka_db_siap()?;
    buat_data_awal_lengkap(&mut db)?;

    mulai_atau_ulang_unduh_ulang(db.conn_mut(), EPOCH_2)?;
    let p1 = buat_paket(
        0,
        1,
        true,
        &EPOCH_2,
        &TOKEN_2,
        vec![ubah_produk(
            1,
            ChangeOperation::ChangeOpUpsert,
            PROD_2,
            "OLD",
            "Produk Epoch 2",
            true,
        )],
    );
    terapkan_paket_staging(
        db.conn_mut(),
        &bungkus_paket_online(&p1)?,
        SumberPaket::Online,
        None,
        WAKTU_MS,
    )?;

    let p_e3 = buat_paket(0, 1, true, &EPOCH_3, &TOKEN_3, vec![]);
    assert_eq!(
        terapkan_paket_staging(
            db.conn_mut(),
            &bungkus_paket_online(&p_e3)?,
            SumberPaket::Online,
            None,
            WAKTU_MS
        ),
        Err(ErrorUnduh::EpochTidakCocok {
            lokal: EPOCH_2,
            diterima: EPOCH_3,
        })
    );

    mulai_atau_ulang_unduh_ulang(db.conn_mut(), EPOCH_3)?;
    let req = siapkan_unduh_lanjutan(db.conn())?.ok_or("req kosong")?;
    assert!(req.sedang_unduh_ulang);
    assert_eq!(req.cursor, 0);
    assert_eq!(req.epoch, Some(EPOCH_3));
    let staging_produk: i64 =
        db.conn()
            .query_row("SELECT COUNT(*) FROM sync_staging_product", [], |r| {
                r.get(0)
            })?;
    assert_eq!(staging_produk, 0);
    Ok(())
}

#[test]
fn resync_tanpa_barang_aktif_atau_pengguna_aktif_ditolak_dan_masuk_backoff() -> TestResult {
    let mut db = buka_db_siap()?;
    buat_data_awal_lengkap(&mut db)?;

    mulai_atau_ulang_unduh_ulang(db.conn_mut(), EPOCH_2)?;
    let p_tanpa_barang = buat_paket(
        0,
        2,
        false,
        &EPOCH_2,
        &TOKEN_2,
        vec![
            ubah_user(
                1,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_1,
                "Budi",
                true,
            ),
            ubah_role(
                2,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_1,
                UserRole::Cashier,
                STORE_ID.to_vec(),
            ),
        ],
    );
    let hasil = terapkan_paket_staging(
        db.conn_mut(),
        &bungkus_paket_online(&p_tanpa_barang)?,
        SumberPaket::Online,
        None,
        WAKTU_MS,
    )?;
    match hasil {
        HasilTerapStaging::DitolakKosong {
            next_retry_at_ms, ..
        } => {
            assert!(next_retry_at_ms > WAKTU_MS);
        }
        other => {
            return Err(format!("seharusnya DitolakKosong, dapat {other:?}").into());
        }
    }

    let err_db: Option<String> = db.conn().query_row(
        "SELECT downlink_last_error_code FROM device_state WHERE one = 1",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(err_db.as_deref(), Some(KODE_ERROR_RESYNC_KOSONG));
    let prod1_active: i64 = db.conn().query_row(
        "SELECT active FROM product WHERE product_id = ?1",
        [&PROD_1[..]],
        |r| r.get(0),
    )?;
    assert_eq!(prod1_active, 1);

    let p_tanpa_peran = buat_paket(
        0,
        2,
        false,
        &EPOCH_2,
        &TOKEN_4,
        vec![
            ubah_produk(
                1,
                ChangeOperation::ChangeOpUpsert,
                PROD_2,
                "SKU2",
                "Teh",
                true,
            ),
            ubah_user(
                2,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_2,
                "Siti",
                true,
            ),
        ],
    );
    let hasil2 = terapkan_paket_staging(
        db.conn_mut(),
        &bungkus_paket_online(&p_tanpa_peran)?,
        SumberPaket::Online,
        None,
        WAKTU_MS + 10_000,
    )?;
    assert!(matches!(hasil2, HasilTerapStaging::DitolakKosong { .. }));
    let prod1_masih_aktif: i64 = db.conn().query_row(
        "SELECT active FROM product WHERE product_id = ?1",
        [&PROD_1[..]],
        |r| r.get(0),
    )?;
    assert_eq!(prod1_masih_aktif, 1);
    Ok(())
}

#[test]
fn pengguna_nonaktif_dilarang_jual_kas_buka_shift_tutup_shift_lain_hanya_boleh_tutup_shift_sendiri()
-> TestResult {
    let mut db = buka_db_siap()?;
    buat_data_awal_lengkap(&mut db)?;

    let p_user2 = buat_paket(
        5,
        7,
        false,
        &EPOCH_1,
        &TOKEN_2,
        vec![
            ubah_user(
                6,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_2,
                "Siti",
                true,
            ),
            ubah_role(
                7,
                ChangeOperation::ChangeOpUpsert,
                USER_KASIR_2,
                UserRole::Cashier,
                STORE_ID.to_vec(),
            ),
        ],
    );
    terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&p_user2)?,
        SumberPaket::Online,
        None,
    )?;

    buka_kasir(
        &mut db,
        &InputBukaKasir {
            command_id: [0x71; 16],
            session_id: [0x70; 16],
            actor_user_id: USER_KASIR_1,
            business_date: 20261228,
            opening_cash: 50_000,
            occurred_at_ms: WAKTU_MS,
            catalog_version: 1,
        },
    )?;
    let cart_id = [0x72; 16];
    buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id,
            sale_id: [0x79; 16],
        },
    )?;
    tambah_barang(
        &mut db,
        &InputTambahBarang {
            cart_id,
            expected_revision: 1,
            product_id: PROD_1,
            qty_milli: 1_000,
            sekarang_ms: WAKTU_MS,
        },
    )?;

    let p_nonaktif = buat_paket(
        7,
        8,
        false,
        &EPOCH_1,
        &TOKEN_3,
        vec![ubah_user(
            8,
            ChangeOperation::ChangeOpUpsert,
            USER_KASIR_1,
            "Budi",
            false,
        )],
    );
    terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&p_nonaktif)?,
        SumberPaket::Online,
        None,
    )?;

    // 1. Bayar keranjang yang sedang berjalan ditolak.
    let err_bayar = bayar_tunai(
        &mut db,
        &InputBayarTunai {
            command_id: [0x73; 16],
            payment_id: [0x7A; 16],
            print_job_id: [0x7B; 16],
            cart_id,
            actor_user_id: USER_KASIR_1,
            expected_revision: 2,
            paid: 10_000,
            occurred_at_ms: WAKTU_MS + 100,
            catalog_version: 1,
        },
    )
    .err()
    .ok_or("bayar_tunai seharusnya ditolak")?;
    assert!(matches!(
        err_bayar,
        ErrorPenjualan::Sesi(ErrorSesi::AkunNonaktif)
    ));

    // 2. Kas masuk/keluar ditolak.
    let err_kas = catat_kas(
        &mut db,
        &InputKasGerak {
            command_id: [0x74; 16],
            movement_id: [0x7C; 16],
            actor_user_id: USER_KASIR_1,
            amount: -5_000,
            category: CashMoveCategory::Lainnya,
            reason: "Uji".to_owned(),
            occurred_at_ms: WAKTU_MS + 200,
            catalog_version: 1,
        },
    )
    .err()
    .ok_or("catat_kas seharusnya ditolak")?;
    assert!(matches!(err_kas, ErrorSesi::AkunNonaktif));

    // 3. Tutup shift milik USER_KASIR_1 oleh USER_KASIR_1 (nonaktif) DIIZINKAN.
    let hasil_tutup = tutup_kasir(
        &mut db,
        &InputTutupKasir {
            command_id: [0x75; 16],
            actor_user_id: USER_KASIR_1,
            counted_cash: 50_000,
            deposited_cash: 0,
            occurred_at_ms: WAKTU_MS + 300,
            catalog_version: 1,
        },
    )?;
    assert_eq!(hasil_tutup.expected_cash, 50_000);

    // 4. Membuka shift baru oleh pengguna nonaktif ditolak.
    let err_buka = buka_kasir(
        &mut db,
        &InputBukaKasir {
            command_id: [0x76; 16],
            session_id: [0x7D; 16],
            actor_user_id: USER_KASIR_1,
            business_date: 20261229,
            opening_cash: 50_000,
            occurred_at_ms: WAKTU_MS + 400,
            catalog_version: 1,
        },
    )
    .err()
    .ok_or("buka_kasir seharusnya ditolak")?;
    assert!(matches!(err_buka, ErrorSesi::AkunNonaktif));

    // 5. USER_KASIR_2 (masih aktif) membuka shift, lalu USER_KASIR_1 (nonaktif) mencoba menutup shift orang lain -> DITOLAK.
    buka_kasir(
        &mut db,
        &InputBukaKasir {
            command_id: [0x77; 16],
            session_id: [0x7E; 16],
            actor_user_id: USER_KASIR_2,
            business_date: 20261229,
            opening_cash: 75_000,
            occurred_at_ms: WAKTU_MS + 500,
            catalog_version: 1,
        },
    )?;
    let err_tutup_lain = tutup_kasir(
        &mut db,
        &InputTutupKasir {
            command_id: [0x78; 16],
            actor_user_id: USER_KASIR_1,
            counted_cash: 75_000,
            deposited_cash: 0,
            occurred_at_ms: WAKTU_MS + 600,
            catalog_version: 1,
        },
    )
    .err()
    .ok_or("tutup_kasir shift orang lain seharusnya ditolak")?;
    assert!(matches!(err_tutup_lain, ErrorSesi::AkunNonaktif));
    Ok(())
}
