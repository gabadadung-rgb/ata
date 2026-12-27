//! Tes TDD (diharapkan gagal sebelum perbaikan) untuk BUG-0021 pilihan C:
//! - Keranjang `open` otomatis menjadi `dropped` saat tutup kasir.
//! - Keranjang `held` tetap `held` saat tutup kasir, lalu saat `ResumeCart`
//!   harga baris disegarkan dari tabel `price` aktif pada waktu `sekarang_ms`.

use std::sync::{
    Arc,
    atomic::{AtomicI64, AtomicU64, Ordering},
};

use ata_core::db::{KunciDb, buka_db};
use ata_core::perintah::hash_awal;
use ata_core::sesi::buat_hash_pin;
use ata_core::uang::SKALA_MILLI;
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam, UiErrorCode};
use tempfile::tempdir;

const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const USER_KASIR: [u8; 16] = [0x44; 16];
const PRODUK_A: [u8; 16] = [0xA1; 16];
const KUNCI_DB: [u8; 32] = [0x5A; 32];

struct JamAtur {
    waktu_ms: AtomicI64,
    tanggal: AtomicU64,
}

impl JamAtur {
    fn baru(waktu_ms: i64, tanggal: u32) -> Self {
        Self {
            waktu_ms: AtomicI64::new(waktu_ms),
            tanggal: AtomicU64::new(u64::from(tanggal)),
        }
    }

    fn set(&self, waktu_ms: i64, tanggal: u32) {
        self.waktu_ms.store(waktu_ms, Ordering::SeqCst);
        self.tanggal.store(u64::from(tanggal), Ordering::SeqCst);
    }
}

impl SumberJam for JamAtur {
    fn sekarang_ms(&self) -> i64 {
        self.waktu_ms.load(Ordering::SeqCst)
    }

    fn tanggal_bisnis(&self) -> u32 {
        self.tanggal.load(Ordering::SeqCst) as u32
    }
}

struct IdBerurutan {
    penghitung: AtomicU64,
}

impl IdBerurutan {
    fn baru(awal: u64) -> Self {
        Self {
            penghitung: AtomicU64::new(awal),
        }
    }
}

impl PembuatId for IdBerurutan {
    fn id_baru(&self) -> [u8; 16] {
        let n = self.penghitung.fetch_add(1, Ordering::SeqCst);
        let mut id = [0u8; 16];
        id[8..].copy_from_slice(&n.to_be_bytes());
        id
    }
}

fn siapkan_db_awal(jalur: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let db = buka_db(jalur, &KunciDb::dari_bytes(KUNCI_DB))?;
    let genesis = hash_awal(&TENANT_ID, &DEVICE_ID);
    let pin_hash = buat_hash_pin("123456")?;

    db.conn().execute(
        "INSERT INTO device_state
         (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
         VALUES (1, ?1, ?2, ?3, 'KSR1', 'TK01', 1, ?4, 0, 0, 0)",
        (&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &genesis[..]),
    )?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, failed_tries, locked_until, active)
         VALUES (?1, 'Budi', 'cashier', ?2, 0, NULL, 1)",
        (&USER_KASIR[..], pin_hash),
    )?;
    db.conn().execute(
        "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'SKU-001', 'Kopi', 1)",
        [&PRODUK_A[..]],
    )?;
    db.conn().execute(
        "INSERT INTO barcode (code, product_id) VALUES ('8990001', ?1)",
        [&PRODUK_A[..]],
    )?;
    db.conn().execute(
        "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 0, NULL, 10000)",
        [&PRODUK_A[..]],
    )?;
    Ok(())
}

#[test]
fn keranjang_open_otomatis_dropped_saat_tutup_kasir() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let jalur = dir.path().join("bug21_open.db");
    siapkan_db_awal(&jalur)?;

    let t1 = 1_767_000_000_000_i64;
    let jam = Arc::new(JamAtur::baru(t1, 20261226));
    let id_gen = Arc::new(IdBerurutan::baru(1));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam.clone(), id_gen, 1)?;

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 100_000,
    })?;

    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_A,
        qty_milli: SKALA_MILLI,
    })?;
    let cart_open = s.cart.ok_or("cart open harus ada")?;

    let _ = mesin.dispatch(Action::CloseSession {
        counted_cash: 100_000,
        deposited_cash: 0,
    })?;

    let db = buka_db(&jalur, &KunciDb::dari_bytes(KUNCI_DB))?;
    let state_cart: String = db.conn().query_row(
        "SELECT state FROM cart WHERE cart_id = ?1",
        [&cart_open.cart_id[..]],
        |r| r.get(0),
    )?;
    assert_eq!(state_cart, "dropped", "keranjang open wajib menjadi dropped saat tutup kasir");

    jam.set(t1 + 86_400_000, 20261227);
    let _ = mesin.dispatch(Action::OpenSession {
        opening_cash: 50_000,
    })?;

    let err = mesin.dispatch(Action::PayCash {
        cart_id: cart_open.cart_id,
        revision: cart_open.revision,
        paid: 10_000,
    });
    assert_eq!(err.err().map(|e| e.code), Some(UiErrorCode::CartNotOpen));
    Ok(())
}

#[test]
fn keranjang_held_disegarkan_harga_terbaru_saat_resume() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let jalur = dir.path().join("bug21_held.db");
    siapkan_db_awal(&jalur)?;

    let t1 = 1_767_000_000_000_i64;
    let jam = Arc::new(JamAtur::baru(t1, 20261226));
    let id_gen = Arc::new(IdBerurutan::baru(1));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam.clone(), id_gen, 1)?;

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 100_000,
    })?;

    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_A,
        qty_milli: SKALA_MILLI,
    })?;
    let cart_held = s.cart.ok_or("cart held harus ada")?;
    let _ = mesin.dispatch(Action::HoldCart {
        cart_id: cart_held.cart_id,
        revision: cart_held.revision,
    })?;

    let _ = mesin.dispatch(Action::CloseSession {
        counted_cash: 100_000,
        deposited_cash: 0,
    })?;

    let t2 = t1 + 86_400_000;
    {
        let db = buka_db(&jalur, &KunciDb::dari_bytes(KUNCI_DB))?;
        db.conn().execute(
            "UPDATE price SET valid_to = ?1 WHERE product_id = ?2 AND valid_to IS NULL",
            (t2, &PRODUK_A[..]),
        )?;
        db.conn().execute(
            "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, ?2, NULL, 20000)",
            (&PRODUK_A[..], t2),
        )?;
    }

    jam.set(t2, 20261227);
    let _ = mesin.dispatch(Action::OpenSession {
        opening_cash: 50_000,
    })?;

    let s_resume = mesin.dispatch(Action::ResumeCart {
        cart_id: cart_held.cart_id,
        revision: cart_held.revision + 1,
    })?;
    let c = s_resume.cart.ok_or("cart harus aktif lagi setelah resume")?;
    assert_eq!(c.lines.first().map(|l| l.unit_price), Some(20_000));
    assert_eq!(c.total, 20_000);
    Ok(())
}

#[test]
fn keranjang_held_gagal_resume_bila_produk_nonaktif() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let jalur = dir.path().join("bug21_nonaktif.db");
    siapkan_db_awal(&jalur)?;

    let t1 = 1_767_000_000_000_i64;
    let jam = Arc::new(JamAtur::baru(t1, 20261226));
    let id_gen = Arc::new(IdBerurutan::baru(1));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam.clone(), id_gen, 1)?;

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 100_000,
    })?;

    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_A,
        qty_milli: SKALA_MILLI,
    })?;
    let cart_held = s.cart.ok_or("cart held harus ada")?;
    let _ = mesin.dispatch(Action::HoldCart {
        cart_id: cart_held.cart_id,
        revision: cart_held.revision,
    })?;

    {
        let db = buka_db(&jalur, &KunciDb::dari_bytes(KUNCI_DB))?;
        db.conn().execute(
            "UPDATE product SET active = 0 WHERE product_id = ?1",
            [&PRODUK_A[..]],
        )?;
    }

    let err = mesin.dispatch(Action::ResumeCart {
        cart_id: cart_held.cart_id,
        revision: cart_held.revision + 1,
    });
    assert_eq!(err.err().map(|e| e.code), Some(UiErrorCode::ProductInactive));
    Ok(())
}
