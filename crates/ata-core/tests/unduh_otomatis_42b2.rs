//! Tes wajib tugas `4.2b.2` (`ADR-0024`):
//! 1. Database lama versi 6 tetap bisa login & berjualan sesudah migrasi 0007 (`DEFAULT 1`).
//! 2. `simpan_identitas_perangkat` menulis `initial_sync_done = 0` dan memakai aturan
//!    `store_code` (`ADR-0025`) & `device_code` (`ADR-0026`).
//! 3. `initial_sync_done = 1` tersetel juga saat halaman terakhir kosong
//!    (`TidakAdaPerubahan` dan `SudahDiterapkan`) dalam transaksi yang sama.
//! 4. `has_more = true` tapi cursor tidak maju -> error, backoff, tidak berputar.
//! 5. Pekerja unduh tidak menelan `Ok(Err(..))` (status & UI diberi tahu).
//! 6. Unduhan lambat tidak memblokir `AddItem` dan `PayCash`.
//! 7. Panic/error dari callback pengunduh tidak mematikan pekerja atau aplikasi.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ata_core::db::{KunciDb, VERSI_SKEMA_TERBARU, buka_db};
use ata_core::perintah::hash_awal;
use ata_core::sesi::buat_hash_pin;
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    BarcodeChange, ChangeOperation, DownlinkChange, DownlinkPacket, PriceChange, ProductChange,
    RoleChange, UserChange, UserRole,
};
use ata_core::sinkron_turun::{
    ErrorUnduhJaringan, IdentitasPerangkatBaru, PengunduhSinkron, SumberPaket,
    bungkus_paket_online, jeda_backoff_unduh_ms, simpan_identitas_perangkat,
    terapkan_paket_unduh_bytes,
};
use ata_core::ui::{Action, MesinKasir, PembuatId, PemicuUnduh, SumberJam, UiErrorCode};
use prost::Message;
use rusqlite::{Connection, params};
use tempfile::tempdir;

const KUNCI_UJI: [u8; 32] = [0x42; 32];
const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const USER_ID: [u8; 16] = [0x44; 16];
const PRODUCT_ID: [u8; 16] = [0x55; 16];

struct JamUji {
    ms: Mutex<i64>,
}

impl JamUji {
    fn baru(awal_ms: i64) -> Self {
        Self {
            ms: Mutex::new(awal_ms),
        }
    }
    fn maju(&self, delta_ms: i64) {
        if let Ok(mut g) = self.ms.lock() {
            *g += delta_ms;
        }
    }
}

impl SumberJam for JamUji {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.ms.lock().map(|g| *g).unwrap_or(0))
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20_261_227)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdUji {
    n: AtomicUsize,
}

impl IdUji {
    fn baru() -> Self {
        Self {
            n: AtomicUsize::new(1),
        }
    }
}

impl PembuatId for IdUji {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({
            let v = self.n.fetch_add(1, Ordering::SeqCst) as u64;
            let mut id = [0u8; 16];
            id[8..].copy_from_slice(&v.to_be_bytes());
            id
        })
    }
}

fn buat_amplop_bytes(
    from_cursor: i64,
    next_cursor: i64,
    has_more: bool,
    changes: Vec<DownlinkChange>,
) -> Vec<u8> {
    let last_change_token = if next_cursor > 0 || !changes.is_empty() {
        vec![0xA1; 16]
    } else {
        Vec::new()
    };
    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor,
        next_cursor,
        has_more,
        changes,
        generated_at_ms: 1_700_000_000_000,
        restore_epoch: vec![0x11; 16],
        last_change_token,
    };
    bungkus_paket_online(&paket)
        .map(|a| a.encode_to_vec())
        .unwrap_or_default()
}

fn buat_perubahan_awal_toko(pin_hash: &str) -> Vec<DownlinkChange> {
    vec![
        DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::User(UserChange {
                user_id: USER_ID.to_vec(),
                name: "Kasir Uji".to_owned(),
                pin_hash: pin_hash.to_owned(),
                active: true,
            })),
        },
        DownlinkChange {
            change_seq: 2,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Role(RoleChange {
                user_id: USER_ID.to_vec(),
                role: UserRole::Cashier as i32,
                store_id: STORE_ID.to_vec(),
            })),
        },
        DownlinkChange {
            change_seq: 3,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Product(ProductChange {
                product_id: PRODUCT_ID.to_vec(),
                sku: "KOPI-01".to_owned(),
                name: "Kopi Hitam".to_owned(),
                active: true,
                ..Default::default()
            })),
        },
        DownlinkChange {
            change_seq: 4,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Barcode(BarcodeChange {
                code: "8991234567890".to_owned(),
                product_id: PRODUCT_ID.to_vec(),
            })),
        },
        DownlinkChange {
            change_seq: 5,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Price(PriceChange {
                product_id: PRODUCT_ID.to_vec(),
                valid_from_ms: 1_000,
                valid_to_ms: None,
                amount_rp: 15_000,
            })),
        },
    ]
}

fn buat_db_versi_6_lama(path: &std::path::Path) -> Result<(), String> {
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
    ] {
        conn.execute_batch(sql).map_err(|e| e.to_string())?;
        conn.pragma_update(None, "user_version", v)
            .map_err(|e| e.to_string())?;
    }

    let pin_hash = buat_hash_pin("123456").map_err(|e| format!("{e:?}"))?;
    let head = hash_awal(&TENANT_ID, &DEVICE_ID);
    conn.execute(
        "INSERT INTO device_state (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
         VALUES (1, ?1, ?2, ?3, 'TOKO-LAMA', 'KSR-01', 1, ?4, 0, 0, 0)",
        params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Siti Lama', 'cashier', ?2, 1)",
        params![&USER_ID[..], pin_hash],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO role_assignment (user_id, role, store_id)
         VALUES (?1, 'cashier', ?2)",
        params![&USER_ID[..], &STORE_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO product (product_id, sku, name, active)
         VALUES (?1, 'SKU-1', 'Teh Botol', 1)",
        params![&PRODUCT_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO price (product_id, valid_from, valid_to, amount)
         VALUES (?1, 1000, NULL, 10000)",
        params![&PRODUCT_ID[..]],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn database_lama_versi_6_tetap_bisa_login_dan_jual_sesudah_migrasi_0007() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("lama.db");
    buat_db_versi_6_lama(&db_path)?;

    const { assert!(VERSI_SKEMA_TERBARU >= 7) };
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mesin = MesinKasir::buka(
        &db_path,
        &kunci,
        Arc::new(JamUji::baru(1_700_000_000_000)),
        Arc::new(IdUji::baru()),
        1,
    )
    .map_err(|e| format!("{e:?}"))?;

    let s0 = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(
        s0.sync.initial_sync_done,
        "DB lama hasil migrasi 0007 DEFAULT 1 harus langsung siap"
    );

    mesin
        .dispatch(Action::Login {
            user_id: USER_ID,
            pin: "123456".to_owned(),
        })
        .map_err(|e| format!("{e:?}"))?;
    mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .map_err(|e| format!("{e:?}"))?;
    let s_add = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        })
        .map_err(|e| format!("{e:?}"))?;
    let cart = s_add.cart.ok_or_else(|| "keranjang kosong".to_owned())?;
    let s_bayar = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 20_000,
        })
        .map_err(|e| format!("{e:?}"))?;
    assert!(s_bayar.payment.is_some());
    Ok(())
}

#[test]
fn simpan_identitas_perangkat_validasi_kode_dan_tahan_penjualan() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("baru.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;

    let err_store = simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO_SALAH".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    );
    assert!(err_store.is_err(), "store_code dengan '_' harus ditolak");

    let err_dev = simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "12345678901234567".to_owned(),
        },
    );
    assert!(err_dev.is_err(), "device_code 17 karakter harus ditolak");

    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;

    assert!(
        simpan_identitas_perangkat(
            db.conn_mut(),
            &IdentitasPerangkatBaru {
                tenant_id: TENANT_ID,
                store_id: STORE_ID,
                device_id: DEVICE_ID,
                store_code: "TOKO-01".to_owned(),
                device_code: "KSR-01".to_owned(),
            },
        )
        .is_err()
    );
    drop(db);

    let mesin = MesinKasir::buka(
        &db_path,
        &kunci,
        Arc::new(JamUji::baru(1_700_000_000_000)),
        Arc::new(IdUji::baru()),
        1,
    )
    .map_err(|e| format!("{e:?}"))?;
    let s0 = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(!s0.sync.initial_sync_done);

    let err_login = mesin.dispatch(Action::Login {
        user_id: USER_ID,
        pin: "123456".to_owned(),
    });
    assert_eq!(
        err_login.err().map(|e| e.code),
        Some(UiErrorCode::DeviceNotReady)
    );
    Ok(())
}

#[test]
fn initial_sync_done_disetel_saat_halaman_terakhir_kosong_dan_sudah_diterapkan()
-> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("kosong.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;

    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;

    // Jalur TidakAdaPerubahan: cursor 0 -> 0, changes kosong, has_more = false.
    let kosong = buat_amplop_bytes(0, 0, false, Vec::new());
    terapkan_paket_unduh_bytes(db.conn_mut(), &kosong, SumberPaket::Online, None)
        .map_err(|e| format!("{e:?}"))?;
    let done: i64 = db
        .conn()
        .query_row(
            "SELECT initial_sync_done FROM device_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(
        done, 1,
        "initial_sync_done harus 1 pada jalur TidakAdaPerubahan"
    );

    // Jalur SudahDiterapkan: cursor = 5, initial_sync_done = 0, next_cursor = 4, has_more = false.
    db.conn()
        .execute(
            "UPDATE device_state SET sync_cursor = 5, initial_sync_done = 0 WHERE one = 1",
            [],
        )
        .map_err(|e| e.to_string())?;
    let lama = buat_amplop_bytes(0, 4, false, Vec::new());
    terapkan_paket_unduh_bytes(db.conn_mut(), &lama, SumberPaket::Online, None)
        .map_err(|e| format!("{e:?}"))?;
    let done2: i64 = db
        .conn()
        .query_row(
            "SELECT initial_sync_done FROM device_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    assert_eq!(
        done2, 0,
        "initial_sync_done harus tetap 0 pada jalur SudahDiterapkan (Pilihan B, ADR-0027)"
    );
    Ok(())
}

struct PengunduhStalled {
    panggilan: AtomicUsize,
}

impl PengunduhSinkron for PengunduhStalled {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        self.panggilan.fetch_add(1, Ordering::SeqCst);
        Ok(buat_amplop_bytes(0, 0, true, Vec::new()))
    }
}

#[test]
fn has_more_true_tapi_cursor_tidak_maju_dianggap_error_tanpa_berputar() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("stalled.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let mesin = MesinKasir::buka(
        &db_path,
        &kunci,
        Arc::new(JamUji::baru(1_700_000_000_000)),
        Arc::new(IdUji::baru()),
        1,
    )
    .map_err(|e| format!("{e:?}"))?;

    let pengunduh = Arc::new(PengunduhStalled {
        panggilan: AtomicUsize::new(0),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    assert_eq!(
        pengunduh.panggilan.load(Ordering::SeqCst),
        1,
        "pekerja tidak boleh berputar saat cursor tidak maju"
    );
    let s = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        s.sync.downlink_last_error_code.as_deref(),
        Some("CURSOR_STALLED")
    );
    Ok(())
}

struct PengunduhLambat {
    masuk_tx: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
    lepas_rx: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    dilepas_sebelum_timeout: AtomicBool,
    bytes: Vec<u8>,
}

impl PengunduhSinkron for PengunduhLambat {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        if let Ok(mut guard) = self.masuk_tx.lock()
            && let Some(tx) = guard.take()
        {
            let _ = tx.send(());
        }
        let rx = self.lepas_rx.lock().ok().and_then(|mut guard| guard.take());
        if let Some(rx) = rx {
            // Batas tunggu agar tes tidak menggantung bila kasir benar-benar terblokir.
            let dilepas = rx.recv_timeout(Duration::from_secs(3)).is_ok();
            self.dilepas_sebelum_timeout
                .store(dilepas, Ordering::SeqCst);
        }
        Ok(self.bytes.clone())
    }
}

#[test]
fn unduhan_lambat_tidak_memblokir_kasir_scan_atau_bayar() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("lambat.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    let pin_hash = buat_hash_pin("123456").map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let awal = buat_amplop_bytes(0, 5, false, buat_perubahan_awal_toko(&pin_hash));
    terapkan_paket_unduh_bytes(db.conn_mut(), &awal, SumberPaket::Online, None)
        .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let jam = Arc::new(JamUji::baru(1_700_000_000_000));
    let mesin = MesinKasir::buka(&db_path, &kunci, jam, Arc::new(IdUji::baru()), 1)
        .map_err(|e| format!("{e:?}"))?;
    mesin
        .dispatch(Action::Login {
            user_id: USER_ID,
            pin: "123456".to_owned(),
        })
        .map_err(|e| format!("{e:?}"))?;
    mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .map_err(|e| format!("{e:?}"))?;

    let (masuk_tx, masuk_rx) = std::sync::mpsc::channel();
    let (lepas_tx, lepas_rx) = std::sync::mpsc::channel();
    let pengunduh = Arc::new(PengunduhLambat {
        masuk_tx: std::sync::Mutex::new(Some(masuk_tx)),
        lepas_rx: std::sync::Mutex::new(Some(lepas_rx)),
        dilepas_sebelum_timeout: AtomicBool::new(false),
        bytes: buat_amplop_bytes(5, 5, false, Vec::new()),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;

    masuk_rx
        .recv_timeout(Duration::from_secs(3))
        .map_err(|_| "pengunduh tiruan tidak kunjung masuk dalam 3 detik".to_owned())?;

    let barcode = mesin
        .cari_barcode_tepat("8991234567890")
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        barcode.is_some(),
        "cari_barcode_tepat harus menemukan barang saat unduhan lambat"
    );
    let s_add = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        })
        .map_err(|e| format!("{e:?}"))?;
    let cart = s_add.cart.ok_or_else(|| "keranjang kosong".to_owned())?;
    mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 20_000,
        })
        .map_err(|e| format!("{e:?}"))?;

    // Sinyal pelepas baru dikirim SESUDAH cari_barcode_tepat + AddItem + PayCash selesai.
    let sinyal_diterima = lepas_tx.send(()).is_ok();
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));
    assert!(
        sinyal_diterima && pengunduh.dilepas_sebelum_timeout.load(Ordering::SeqCst),
        "kasir terblokir: unduhan sudah timeout sebelum AddItem + PayCash selesai mengirim sinyal"
    );
    Ok(())
}

struct PengunduhErrorLaluSukses {
    gagal_sekali: AtomicBool,
    bytes: Vec<u8>,
}

impl PengunduhSinkron for PengunduhErrorLaluSukses {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        if !self.gagal_sekali.swap(true, Ordering::SeqCst) {
            return Err(ErrorUnduhJaringan::Sementara(
                "simulasi exception callback".to_owned(),
            ));
        }
        Ok(self.bytes.clone())
    }
}

#[test]
fn error_callback_pengunduh_terlihat_di_status_dan_pekerja_tetap_hidup() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("err_unduh.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let jam = Arc::new(JamUji::baru(1_700_000_000_000));
    let mesin = MesinKasir::buka(&db_path, &kunci, jam.clone(), Arc::new(IdUji::baru()), 1)
        .map_err(|e| format!("{e:?}"))?;

    let pengunduh = Arc::new(PengunduhErrorLaluSukses {
        gagal_sekali: AtomicBool::new(false),
        bytes: buat_amplop_bytes(0, 0, false, Vec::new()),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let s1 = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(
        s1.sync.downlink_last_error_code.is_some(),
        "error callback pengunduh harus terlihat di SyncView"
    );
    assert!(!s1.sync.initial_sync_done);

    // Majukan jam melewati backoff dan picu siklus kedua.
    jam.maju(600_000);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let s2 = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(s2.sync.initial_sync_done);
    assert!(s2.sync.downlink_last_error_code.is_none());
    Ok(())
}

struct JamNyata {
    awal: Instant,
    dasar_ms: i64,
}

impl JamNyata {
    fn baru(dasar_ms: i64) -> Self {
        Self {
            awal: Instant::now(),
            dasar_ms,
        }
    }
}

impl SumberJam for JamNyata {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        let elapsed = i64::try_from(self.awal.elapsed().as_millis())
            .map_err(|_| ata_core::jam_sistem::ErrorJam::JamDindingTidakValid)?;
        Ok(self.dasar_ms.saturating_add(elapsed))
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20_261_227)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct PengunduhGagalSekaliLaluSukses {
    panggilan: AtomicUsize,
    bytes_sukses: Vec<u8>,
}

impl PengunduhSinkron for PengunduhGagalSekaliLaluSukses {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        let ke = self.panggilan.fetch_add(1, Ordering::SeqCst);
        if ke == 0 {
            return Err(ErrorUnduhJaringan::Sementara("putus sesaat".to_owned()));
        }
        Ok(self.bytes_sukses.clone())
    }
}

#[test]
fn coba_ulang_unduh_jalan_sendiri_tanpa_picu_unduh() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("auto_retry.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let jam = Arc::new(JamNyata::baru(1_700_000_000_000));
    let mesin = MesinKasir::buka(&db_path, &kunci, jam, Arc::new(IdUji::baru()), 1)
        .map_err(|e| format!("{e:?}"))?;

    let pengunduh = Arc::new(PengunduhGagalSekaliLaluSukses {
        panggilan: AtomicUsize::new(0),
        bytes_sukses: buat_amplop_bytes(0, 0, false, Vec::new()),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    // Hanya SATU kali picu_unduh. Coba ulang harus jalan sendiri sesudah backoff (~2-2.5 dtk).
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;

    let batas = Instant::now() + Duration::from_secs(5);
    let mut sukses = false;
    while Instant::now() < batas {
        let s = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
        if s.sync.initial_sync_done && s.sync.downlink_last_error_code.is_none() {
            sukses = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        sukses,
        "pekerja harus mencoba ulang sendiri tanpa picu_unduh kedua"
    );
    assert!(pengunduh.panggilan.load(Ordering::SeqCst) >= 2);
    Ok(())
}

#[test]
fn pemicu_aplikasi_dibuka_melewati_backoff() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("bypass_backoff.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let jam = Arc::new(JamUji::baru(1_700_000_000_000));
    let mesin = MesinKasir::buka(&db_path, &kunci, jam, Arc::new(IdUji::baru()), 1)
        .map_err(|e| format!("{e:?}"))?;
    let pengunduh = Arc::new(PengunduhGagalSekaliLaluSukses {
        panggilan: AtomicUsize::new(0),
        bytes_sukses: buat_amplop_bytes(0, 0, false, Vec::new()),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let s1 = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(!s1.sync.initial_sync_done);
    assert!(s1.sync.downlink_last_error_code.is_some());

    // Tanpa memajukan jam, pemicu AplikasiDibuka harus melewati backoff dan langsung berhasil.
    mesin
        .picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)
        .map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let s2 = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(s2.sync.initial_sync_done);
    assert!(s2.sync.downlink_last_error_code.is_none());
    Ok(())
}

#[test]
fn mesin_kasir_bisa_ditutup_saat_pekerja_menunggu_backoff() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("drop_backoff.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let jam = Arc::new(JamUji::baru(1_700_000_000_000));
    let mesin = MesinKasir::buka(&db_path, &kunci, jam, Arc::new(IdUji::baru()), 1)
        .map_err(|e| format!("{e:?}"))?;
    let pengunduh = Arc::new(PengunduhGagalSekaliLaluSukses {
        panggilan: AtomicUsize::new(0),
        bytes_sukses: buat_amplop_bytes(0, 0, false, Vec::new()),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let t0 = Instant::now();
    drop(mesin);
    assert!(
        t0.elapsed() < Duration::from_millis(500),
        "drop(MesinKasir) tidak boleh macet saat pekerja menunggu backoff"
    );
    Ok(())
}

struct PengunduhBanyakHalaman {
    total_halaman: i64,
    panggilan: AtomicUsize,
}

impl PengunduhSinkron for PengunduhBanyakHalaman {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        self.panggilan.fetch_add(1, Ordering::SeqCst);
        let next = cursor + 1;
        let has_more = next < self.total_halaman;
        let prod_id = {
            let mut id = [0x70u8; 16];
            id[8..].copy_from_slice(&(next as u64).to_be_bytes());
            id
        };
        let change = DownlinkChange {
            change_seq: next,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Product(ProductChange {
                product_id: prod_id.to_vec(),
                sku: format!("SKU-{next}"),
                name: format!("Produk {next}"),
                active: true,
                ..Default::default()
            })),
        };
        Ok(buat_amplop_bytes(cursor, next, has_more, vec![change]))
    }
}

#[test]
fn lebih_dari_50_halaman_has_more_berlanjut_otomatis() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("banyak_hal.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let mesin = MesinKasir::buka(
        &db_path,
        &kunci,
        Arc::new(JamUji::baru(1_700_000_000_000)),
        Arc::new(IdUji::baru()),
        1,
    )
    .map_err(|e| format!("{e:?}"))?;

    let pengunduh = Arc::new(PengunduhBanyakHalaman {
        total_halaman: 55,
        panggilan: AtomicUsize::new(0),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(10)));

    let s = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(
        s.sync.initial_sync_done,
        "semua 55 halaman has_more harus selesai otomatis"
    );
    assert_eq!(pengunduh.panggilan.load(Ordering::SeqCst), 55);
    Ok(())
}

struct PengunduhPaketUsang {
    bytes: Vec<u8>,
}

impl PengunduhSinkron for PengunduhPaketUsang {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        Ok(self.bytes.clone())
    }
}

#[test]
fn sudah_diterapkan_saat_initial_sync_done_nol_catat_error_dan_backoff() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("stale_unduh.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    db.conn()
        .execute(
            "UPDATE device_state SET sync_cursor = 5, initial_sync_done = 0 WHERE one = 1",
            [],
        )
        .map_err(|e| e.to_string())?;
    drop(db);

    let mesin = MesinKasir::buka(
        &db_path,
        &kunci,
        Arc::new(JamUji::baru(1_700_000_000_000)),
        Arc::new(IdUji::baru()),
        1,
    )
    .map_err(|e| format!("{e:?}"))?;

    let pengunduh = Arc::new(PengunduhPaketUsang {
        bytes: buat_amplop_bytes(0, 4, false, Vec::new()),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let s = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(!s.sync.initial_sync_done);
    assert!(
        s.sync.downlink_last_error_code.is_some(),
        "SudahDiterapkan saat initial_sync_done=0 harus mencatat error dan backoff"
    );
    Ok(())
}

#[test]
fn jam_mundur_saat_backoff_tidak_menahan_unduhan() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("jam_mundur.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let jam = Arc::new(JamUji::baru(1_700_000_000_000));
    let mesin = MesinKasir::buka(&db_path, &kunci, jam.clone(), Arc::new(IdUji::baru()), 1)
        .map_err(|e| format!("{e:?}"))?;
    let pengunduh = Arc::new(PengunduhGagalSekaliLaluSukses {
        panggilan: AtomicUsize::new(0),
        bytes_sukses: buat_amplop_bytes(0, 0, false, Vec::new()),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    // Mundurkan jam HP 1 jam ke belakang.
    jam.maju(-3_600_000);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let s = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(
        s.sync.initial_sync_done,
        "jam HP mundur tidak boleh menahan unduhan lama"
    );
    Ok(())
}

#[test]
fn jitter_backoff_unduh_berbeda_antar_device_id() {
    let dev_a = [0x11u8; 16];
    let dev_b = [0x22u8; 16];
    let mut ada_beda = false;
    for retry in 1..=6 {
        let ja = jeda_backoff_unduh_ms(retry, &dev_a);
        let jb = jeda_backoff_unduh_ms(retry, &dev_b);
        assert!(
            (2_000..=375_000).contains(&ja),
            "jeda A di luar rentang wajar: {ja}"
        );
        assert!(
            (2_000..=375_000).contains(&jb),
            "jeda B di luar rentang wajar: {jb}"
        );
        if ja != jb {
            ada_beda = true;
        }
    }
    assert!(ada_beda, "jitter backoff harus berbeda antar device_id");
}

struct PengunduhPanicSekali {
    sudah_panic: AtomicBool,
    bytes_sukses: Vec<u8>,
}

impl PengunduhSinkron for PengunduhPanicSekali {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        if !self.sudah_panic.swap(true, Ordering::SeqCst) {
            std::panic::resume_unwind(Box::new("simulasi panic callback pengunduh"));
        }
        Ok(self.bytes_sukses.clone())
    }
}

#[test]
fn callback_pengunduh_panic_tercatat_dan_pekerja_tetap_hidup() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("panic_unduh.db");
    let kunci = KunciDb::dari_bytes(KUNCI_UJI);
    let mut db = buka_db(&db_path, &kunci).map_err(|e| format!("{e:?}"))?;
    simpan_identitas_perangkat(
        db.conn_mut(),
        &IdentitasPerangkatBaru {
            tenant_id: TENANT_ID,
            store_id: STORE_ID,
            device_id: DEVICE_ID,
            store_code: "TOKO-01".to_owned(),
            device_code: "KSR-01".to_owned(),
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    drop(db);

    let jam = Arc::new(JamUji::baru(1_700_000_000_000));
    let mesin = MesinKasir::buka(&db_path, &kunci, jam.clone(), Arc::new(IdUji::baru()), 1)
        .map_err(|e| format!("{e:?}"))?;

    let pengunduh = Arc::new(PengunduhPanicSekali {
        sudah_panic: AtomicBool::new(false),
        bytes_sukses: buat_amplop_bytes(0, 0, false, Vec::new()),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let s1 = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        s1.sync.downlink_last_error_code.as_deref(),
        Some("DOWNLOADER_PANIC")
    );
    assert!(!s1.sync.initial_sync_done);

    jam.maju(600_000);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));

    let s2 = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(s2.sync.initial_sync_done);
    assert!(s2.sync.downlink_last_error_code.is_none());
    Ok(())
}
