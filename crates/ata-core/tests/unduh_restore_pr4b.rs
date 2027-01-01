//! Tes TDD PR 4b RFC-0017:
//! - Pekerja unduh latar (`ui.rs`) untuk `409 RESYNC_REQUIRED`, `409 UPDATE_REQUIRED`,
//!   `EpochLokalKosong`, HP lama, batas anti-loop, `EMPTY_RESYNC_DATA`, >50 halaman,
//!   dan peran toko lain di `sync_staging_role`.
//! - Login terbatas kasir nonaktif pemilik shift terbuka (`ADR-0036`), daftar pengguna
//!   Layar Masuk, penyegaran status mid-session, `buka_kunci_pengguna` tetap ketat,
//!   serta tutup shift saat ada keranjang `open`/`held`.
//! - Penjualan paralel bersamaan dengan penulisan staging & atomic swap.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ata_core::db::{KunciDb, buka_db};
use ata_core::perintah::CashMoveCategory;
use ata_core::sesi::{
    ErrorSesi, InputBukaKasir, buat_hash_pin, buka_kasir, buka_kunci_pengguna, login_pin,
};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    BarcodeChange, ChangeOperation, DownlinkChange, DownlinkPacket, PriceChange, ProductChange,
    RoleChange, UserChange, UserRole,
};
use ata_core::sinkron_turun::{
    ErrorUnduhJaringan, HasilTerapStaging, KODE_ERROR_RESYNC_KOSONG, PengunduhSinkron, SumberPaket,
    bungkus_paket_online, bungkus_paket_online_bytes, mulai_atau_ulang_unduh_ulang,
    terapkan_paket_staging,
};
use ata_core::ui::{
    Action, MesinKasir, PembuatId, PemicuUnduh, Screen, SumberJam, UiErrorCode, ViewState,
};
use rusqlite::params;
use tempfile::TempDir;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const TENANT_ID: [u8; 16] = [1; 16];
const STORE_ID: [u8; 16] = [2; 16];
const STORE_LAIN: [u8; 16] = [9; 16];
const DEVICE_ID: [u8; 16] = [3; 16];
const EPOCH_1: [u8; 16] = [0x11; 16];
const EPOCH_2: [u8; 16] = [0x22; 16];
const EPOCH_3: [u8; 16] = [0x33; 16];
const TOKEN_1: [u8; 16] = [0xA1; 16];
const TOKEN_2: [u8; 16] = [0xA2; 16];
const USER_KASIR_1: [u8; 16] = [0x41; 16];
const USER_KASIR_2: [u8; 16] = [0x42; 16];
const USER_SUPERVISOR: [u8; 16] = [0x43; 16];
const PROD_1: [u8; 16] = [0x51; 16];
const PROD_2: [u8; 16] = [0x52; 16];
const WAKTU_AWAL_MS: i64 = 1_760_000_000_000;

struct JamTetap(AtomicU64);
impl JamTetap {
    fn baru(ms: i64) -> Self {
        Self(AtomicU64::new(ms.max(0) as u64))
    }
    fn maju(&self, delta_ms: i64) {
        self.0.fetch_add(delta_ms.max(0) as u64, Ordering::SeqCst);
    }
}
impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.0.load(Ordering::SeqCst) as i64)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20261228)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdUrut(AtomicU64);
impl IdUrut {
    fn baru() -> Self {
        Self(AtomicU64::new(100))
    }
}
impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            let mut id = [0_u8; 16];
            id[8..].copy_from_slice(&n.to_be_bytes());
            id
        })
    }
}

fn buat_mesin_siap(
    sync_cursor: i64,
    epoch: Option<[u8; 16]>,
    token: Option<[u8; 16]>,
    initial_sync_done: bool,
) -> Result<(TempDir, MesinKasir, Arc<JamTetap>), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("uji.db");
    let kunci = KunciDb::dari_bytes([7; 32]);
    let db = buka_db(&path, &kunci)?;
    let head = ata_core::perintah::hash_awal(&TENANT_ID, &DEVICE_ID);
    db.conn().execute(
        "INSERT INTO device_state \
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, \
          sent_seq, durable_seq, sync_cursor, initial_sync_done, server_restore_epoch, sync_cursor_token) \
         VALUES (1, ?1, ?2, ?3, 'TKO01', 'KSR1', 1, ?4, 0, 0, ?5, ?6, ?7, ?8)",
        params![
            &TENANT_ID[..],
            &STORE_ID[..],
            &DEVICE_ID[..],
            &head[..],
            sync_cursor,
            i64::from(initial_sync_done),
            epoch.as_ref().map(|e| &e[..]),
            token.as_ref().map(|t| &t[..]),
        ],
    )?;
    drop(db);
    let jam = Arc::new(JamTetap::baru(WAKTU_AWAL_MS));
    let id_gen = Arc::new(IdUrut::baru());
    let mesin = MesinKasir::buka(&path, &kunci, jam.clone(), id_gen, 1)?;
    Ok((dir, mesin, jam))
}

fn paket_bytes(
    from_cursor: i64,
    next_cursor: i64,
    has_more: bool,
    epoch: [u8; 16],
    token: [u8; 16],
    changes: Vec<DownlinkChange>,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor,
        next_cursor,
        has_more,
        generated_at_ms: WAKTU_AWAL_MS,
        changes,
        restore_epoch: epoch.to_vec(),
        last_change_token: token.to_vec(),
    };
    Ok(bungkus_paket_online_bytes(&paket)?)
}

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
            valid_from_ms: WAKTU_AWAL_MS - 1_000,
            valid_to_ms: None,
            amount_rp,
        })),
    }
}

fn ubah_user(seq: i64, id: [u8; 16], name: &str, pin_hash: &str, active: bool) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::User(UserChange {
            user_id: id.to_vec(),
            name: name.to_owned(),
            pin_hash: pin_hash.to_owned(),
            active,
        })),
    }
}

fn ubah_role(seq: i64, user_id: [u8; 16], role: UserRole, store_id: Vec<u8>) -> DownlinkChange {
    DownlinkChange {
        change_seq: seq,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::Role(RoleChange {
            user_id: user_id.to_vec(),
            role: role as i32,
            store_id,
        })),
    }
}

type LogPanggilanUnduh = (i64, Option<[u8; 16]>, Option<[u8; 16]>);

struct PengunduhAntrean {
    hasil: Mutex<VecDeque<Result<Vec<u8>, ErrorUnduhJaringan>>>,
    panggilan: Mutex<Vec<LogPanggilanUnduh>>,
}

impl PengunduhAntrean {
    fn baru(hasil: Vec<Result<Vec<u8>, ErrorUnduhJaringan>>) -> Self {
        Self {
            hasil: Mutex::new(VecDeque::from(hasil)),
            panggilan: Mutex::new(Vec::new()),
        }
    }
}

impl PengunduhSinkron for PengunduhAntrean {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        cursor: i64,
        _limit: u32,
        epoch: Option<[u8; 16]>,
        cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        if let Ok(mut log) = self.panggilan.lock() {
            log.push((cursor, epoch, cursor_token));
        }
        self.hasil
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .unwrap_or_else(|| Err(ErrorUnduhJaringan::Sementara("antrean kosong".to_owned())))
    }
}

fn tunggu_sampai(mesin: &MesinKasir, pred: impl Fn(&ViewState) -> bool) -> bool {
    let batas = Instant::now() + Duration::from_secs(5);
    while Instant::now() < batas {
        if let Ok(s) = mesin.state_saat_ini()
            && pred(&s)
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

#[test]
fn pekerja_unduh_409_resync_required_memicu_staging_sampai_selesai() -> TestResult {
    let (_dir, mesin, _) = buat_mesin_siap(5, Some(EPOCH_1), Some(TOKEN_1), true)?;
    let hash = buat_hash_pin("123456")?;
    let p_full = paket_bytes(
        0,
        4,
        false,
        EPOCH_2,
        TOKEN_2,
        vec![
            ubah_produk(1, PROD_2, "SKU2", "Teh Baru", true),
            ubah_harga(2, PROD_2, 8_000),
            ubah_user(3, USER_KASIR_1, "Budi", &hash, true),
            ubah_role(4, USER_KASIR_1, UserRole::Cashier, STORE_ID.to_vec()),
        ],
    )?;
    let pengunduh = Arc::new(PengunduhAntrean::baru(vec![
        Err(ErrorUnduhJaringan::ResyncRequired {
            server_epoch: EPOCH_2,
            pesan: "EPOCH_MISMATCH".to_owned(),
        }),
        Ok(p_full),
    ]));
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;

    assert!(
        tunggu_sampai(&mesin, |s| !s.sync.downlink_resyncing
            && !s.sync.downlink_in_progress
            && s.sync.downlink_last_error_code.is_none()
            && s.users.iter().any(|u| u.user_id == USER_KASIR_1)),
        "pekerja unduh gagal menyelesaikan RESYNC_REQUIRED"
    );
    let log = pengunduh.panggilan.lock().map_err(|_| "lock")?;
    assert_eq!(log[0], (5, Some(EPOCH_1), Some(TOKEN_1)));
    assert_eq!(log[1], (0, Some(EPOCH_2), None));
    Ok(())
}

#[test]
fn pekerja_unduh_hp_lama_tanpa_epoch_langsung_unduh_ulang_dari_nol() -> TestResult {
    let (_dir, mesin, _) = buat_mesin_siap(7, None, None, true)?;
    let hash = buat_hash_pin("123456")?;
    let p1 = paket_bytes(
        0,
        2,
        true,
        EPOCH_2,
        TOKEN_1,
        vec![
            ubah_produk(1, PROD_1, "SKU1", "Kopi", true),
            ubah_harga(2, PROD_1, 10_000),
        ],
    )?;
    let p2 = paket_bytes(
        2,
        4,
        false,
        EPOCH_2,
        TOKEN_2,
        vec![
            ubah_user(3, USER_KASIR_1, "Budi", &hash, true),
            ubah_role(4, USER_KASIR_1, UserRole::Cashier, STORE_ID.to_vec()),
        ],
    )?;
    let pengunduh = Arc::new(PengunduhAntrean::baru(vec![Ok(p1), Ok(p2)]));
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;

    assert!(
        tunggu_sampai(&mesin, |s| !s.sync.downlink_resyncing
            && !s.sync.downlink_in_progress
            && s.users.iter().any(|u| u.user_id == USER_KASIR_1)),
        "HP lama gagal menyelesaikan unduh ulang staging"
    );
    let log = pengunduh.panggilan.lock().map_err(|_| "lock")?;
    assert_eq!(log[0], (0, None, None));
    assert_eq!(log[1], (2, Some(EPOCH_2), Some(TOKEN_1)));
    Ok(())
}

#[test]
fn pekerja_unduh_409_update_required_setel_flag_dan_kembali_false_saat_sukses() -> TestResult {
    let (_dir, mesin, jam) = buat_mesin_siap(5, Some(EPOCH_1), Some(TOKEN_1), true)?;
    let p_ok = paket_bytes(
        5,
        6,
        false,
        EPOCH_1,
        TOKEN_2,
        vec![ubah_produk(6, PROD_1, "SKU1", "Kopi", true)],
    )?;
    let pengunduh = Arc::new(PengunduhAntrean::baru(vec![
        Err(ErrorUnduhJaringan::UpdateRequired(
            "perlu update".to_owned(),
        )),
        Ok(p_ok),
    ]));
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;

    assert!(
        tunggu_sampai(&mesin, |s| s.sync.downlink_update_required
            && s.sync.downlink_last_error_code.as_deref()
                == Some("UPDATE_REQUIRED")),
        "downlink_update_required harus true"
    );

    jam.maju(400_000);
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    assert!(
        tunggu_sampai(&mesin, |s| !s.sync.downlink_update_required
            && s.sync.downlink_last_error_code.is_none()),
        "downlink_update_required harus kembali false setelah sukses"
    );
    Ok(())
}

#[test]
fn pekerja_unduh_batas_anti_loop_saat_resync_required_berulang() -> TestResult {
    let (_dir, mesin, _) = buat_mesin_siap(5, Some(EPOCH_1), Some(TOKEN_1), true)?;
    let pengunduh = Arc::new(PengunduhAntrean::baru(vec![
        Err(ErrorUnduhJaringan::ResyncRequired {
            server_epoch: EPOCH_2,
            pesan: "EPOCH_MISMATCH".to_owned(),
        }),
        Err(ErrorUnduhJaringan::ResyncRequired {
            server_epoch: EPOCH_3,
            pesan: "EPOCH_MISMATCH".to_owned(),
        }),
        Err(ErrorUnduhJaringan::ResyncRequired {
            server_epoch: EPOCH_1,
            pesan: "EPOCH_MISMATCH".to_owned(),
        }),
        Err(ErrorUnduhJaringan::ResyncRequired {
            server_epoch: EPOCH_2,
            pesan: "EPOCH_MISMATCH".to_owned(),
        }),
    ]));
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;

    assert!(
        tunggu_sampai(&mesin, |s| !s.sync.downlink_in_progress
            && s.sync.downlink_last_error_code.is_some()),
        "pekerja wajib berhenti dengan backoff saat RESYNC_REQUIRED berulang"
    );
    let jml = pengunduh.panggilan.lock().map_err(|_| "lock")?.len();
    assert!(jml <= 3, "tidak boleh berputar tanpa batas, dapat {jml}");
    Ok(())
}

#[test]
fn peran_aktif_hanya_milik_toko_lain_ditolak_sebagai_kosong() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("uji.db");
    let mut db = buka_db(&path, &KunciDb::dari_bytes([7; 32]))?;
    let head = ata_core::perintah::hash_awal(&TENANT_ID, &DEVICE_ID);
    db.conn().execute(
        "INSERT INTO device_state \
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, \
          sent_seq, durable_seq, sync_cursor, initial_sync_done, server_restore_epoch, sync_cursor_token) \
         VALUES (1, ?1, ?2, ?3, 'TKO01', 'KSR1', 1, ?4, 0, 0, 5, 1, ?5, ?6)",
        params![
            &TENANT_ID[..],
            &STORE_ID[..],
            &DEVICE_ID[..],
            &head[..],
            &EPOCH_1[..],
            &TOKEN_1[..],
        ],
    )?;
    mulai_atau_ulang_unduh_ulang(db.conn_mut(), EPOCH_2)?;
    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor: 0,
        next_cursor: 3,
        has_more: false,
        generated_at_ms: WAKTU_AWAL_MS,
        restore_epoch: EPOCH_2.to_vec(),
        last_change_token: TOKEN_2.to_vec(),
        changes: vec![
            ubah_produk(1, PROD_1, "SKU1", "Kopi", true),
            ubah_user(2, USER_KASIR_1, "Budi", "$argon2id$hash", true),
            ubah_role(3, USER_KASIR_1, UserRole::Cashier, STORE_LAIN.to_vec()),
        ],
    };
    let hasil = terapkan_paket_staging(
        db.conn_mut(),
        &bungkus_paket_online(&paket)?,
        SumberPaket::Online,
        None,
        WAKTU_AWAL_MS,
    )?;
    assert!(matches!(hasil, HasilTerapStaging::DitolakKosong { .. }));
    let err_db: Option<String> = db.conn().query_row(
        "SELECT downlink_last_error_code FROM device_state WHERE one = 1",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(err_db.as_deref(), Some(KODE_ERROR_RESYNC_KOSONG));
    Ok(())
}

#[test]
fn adr0036_login_terbatas_daftar_pengguna_dan_tutup_shift_dengan_keranjang() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("uji.db");
    let kunci = KunciDb::dari_bytes([7; 32]);
    let mut db = buka_db(&path, &kunci)?;
    let head = ata_core::perintah::hash_awal(&TENANT_ID, &DEVICE_ID);
    db.conn().execute(
        "INSERT INTO device_state \
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, \
          sent_seq, durable_seq, sync_cursor, initial_sync_done, server_restore_epoch, sync_cursor_token) \
         VALUES (1, ?1, ?2, ?3, 'TKO01', 'KSR1', 1, ?4, 0, 0, 5, 1, ?5, ?6)",
        params![
            &TENANT_ID[..],
            &STORE_ID[..],
            &DEVICE_ID[..],
            &head[..],
            &EPOCH_1[..],
            &TOKEN_1[..],
        ],
    )?;
    let hash1 = buat_hash_pin("123456")?;
    let hash2 = buat_hash_pin("654321")?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active) VALUES (?1, 'Budi', 'cashier', ?2, 1)",
        params![&USER_KASIR_1[..], hash1],
    )?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active) VALUES (?1, 'Siti', 'supervisor', ?2, 1)",
        params![&USER_SUPERVISOR[..], hash2],
    )?;
    db.conn().execute(
        "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'SKU1', 'Kopi', 1)",
        [&PROD_1[..]],
    )?;
    db.conn().execute(
        "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, ?2, NULL, 10000)",
        params![&PROD_1[..], WAKTU_AWAL_MS - 1_000],
    )?;

    buka_kasir(
        &mut db,
        &InputBukaKasir {
            command_id: [0x81; 16],
            session_id: [0x80; 16],
            actor_user_id: USER_KASIR_1,
            business_date: 20261228,
            opening_cash: 50_000,
            occurred_at_ms: WAKTU_AWAL_MS,
            catalog_version: 1,
        },
    )?;
    db.conn().execute(
        "INSERT INTO cart (cart_id, sale_id, state, discount, revision) VALUES (?1, ?2, 'open', 0, 1)",
        params![&[0x82_u8; 16][..], &[0x83_u8; 16][..]],
    )?;
    db.conn().execute(
        "INSERT INTO cart (cart_id, sale_id, state, discount, revision) VALUES (?1, ?2, 'held', 0, 1)",
        params![&[0x84_u8; 16][..], &[0x85_u8; 16][..]],
    )?;

    db.conn().execute(
        "UPDATE app_user SET active = 0 WHERE user_id = ?1",
        [&USER_KASIR_1[..]],
    )?;
    let err_unlock = buka_kunci_pengguna(
        &mut db,
        &USER_KASIR_1,
        "123456",
        &USER_SUPERVISOR,
        WAKTU_AWAL_MS + 10,
    )
    .err()
    .ok_or("buka_kunci_pengguna wajib menolak active=0")?;
    assert!(matches!(err_unlock, ErrorSesi::AkunNonaktif));

    let err_pin = login_pin(&mut db, &USER_KASIR_1, "0000", WAKTU_AWAL_MS + 20)
        .err()
        .ok_or("pin salah wajib ditolak")?;
    assert!(matches!(err_pin, ErrorSesi::PinSalah { .. }));
    drop(db);

    let jam = Arc::new(JamTetap::baru(WAKTU_AWAL_MS + 100));
    let id_gen = Arc::new(IdUrut::baru());
    let mesin = MesinKasir::buka(&path, &kunci, jam, id_gen, 1)?;

    // 1. Kasir nonaktif pemilik shift terbuka MUNCUL di daftar pengguna Layar Masuk.
    let view_awal = mesin.state_saat_ini()?;
    assert!(
        view_awal.users.iter().any(|u| u.user_id == USER_KASIR_1),
        "pemilik shift terbuka nonaktif harus muncul di Layar Masuk"
    );

    // 2. Login berhasil dalam mode terbatas, langsung ke Screen::TutupKasir.
    let view_login = mesin.dispatch(Action::Login {
        user_id: USER_KASIR_1,
        pin: "123456".to_owned(),
    })?;
    assert_eq!(view_login.screen, Screen::TutupKasir);
    let kasir = view_login.cashier.ok_or("cashier kosong")?;
    assert!(kasir.hanya_tutup_shift);

    // 3. Semua aksi selain CloseSession & Logout ditolak di ata-core.
    assert_eq!(
        mesin
            .dispatch(Action::Navigate(Screen::Jual))
            .err()
            .map(|e| e.code),
        Some(UiErrorCode::Unauthorized)
    );
    assert_eq!(
        mesin
            .dispatch(Action::Navigate(Screen::Masuk))
            .err()
            .map(|e| e.code),
        Some(UiErrorCode::Unauthorized)
    );
    assert_eq!(
        mesin
            .dispatch(Action::AddItem {
                product_id: PROD_1,
                qty_milli: 1_000,
            })
            .err()
            .map(|e| e.code),
        Some(UiErrorCode::Unauthorized)
    );
    assert_eq!(
        mesin
            .dispatch(Action::CashMove {
                amount: -5_000,
                category: CashMoveCategory::Lainnya,
                reason: "uji".to_owned(),
            })
            .err()
            .map(|e| e.code),
        Some(UiErrorCode::Unauthorized)
    );

    // 4. CloseSession tetap berhasil walau ada keranjang open & held, lalu otomatis logout.
    let view_tutup = mesin.dispatch(Action::CloseSession {
        counted_cash: 50_000,
        deposited_cash: 0,
        pin: "123456".to_owned(),
    })?;
    assert!(view_tutup.cashier.is_none());
    assert_eq!(view_tutup.screen, Screen::Masuk);
    assert!(
        !view_tutup.users.iter().any(|u| u.user_id == USER_KASIR_1),
        "sesudah shift ditutup, pengguna nonaktif wajib hilang dari Layar Masuk"
    );

    // 5. Login ulang ditolak.
    assert_eq!(
        mesin
            .dispatch(Action::Login {
                user_id: USER_KASIR_1,
                pin: "123456".to_owned(),
            })
            .err()
            .map(|e| e.code),
        Some(UiErrorCode::UserInactive)
    );
    Ok(())
}

#[test]
fn pekerja_unduh_staging_lebih_dari_50_halaman_lanjut_otomatis() -> TestResult {
    let (_dir, mesin, _) = buat_mesin_siap(5, Some(EPOCH_1), Some(TOKEN_1), true)?;
    let hash = buat_hash_pin("123456")?;
    let mut antrean = Vec::new();
    antrean.push(Err(ErrorUnduhJaringan::ResyncRequired {
        server_epoch: EPOCH_2,
        pesan: "EPOCH_MISMATCH".to_owned(),
    }));
    for hal in 1..=55_i64 {
        let from = hal - 1;
        let has_more = hal < 55;
        let mut tok = [0xB0_u8; 16];
        tok[15] = hal as u8;
        let mut pid = [0x60_u8; 16];
        pid[15] = hal as u8;
        let mut changes = vec![ubah_produk(
            hal,
            pid,
            &format!("SKU-{hal}"),
            &format!("Barang {hal}"),
            true,
        )];
        if hal == 55 {
            changes.push(ubah_user(56, USER_KASIR_1, "Budi", &hash, true));
            changes.push(ubah_role(
                57,
                USER_KASIR_1,
                UserRole::Cashier,
                STORE_ID.to_vec(),
            ));
            antrean.push(Ok(paket_bytes(from, 57, false, EPOCH_2, tok, changes)?));
        } else {
            antrean.push(Ok(paket_bytes(from, hal, has_more, EPOCH_2, tok, changes)?));
        }
    }
    let pengunduh = Arc::new(PengunduhAntrean::baru(antrean));
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;

    assert!(
        tunggu_sampai(&mesin, |s| !s.sync.downlink_resyncing
            && !s.sync.downlink_in_progress
            && s.users.iter().any(|u| u.user_id == USER_KASIR_1)),
        "staging > 50 halaman gagal dilanjutkan otomatis sampai selesai"
    );
    Ok(())
}

#[test]
fn kasir_nonaktif_di_tengah_sesi_otomatis_masuk_mode_terbatas_atau_logout() -> TestResult {
    let (_dir, mesin, _) = buat_mesin_siap(5, Some(EPOCH_1), Some(TOKEN_1), true)?;
    let hash = buat_hash_pin("123456")?;
    let p_init = paket_bytes(
        5,
        9,
        false,
        EPOCH_1,
        TOKEN_2,
        vec![
            ubah_user(6, USER_KASIR_1, "Budi", &hash, true),
            ubah_role(7, USER_KASIR_1, UserRole::Cashier, STORE_ID.to_vec()),
            ubah_user(8, USER_KASIR_2, "Ani", &hash, true),
            ubah_role(9, USER_KASIR_2, UserRole::Cashier, STORE_ID.to_vec()),
        ],
    )?;
    let p_nonaktif_1 = paket_bytes(
        9,
        10,
        false,
        EPOCH_1,
        TOKEN_2,
        vec![ubah_user(10, USER_KASIR_1, "Budi", &hash, false)],
    )?;
    let pengunduh = Arc::new(PengunduhAntrean::baru(vec![Ok(p_init), Ok(p_nonaktif_1)]));
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    assert!(tunggu_sampai(&mesin, |s| s.users.len() == 2));

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR_1,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 50_000,
    })?;

    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    assert!(
        tunggu_sampai(&mesin, |s| s
            .cashier
            .as_ref()
            .is_some_and(|c| c.hanya_tutup_shift)
            && s.screen == Screen::TutupKasir),
        "kasir pemilik shift terbuka yang dinonaktifkan di tengah sesi wajib masuk mode hanya_tutup_shift"
    );

    let v_tutup = mesin.dispatch(Action::CloseSession {
        counted_cash: 50_000,
        deposited_cash: 0,
        pin: "123456".to_owned(),
    })?;
    assert!(v_tutup.cashier.is_none());
    assert_eq!(v_tutup.screen, Screen::Masuk);
    Ok(())
}

#[test]
fn kasir_login_lalu_dinonaktifkan_tanpa_shift_langsung_logout() -> TestResult {
    let (_dir, mesin, _) = buat_mesin_siap(5, Some(EPOCH_1), Some(TOKEN_1), true)?;
    let hash = buat_hash_pin("123456")?;
    let p_init = paket_bytes(
        5,
        7,
        false,
        EPOCH_1,
        TOKEN_2,
        vec![
            ubah_user(6, USER_KASIR_1, "Budi", &hash, true),
            ubah_role(7, USER_KASIR_1, UserRole::Cashier, STORE_ID.to_vec()),
        ],
    )?;
    let p_nonaktif = paket_bytes(
        7,
        8,
        false,
        EPOCH_1,
        TOKEN_2,
        vec![ubah_user(8, USER_KASIR_1, "Budi", &hash, false)],
    )?;
    let pengunduh = Arc::new(PengunduhAntrean::baru(vec![Ok(p_init), Ok(p_nonaktif)]));
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    assert!(tunggu_sampai(&mesin, |s| s.users.len() == 1));

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR_1,
        pin: "123456".to_owned(),
    })?;
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    assert!(
        tunggu_sampai(&mesin, |s| s.cashier.is_none() && s.screen == Screen::Masuk),
        "kasir nonaktif tanpa shift terbuka wajib langsung logout"
    );
    Ok(())
}

#[test]
fn jualan_paralel_saat_staging_dan_atomic_swap_tidak_deadlock() -> TestResult {
    let (_dir, mesin, _) = buat_mesin_siap(5, Some(EPOCH_1), Some(TOKEN_1), true)?;
    let hash = buat_hash_pin("123456")?;
    let p_init = paket_bytes(
        5,
        10,
        false,
        EPOCH_1,
        TOKEN_2,
        vec![
            ubah_produk(6, PROD_1, "SKU1", "Kopi", true),
            ubah_barcode(7, "8991", PROD_1),
            ubah_harga(8, PROD_1, 10_000),
            ubah_user(9, USER_KASIR_1, "Budi", &hash, true),
            ubah_role(10, USER_KASIR_1, UserRole::Cashier, STORE_ID.to_vec()),
        ],
    )?;
    let p_resync = paket_bytes(
        0,
        5,
        false,
        EPOCH_2,
        TOKEN_2,
        vec![
            ubah_produk(1, PROD_1, "SKU1", "Kopi Baru", true),
            ubah_barcode(2, "8991", PROD_1),
            ubah_harga(3, PROD_1, 12_000),
            ubah_user(4, USER_KASIR_1, "Budi", &hash, true),
            ubah_role(5, USER_KASIR_1, UserRole::Cashier, STORE_ID.to_vec()),
        ],
    )?;
    let pengunduh = Arc::new(PengunduhAntrean::baru(vec![
        Ok(p_init),
        Err(ErrorUnduhJaringan::ResyncRequired {
            server_epoch: EPOCH_2,
            pesan: "EPOCH_MISMATCH".to_owned(),
        }),
        Ok(p_resync),
    ]));
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    assert!(tunggu_sampai(&mesin, |s| s.users.len() == 1));

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR_1,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 50_000,
    })?;

    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    for _ in 0..5 {
        let v_add = mesin.dispatch(Action::AddItem {
            product_id: PROD_1,
            qty_milli: 1_000,
        })?;
        let cart = v_add.cart.ok_or("cart kosong")?;
        mesin.dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 20_000,
        })?;
    }
    assert!(tunggu_sampai(&mesin, |s| !s.sync.downlink_resyncing
        && !s.sync.downlink_in_progress));
    let akhir = mesin.state_saat_ini()?;
    assert_eq!(akhir.sync.unsent_count, 6);
    Ok(())
}
