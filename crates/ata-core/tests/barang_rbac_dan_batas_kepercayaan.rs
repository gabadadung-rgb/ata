//! Tes penolakan dan alur sah untuk layar Barang dan tambah barang (`PR Barang`).
//!
//! Memastikan `ata-core` selalu memeriksa ulang login, peran (`Peran::Owner`),
//! status `hanya_tutup_shift`, PIN, serta larangan teks `harga_beli`/`harga_setor`
//! di dalam Rust — tidak pernah mengandalkan penyembunyian menu di UI.

use std::sync::{Arc, Mutex};

use ata_core::buat_barang::{ErrorBuatBarang, InputSimpanBarangBaru, simpan_barang_baru};
use ata_core::db::{Database, KunciDb};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::otorisasi::{ErrorOtorisasi, terbitkan_tiket_tambah_barang};
use ata_core::perintah::{ProductCreateBody, ProductUnitDraft};
use ata_core::sesi::{Peran, buat_hash_pin};
use ata_core::ui::{Action, MesinKasir, PembuatId, Screen, SumberJam, UiErrorCode};

struct JamTetap {
    wall_ms: i64,
    boot_ms: i64,
    tanggal_bisnis: u32,
}

impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ErrorJam> {
        Ok(self.wall_ms)
    }
    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        Ok(self.boot_ms)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ErrorJam> {
        Ok(self.tanggal_bisnis)
    }
}

struct IdUrut(Mutex<u8>);

impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ErrorUuid> {
        let mut g = self.0.lock().map_err(|_| ErrorUuid::KunciRusak)?;
        *g = g.wrapping_add(1);
        Ok([*g; 16])
    }
}

const TENANT_ID: [u8; 16] = [0x11; 16];
const DEVICE_ID: [u8; 16] = [0x22; 16];
const STORE_ID: [u8; 16] = [0x33; 16];
const OWNER_ID: [u8; 16] = [0xA1; 16];
const KASIR_ID: [u8; 16] = [0xB1; 16];
const PIN_OWNER: &str = "123456";
const PIN_KASIR: &str = "654321";

fn buat_mesin_uji() -> MesinKasir {
    let jam = Arc::new(JamTetap {
        wall_ms: 1_767_225_600_000,
        boot_ms: 10_000,
        tanggal_bisnis: 20270101,
    });
    let id_gen = Arc::new(IdUrut(Mutex::new(0x50)));
    let kunci = KunciDb::dari_bytes([0x77; 32]);
    let mesin = MesinKasir::buka_memori(&kunci, jam, id_gen, 1).expect("buka mesin memori");

    let hash_owner = buat_hash_pin(PIN_OWNER).expect("hash pin owner");
    let hash_kasir = buat_hash_pin(PIN_KASIR).expect("hash pin kasir");

    mesin
        .dengan_db(|db: &mut Database| {
            let conn = db.conn();
            let genesis = [0u8; 32];
            conn.execute(
                "INSERT INTO device_state (one, tenant_id, device_id, store_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
                 VALUES (1, ?1, ?2, ?3, 'TOKO1', 'HP1', 1, ?4, 1)",
                rusqlite::params![TENANT_ID.as_slice(), DEVICE_ID.as_slice(), STORE_ID.as_slice(), genesis.as_slice()],
            )
            .expect("isi device_state");
            conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Budi Pemilik', 'owner', ?2, 1)",
                rusqlite::params![OWNER_ID.as_slice(), hash_owner],
            )
            .expect("isi owner");
            conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Siti Kasir', 'cashier', ?2, 1)",
                rusqlite::params![KASIR_ID.as_slice(), hash_kasir],
            )
            .expect("isi kasir");
            Ok(())
        })
        .expect("siapkan data uji");

    mesin
}

fn input_barang_contoh(name: &str, sku: &str) -> InputSimpanBarangBaru {
    InputSimpanBarangBaru {
        command_id: [0x90; 16],
        catalog_version: 1,
        body: ProductCreateBody {
            product_id: vec![0x91; 16],
            sku: sku.to_owned(),
            name: name.to_owned(),
            active: true,
            barcodes: vec!["8991234567890".to_owned()],
            ownership_kind: "milik_sendiri".to_owned(),
            primary_location: "Rak A".to_owned(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: Some(30),
            max_shrink_bps: None,
            min_stock_milli: 0,
            units: vec![ProductUnitDraft {
                unit_id: vec![0x92; 16],
                unit_name: "Pcs".to_owned(),
                conversion_milli: 1_000,
                barcode: Some("8991234567890".to_owned()),
                sell_price_rp: Some(5_000),
                is_base: true,
                active: true,
                allow_fraction: false,
            }],
        },
    }
}

#[test]
fn belum_login_ditolak_masuk_layar_barang() {
    let mesin = buat_mesin_uji();
    let err = mesin
        .dispatch(Action::Navigate(Screen::Barang))
        .expect_err("belum login harus ditolak");
    assert_eq!(err.code, UiErrorCode::Unauthorized);
}

#[test]
fn kasir_ditolak_layar_barang_dan_tambah_barang() {
    let mesin = buat_mesin_uji();
    let state = mesin
        .dispatch(Action::Login {
            user_id: KASIR_ID,
            pin: PIN_KASIR.to_owned(),
        })
        .expect("login kasir");
    let cashier = state.cashier.expect("cashier view");
    assert!(!cashier.boleh_kelola_barang);

    let err_nav = mesin
        .dispatch(Action::Navigate(Screen::Barang))
        .expect_err("kasir tidak boleh buka layar Barang");
    assert_eq!(err_nav.code, UiErrorCode::Unauthorized);

    let pengguna = mesin.pengguna_login().expect("baca pengguna");
    let jam = mesin.jam();
    let err_tiket = mesin
        .dengan_db(|db| {
            Ok(terbitkan_tiket_tambah_barang(
                db,
                pengguna.as_ref(),
                PIN_KASIR,
                jam.as_ref(),
            ))
        })
        .expect("akses db")
        .expect_err("kasir tidak boleh dapat tiket TambahBarang");
    assert_eq!(
        err_tiket,
        ErrorOtorisasi::PeranDitolak {
            diperlukan: Peran::Owner,
            aktual: Peran::Cashier,
        }
    );
}

#[test]
fn owner_boleh_layar_barang_simpan_sah_dan_tolak_pin_salah_serta_harga_beli() {
    let mesin = buat_mesin_uji();
    let state = mesin
        .dispatch(Action::Login {
            user_id: OWNER_ID,
            pin: PIN_OWNER.to_owned(),
        })
        .expect("login owner");
    let cashier = state.cashier.expect("cashier view");
    assert!(cashier.boleh_kelola_barang);

    let st_barang = mesin
        .dispatch(Action::Navigate(Screen::Barang))
        .expect("owner boleh buka layar Barang");
    assert_eq!(st_barang.screen, Screen::Barang);

    let pengguna = mesin.pengguna_login().expect("baca pengguna");
    let jam = mesin.jam();

    // PIN salah ditolak dengan sisa percobaan.
    let err_pin = mesin
        .dengan_db(|db| {
            Ok(terbitkan_tiket_tambah_barang(
                db,
                pengguna.as_ref(),
                "000000",
                jam.as_ref(),
            ))
        })
        .expect("akses db")
        .expect_err("PIN salah wajib ditolak");
    assert!(matches!(err_pin, ErrorOtorisasi::PinSalah { .. }));

    // Teks harga_beli wajib ditolak meskipun tiket Owner sah.
    let req_bocor = input_barang_contoh("Gula harga_beli 10000", "SKU-BOCOR");
    let err_bocor = mesin
        .dengan_db(|db| {
            let tiket =
                terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref())
                    .expect("tiket owner");
            Ok(simpan_barang_baru(db, tiket, jam.as_ref(), &req_bocor))
        })
        .expect("akses db")
        .expect_err("teks harga_beli wajib ditolak");
    assert_eq!(err_bocor, ErrorBuatBarang::MengandungDataModalTerlarang);

    // Masukan sah dengan tiket Owner berhasil tersimpan.
    let req_sah = input_barang_contoh("Gula Pasir 1kg", "BRG-0001");
    let hasil = mesin
        .dengan_db(|db| {
            let tiket =
                terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref())
                    .expect("tiket owner");
            Ok(simpan_barang_baru(db, tiket, jam.as_ref(), &req_sah))
        })
        .expect("akses db")
        .expect("simpan barang sah");
    assert_eq!(hasil.product_id, [0x91; 16]);
}
