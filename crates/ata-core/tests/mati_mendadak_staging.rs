//! Tes mati paksa (`SIGKILL`) pada jalur staging & atomic swap (`RFC-0017` PR 5).
//!
//! Mengikuti pola `ADR-0006`: proses induk menjalankan ulang berkas tes ini dengan
//! variabel lingkungan `ATA_CRASH_STAGING_WORKER`, lalu mematikan paksa proses anak
//! dengan `child.kill()` (`SIGKILL`, tanpa kode `unsafe` dan selalu aktif di CI).
//!
//! Agar titik mati paksa **pasti mengenai** momen tepat sebelum `COMMIT`:
//! - Pekerja memasang `TEMP TRIGGER` SQLite yang menjalankan loop rekursif CPU
//!   selama beberapa detik tepat pada `AFTER UPDATE OF initial_sync_done ON device_state`
//!   (perintah terakhir sebelum `tx.commit()` pada *atomic swap*), atau pada
//!   `AFTER UPDATE OF resync_cursor ON device_state` (tengah pengisian staging).
//! - Induk memeriksa `child.try_wait()` bernilai `Ok(None)` tepat sebelum `child.kill()`
//!   untuk membuktikan proses anak benar-benar masih hidup saat dimatikan.

use std::env;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ata_core::db::{KunciDb, buka_db};
use ata_core::perintah::verifikasi_rantai;
use ata_core::sesi::{InputBukaKasir, buka_kasir};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    BarcodeChange, ChangeOperation, DownlinkChange, DownlinkPacket, PriceChange, ProductChange,
    RoleChange, UserChange, UserRole,
};
use ata_core::sinkron_turun::{
    HasilTerapStaging, SumberPaket, bungkus_paket_online, mulai_atau_ulang_unduh_ulang,
    siapkan_unduh_lanjutan, terapkan_paket_staging, terapkan_paket_unduh,
};
use rusqlite::params;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const KUNCI: [u8; 32] = [0x5A; 32];
const TENANT_ID: [u8; 16] = [1; 16];
const STORE_ID: [u8; 16] = [2; 16];
const DEVICE_ID: [u8; 16] = [3; 16];
const EPOCH_1: [u8; 16] = [0x11; 16];
const EPOCH_2: [u8; 16] = [0x22; 16];
const TOKEN_1: [u8; 16] = [0xA1; 16];
const TOKEN_2: [u8; 16] = [0xA2; 16];
const TOKEN_3: [u8; 16] = [0xA3; 16];
const USER_1: [u8; 16] = [0x41; 16];
const PROD_1: [u8; 16] = [0x51; 16];
const PROD_2: [u8; 16] = [0x52; 16];
const WAKTU_MS: i64 = 1_760_000_000_000;
const BATAS_BUKA_ULANG_MS: u128 = 2_000;

fn ubah_produk(seq: i64, id: [u8; 16], sku: &str, name: &str, active: bool) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::Product(ProductChange {
            product_id: id.to_vec(),
            sku: sku.to_owned(),
            name: name.to_owned(),
            active,
            ..Default::default()
        })),
    }
}

fn ubah_barcode(seq: i64, code: &str, id: [u8; 16]) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::Barcode(BarcodeChange {
            code: code.to_owned(),
            product_id: id.to_vec(),
        })),
    }
}

fn ubah_harga(seq: i64, id: [u8; 16], amount_rp: i64) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::Price(PriceChange {
            product_id: id.to_vec(),
            valid_from_ms: WAKTU_MS - 1_000,
            valid_to_ms: None,
            amount_rp,
        })),
    }
}

fn ubah_user(seq: i64, id: [u8; 16], name: &str, active: bool) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::User(UserChange {
            user_id: id.to_vec(),
            name: name.to_owned(),
            pin_hash: "$argon2id$hash-uji".to_owned(),
            active,
        })),
    }
}

fn ubah_role(seq: i64, user_id: [u8; 16], role: UserRole) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::Role(RoleChange {
            user_id: user_id.to_vec(),
            role: role as i32,
            store_id: STORE_ID.to_vec(),
        })),
    }
}

fn paket_halaman_1_epoch2() -> DownlinkPacket {
    DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor: 0,
        next_cursor: 2,
        has_more: true,
        generated_at_ms: WAKTU_MS,
        restore_epoch: EPOCH_2.to_vec(),
        last_change_token: TOKEN_2.to_vec(),
        changes: vec![
            ubah_produk(1, PROD_2, "SKU2", "Kopi Baru", true),
            ubah_barcode(2, "8992", PROD_2),
        ],
    }
}

fn paket_halaman_2_epoch2() -> DownlinkPacket {
    DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor: 2,
        next_cursor: 5,
        has_more: false,
        generated_at_ms: WAKTU_MS + 100,
        restore_epoch: EPOCH_2.to_vec(),
        last_change_token: TOKEN_3.to_vec(),
        changes: vec![
            ubah_harga(3, PROD_2, 15_000),
            ubah_user(4, USER_1, "Budi", true),
            ubah_role(5, USER_1, UserRole::Cashier),
        ],
    }
}

fn siapkan_db_awal(path: &Path) -> TestResult {
    let mut db = buka_db(path, &KunciDb::dari_bytes(KUNCI))?;
    let head = ata_core::perintah::hash_awal(&TENANT_ID, &DEVICE_ID);
    db.conn().execute(
        "INSERT INTO device_state \
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, \
          sent_seq, durable_seq, sync_cursor, initial_sync_done) \
         VALUES (1, ?1, ?2, ?3, 'TKO01', 'KSR1', 1, ?4, 0, 0, 0, 0)",
        params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]],
    )?;
    let awal = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor: 0,
        next_cursor: 5,
        has_more: false,
        generated_at_ms: WAKTU_MS - 10_000,
        restore_epoch: EPOCH_1.to_vec(),
        last_change_token: TOKEN_1.to_vec(),
        changes: vec![
            ubah_produk(1, PROD_1, "SKU1", "Kopi Lama", true),
            ubah_barcode(2, "8991", PROD_1),
            ubah_harga(3, PROD_1, 10_000),
            ubah_user(4, USER_1, "Budi", true),
            ubah_role(5, USER_1, UserRole::Cashier),
        ],
    };
    terapkan_paket_unduh(
        db.conn_mut(),
        &bungkus_paket_online(&awal)?,
        SumberPaket::Online,
        None,
    )?;
    buka_kasir(
        &mut db,
        &InputBukaKasir {
            command_id: [0x91; 16],
            session_id: [0x90; 16],
            actor_user_id: USER_1,
            business_date: 20261228,
            opening_cash: 50_000,
            occurred_at_ms: WAKTU_MS,
            catalog_version: 1,
        },
    )?;
    mulai_atau_ulang_unduh_ulang(db.conn_mut(), EPOCH_2)?;
    Ok(())
}

fn jalankan_pekerja_jika_diminta() -> TestResult {
    let Ok(mode) = env::var("ATA_CRASH_STAGING_WORKER") else {
        return Ok(());
    };
    let path_str = env::var("ATA_CRASH_DB_PATH")?;
    let mut db = buka_db(Path::new(&path_str), &KunciDb::dari_bytes(KUNCI))?;

    if mode == "mid_staging" {
        db.conn().execute_batch(
            "CREATE TEMP TRIGGER uji_tahan_staging \
             AFTER UPDATE OF resync_cursor ON device_state \
             WHEN NEW.resync_cursor = 2 \
             BEGIN \
               WITH RECURSIVE r(x) AS ( \
                 SELECT 1 UNION ALL SELECT x + 1 FROM r WHERE x < 50000000 \
               ) \
               SELECT COUNT(*) FROM r; \
             END;",
        )?;
        let mut out = std::io::stdout().lock();
        out.write_all(b"SIAP_STAGING\n")?;
        out.flush()?;
        drop(out);
        let _ = terapkan_paket_staging(
            db.conn_mut(),
            &bungkus_paket_online(&paket_halaman_1_epoch2())?,
            SumberPaket::Online,
            None,
            WAKTU_MS + 10,
        );
    } else if mode == "before_commit_swap" {
        // Simpan halaman 1 lebih dulu dengan sukses (commit nyata).
        terapkan_paket_staging(
            db.conn_mut(),
            &bungkus_paket_online(&paket_halaman_1_epoch2())?,
            SumberPaket::Online,
            None,
            WAKTU_MS + 10,
        )?;
        // Pasang TEMP TRIGGER tepat pada pernyataan terakhir sebelum tx.commit() atomic swap.
        db.conn().execute_batch(
            "CREATE TEMP TRIGGER uji_tahan_swap \
             AFTER UPDATE OF initial_sync_done ON device_state \
             BEGIN \
               WITH RECURSIVE r(x) AS ( \
                 SELECT 1 UNION ALL SELECT x + 1 FROM r WHERE x < 50000000 \
               ) \
               SELECT COUNT(*) FROM r; \
             END;",
        )?;
        let mut out = std::io::stdout().lock();
        out.write_all(b"SIAP_SWAP\n")?;
        out.flush()?;
        drop(out);
        let _ = terapkan_paket_staging(
            db.conn_mut(),
            &bungkus_paket_online(&paket_halaman_2_epoch2())?,
            SumberPaket::Online,
            None,
            WAKTU_MS + 20,
        );
    }
    std::process::exit(0);
}

fn periksa_integritas_lama_dan_rantai(path: &Path) -> Result<u128, Box<dyn std::error::Error>> {
    let mulai = Instant::now();
    let db = buka_db(path, &KunciDb::dari_bytes(KUNCI))?;
    let qc: String = db
        .conn()
        .query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    assert_eq!(qc, "ok", "PRAGMA quick_check harus ok");
    let fk_err: i64 =
        db.conn()
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
    assert_eq!(fk_err, 0, "PRAGMA foreign_key_check harus kosong");
    let durasi_ms = mulai.elapsed().as_millis();
    assert!(
        durasi_ms < BATAS_BUKA_ULANG_MS,
        "waktu buka ulang ({durasi_ms} ms) melebihi batas 2000 ms"
    );

    // Katalog aktif harus tetap 100% versi lama (epoch 1).
    let nama_prod1: String = db.conn().query_row(
        "SELECT name FROM product WHERE product_id = ?1",
        [&PROD_1[..]],
        |r| r.get(0),
    )?;
    let prod1_active: i64 = db.conn().query_row(
        "SELECT active FROM product WHERE product_id = ?1",
        [&PROD_1[..]],
        |r| r.get(0),
    )?;
    let prod2_ada: i64 = db.conn().query_row(
        "SELECT COUNT(*) FROM product WHERE product_id = ?1",
        [&PROD_2[..]],
        |r| r.get(0),
    )?;
    assert_eq!(nama_prod1, "Kopi Lama");
    assert_eq!(prod1_active, 1);
    assert_eq!(prod2_ada, 0);

    // server_restore_epoch & sync_cursor tidak boleh berubah.
    let (epoch_db, cursor_db): (Vec<u8>, i64) = db.conn().query_row(
        "SELECT server_restore_epoch, sync_cursor FROM device_state WHERE one = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(epoch_db, EPOCH_1.to_vec());
    assert_eq!(cursor_db, 5);

    // Rantai hash command lokal tetap utuh.
    let mut stmt = db
        .conn()
        .prepare("SELECT header, body, prev_hash, hash FROM command ORDER BY device_seq ASC")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, Vec<u8>>(0)?,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, Vec<u8>>(2)?,
            r.get::<_, Vec<u8>>(3)?,
        ))
    })?;
    let mut daftar = Vec::new();
    for row in rows {
        let (header, body, prev_v, hash_v) = row?;
        let prev_hash: [u8; 32] = prev_v.try_into().map_err(|_| "prev_hash bukan 32 byte")?;
        let hash: [u8; 32] = hash_v.try_into().map_err(|_| "hash bukan 32 byte")?;
        daftar.push(ata_core::perintah::PerintahTersandi {
            header,
            body,
            prev_hash,
            hash,
        });
    }
    assert_eq!(daftar.len(), 1);
    verifikasi_rantai(&TENANT_ID, &DEVICE_ID, &daftar)?;
    Ok(durasi_ms)
}

fn jalankan_uji_kill(mode: &str, penanda: &str, nama_test: &str) -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("crash_staging.db");
    siapkan_db_awal(&path)?;

    let exe = env::current_exe()?;
    let mut child = Command::new(exe)
        .args(["--exact", nama_test, "--nocapture"])
        .env("ATA_CRASH_STAGING_WORKER", mode)
        .env("ATA_CRASH_DB_PATH", &path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;

    let stdout = child.stdout.take().ok_or("stdout anak tidak tersedia")?;
    let mut reader = BufReader::new(stdout);
    let mut baris = String::new();
    let mulai = Instant::now();
    let mut siap = false;
    while mulai.elapsed() < Duration::from_secs(5) {
        baris.clear();
        let n = reader.read_line(&mut baris)?;
        if n == 0 {
            break;
        }
        if baris.trim() == penanda {
            siap = true;
            break;
        }
    }
    assert!(siap, "penanda {penanda} tidak diterima dari proses anak");

    // Beri waktu singkat agar SQLite masuk ke dalam TEMP TRIGGER sebelum COMMIT.
    std::thread::sleep(Duration::from_millis(80));
    // Wajib membuktikan proses anak MASIH HIDUP tepat sebelum SIGKILL.
    assert!(
        child.try_wait()?.is_none(),
        "proses anak sudah mati sebelum SIGKILL pada mode {mode}"
    );
    child.kill()?;
    let _ = child.wait()?;

    let _buka_ms = periksa_integritas_lama_dan_rantai(&path)?;

    // Lanjutkan proses staging sesudah pemulihan hingga atomic swap berhasil.
    let mut db = buka_db(&path, &KunciDb::dari_bytes(KUNCI))?;
    let req = siapkan_unduh_lanjutan(db.conn())?.ok_or("req staging kosong")?;
    assert!(req.sedang_unduh_ulang);
    if req.cursor == 0 {
        terapkan_paket_staging(
            db.conn_mut(),
            &bungkus_paket_online(&paket_halaman_1_epoch2())?,
            SumberPaket::Online,
            None,
            WAKTU_MS + 200,
        )?;
    }
    let akhir = terapkan_paket_staging(
        db.conn_mut(),
        &bungkus_paket_online(&paket_halaman_2_epoch2())?,
        SumberPaket::Online,
        None,
        WAKTU_MS + 300,
    )?;
    assert_eq!(
        akhir,
        HasilTerapStaging::SelesaiDitukar {
            jumlah_perubahan: 3,
            sync_cursor: 5,
            server_restore_epoch: EPOCH_2,
        }
    );
    let prod2_aktif: i64 = db.conn().query_row(
        "SELECT active FROM product WHERE product_id = ?1",
        [&PROD_2[..]],
        |r| r.get(0),
    )?;
    let prod1_aktif: i64 = db.conn().query_row(
        "SELECT active FROM product WHERE product_id = ?1",
        [&PROD_1[..]],
        |r| r.get(0),
    )?;
    assert_eq!(prod2_aktif, 1);
    assert_eq!(prod1_aktif, 0);
    Ok(())
}

#[test]
fn sigkill_di_tengah_staging_jaga_katalog_lama_dan_bisa_lanjut() -> TestResult {
    jalankan_pekerja_jika_diminta()?;
    if env::var("ATA_CRASH_STAGING_WORKER").is_ok() {
        return Ok(());
    }
    jalankan_uji_kill(
        "mid_staging",
        "SIAP_STAGING",
        "sigkill_di_tengah_staging_jaga_katalog_lama_dan_bisa_lanjut",
    )
}

#[test]
fn sigkill_tepat_sebelum_commit_atomic_swap_roll_back_utuh() -> TestResult {
    jalankan_pekerja_jika_diminta()?;
    if env::var("ATA_CRASH_STAGING_WORKER").is_ok() {
        return Ok(());
    }
    jalankan_uji_kill(
        "before_commit_swap",
        "SIAP_SWAP",
        "sigkill_tepat_sebelum_commit_atomic_swap_roll_back_utuh",
    )
}
