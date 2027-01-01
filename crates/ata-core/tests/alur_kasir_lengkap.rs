//! Tes integrasi pintu UI (`dispatch(action)`, `ViewState`, `UiError`, `subscribe`).
//!
//! Mengikuti `docs/ROADMAP.md` tugas 1.7 ("Cek: satu tes menjalankan buka kasir
//! sampai tutup kasir"), `docs/Rancangan_Ata_teknis.md` bagian 4, dan `ADR-0007`.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicI64, AtomicU64, Ordering},
};
use std::time::Instant;

use ata_core::db::{KunciDb, buka_db};
use ata_core::perintah::{CashMoveCategory, PerintahTersandi, hash_awal, verifikasi_rantai};
use ata_core::sesi::buat_hash_pin;
use ata_core::uang::Diskon;
use ata_core::ui::{
    Action, AlertCode, AlertLevel, MesinKasir, PembuatId, PengamatState, Screen, StatusCetak,
    SumberJam, UiErrorCode, VERSI_KONTRAK_UI, ViewState,
};
use tempfile::tempdir;

const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const USER_KASIR: [u8; 16] = [0x44; 16];
const PRODUK_KOPI: [u8; 16] = [0xA1; 16];
const PRODUK_GULA: [u8; 16] = [0xA2; 16];
const PRODUK_TEH: [u8; 16] = [0xA3; 16];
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

struct PengamatRekam {
    riwayat: Mutex<Vec<Screen>>,
}

impl PengamatRekam {
    fn baru() -> Self {
        Self {
            riwayat: Mutex::new(Vec::new()),
        }
    }

    fn daftar_screen(&self) -> Vec<Screen> {
        self.riwayat.lock().map(|r| r.clone()).unwrap_or_default()
    }
}

impl PengamatState for PengamatRekam {
    fn saat_berubah(&self, state: ViewState) {
        if let Ok(mut riwayat) = self.riwayat.lock() {
            riwayat.push(state.screen);
        }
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

    let daftar_produk = [
        (
            &PRODUK_KOPI[..],
            "SKU-001",
            "Kopi Hitam",
            "8990001",
            3_333_i64,
        ),
        (
            &PRODUK_GULA[..],
            "SKU-002",
            "Gula Pasir",
            "8990002",
            15_000_i64,
        ),
        (
            &PRODUK_TEH[..],
            "SKU-003",
            "Teh Celup",
            "8990003",
            7_500_i64,
        ),
    ];

    for (id, sku, nama, barcode, harga) in daftar_produk {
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

fn baca_seluruh_perintah(
    jalur: &std::path::Path,
) -> Result<Vec<PerintahTersandi>, Box<dyn std::error::Error>> {
    let db = buka_db(jalur, &KunciDb::dari_bytes(KUNCI_DB))?;
    let mut stmt = db
        .conn()
        .prepare("SELECT header, body, prev_hash, hash FROM command ORDER BY device_seq ASC")?;

    let rows = stmt.query_map([], |r| {
        let header: Vec<u8> = r.get(0)?;
        let body: Vec<u8> = r.get(1)?;
        let prev_vec: Vec<u8> = r.get(2)?;
        let hash_vec: Vec<u8> = r.get(3)?;
        let mut prev_hash = [0u8; 32];
        let mut hash = [0u8; 32];
        prev_hash.copy_from_slice(&prev_vec);
        hash.copy_from_slice(&hash_vec);
        Ok(PerintahTersandi {
            header,
            body,
            prev_hash,
            hash,
        })
    })?;
    let mut hasil = Vec::new();
    for r in rows {
        hasil.push(r?);
    }
    Ok(hasil)
}

#[test]
fn alur_lengkap_buka_kasir_sampai_tutup_kasir() {
    let dir = tempdir().unwrap();
    let jalur = dir.path().join("kasir.db");
    siapkan_db_awal(&jalur).unwrap();

    let jam = Arc::new(JamTetap::baru(1_766_620_800_000, 20261225));
    let id_gen = Arc::new(IdBerurutan::baru(1));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam, id_gen, 1).unwrap();

    let pengamat = Arc::new(PengamatRekam::baru());
    let sub_id = mesin.subscribe(pengamat.clone());

    // State awal harus di layar Masuk.
    let awal = mesin.state_saat_ini().unwrap();
    assert_eq!(awal.versi_kontrak, VERSI_KONTRAK_UI);
    assert_eq!(awal.screen, Screen::Masuk);
    assert!(awal.cashier.is_none());
    assert!(awal.session.is_none());

    // 1. Login -> karena belum ada sesi terbuka, harus langsung ke BukaKasir.
    let st = mesin
        .dispatch(Action::Login {
            user_id: USER_KASIR,
            pin: "123456".to_owned(),
        })
        .unwrap();
    assert_eq!(st.screen, Screen::BukaKasir);
    assert_eq!(st.cashier.as_ref().unwrap().name, "Budi");

    // 2. Buka kasir dengan modal awal Rp 100.000 -> pindah ke Jual.
    let st = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .unwrap();
    assert_eq!(st.screen, Screen::Jual);
    assert_eq!(st.session.as_ref().unwrap().opening_cash, 100_000);
    assert_eq!(st.sync.unsent_count, 1);

    // 3. Scan Kopi (harga 3.333) -> otomatis membuat keranjang aktif dengan 1 satuan.
    let st = mesin
        .dispatch(Action::Scan {
            barcode: "8990001".to_owned(),
        })
        .unwrap();
    let cart = st.cart.as_ref().unwrap();
    let cart_id_1 = cart.cart_id;
    assert_eq!(cart.lines.len(), 1);
    assert_eq!(cart.total, 3_333);

    // 4. Ubah jumlah Kopi menjadi 1,5 (1_500 milli) -> 1,5 x 3.333 = 5.000 (aturan pembulatan).
    let st = mesin
        .dispatch(Action::SetQty {
            line_no: 1,
            qty_milli: 1_500,
            revision: cart.revision,
        })
        .unwrap();
    assert_eq!(st.cart.as_ref().unwrap().total, 5_000);

    // 5. Cari produk "gula" -> harus ketemu Gula Pasir.
    let st = mesin
        .dispatch(Action::Search {
            query: "gula".to_owned(),
            page: 0,
        })
        .unwrap();
    assert_eq!(st.search.items.len(), 1);
    assert_eq!(st.search.items[0].product_id, PRODUK_GULA);
    assert_eq!(st.search.items[0].price, Some(15_000));
    assert!(!st.search.has_next);

    // 6. AddItem Gula Pasir 1 satuan -> total 20.000.
    let st = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUK_GULA,
            qty_milli: 1_000,
        })
        .unwrap();
    let rev = st.cart.as_ref().unwrap().revision;
    assert_eq!(st.cart.as_ref().unwrap().total, 20_000);

    // 7. Diskon baris ke-2 Rp 2.000 dan diskon keranjang Rp 1.000 -> total 17.000.
    let st = mesin
        .dispatch(Action::SetLineDiscount {
            line_no: 2,
            discount: Diskon::Nominal(ata_core::uang::Rupiah::dari_i64(2_000)),
            revision: rev,
        })
        .unwrap();
    let rev = st.cart.as_ref().unwrap().revision;
    assert_eq!(st.cart.as_ref().unwrap().total, 18_000);

    let st = mesin
        .dispatch(Action::SetCartDiscount {
            discount: Diskon::Nominal(ata_core::uang::Rupiah::dari_i64(1_000)),
            revision: rev,
        })
        .unwrap();
    let rev = st.cart.as_ref().unwrap().revision;
    assert_eq!(st.cart.as_ref().unwrap().total, 17_000);

    // 8. Tahan keranjang (HoldCart) -> keranjang aktif kosong, muncul di held_carts.
    let st = mesin
        .dispatch(Action::HoldCart {
            cart_id: cart_id_1,
            revision: rev,
        })
        .unwrap();
    assert!(st.cart.is_none());
    assert_eq!(st.held_carts.len(), 1);
    assert_eq!(st.held_carts[0].cart_id, cart_id_1);

    // 9. Buat keranjang kedua lewat Scan Teh, lalu batalkan (DropCart).
    let st = mesin
        .dispatch(Action::Scan {
            barcode: "8990003".to_owned(),
        })
        .unwrap();
    let cart_2 = st.cart.as_ref().unwrap();
    let st = mesin
        .dispatch(Action::DropCart {
            cart_id: cart_2.cart_id,
            revision: cart_2.revision,
        })
        .unwrap();
    assert!(st.cart.is_none());

    // 10. Lanjutkan keranjang pertama (ResumeCart).
    let st = mesin
        .dispatch(Action::ResumeCart {
            cart_id: cart_id_1,
            revision: st.held_carts[0].revision,
        })
        .unwrap();
    let rev = st.cart.as_ref().unwrap().revision;
    assert_eq!(st.cart.as_ref().unwrap().total, 17_000);
    assert!(st.held_carts.is_empty());

    // 11. Pindah ke layar Bayar.
    let st = mesin.dispatch(Action::Navigate(Screen::Bayar)).unwrap();
    assert_eq!(st.screen, Screen::Bayar);

    // 12. Bayar tunai Rp 20.000 -> kembalian Rp 3.000, antrean cetak bertambah 1.
    let st = mesin
        .dispatch(Action::PayCash {
            cart_id: cart_id_1,
            revision: rev,
            paid: 20_000,
        })
        .unwrap();
    let pay1 = st.payment.as_ref().unwrap().clone();
    assert_eq!(pay1.total, 17_000);
    assert_eq!(pay1.paid, 20_000);
    assert_eq!(pay1.change_due, 3_000);
    assert!(!pay1.already_paid);
    assert_eq!(pay1.receipt_no, "TK01-KSR1-20261225-1");
    assert!(pay1.created_at_ms > 0);
    assert_eq!(pay1.lines.len(), 2);
    assert_eq!(pay1.lines[0].line_no, 1);
    assert_eq!(pay1.lines[1].line_no, 2);
    assert_eq!(pay1.lines.iter().map(|l| l.line_total).sum::<i64>(), 18_000);
    assert!(pay1.lines.iter().all(|l| l.tax == 0));
    assert_eq!(st.print_queue.len(), 1);
    assert_eq!(st.sync.unsent_count, 2);

    // 13. Ketuk ganda PayCash dengan revisi lama -> tetap satu struk (idempoten).
    let st_ulang = mesin
        .dispatch(Action::PayCash {
            cart_id: cart_id_1,
            revision: rev,
            paid: 20_000,
        })
        .unwrap();
    let pay2 = st_ulang.payment.as_ref().unwrap();
    assert_eq!(pay2.sale_id, pay1.sale_id);
    assert_eq!(pay2.receipt_no, pay1.receipt_no);
    assert_eq!(pay2.created_at_ms, pay1.created_at_ms);
    assert_eq!(pay2.lines, pay1.lines);
    assert!(pay2.already_paid);
    assert_eq!(st_ulang.print_queue.len(), 1);
    assert_eq!(st_ulang.sync.unsent_count, 2);

    // 14. Tandai hasil cetak selesai, lalu minta Reprint -> muncul print_job baru.
    let job_1 = st_ulang.print_queue[0].job_id;
    let st = mesin
        .dispatch(Action::PrintResult {
            job_id: job_1,
            success: true,
        })
        .unwrap();
    assert!(st.print_queue.is_empty());

    let st = mesin
        .dispatch(Action::Reprint {
            sale_id: pay1.sale_id,
        })
        .unwrap();
    assert_eq!(st.print_queue.len(), 1);
    assert_eq!(st.print_queue[0].state, StatusCetak::Waiting);

    // 15. Kas masuk Rp 50.000 & kas keluar Rp 20.000.
    let st = mesin
        .dispatch(Action::CashMove {
            amount: 50_000,
            category: CashMoveCategory::Lainnya,
            reason: "Tambahan kembalian".to_owned(),
        })
        .unwrap();
    assert_eq!(st.sync.unsent_count, 3);

    let st = mesin
        .dispatch(Action::CashMove {
            amount: -20_000,
            category: CashMoveCategory::Perlengkapan,
            reason: "Beli plastik".to_owned(),
        })
        .unwrap();
    assert_eq!(st.sync.unsent_count, 4);

    // 16. Pindah ke TutupKasir dan tutup dengan uang fisik Rp 145.000
    // Expected = 100.000 + 17.000 + 50.000 - 20.000 = 147.000 -> selisih -2.000.
    let st = mesin
        .dispatch(Action::Navigate(Screen::TutupKasir))
        .unwrap();
    assert_eq!(st.screen, Screen::TutupKasir);

    let st = mesin
        .dispatch(Action::CloseSession {
            counted_cash: 145_000,
            deposited_cash: 100_000,
            pin: "123456".to_owned(),
        })
        .unwrap();
    assert_eq!(st.screen, Screen::BukaKasir);
    assert!(st.session.is_none());
    assert_eq!(st.sync.unsent_count, 5);
    let last_close = st.last_close.as_ref().unwrap();
    assert_eq!(last_close.expected_cash, 147_000);
    assert_eq!(last_close.counted_cash, 145_000);
    assert_eq!(last_close.difference, -2_000);
    assert_eq!(last_close.deposited_cash, 100_000);

    // Pastikan observer menerima notifikasi perubahan state.
    assert!(!pengamat.daftar_screen().is_empty());
    let jumlah_sebelum_unsub = pengamat.daftar_screen().len();
    mesin.unsubscribe(sub_id);

    let st = mesin.dispatch(Action::Logout).unwrap();
    assert_eq!(st.screen, Screen::Masuk);
    assert!(st.cashier.is_none());
    assert_eq!(pengamat.daftar_screen().len(), jumlah_sebelum_unsub);

    // Pastikan rantai hash BLAKE3 seluruh perintah utuh dari device_seq 1..=5.
    let semua_perintah = baca_seluruh_perintah(&jalur).unwrap();
    assert_eq!(semua_perintah.len(), 5);
    verifikasi_rantai(&TENANT_ID, &DEVICE_ID, &semua_perintah).unwrap();
}

#[test]
fn validasi_error_pin_akses_revisi_dan_fitur_fase1() {
    let dir = tempdir().unwrap();
    let jalur = dir.path().join("error.db");
    siapkan_db_awal(&jalur).unwrap();

    let jam = Arc::new(JamTetap::baru(1_766_620_800_000, 20261225));
    let id_gen = Arc::new(IdBerurutan::baru(100));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam, id_gen, 1).unwrap();

    // Tanpa login, aksi kasir harus ditolak Unauthorized.
    let err = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .unwrap_err();
    assert_eq!(err.code, UiErrorCode::Unauthorized);

    // Fitur fase selanjutnya ditolak FEATURE_NOT_AVAILABLE.
    let err = mesin
        .dispatch(Action::Approve {
            supervisor_id: USER_KASIR,
            supervisor_pin: "123456".to_owned(),
            reason: "retur".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err.code, UiErrorCode::FeatureNotAvailable);

    let err = mesin.dispatch(Action::SyncNow).unwrap_err();
    assert_eq!(err.code, UiErrorCode::FeatureNotAvailable);

    // Salah PIN 4 kali -> InvalidPin; ke-5 -> UserLocked.
    for _ in 0..4 {
        let err = mesin
            .dispatch(Action::Login {
                user_id: USER_KASIR,
                pin: "000000".to_owned(),
            })
            .unwrap_err();
        assert_eq!(err.code, UiErrorCode::InvalidPin);
    }
    let err = mesin
        .dispatch(Action::Login {
            user_id: USER_KASIR,
            pin: "000000".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err.code, UiErrorCode::UserLocked);

    // Saat terkunci, bahkan PIN benar tetap ditolak.
    let err = mesin
        .dispatch(Action::Login {
            user_id: USER_KASIR,
            pin: "123456".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err.code, UiErrorCode::UserLocked);

    // Cek alert kode tetap (tanpa teks UI) muncul untuk status offline/fase 1.
    let st = mesin.state_saat_ini().unwrap();
    assert!(
        st.alerts
            .iter()
            .any(|a| { a.level == AlertLevel::Info && a.code == AlertCode::OfflineMode })
    );
}

#[test]
fn validasi_scan_bayar_revisi_usang_dan_pemulihan_keranjang() {
    let dir = tempdir().unwrap();
    let jalur = dir.path().join("pulih.db");
    siapkan_db_awal(&jalur).unwrap();

    let jam = Arc::new(JamTetap::baru(1_766_620_800_000, 20261225));
    let id_gen = Arc::new(IdBerurutan::baru(200));

    let cart_id_awal: [u8; 16];
    {
        let mesin = MesinKasir::buka(
            &jalur,
            &KunciDb::dari_bytes(KUNCI_DB),
            jam.clone(),
            id_gen.clone(),
            1,
        )
        .unwrap();
        let _ = mesin
            .dispatch(Action::Login {
                user_id: USER_KASIR,
                pin: "123456".to_owned(),
            })
            .unwrap();

        // Tutup kasir sebelum buka -> NoOpenSession.
        let err = mesin
            .dispatch(Action::CloseSession {
                counted_cash: 0,
                deposited_cash: 0,
                pin: "123456".to_owned(),
            })
            .unwrap_err();
        assert_eq!(err.code, UiErrorCode::NoOpenSession);

        let _ = mesin
            .dispatch(Action::OpenSession {
                opening_cash: 50_000,
            })
            .unwrap();

        // Navigasi ke Bayar dengan keranjang kosong -> CartEmpty.
        let err = mesin.dispatch(Action::Navigate(Screen::Bayar)).unwrap_err();
        assert_eq!(err.code, UiErrorCode::CartEmpty);

        // Barcode tidak dikenal -> ProductNotFound.
        let err = mesin
            .dispatch(Action::Scan {
                barcode: "TIDAK-ADA".to_owned(),
            })
            .unwrap_err();
        assert_eq!(err.code, UiErrorCode::ProductNotFound);

        let st = mesin
            .dispatch(Action::Scan {
                barcode: "8990002".to_owned(),
            })
            .unwrap();
        let cart = st.cart.as_ref().unwrap();
        cart_id_awal = cart.cart_id;

        // Revisi usang -> StaleCart.
        let err = mesin
            .dispatch(Action::SetQty {
                line_no: 1,
                qty_milli: 2_000,
                revision: cart.revision - 1,
            })
            .unwrap_err();
        assert_eq!(err.code, UiErrorCode::StaleCart);

        // Bayar kurang -> InsufficientPayment.
        let err = mesin
            .dispatch(Action::PayCash {
                cart_id: cart.cart_id,
                revision: cart.revision,
                paid: 1_000,
            })
            .unwrap_err();
        assert_eq!(err.code, UiErrorCode::InsufficientPayment);
    }

    // Simulasi aplikasi dibuka ulang setelah mati mendadak.
    let mesin_baru =
        MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam, id_gen, 1).unwrap();
    let st_awal = mesin_baru.state_saat_ini().unwrap();
    assert_eq!(st_awal.screen, Screen::Masuk);
    // Sesi dan keranjang terbuka sudah dipulihkan dari database.
    assert!(st_awal.session.is_some());
    assert_eq!(st_awal.cart.as_ref().unwrap().cart_id, cart_id_awal);

    // Setelah login ulang, langsung masuk ke layar Jual dengan keranjang utuh.
    let st_login = mesin_baru
        .dispatch(Action::Login {
            user_id: USER_KASIR,
            pin: "123456".to_owned(),
        })
        .unwrap();
    assert_eq!(st_login.screen, Screen::Jual);
    assert_eq!(st_login.cart.as_ref().unwrap().cart_id, cart_id_awal);
    assert_eq!(st_login.cart.as_ref().unwrap().total, 15_000);
}

#[test]
fn performa_cari_barcode_p99_di_bawah_5ms() {
    let dir = tempdir().unwrap();
    let jalur = dir.path().join("bench_barcode.db");
    siapkan_db_awal(&jalur).unwrap();

    {
        let mut db = buka_db(&jalur, &KunciDb::dari_bytes(KUNCI_DB)).unwrap();
        let tx = db.conn_mut().transaction().unwrap();
        for i in 10u64..5_010u64 {
            let mut pid = [0u8; 16];
            pid[8..].copy_from_slice(&i.to_be_bytes());
            let sku = format!("SKU-{i:05}");
            let nama = format!("Produk Uji {i:05}");
            let barcode = format!("8991000{i:05}");
            let harga = 1_000_i64 + i64::try_from(i).unwrap();
            tx.execute(
                "INSERT INTO product (product_id, sku, name, active) VALUES (?1, ?2, ?3, 1)",
                (&pid[..], sku, nama),
            )
            .unwrap();
            tx.execute(
                "INSERT INTO barcode (code, product_id) VALUES (?1, ?2)",
                (barcode, &pid[..]),
            )
            .unwrap();
            tx.execute(
                "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 0, NULL, ?2)",
                (&pid[..], harga),
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }

    let jam = Arc::new(JamTetap::baru(1_766_620_800_000, 20261225));
    let id_gen = Arc::new(IdBerurutan::baru(500));
    let mesin = MesinKasir::buka(&jalur, &KunciDb::dari_bytes(KUNCI_DB), jam, id_gen, 1).unwrap();
    let _ = mesin
        .dispatch(Action::Login {
            user_id: USER_KASIR,
            pin: "123456".to_owned(),
        })
        .unwrap();
    let _ = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .unwrap();

    let mut durasi_us = Vec::with_capacity(500);
    for i in 10u64..510u64 {
        let barcode = format!("8991000{i:05}");
        let mulai = Instant::now();
        let hasil = mesin.cari_barcode_tepat(&barcode).unwrap();
        let lewat = mulai.elapsed().as_micros();
        assert!(hasil.is_some());
        durasi_us.push(lewat);
    }
    durasi_us.sort_unstable();
    let idx_p99 = (durasi_us.len() * 99) / 100;
    let p99_us = durasi_us[idx_p99.min(durasi_us.len() - 1)];
    eprintln!(
        "Performa cari barcode tepat (5.003 produk, 500 lookup): median={}us, p99={}us (target < 5000us)",
        durasi_us[durasi_us.len() / 2],
        p99_us
    );
    assert!(
        p99_us < 5_000,
        "cari barcode p99 {p99_us}us melebihi batas 5.000us"
    );
}
