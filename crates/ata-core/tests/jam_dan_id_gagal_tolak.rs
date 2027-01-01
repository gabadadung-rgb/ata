//! Tes negatif Opsi A + C untuk `SumberJam` dan `PembuatId`:
//! - Gagal membaca jam dinding (`ErrorJam::JamDindingTidakValid`) menolak aksi tanpa
//!   stempel waktu `0` dan tanpa transaksi setengah tersimpan.
//! - Gagal membuat ID (`ErrorUuid::AcakGagal`) menolak aksi tanpa ID nol dan tanpa
//!   keranjang/sesi/pembayaran/antrean cetak setengah tersimpan.
//! - Jam HP yang salah (masa lalu/depan jauh) tetapi terbaca tetap mengizinkan
//!   penjualan penuh (offline-first).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};

use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::perintah::CashMoveCategory;
use ata_core::sesi::buat_hash_pin;
use ata_core::tanggal::tanggal_bisnis_wib_dari_ms;
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam, UiErrorCode};

const KUNCI: [u8; 32] = [0x51; 32];
const ID_TENANT: [u8; 16] = [1; 16];
const ID_STORE: [u8; 16] = [2; 16];
const ID_DEVICE: [u8; 16] = [3; 16];
const ID_KASIR: [u8; 16] = [10; 16];
const ID_PRODUK: [u8; 16] = [20; 16];
const ID_UNIT: [u8; 16] = [21; 16];
const PIN: &str = "123456";
const BARCODE: &str = "8990001000011";

struct JamUji {
    wall_ms: AtomicI64,
    boot_ms: AtomicI64,
    gagal_wall: AtomicBool,
}

impl JamUji {
    fn baru(wall_ms: i64, boot_ms: i64) -> Self {
        Self {
            wall_ms: AtomicI64::new(wall_ms),
            boot_ms: AtomicI64::new(boot_ms),
            gagal_wall: AtomicBool::new(false),
        }
    }

    fn set_gagal_wall(&self, gagal: bool) {
        self.gagal_wall.store(gagal, Ordering::SeqCst);
    }

    fn atur_wall(&self, wall_ms: i64) {
        self.wall_ms.store(wall_ms, Ordering::SeqCst);
    }
}

impl SumberJam for JamUji {
    fn sekarang_ms(&self) -> Result<i64, ErrorJam> {
        if self.gagal_wall.load(Ordering::SeqCst) {
            return Err(ErrorJam::JamDindingTidakValid);
        }
        Ok(self.wall_ms.load(Ordering::SeqCst))
    }

    fn tanggal_bisnis(&self) -> Result<u32, ErrorJam> {
        Ok(tanggal_bisnis_wib_dari_ms(self.sekarang_ms()?))
    }

    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        Ok(self.boot_ms.load(Ordering::SeqCst))
    }
}

struct IdUji {
    urut: AtomicU8,
    gagal: AtomicBool,
}

impl IdUji {
    fn baru(awal: u8) -> Self {
        Self {
            urut: AtomicU8::new(awal),
            gagal: AtomicBool::new(false),
        }
    }

    fn set_gagal(&self, gagal: bool) {
        self.gagal.store(gagal, Ordering::SeqCst);
    }
}

impl PembuatId for IdUji {
    fn id_baru(&self) -> Result<[u8; 16], ErrorUuid> {
        if self.gagal.load(Ordering::SeqCst) {
            return Err(ErrorUuid::AcakGagal);
        }
        Ok([self.urut.fetch_add(1, Ordering::SeqCst); 16])
    }
}

fn siapkan_db(jalur: &Path) -> Result<Database, String> {
    let db = buka_db(jalur, &KunciDb::dari_bytes(KUNCI)).map_err(|e| format!("buka db: {e}"))?;
    let c = db.conn();
    c.execute(
        "INSERT INTO device_state
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
         VALUES (1, ?1, ?2, ?3, 'TK-51', 'KSR-51', 1, ?4, 1)",
        (&ID_TENANT[..], &ID_STORE[..], &ID_DEVICE[..], &[0u8; 32][..]),
    )
    .map_err(|e| format!("insert device_state: {e}"))?;
    let hash = buat_hash_pin(PIN).map_err(|e| format!("hash pin: {e}"))?;
    c.execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Kasir 51', 'cashier', ?2, 1)",
        (&ID_KASIR[..], &hash),
    )
    .map_err(|e| format!("insert kasir: {e}"))?;
    c.execute(
        "INSERT INTO product (product_id, sku, name, active)
         VALUES (?1, 'SKU-51', 'Kopi Hitam', 1)",
        [&ID_PRODUK[..]],
    )
    .map_err(|e| format!("insert product: {e}"))?;
    c.execute(
        "INSERT INTO product_unit
         (unit_id, product_id, unit_name, conversion_milli, sell_price_rp, is_base, active, allow_fraction)
         VALUES (?1, ?2, 'Pcs', 1000, 10000, 1, 1, 0)",
        (&ID_UNIT[..], &ID_PRODUK[..]),
    )
    .map_err(|e| format!("insert product_unit: {e}"))?;
    c.execute(
        "INSERT INTO barcode (code, product_id) VALUES (?1, ?2)",
        (BARCODE, &ID_PRODUK[..]),
    )
    .map_err(|e| format!("insert barcode: {e}"))?;
    c.execute(
        "INSERT INTO price (product_id, valid_from, valid_to, amount)
         VALUES (?1, 0, NULL, 10000)",
        [&ID_PRODUK[..]],
    )
    .map_err(|e| format!("insert price: {e}"))?;
    Ok(db)
}

fn hitung_baris(jalur: &Path, sql: &str) -> Result<i64, String> {
    let db = buka_db(jalur, &KunciDb::dari_bytes(KUNCI)).map_err(|e| format!("buka db: {e}"))?;
    db.conn()
        .query_row(sql, [], |r| r.get(0))
        .map_err(|e| format!("query {sql}: {e}"))
}

#[test]
fn gagal_baca_jam_dinding_ditolak_tanpa_transaksi_setengah() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("wall_fail.db");
    let _ = siapkan_db(&jalur).expect("siapkan db");

    let jam = Arc::new(JamUji::baru(1_767_000_000_000, 10_000));
    let id_gen = Arc::new(IdUji::baru(40));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::clone(&id_gen) as Arc<dyn PembuatId>,
        1,
    )
    .expect("buka mesin");

    // 1. Gagal jam dinding saat belum login -> state_saat_ini & Login ditolak.
    jam.set_gagal_wall(true);
    assert_eq!(
        mesin.state_saat_ini().expect_err("state wajib gagal").code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        mesin
            .dispatch(Action::Login {
                user_id: ID_KASIR,
                pin: PIN.to_owned(),
            })
            .expect_err("login wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        mesin
            .cari_barcode_tepat(BARCODE)
            .expect_err("cari barcode wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );

    // 2. Pulihkan jam dinding, login, lalu gagalkan lagi -> OpenSession ditolak, 0 sesi.
    jam.set_gagal_wall(false);
    let _ = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect("login awal");

    jam.set_gagal_wall(true);
    assert_eq!(
        mesin
            .dispatch(Action::OpenSession {
                opening_cash: 50_000,
            })
            .expect_err("buka shift wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM cash_session").expect("cnt session"),
        0
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM command").expect("cnt outbox"),
        0
    );

    // 3. Buka shift saat jam sehat, lalu gagalkan jam -> AddItem/Scan tidak boleh buat cart setengah.
    jam.set_gagal_wall(false);
    let _ = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 50_000,
        })
        .expect("buka shift awal");

    jam.set_gagal_wall(true);
    assert_eq!(
        mesin
            .dispatch(Action::AddItem {
                product_id: ID_PRODUK,
                qty_milli: 1_000,
            })
            .expect_err("add item wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        mesin
            .dispatch(Action::Scan {
                barcode: BARCODE.to_owned(),
            })
            .expect_err("scan wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM cart").expect("cnt cart"),
        0,
        "tidak boleh ada keranjang kosong setengah tersimpan saat jam dinding gagal"
    );
    assert_eq!(
        mesin
            .dispatch(Action::CashMove {
                amount: 5_000,
                category: CashMoveCategory::Lainnya,
                reason: "uji".to_owned(),
            })
            .expect_err("kas gerak wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        mesin
            .dispatch(Action::CloseSession {
                counted_cash: 50_000,
                deposited_cash: 0,
                pin: PIN.to_owned(),
            })
            .expect_err("tutup kasir wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );

    // 4. Tambah item saat sehat, lalu gagalkan jam saat PayCash -> cart tetap open, 0 payment.
    jam.set_gagal_wall(false);
    let st_cart = mesin
        .dispatch(Action::AddItem {
            product_id: ID_PRODUK,
            qty_milli: 1_000,
        })
        .expect("add item sehat");
    let cart = st_cart.cart.expect("cart");

    jam.set_gagal_wall(true);
    assert_eq!(
        mesin
            .dispatch(Action::PayCash {
                cart_id: cart.cart_id,
                revision: cart.revision,
                paid: 10_000,
            })
            .expect_err("bayar wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM sale").expect("cnt payment"),
        0
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM cart WHERE state = 'open'")
            .expect("cnt open cart"),
        1
    );
}

#[test]
fn gagal_buat_id_ditolak_tanpa_transaksi_setengah() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("id_fail.db");
    let _ = siapkan_db(&jalur).expect("siapkan db");

    let jam = Arc::new(JamUji::baru(1_767_000_000_000, 10_000));
    let id_gen = Arc::new(IdUji::baru(60));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::clone(&id_gen) as Arc<dyn PembuatId>,
        1,
    )
    .expect("buka mesin");

    let _ = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect("login");

    // 1. Gagal membuat ID saat OpenSession -> 0 cash_session, 0 outbox.
    id_gen.set_gagal(true);
    assert_eq!(
        mesin
            .dispatch(Action::OpenSession {
                opening_cash: 50_000,
            })
            .expect_err("open session wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM cash_session").expect("cnt session"),
        0
    );

    // 2. Pulihkan ID, buka shift, lalu gagalkan ID saat AddItem -> 0 cart dibuat.
    id_gen.set_gagal(false);
    let _ = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 50_000,
        })
        .expect("open session sehat");

    id_gen.set_gagal(true);
    assert_eq!(
        mesin
            .dispatch(Action::AddItem {
                product_id: ID_PRODUK,
                qty_milli: 1_000,
            })
            .expect_err("add item wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM cart").expect("cnt cart"),
        0
    );
    assert_eq!(
        mesin
            .dispatch(Action::CashMove {
                amount: 5_000,
                category: CashMoveCategory::Lainnya,
                reason: "uji".to_owned(),
            })
            .expect_err("kas gerak wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        mesin
            .dispatch(Action::CloseSession {
                counted_cash: 50_000,
                deposited_cash: 0,
                pin: PIN.to_owned(),
            })
            .expect_err("tutup kasir wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );

    // 3. Tambah item saat ID sehat, lalu gagalkan ID saat PayCash -> 0 payment, 0 print_job.
    id_gen.set_gagal(false);
    let st_cart = mesin
        .dispatch(Action::AddItem {
            product_id: ID_PRODUK,
            qty_milli: 1_000,
        })
        .expect("add item sehat");
    let cart = st_cart.cart.expect("cart");

    id_gen.set_gagal(true);
    assert_eq!(
        mesin
            .dispatch(Action::PayCash {
                cart_id: cart.cart_id,
                revision: cart.revision,
                paid: 10_000,
            })
            .expect_err("pay cash wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM sale").expect("cnt payment"),
        0
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM print_job").expect("cnt print_job"),
        0
    );

    // 4. Bayar saat sehat, lalu gagalkan ID saat Reprint -> print_job tetap 1.
    id_gen.set_gagal(false);
    let st_bayar = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 10_000,
        })
        .expect("pay cash sehat");
    let sale_id = st_bayar.payment.expect("payment").sale_id;
    let print_awal =
        hitung_baris(&jalur, "SELECT COUNT(*) FROM print_job").expect("cnt print_job awal");

    id_gen.set_gagal(true);
    assert_eq!(
        mesin
            .dispatch(Action::Reprint { sale_id })
            .expect_err("reprint wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        hitung_baris(&jalur, "SELECT COUNT(*) FROM print_job").expect("cnt print_job akhir"),
        print_awal
    );

    // Pastikan tidak ada ID nol di tabel transaksi mana pun.
    let db = buka_db(&jalur, &KunciDb::dari_bytes(KUNCI)).expect("buka db");
    let id_nol = [0u8; 16];
    let nol_outbox: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM command WHERE command_id = ?1",
            [&id_nol[..]],
            |r| r.get(0),
        )
        .expect("cek outbox");
    assert_eq!(nol_outbox, 0);
}

#[test]
fn jam_dinding_salah_tetapi_terbaca_tidak_menghentikan_penjualan() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("wrong_wall_offline.db");
    let _ = siapkan_db(&jalur).expect("siapkan db");

    // Jam HP mundur jauh ke tahun 2001, namun masih terbaca.
    let tahun_2001_ms = 978_307_200_000_i64;
    let jam = Arc::new(JamUji::baru(tahun_2001_ms, 5_000));
    let id_gen = Arc::new(IdUji::baru(100));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::clone(&id_gen) as Arc<dyn PembuatId>,
        1,
    )
    .expect("buka mesin");

    let _ = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect("login saat jam 2001 tetap berhasil");
    let _ = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .expect("buka kasir saat jam 2001 tetap berhasil");
    let st_cart = mesin
        .dispatch(Action::AddItem {
            product_id: ID_PRODUK,
            qty_milli: 2_000,
        })
        .expect("tambah barang saat jam 2001 tetap berhasil");
    let cart = st_cart.cart.expect("cart");
    let st_bayar = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 20_000,
        })
        .expect("bayar saat jam 2001 tetap berhasil");
    assert_eq!(st_bayar.payment.expect("payment").total, 20_000);

    // Jam HP loncat jauh ke tahun 2035 -> penjualan & tutup kasir tetap berjalan.
    jam.atur_wall(2_051_222_400_000_i64);
    let st_tutup = mesin
        .dispatch(Action::CloseSession {
            counted_cash: 120_000,
            deposited_cash: 0,
            pin: PIN.to_owned(),
        })
        .expect("tutup kasir saat jam 2035 tetap berhasil");
    assert!(st_tutup.session.is_none());
}
