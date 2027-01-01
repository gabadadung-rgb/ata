//! Tes serangan PR-K2 untuk `TiketAksi<TambahBarang>` dan `simpan_barang_baru`.
//!
//! Menguji:
//! - Tanpa login, peran salah (`Cashier`/`Supervisor`/`Manager`), akun nonaktif,
//!   PIN salah, dan penguncian setelah 5x salah.
//! - Tiket kedaluwarsa (lewat 60 detik atau jam mundur) saat `simpan_barang_baru`.
//! - Akun dicabut (`active = 0`) atau peran diturunkan setelah tiket terbit.
//! - Pelaku, waktu kejadian, dan tanggal bisnis diambil Rust dari tiket & jam internal.

use std::sync::atomic::{AtomicI64, Ordering};

use ata_core::buat_barang::{ErrorBuatBarang, InputSimpanBarangBaru, simpan_barang_baru};
use ata_core::db::{Database, KunciDb, buka_db_memori};
use ata_core::otorisasi::{
    ErrorOtorisasi, UMUR_TIKET_TAMBAH_BARANG_MS, terbitkan_tiket_tambah_barang,
};
use ata_core::perintah::{CommandHeader, ProductCreateBody, ProductUnitDraft, hash_awal};
use ata_core::sesi::{BATAS_PERCOBAAN_SALAH, PenggunaAktif, Peran, buat_hash_pin};
use ata_core::tanggal::tanggal_bisnis_wib_dari_ms;
use ata_core::ui::SumberJam;
use prost::Message;

struct JamUji {
    ms: AtomicI64,
    boot_ms: AtomicI64,
}

impl JamUji {
    fn baru(ms: i64) -> Self {
        Self {
            ms: AtomicI64::new(ms),
            boot_ms: AtomicI64::new(100_000),
        }
    }

    fn atur(&self, ms: i64) {
        let lama = self.ms.swap(ms, Ordering::SeqCst);
        let delta = ms.saturating_sub(lama);
        self.boot_ms.fetch_add(delta, Ordering::SeqCst);
    }

    fn atur_wall_saja(&self, ms: i64) {
        self.ms.store(ms, Ordering::SeqCst);
    }
}

impl SumberJam for JamUji {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.ms.load(Ordering::SeqCst))
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(tanggal_bisnis_wib_dari_ms(self.sekarang_ms()?))
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.boot_ms.load(Ordering::SeqCst))
    }
}

fn id(b: u8) -> [u8; 16] {
    [b; 16]
}

fn siapkan_db() -> Result<Database, Box<dyn std::error::Error>> {
    let kunci = KunciDb::dari_bytes([0x77; 32]);
    let db = buka_db_memori(&kunci)?;
    let prev = hash_awal(&id(1), &id(3));
    let conn = db.conn();
    conn.execute(
        "INSERT INTO device_state
         (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash)
         VALUES (1, ?1, ?2, ?3, 'KSR1', 'TOKO', 1, ?4)",
        (&id(1)[..], &id(2)[..], &id(3)[..], &prev[..]),
    )?;

    let hash = buat_hash_pin("123456")?;
    for (uid, nama, role, active) in [
        (10u8, "Pemilik", "owner", 1i64),
        (11u8, "Kasir", "cashier", 1i64),
        (12u8, "Supervisor", "supervisor", 1i64),
        (13u8, "Manajer", "manager", 1i64),
        (14u8, "Pemilik Nonaktif", "owner", 0i64),
    ] {
        conn.execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            (&id(uid)[..], nama, role, &hash, active),
        )?;
    }
    Ok(db)
}

fn user(uid: u8, role: Peran) -> PenggunaAktif {
    PenggunaAktif {
        user_id: id(uid),
        name: "Uji".to_owned(),
        role,
        hanya_tutup_shift: false,
    }
}

fn barang(cmd: u8, prod: u8, sku: &str) -> InputSimpanBarangBaru {
    InputSimpanBarangBaru {
        command_id: id(cmd),
        catalog_version: 1,
        body: ProductCreateBody {
            product_id: id(prod).to_vec(),
            sku: sku.to_owned(),
            name: "Barang Uji".to_owned(),
            active: true,
            barcodes: vec![],
            ownership_kind: "milik_sendiri".to_owned(),
            primary_location: "Rak A1".to_owned(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: Some(30),
            max_shrink_bps: None,
            min_stock_milli: 0,
            units: vec![ProductUnitDraft {
                unit_id: id(prod + 1).to_vec(),
                unit_name: "Pcs".to_owned(),
                conversion_milli: 1_000,
                barcode: None,
                sell_price_rp: Some(10_000),
                is_base: true,
                active: true,
                allow_fraction: false,
            }],
        },
    }
}

fn hitung_baris(db: &Database, tabel: &str) -> Result<i64, String> {
    db.conn()
        .query_row(&format!("SELECT COUNT(*) FROM {tabel}"), [], |r| r.get(0))
        .map_err(|e| e.to_string())
}

#[test]
fn simpan_barang_baru_serangan_tanpa_login_peran_salah_pin_salah_dan_kunci() {
    let mut db = siapkan_db().expect("siapkan_db");
    let jam = JamUji::baru(1_700_000_000_000);

    // 1. Tanpa login
    assert_eq!(
        terbitkan_tiket_tambah_barang(&mut db, None, "123456", &jam).unwrap_err(),
        ErrorOtorisasi::BelumLogin
    );

    // 2. Peran selain Owner ditolak semua
    for (uid, role) in [
        (11, Peran::Cashier),
        (12, Peran::Supervisor),
        (13, Peran::Manager),
    ] {
        let err = terbitkan_tiket_tambah_barang(&mut db, Some(&user(uid, role)), "123456", &jam)
            .unwrap_err();
        assert_eq!(
            err,
            ErrorOtorisasi::PeranDitolak {
                diperlukan: Peran::Owner,
                aktual: role,
            }
        );
    }

    // 3. Akun nonaktif ditolak meski berperan Owner
    assert_eq!(
        terbitkan_tiket_tambah_barang(&mut db, Some(&user(14, Peran::Owner)), "123456", &jam)
            .unwrap_err(),
        ErrorOtorisasi::AkunNonaktif
    );

    // 4. PIN salah 5x berturut-turut mengunci akun
    let owner = user(10, Peran::Owner);
    for i in 1..BATAS_PERCOBAAN_SALAH {
        assert_eq!(
            terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "000000", &jam).unwrap_err(),
            ErrorOtorisasi::PinSalah {
                sisa_percobaan: BATAS_PERCOBAAN_SALAH - i,
            }
        );
    }
    assert!(matches!(
        terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "000000", &jam),
        Err(ErrorOtorisasi::AkunTerkunci { .. })
    ));
    assert_eq!(hitung_baris(&db, "product"), Ok(0));
    assert_eq!(hitung_baris(&db, "command"), Ok(0));
}

#[test]
fn simpan_barang_baru_menolak_tiket_kedaluwarsa_dan_jam_mundur() {
    let mut db = siapkan_db().expect("siapkan_db");
    let awal = 1_700_000_000_000;
    let jam = JamUji::baru(awal);
    let owner = user(10, Peran::Owner);

    let tiket_lewat =
        terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam).expect("tiket");
    jam.atur(awal + UMUR_TIKET_TAMBAH_BARANG_MS + 1);
    let err = simpan_barang_baru(&mut db, tiket_lewat, &jam, &barang(30, 40, "SKU-EXP"))
        .expect_err("tiket kedaluwarsa wajib ditolak");
    assert!(matches!(
        err,
        ErrorBuatBarang::Otorisasi(ErrorOtorisasi::TiketKedaluwarsa { .. })
    ));
    assert_eq!(hitung_baris(&db, "product"), Ok(0));

    jam.atur(awal);
    let tiket_mundur =
        terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam).expect("tiket");
    jam.atur(awal - 1);
    let err_mundur = simpan_barang_baru(&mut db, tiket_mundur, &jam, &barang(31, 42, "SKU-BACK"))
        .expect_err("jam mundur wajib ditolak");
    assert!(matches!(
        err_mundur,
        ErrorBuatBarang::Otorisasi(ErrorOtorisasi::TiketKedaluwarsa { .. })
    ));
    assert_eq!(hitung_baris(&db, "product"), Ok(0));

    // Memajukan jam dinding saja (boot_ms tetap) TIDAK boleh memengaruhi TTL tiket.
    jam.atur(awal);
    let tiket_wall =
        terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam).expect("tiket");
    jam.atur_wall_saja(awal + UMUR_TIKET_TAMBAH_BARANG_MS + 10_000);
    assert!(
        simpan_barang_baru(&mut db, tiket_wall, &jam, &barang(39, 48, "SKU-WALL")).is_ok(),
        "jam dinding maju saja tidak boleh menggugurkan tiket yang masih sah menurut CLOCK_BOOTTIME"
    );
    assert_eq!(hitung_baris(&db, "product"), Ok(1));
}

#[test]
fn simpan_barang_baru_menolak_akun_dicabut_atau_peran_diturunkan_setelah_tiket_terbit() {
    let mut db = siapkan_db().expect("siapkan_db");
    let awal = 1_700_000_000_000;
    let jam = JamUji::baru(awal);
    let owner = user(10, Peran::Owner);

    // Peran diturunkan ke cashier setelah tiket terbit.
    let tiket_turun =
        terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam).expect("tiket");
    db.conn()
        .execute(
            "UPDATE app_user SET role = 'cashier' WHERE user_id = ?1",
            [&id(10)[..]],
        )
        .expect("turunkan peran");
    let err_turun = simpan_barang_baru(&mut db, tiket_turun, &jam, &barang(32, 44, "SKU-DEMOTE"))
        .expect_err("peran diturunkan wajib ditolak");
    assert!(matches!(
        err_turun,
        ErrorBuatBarang::Otorisasi(ErrorOtorisasi::PeranDitolak { .. })
    ));
    assert_eq!(hitung_baris(&db, "product"), Ok(0));

    // Kembalikan peran ke owner, terbitkan tiket baru, lalu cabut akun.
    db.conn()
        .execute(
            "UPDATE app_user SET role = 'owner' WHERE user_id = ?1",
            [&id(10)[..]],
        )
        .expect("kembalikan peran");
    let tiket_cabut =
        terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam).expect("tiket");
    db.conn()
        .execute(
            "UPDATE app_user SET active = 0 WHERE user_id = ?1",
            [&id(10)[..]],
        )
        .expect("cabut akun");
    let err_cabut = simpan_barang_baru(&mut db, tiket_cabut, &jam, &barang(33, 46, "SKU-REVOKED"))
        .expect_err("akun dicabut wajib ditolak");
    assert!(matches!(
        err_cabut,
        ErrorBuatBarang::Otorisasi(ErrorOtorisasi::AkunNonaktif)
    ));
    assert_eq!(hitung_baris(&db, "product"), Ok(0));
}

#[test]
fn simpan_barang_baru_mengisi_pelaku_waktu_dan_tanggal_dari_rust() {
    let mut db = siapkan_db().expect("siapkan_db");
    // 2026-12-30 17:00:00 UTC == 2026-12-31 00:00:00 WIB -> business_date 20261231
    let waktu_terbit = 1_798_650_000_000;
    let waktu_simpan = waktu_terbit + 5_000;
    let jam = JamUji::baru(waktu_terbit);
    let owner = user(10, Peran::Owner);

    let tiket =
        terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam).expect("tiket");
    jam.atur(waktu_simpan);
    let hasil = simpan_barang_baru(&mut db, tiket, &jam, &barang(34, 48, "SKU-OK"))
        .expect("simpan barang sah");
    assert_eq!(hasil.product_id, id(48));

    let header_bytes: Vec<u8> = db
        .conn()
        .query_row("SELECT header FROM command WHERE device_seq = 1", [], |r| {
            r.get(0)
        })
        .expect("header");
    let header = CommandHeader::decode(header_bytes.as_slice()).expect("decode header");
    assert_eq!(header.actor_user_id, id(10).to_vec());
    assert_eq!(header.occurred_at_ms, waktu_simpan);
    assert_eq!(
        header.business_date,
        tanggal_bisnis_wib_dari_ms(waktu_simpan)
    );
}
