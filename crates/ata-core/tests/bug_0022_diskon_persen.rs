//! Tes TDD (diharapkan gagal sebelum perbaikan) untuk BUG-0022 pilihan A:
//! - Diskon persen (`Diskon::PersenBps`) pada baris dan keranjang dihitung ulang
//!   setiap kali jumlah barang berubah atau baris dihapus.
//! - Diskon nominal (`Diskon::Nominal`) tetap bernilai rupiah yang sama saat qty naik.

use std::sync::{
    Arc,
    atomic::{AtomicI64, AtomicU64, Ordering},
};

use ata_core::db::{KunciDb, buka_db};
use ata_core::perintah::hash_awal;
use ata_core::sesi::buat_hash_pin;
use ata_core::uang::{Diskon, Rupiah, SKALA_MILLI};
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam};
use tempfile::tempdir;

const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const USER_KASIR: [u8; 16] = [0x44; 16];
const PRODUK_A: [u8; 16] = [0xA1; 16];
const PRODUK_B: [u8; 16] = [0xA2; 16];
const KUNCI_DB: [u8; 32] = [0x5A; 32];

struct JamTetap {
    waktu_ms: AtomicI64,
    tanggal: u32,
}

impl JamTetap {
    fn baru(waktu_ms: i64, tanggal: u32) -> Self {
        Self {
            waktu_ms: AtomicI64::new(waktu_ms),
            tanggal,
        }
    }
}

impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.waktu_ms.load(Ordering::SeqCst))
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(self.tanggal)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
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
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({
            let n = self.penghitung.fetch_add(1, Ordering::SeqCst);
            let mut id = [0u8; 16];
            id[8..].copy_from_slice(&n.to_be_bytes());
            id
        })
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
    for (id, sku, nama, barcode, harga) in [
        (&PRODUK_A[..], "SKU-001", "Kopi", "8990001", 10_000_i64),
        (&PRODUK_B[..], "SKU-002", "Teh", "8990002", 10_000_i64),
    ] {
        db.conn().execute(
            "INSERT INTO product (product_id, sku, name, active) VALUES (?1, ?2, ?3, 1)",
            (id, sku, nama),
        )?;
        db.conn().execute(
            "INSERT INTO barcode (code, product_id) VALUES (?1, ?2)",
            (barcode, id),
        )?;
        db.conn().execute(
            "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 0, NULL, ?2)",
            (id, harga),
        )?;
    }
    Ok(())
}

#[test]
fn diskon_persen_baris_dan_keranjang_dihitung_ulang_saat_qty_berubah()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let jalur = dir.path().join("bug22_qty.db");
    siapkan_db_awal(&jalur)?;

    let jam = Arc::new(JamTetap::baru(1_767_000_000_000, 20261226));
    let id_gen = Arc::new(IdBerurutan::baru(1));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam, id_gen, 1)?;

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 100_000,
    })?;

    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_A,
        qty_milli: 2 * SKALA_MILLI,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;

    let s = mesin.dispatch(Action::SetLineDiscount {
        line_no: 1,
        discount: Diskon::PersenBps(1_000),
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.discount_line, 2_000);

    let s = mesin.dispatch(Action::SetCartDiscount {
        discount: Diskon::PersenBps(1_000),
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.discount_cart, 1_800);
    assert_eq!(c.total, 16_200);

    // Naikkan qty ke 4 -> subtotal 40.000, diskon baris 10% = 4.000, diskon keranjang 10% = 3.600.
    let s = mesin.dispatch(Action::SetQty {
        line_no: 1,
        qty_milli: 4 * SKALA_MILLI,
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(
        c.discount_line, 4_000,
        "diskon baris persen wajib dihitung ulang"
    );
    assert_eq!(
        c.discount_cart, 3_600,
        "diskon keranjang persen wajib dihitung ulang"
    );
    assert_eq!(c.total, 32_400);

    // Turunkan qty ke 1 -> subtotal 10.000, diskon baris 10% = 1.000, diskon keranjang 10% = 900.
    let s = mesin.dispatch(Action::SetQty {
        line_no: 1,
        qty_milli: SKALA_MILLI,
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.discount_line, 1_000);
    assert_eq!(c.discount_cart, 900);
    assert_eq!(c.total, 8_100);
    Ok(())
}

#[test]
fn diskon_nominal_tetap_saat_qty_naik() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let jalur = dir.path().join("bug22_nominal.db");
    siapkan_db_awal(&jalur)?;

    let jam = Arc::new(JamTetap::baru(1_767_000_000_000, 20261226));
    let id_gen = Arc::new(IdBerurutan::baru(1));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam, id_gen, 1)?;

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 100_000,
    })?;

    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_A,
        qty_milli: 2 * SKALA_MILLI,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;

    let s = mesin.dispatch(Action::SetLineDiscount {
        line_no: 1,
        discount: Diskon::Nominal(Rupiah::dari_i64(2_000)),
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;

    let s = mesin.dispatch(Action::SetCartDiscount {
        discount: Diskon::Nominal(Rupiah::dari_i64(1_000)),
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;

    let s = mesin.dispatch(Action::SetQty {
        line_no: 1,
        qty_milli: 4 * SKALA_MILLI,
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.discount_line, 2_000);
    assert_eq!(c.discount_cart, 1_000);
    assert_eq!(c.total, 37_000);
    Ok(())
}

#[test]
fn diskon_persen_keranjang_dihitung_ulang_saat_baris_dihapus()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let jalur = dir.path().join("bug22_hapus.db");
    siapkan_db_awal(&jalur)?;

    let jam = Arc::new(JamTetap::baru(1_767_000_000_000, 20261226));
    let id_gen = Arc::new(IdBerurutan::baru(1));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam, id_gen, 1)?;

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 100_000,
    })?;

    let _ = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_A,
        qty_milli: SKALA_MILLI,
    })?;
    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_B,
        qty_milli: SKALA_MILLI,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;

    let s = mesin.dispatch(Action::SetCartDiscount {
        discount: Diskon::PersenBps(1_000),
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.discount_cart, 2_000);

    let s = mesin.dispatch(Action::RemoveLine {
        line_no: 2,
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.subtotal, 10_000);
    assert_eq!(
        c.discount_cart, 1_000,
        "diskon keranjang persen wajib dihitung ulang saat baris dihapus"
    );
    assert_eq!(c.total, 9_000);
    Ok(())
}

#[test]
fn diskon_persen_keranjang_dihitung_ulang_saat_tambah_barang()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let jalur = dir.path().join("bug22_tambah.db");
    siapkan_db_awal(&jalur)?;

    let jam = Arc::new(JamTetap::baru(1_767_000_000_000, 20261226));
    let id_gen = Arc::new(IdBerurutan::baru(1));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam, id_gen, 1)?;

    mesin.dispatch(Action::Login {
        user_id: USER_KASIR,
        pin: "123456".to_owned(),
    })?;
    mesin.dispatch(Action::OpenSession {
        opening_cash: 100_000,
    })?;

    // Tambah 1 x PRODUK_A (10.000) dan beri diskon keranjang 10% (1.000).
    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_A,
        qty_milli: SKALA_MILLI,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    let s = mesin.dispatch(Action::SetCartDiscount {
        discount: Diskon::PersenBps(1_000),
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.subtotal, 10_000);
    assert_eq!(c.discount_cart, 1_000);
    assert_eq!(c.total, 9_000);

    // Tambah BARIS BARU: 1 x PRODUK_B (10.000) -> subtotal 20.000, diskon keranjang 10% = 2.000.
    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_B,
        qty_milli: SKALA_MILLI,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.lines.len(), 2);
    assert_eq!(c.subtotal, 20_000);
    assert_eq!(
        c.discount_cart, 2_000,
        "diskon keranjang persen wajib dihitung ulang saat tambah baris baru"
    );
    assert_eq!(c.total, 18_000);

    // Tambah BARIS YANG DIGABUNG: 1 x PRODUK_A (10.000) -> qty baris 1 jadi 2, subtotal 30.000, diskon keranjang 10% = 3.000.
    let s = mesin.dispatch(Action::AddItem {
        product_id: PRODUK_A,
        qty_milli: SKALA_MILLI,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.lines.len(), 2, "PRODUK_A harus digabung ke baris 1");
    assert_eq!(c.lines.first().map(|l| l.qty_milli), Some(2 * SKALA_MILLI));
    assert_eq!(c.subtotal, 30_000);
    assert_eq!(
        c.discount_cart, 3_000,
        "diskon keranjang persen wajib dihitung ulang saat baris digabung"
    );
    assert_eq!(c.total, 27_000);

    // Ubah diskon baris 2 menjadi 10% (1.000) -> setelah diskon baris = 29.000, diskon keranjang 10% = 2.900.
    let s = mesin.dispatch(Action::SetLineDiscount {
        line_no: 2,
        discount: Diskon::PersenBps(1_000),
        revision: c.revision,
    })?;
    let c = s.cart.ok_or("cart harus ada")?;
    assert_eq!(c.discount_line, 1_000);
    assert_eq!(
        c.discount_cart, 2_900,
        "diskon keranjang persen wajib dihitung ulang saat diskon baris berubah"
    );
    assert_eq!(c.total, 26_100);
    Ok(())
}
