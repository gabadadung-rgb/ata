//! Tes integrasi `4P.2 PR-4`: `ServerEncKeyChange` pada jalur downlink normal & staging
//! serta gerbang *trust anchor* Ed25519 di `ata-core`.
//!
//! Memastikan:
//! - Kunci publik v2 yang sah diterima, disimpan `active = 1`, dan lolos verifikasi ulang.
//! - Rotasi `delete` kunci lama sebelum `upsert` kunci baru lolos indeks unik `active = 1`.
//! - Bila *trust anchor* belum ada, seluruh paket (termasuk perubahan produk sebelum kunci)
//!   di-*rollback* dan `sync_cursor` tidak maju (`ErrorUnduh::TrustAnchorBelumAda`).
//! - Kunci yang ditandatangani sah untuk tenant lain (tenant B) **ditolak** di HP tenant A
//!   karena pembanding wajib memakai `device_state.tenant_id` (bukan header paket).
//! - Tanda tangan palsu atau `alg_suite` diubah ditolak dan cursor tidak maju.
//! - Jalur staging unduh ulang menyimpan kunci ke `sync_staging_server_enc_key` lalu menukarnya
//!   secara atomik ke `server_enc_public_key`.

use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::enkripsi_offline::{KunciPrivatServer, KunciPublikServer, KunciPublikServerBertanda};
use ata_core::kunci_server_lokal::{
    muat_kunci_publik_aktif_terverifikasi, muat_trust_anchor, simpan_trust_anchor,
};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    ChangeOperation, DownlinkChange, DownlinkPacket, ProductChange, RoleChange, ServerEncKeyChange,
    UserChange, UserRole,
};
use ata_core::sinkron_turun::{
    ErrorUnduh, HasilTerapStaging, HasilTerapUnduh, IdentitasPerangkatBaru, SumberPaket,
    bungkus_paket_online_bytes, mulai_atau_ulang_unduh_ulang, simpan_identitas_perangkat,
    terapkan_paket_staging_bytes, terapkan_paket_unduh_bytes,
};
use ed25519_dalek::{Signer, SigningKey};
use tempfile::tempdir;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const TENANT_A: [u8; 16] = [0x11; 16];
const TENANT_B: [u8; 16] = [0x22; 16];
const STORE_A: [u8; 16] = [0x33; 16];
const DEVICE_A: [u8; 16] = [0x44; 16];
const EPOCH_1: [u8; 16] = [0x55; 16];

fn buat_db_terdaftar() -> TestResult<(tempfile::TempDir, Database)> {
    let dir = tempdir()?;
    let path = dir.path().join("ata.db");
    let mut db = buka_db(&path, &KunciDb::dari_bytes([0xAB; 32]))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_A,
            store_id: STORE_A,
            device_id: DEVICE_A,
            store_code: "TKA".to_owned(),
            device_code: "KSR01".to_owned(),
        },
    )?;
    Ok((dir, db))
}

fn buat_kunci_bertanda_v2(
    seed: &[u8; 32],
    tenant_id: [u8; 16],
    alg_suite: u32,
    enc_key_id: [u8; 16],
) -> TestResult<(ServerEncKeyChange, [u8; 32])> {
    let sk = SigningKey::from_bytes(seed);
    let vk = sk.verifying_key().to_bytes();
    let (pub_k, _priv_k) = KunciPrivatServer::buat_pasangan(enc_key_id)?;
    let payload = KunciPublikServerBertanda::payload_tanda_tangan(&tenant_id, alg_suite, &pub_k);
    let sig = sk.sign(&payload).to_bytes();
    let proto = ServerEncKeyChange {
        enc_key_id: enc_key_id.to_vec(),
        alg_suite,
        x25519_pub: pub_k.x25519_pub.to_vec(),
        mlkem768_pub: pub_k.mlkem768_pub,
        signature_ed25519: sig.to_vec(),
    };
    Ok((proto, vk))
}

fn bungkus_amplop(
    tenant_id: [u8; 16],
    from_cursor: i64,
    next_cursor: i64,
    has_more: bool,
    changes: Vec<DownlinkChange>,
) -> TestResult<Vec<u8>> {
    let paket = DownlinkPacket {
        tenant_id: tenant_id.to_vec(),
        store_id: STORE_A.to_vec(),
        from_cursor,
        next_cursor,
        has_more,
        generated_at_ms: 1_700_000_000_000,
        changes,
        restore_epoch: EPOCH_1.to_vec(),
        last_change_token: vec![0x99; 16],
    };
    Ok(bungkus_paket_online_bytes(&paket)?)
}

fn baca_cursor(db: &Database) -> TestResult<i64> {
    Ok(db.conn().query_row(
        "SELECT sync_cursor FROM device_state WHERE one = 1",
        [],
        |r| r.get(0),
    )?)
}

#[test]
fn tanpa_trust_anchor_seluruh_paket_rollback_dan_cursor_tidak_maju() -> TestResult {
    let (_dir, mut db) = buat_db_terdaftar()?;
    let seed = [0x71u8; 32];
    let (k_proto, _vk) = buat_kunci_bertanda_v2(&seed, TENANT_A, 1, [0xA1; 16])?;

    // Sisipkan perubahan produk sah SEBELUM ServerEncKeyChange untuk membuktikan rollback penuh.
    let c_produk = DownlinkChange {
        change_seq: 1,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::Product(ProductChange {
            product_id: vec![0x61; 16],
            sku: "SKU-1".to_owned(),
            name: "Beras".to_owned(),
            active: true,
            ..Default::default()
        })),
    };
    let c_kunci = DownlinkChange {
        change_seq: 2,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::ServerEncKey(k_proto)),
    };
    let bytes = bungkus_amplop(TENANT_A, 0, 2, false, vec![c_produk, c_kunci])?;

    let err =
        terapkan_paket_unduh_bytes(db.conn_mut(), &bytes, SumberPaket::Online, None).unwrap_err();
    assert_eq!(err, ErrorUnduh::TrustAnchorBelumAda);

    // Cursor tetap 0 dan produk TIDAK tersimpan karena seluruh transaksi rollback.
    assert_eq!(baca_cursor(&db)?, 0);
    let jml_produk: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0))?;
    assert_eq!(jml_produk, 0);
    assert!(muat_trust_anchor(db.conn())?.is_none());
    Ok(())
}

#[test]
fn upsert_sah_dan_rotasi_delete_sebelum_upsert_berhasil() -> TestResult {
    let (_dir, mut db) = buat_db_terdaftar()?;
    let seed = [0x72u8; 32];
    let (k1, vk) = buat_kunci_bertanda_v2(&seed, TENANT_A, 1, [0xB1; 16])?;
    simpan_trust_anchor(db.conn(), &TENANT_A, &vk, 1_700_000_000_000)?;

    let pkt1 = bungkus_amplop(
        TENANT_A,
        0,
        1,
        false,
        vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::ServerEncKey(k1.clone())),
        }],
    )?;
    let h1 = terapkan_paket_unduh_bytes(db.conn_mut(), &pkt1, SumberPaket::Online, None)?;
    assert!(matches!(
        h1,
        HasilTerapUnduh::Diterapkan { sync_cursor: 1, .. }
    ));

    let aktif1 = muat_kunci_publik_aktif_terverifikasi(db.conn(), &TENANT_A)?
        .ok_or("kunci aktif 1 seharusnya ada")?;
    assert_eq!(aktif1.kunci_publik.enc_key_id, [0xB1; 16]);

    // Rotasi: delete k1 SEBELUM upsert k2 dalam satu paket.
    let (k2, _) = buat_kunci_bertanda_v2(&seed, TENANT_A, 2, [0xB2; 16])?;
    let pkt2 = bungkus_amplop(
        TENANT_A,
        1,
        3,
        false,
        vec![
            DownlinkChange {
                change_seq: 2,
                operation: ChangeOperation::ChangeOpDelete as i32,
                entity: Some(Entity::ServerEncKey(k1)),
            },
            DownlinkChange {
                change_seq: 3,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::ServerEncKey(k2)),
            },
        ],
    )?;
    let h2 = terapkan_paket_unduh_bytes(db.conn_mut(), &pkt2, SumberPaket::Online, None)?;
    assert!(matches!(
        h2,
        HasilTerapUnduh::Diterapkan { sync_cursor: 3, .. }
    ));

    let aktif2 = muat_kunci_publik_aktif_terverifikasi(db.conn(), &TENANT_A)?
        .ok_or("kunci aktif 2 seharusnya ada")?;
    assert_eq!(aktif2.kunci_publik.enc_key_id, [0xB2; 16]);
    assert_eq!(aktif2.alg_suite, 2);

    // Kunci lama tidak dihapus, hanya dinonaktifkan (active = 0).
    let jml_nonaktif: i64 = db.conn().query_row(
        "SELECT COUNT(*) FROM server_enc_public_key WHERE active = 0",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(jml_nonaktif, 1);
    Ok(())
}

#[test]
fn kunci_sah_tenant_lain_dan_tanda_tangan_rusak_ditolak_cursor_tetap() -> TestResult {
    let (_dir, mut db) = buat_db_terdaftar()?;
    let seed = [0x73u8; 32];
    let (mut k_tenant_b, vk) = buat_kunci_bertanda_v2(&seed, TENANT_B, 1, [0xC1; 16])?;
    simpan_trust_anchor(db.conn(), &TENANT_A, &vk, 1_700_000_000_000)?;

    // Paket mengaku TENANT_A, tetapi kunci ditandatangani sah untuk TENANT_B.
    let pkt_b = bungkus_amplop(
        TENANT_A,
        0,
        1,
        false,
        vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::ServerEncKey(k_tenant_b.clone())),
        }],
    )?;
    let err_tenant =
        terapkan_paket_unduh_bytes(db.conn_mut(), &pkt_b, SumberPaket::Online, None).unwrap_err();
    assert_eq!(err_tenant, ErrorUnduh::TandaTanganTidakValid);
    assert_eq!(baca_cursor(&db)?, 0);

    // Tanda tangan palsu / rusak juga ditolak.
    let (mut k_palsu, _) = buat_kunci_bertanda_v2(&seed, TENANT_A, 1, [0xC2; 16])?;
    k_palsu.signature_ed25519[0] ^= 0xFF;
    let pkt_palsu = bungkus_amplop(
        TENANT_A,
        0,
        1,
        false,
        vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::ServerEncKey(k_palsu)),
        }],
    )?;
    let err_sig = terapkan_paket_unduh_bytes(db.conn_mut(), &pkt_palsu, SumberPaket::Online, None)
        .unwrap_err();
    assert_eq!(err_sig, ErrorUnduh::TandaTanganTidakValid);
    assert_eq!(baca_cursor(&db)?, 0);

    // alg_suite diubah setelah penandatanganan juga ditolak.
    k_tenant_b.alg_suite = 2;
    let pkt_alg = bungkus_amplop(
        TENANT_A,
        0,
        1,
        false,
        vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::ServerEncKey(k_tenant_b)),
        }],
    )?;
    let err_alg =
        terapkan_paket_unduh_bytes(db.conn_mut(), &pkt_alg, SumberPaket::Online, None).unwrap_err();
    assert_eq!(err_alg, ErrorUnduh::TandaTanganTidakValid);
    assert_eq!(baca_cursor(&db)?, 0);

    // Tidak ada satu pun kunci palsu/lintas tenant yang masuk tabel lokal.
    let jml_kunci: i64 =
        db.conn()
            .query_row("SELECT COUNT(*) FROM server_enc_public_key", [], |r| {
                r.get(0)
            })?;
    assert_eq!(jml_kunci, 0);
    Ok(())
}

#[test]
fn jalur_staging_menyimpan_dan_menukar_kunci_secara_atomik() -> TestResult {
    let (_dir, mut db) = buat_db_terdaftar()?;
    let seed = [0x74u8; 32];
    let (k1, vk) = buat_kunci_bertanda_v2(&seed, TENANT_A, 1, [0xD1; 16])?;
    simpan_trust_anchor(db.conn(), &TENANT_A, &vk, 1_700_000_000_000)?;

    mulai_atau_ulang_unduh_ulang(db.conn_mut(), EPOCH_1)?;

    let pkt = bungkus_amplop(
        TENANT_A,
        0,
        4,
        false,
        vec![
            DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: vec![0x61; 16],
                    sku: "SKU-RESYNC".to_owned(),
                    name: "Gula".to_owned(),
                    active: true,
                    ..Default::default()
                })),
            },
            DownlinkChange {
                change_seq: 2,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::User(UserChange {
                    user_id: vec![0x71; 16],
                    name: "Kasir Resync".to_owned(),
                    pin_hash: "$argon2id$v=19$m=19456,t=2,p=1$dummy$dummy".to_owned(),
                    active: true,
                })),
            },
            DownlinkChange {
                change_seq: 3,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Role(RoleChange {
                    user_id: vec![0x71; 16],
                    role: UserRole::Cashier as i32,
                    store_id: STORE_A.to_vec(),
                })),
            },
            DownlinkChange {
                change_seq: 4,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::ServerEncKey(k1)),
            },
        ],
    )?;
    let hasil = terapkan_paket_staging_bytes(
        db.conn_mut(),
        &pkt,
        SumberPaket::Online,
        None,
        1_700_000_000_100,
    )?;
    assert!(matches!(hasil, HasilTerapStaging::SelesaiDitukar { .. }));

    let aktif = muat_kunci_publik_aktif_terverifikasi(db.conn(), &TENANT_A)?
        .ok_or("kunci aktif staging seharusnya ada")?;
    assert_eq!(aktif.kunci_publik.enc_key_id, [0xD1; 16]);
    Ok(())
}

#[test]
fn verifikasi_ulang_memastikan_payload_v2_cocok_dengan_kunci_tersimpan() -> TestResult {
    let (_dir, mut db) = buat_db_terdaftar()?;
    let seed = [0x75u8; 32];
    let (k1, vk) = buat_kunci_bertanda_v2(&seed, TENANT_A, 1, [0xE1; 16])?;
    simpan_trust_anchor(db.conn(), &TENANT_A, &vk, 1_700_000_000_000)?;

    let pkt = bungkus_amplop(
        TENANT_A,
        0,
        1,
        false,
        vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::ServerEncKey(k1.clone())),
        }],
    )?;
    terapkan_paket_unduh_bytes(db.conn_mut(), &pkt, SumberPaket::Online, None)?;

    // Ubah byte mlkem768_pub langsung di SQLite untuk memastikan verifikasi ulang menangkapnya.
    let rusak = KunciPublikServer {
        enc_key_id: [0xE1; 16],
        x25519_pub: k1.x25519_pub.try_into().map_err(|_| "panjang x25519")?,
        mlkem768_pub: vec![0xFF; k1.mlkem768_pub.len()],
    };
    db.conn().execute(
        "UPDATE server_enc_public_key SET mlkem768_pub = ?1 WHERE active = 1",
        [rusak.mlkem768_pub.as_slice()],
    )?;

    let err = muat_kunci_publik_aktif_terverifikasi(db.conn(), &TENANT_A).unwrap_err();
    assert_eq!(err, ErrorUnduh::TandaTanganTidakValid);
    Ok(())
}
