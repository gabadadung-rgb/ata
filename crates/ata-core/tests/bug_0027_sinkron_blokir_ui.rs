//! Tes pembuktian `BUG-0027`: `picu_sinkron` menahan kunci `self.dalam` selama
//! menunggu jaringan, dan `dispatch(PayCash)` memanggil `picu_sinkron` secara langsung.
//!
//! Dengan pengirim tiruan yang lambat:
//! 1. `dispatch(PayCash)` harus selesai tanpa menunggu server (`< 150 ms`).
//! 2. Aksi lain (`state_saat_ini` / `cari_barcode_tepat`) harus tetap selesai
//!    saat `picu_sinkron` masih menunggu balasan server.
//!
//! Kedua tes ini sengaja **gagal** sebelum perbaikan `BUG-0027` diterapkan.

use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use ata_core::db::KunciDb;
use ata_core::perintah::hash_awal;
use ata_core::sesi::buat_hash_pin;
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, ErrorKirim, PemicuSinkron, PengirimSinkron, PerintahKirim,
    StatusBalasanServer, StatusPerangkatServer,
};
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam};

const TENANT_ID: [u8; 16] = [1u8; 16];
const STORE_ID: [u8; 16] = [2u8; 16];
const DEVICE_ID: [u8; 16] = [3u8; 16];
const USER_ID: [u8; 16] = [4u8; 16];
const PRODUCT_ID: [u8; 16] = [5u8; 16];
const BARCODE_KOPI: &str = "8990001112223";

struct JamTetap;
impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(1_700_000_000_000)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20_261_227)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdUrut(Mutex<u64>);
impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        let mut g = self
            .0
            .lock()
            .map_err(|_| ata_core::id_uuid::ErrorUuid::KunciRusak)?;
        let n = *g;
        *g += 1;
        drop(g);
        let mut out = [0u8; 16];
        out[8..16].copy_from_slice(&n.to_be_bytes());
        Ok(out)
    }
}

/// Pengirim palsu yang tidur selama `tunda` di setiap panggilan jaringan.
struct PengirimLambat {
    tunda: Duration,
}

impl PengirimSinkron for PengirimLambat {
    fn tanya_status(
        &self,
        _tenant_id: &[u8; 16],
        device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        thread::sleep(self.tunda);
        Ok(BalasanStatusServer {
            device_id: *device_id,
            status: StatusPerangkatServer::Active,
            last_seq: 0,
            durable_seq: 0,
        })
    }

    fn kirim_perintah(&self, perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        thread::sleep(self.tunda);
        Ok(BalasanKirim {
            status: StatusBalasanServer::Accepted,
            last_seq: perintah.device_seq,
            durable_seq: 0,
            detail: None,
        })
    }
}

/// Pengirim palsu yang tertahan di `tanya_status` **sekali** sampai dilepas lewat channel.
struct PengirimTertahan {
    masuk_tx: Mutex<Option<mpsc::Sender<()>>>,
    lepas_rx: Mutex<mpsc::Receiver<()>>,
    sudah_dilepas: std::sync::atomic::AtomicBool,
}

impl PengirimSinkron for PengirimTertahan {
    fn tanya_status(
        &self,
        _tenant_id: &[u8; 16],
        device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        if !self
            .sudah_dilepas
            .load(std::sync::atomic::Ordering::Acquire)
        {
            if let Ok(mut slot) = self.masuk_tx.lock()
                && let Some(tx) = slot.take()
            {
                let _ = tx.send(());
            }
            if let Ok(rx) = self.lepas_rx.lock() {
                let _ = rx.recv_timeout(Duration::from_secs(2));
            }
            self.sudah_dilepas
                .store(true, std::sync::atomic::Ordering::Release);
        }
        Ok(BalasanStatusServer {
            device_id: *device_id,
            status: StatusPerangkatServer::Active,
            last_seq: 0,
            durable_seq: 0,
        })
    }

    fn kirim_perintah(&self, perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        Ok(BalasanKirim {
            status: StatusBalasanServer::Accepted,
            last_seq: perintah.device_seq,
            durable_seq: 0,
            detail: None,
        })
    }
}

fn siapkan_mesin_siap_jual() -> Arc<MesinKasir> {
    let Ok(mesin) = MesinKasir::buka_memori(
        &KunciDb::dari_bytes([9u8; 32]),
        Arc::new(JamTetap),
        Arc::new(IdUrut(Mutex::new(1))),
        1,
    ) else {
        unreachable!("gagal membuka MesinKasir memori");
    };
    let Ok(pin_hash) = buat_hash_pin("123456") else {
        unreachable!("gagal hash pin");
    };
    let hasil = mesin.dengan_db(|db| {
        let head = hash_awal(&TENANT_ID, &DEVICE_ID);
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO device_state
                     (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                     VALUES (1, ?1, ?2, ?3, 'KSR1', 'TK1', 1, ?4, 0, 0, 0)",
                    (&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]),
                )
                .is_ok()
        );
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                     VALUES (?1, 'Siti', 'cashier', ?2, 1)",
                    (&USER_ID[..], pin_hash),
                )
                .is_ok()
        );
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO product (product_id, sku, name, active)
                     VALUES (?1, 'BRG-1', 'Kopi', 1)",
                    [&PRODUCT_ID[..]],
                )
                .is_ok()
        );
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO barcode (code, product_id) VALUES (?1, ?2)",
                    (BARCODE_KOPI, &PRODUCT_ID[..]),
                )
                .is_ok()
        );
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO price (product_id, valid_from, valid_to, amount)
                     VALUES (?1, 0, NULL, 10000)",
                    [&PRODUCT_ID[..]],
                )
                .is_ok()
        );
        Ok(())
    });
    assert!(hasil.is_ok());
    assert!(
        mesin
            .dispatch(Action::Login {
                user_id: USER_ID,
                pin: "123456".to_owned(),
            })
            .is_ok()
    );
    assert!(
        mesin
            .dispatch(Action::OpenSession {
                opening_cash: 100_000,
            })
            .is_ok()
    );
    Arc::new(mesin)
}

#[test]
fn pay_cash_tidak_boleh_menunggu_server_lambat() {
    let mesin = siapkan_mesin_siap_jual();
    let s_jual = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        })
        .unwrap();
    let cart = s_jual.cart.unwrap();

    // Pasang pengirim lambat (500 ms per panggilan jaringan).
    mesin.pasang_pengirim_sinkron(Arc::new(PengirimLambat {
        tunda: Duration::from_millis(500),
    }));

    let mulai = Instant::now();
    let s_bayar = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 10_000,
        })
        .unwrap();
    let durasi = mulai.elapsed();

    assert!(s_bayar.payment.is_some());
    assert!(
        durasi < Duration::from_millis(150),
        "PayCash terblokir menunggu server lambat: butuh {} ms (batas 150 ms)",
        durasi.as_millis()
    );
}

#[test]
fn aksi_lain_tidak_boleh_terblokir_saat_picu_sinkron_menunggu_server() {
    let mesin = siapkan_mesin_siap_jual();
    let (masuk_tx, masuk_rx) = mpsc::channel();
    let (lepas_tx, lepas_rx) = mpsc::channel();

    mesin.pasang_pengirim_sinkron(Arc::new(PengirimTertahan {
        masuk_tx: Mutex::new(Some(masuk_tx)),
        lepas_rx: Mutex::new(lepas_rx),
        sudah_dilepas: std::sync::atomic::AtomicBool::new(false),
    }));

    // Jalankan picu_sinkron di thread terpisah; ia akan tertahan di tanya_status.
    let mesin_sinkron = Arc::clone(&mesin);
    let t_sinkron = thread::spawn(move || mesin_sinkron.picu_sinkron(PemicuSinkron::Manual));

    // Pastikan picu_sinkron benar-benar sudah berada di dalam panggilan jaringan.
    masuk_rx.recv_timeout(Duration::from_secs(1)).unwrap();

    // Saat jaringan masih tertahan, pembacaan barcode / state harus selesai cepat (< 150 ms).
    let (aksi_tx, aksi_rx) = mpsc::channel();
    let mesin_ui = Arc::clone(&mesin);
    let t_ui = thread::spawn(move || {
        let mulai = Instant::now();
        let hasil = mesin_ui.cari_barcode_tepat(BARCODE_KOPI);
        let _ = aksi_tx.send((hasil.is_ok(), mulai.elapsed()));
    });

    let hasil_ui = aksi_rx.recv_timeout(Duration::from_millis(150));

    // Selalu lepas pengirim agar kedua thread bersih sebelum assert.
    let _ = lepas_tx.send(());
    let _ = t_sinkron.join();
    let _ = t_ui.join();

    let (sukses, durasi) = hasil_ui
        .expect("cari_barcode_tepat terblokir > 150 ms karena picu_sinkron memegang kunci state/DB saat menunggu jaringan");
    assert!(sukses);
    assert!(durasi < Duration::from_millis(150));
}

struct JamMaju(Mutex<i64>);
impl JamMaju {
    fn baru(ms: i64) -> Self {
        Self(Mutex::new(ms))
    }
    fn maju(&self, delta_ms: i64) {
        if let Ok(mut g) = self.0.lock() {
            *g += delta_ms;
        }
    }
}
impl SumberJam for JamMaju {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.0.lock().map(|g| *g).unwrap_or(0))
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20_261_227)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

fn siapkan_mesin_dengan_jam(jam: Arc<dyn SumberJam>) -> Arc<MesinKasir> {
    let Ok(mesin) = MesinKasir::buka_memori(
        &KunciDb::dari_bytes([11u8; 32]),
        jam,
        Arc::new(IdUrut(Mutex::new(1))),
        1,
    ) else {
        unreachable!("gagal membuka MesinKasir memori");
    };
    let Ok(pin_hash) = buat_hash_pin("123456") else {
        unreachable!("gagal hash pin");
    };
    let hasil = mesin.dengan_db(|db| {
        let head = hash_awal(&TENANT_ID, &DEVICE_ID);
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO device_state
                     (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                     VALUES (1, ?1, ?2, ?3, 'KSR1', 'TK1', 1, ?4, 0, 0, 0)",
                    (&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]),
                )
                .is_ok()
        );
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                     VALUES (?1, 'Siti', 'cashier', ?2, 1)",
                    (&USER_ID[..], pin_hash),
                )
                .is_ok()
        );
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO product (product_id, sku, name, active)
                     VALUES (?1, 'BRG-1', 'Kopi', 1)",
                    [&PRODUCT_ID[..]],
                )
                .is_ok()
        );
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO price (product_id, valid_from, valid_to, amount)
                     VALUES (?1, 0, NULL, 10000)",
                    [&PRODUCT_ID[..]],
                )
                .is_ok()
        );
        Ok(())
    });
    assert!(hasil.is_ok());
    assert!(
        mesin
            .dispatch(Action::Login {
                user_id: USER_ID,
                pin: "123456".to_owned(),
            })
            .is_ok()
    );
    assert!(
        mesin
            .dispatch(Action::OpenSession {
                opening_cash: 100_000,
            })
            .is_ok()
    );
    Arc::new(mesin)
}

#[test]
fn pay_cash_saat_sync_now_berjalan_tidak_kehilangan_sinyal() {
    let mesin = siapkan_mesin_siap_jual();
    let (masuk_tx, masuk_rx) = mpsc::channel();
    let (lepas_tx, lepas_rx) = mpsc::channel();

    mesin.pasang_pengirim_sinkron(Arc::new(PengirimTertahan {
        masuk_tx: Mutex::new(Some(masuk_tx)),
        lepas_rx: Mutex::new(lepas_rx),
        sudah_dilepas: std::sync::atomic::AtomicBool::new(false),
    }));

    // Jalankan SyncNow di thread lain; akan tertahan di tanya_status.
    let mesin_sync = Arc::clone(&mesin);
    let t_sync = thread::spawn(move || mesin_sync.dispatch(Action::SyncNow));

    masuk_rx.recv_timeout(Duration::from_secs(1)).unwrap();

    // Saat SyncNow berjalan, tambah barang + PayCash harus selesai cepat tanpa menunggu server.
    let s_jual = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        })
        .unwrap();
    let cart = s_jual.cart.unwrap();
    let mulai = Instant::now();
    let s_bayar = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 10_000,
        })
        .unwrap();
    let durasi = mulai.elapsed();
    assert!(s_bayar.payment.is_some());
    assert!(
        durasi < Duration::from_millis(150),
        "PayCash menunggu SyncNow: {} ms",
        durasi.as_millis()
    );

    // Lepas SyncNow, lalu tunggu seluruh siklus (termasuk sinyal PayCash) selesai.
    let _ = lepas_tx.send(());
    let _ = t_sync.join();
    assert!(
        mesin.tunggu_sinkron_selesai(Duration::from_secs(2)),
        "pekerja sinkron tidak selesai dalam batas waktu"
    );

    let akhir = mesin.state_saat_ini().unwrap();
    assert_eq!(akhir.sync.sent_seq, 2);
    assert_eq!(akhir.sync.unsent_count, 0);
}

#[test]
fn pengamat_memanggil_dispatch_tidak_deadlock() {
    use ata_core::ui::{PengamatState, ViewState};
    use std::sync::atomic::{AtomicBool, Ordering};

    struct PengamatRekursif {
        mesin: Arc<MesinKasir>,
        sudah_panggil: AtomicBool,
        selesai_tx: Mutex<Option<mpsc::Sender<bool>>>,
    }

    impl PengamatState for PengamatRekursif {
        fn saat_berubah(&self, _state: ViewState) {
            if self
                .sudah_panggil
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let ok = self
                    .mesin
                    .dispatch(Action::AddItem {
                        product_id: PRODUCT_ID,
                        qty_milli: 1_000,
                    })
                    .is_ok();
                if let Ok(mut slot) = self.selesai_tx.lock()
                    && let Some(tx) = slot.take()
                {
                    let _ = tx.send(ok);
                }
            }
        }
    }

    let mesin = siapkan_mesin_siap_jual();
    let (selesai_tx, selesai_rx) = mpsc::channel();
    let obs = Arc::new(PengamatRekursif {
        mesin: Arc::clone(&mesin),
        sudah_panggil: AtomicBool::new(false),
        selesai_tx: Mutex::new(Some(selesai_tx)),
    });
    let _sub = mesin.subscribe(obs);

    let _ = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        })
        .unwrap();

    let ok = selesai_rx
        .recv_timeout(Duration::from_secs(1))
        .expect("pengamat memanggil dispatch mengalami deadlock");
    assert!(ok);
}

#[test]
fn pengamat_tidak_menerima_state_lama_setelah_baru() {
    use ata_core::ui::{PengamatState, ViewState};

    struct PengamatPenahan {
        masuk_pertama_tx: Mutex<Option<mpsc::Sender<()>>>,
        lepas_pertama_rx: Mutex<mpsc::Receiver<()>>,
    }

    impl PengamatState for PengamatPenahan {
        fn saat_berubah(&self, state: ViewState) {
            let total_qty: i64 = state
                .cart
                .as_ref()
                .map(|c| c.lines.iter().map(|l| l.qty_milli).sum())
                .unwrap_or(0);
            if total_qty == 1_000
                && let Ok(mut slot) = self.masuk_pertama_tx.lock()
                && let Some(tx) = slot.take()
            {
                let _ = tx.send(());
                if let Ok(rx) = self.lepas_pertama_rx.lock() {
                    let _ = rx.recv_timeout(Duration::from_secs(2));
                }
            }
        }
    }

    struct PengamatPencatat {
        urutan_qty: Mutex<Vec<i64>>,
    }

    impl PengamatState for PengamatPencatat {
        fn saat_berubah(&self, state: ViewState) {
            let total_qty: i64 = state
                .cart
                .as_ref()
                .map(|c| c.lines.iter().map(|l| l.qty_milli).sum())
                .unwrap_or(0);
            if let Ok(mut g) = self.urutan_qty.lock() {
                g.push(total_qty);
            }
        }
    }

    let mesin = siapkan_mesin_siap_jual();
    let (masuk_tx, masuk_rx) = mpsc::channel();
    let (lepas_tx, lepas_rx) = mpsc::channel();
    let obs1 = Arc::new(PengamatPenahan {
        masuk_pertama_tx: Mutex::new(Some(masuk_tx)),
        lepas_pertama_rx: Mutex::new(lepas_rx),
    });
    let obs2 = Arc::new(PengamatPencatat {
        urutan_qty: Mutex::new(Vec::new()),
    });
    let _sub1 = mesin.subscribe(obs1);
    let _sub2 = mesin.subscribe(obs2.clone());

    // Thread A menambah item ke-1 (qty 1000) dan tertahan di obs1 SEBELUM mengirim ke obs2.
    let mesin_a = Arc::clone(&mesin);
    let t_a = thread::spawn(move || {
        let _ = mesin_a.dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        });
    });

    masuk_rx.recv_timeout(Duration::from_secs(1)).unwrap();

    // Thread B menambah qty 2000 (total 3000) saat thread A masih tertahan di obs1.
    // Tanpa pengaman sedang_kirim, thread B akan langsung mengirim 3000 ke obs2 lebih dulu,
    // lalu thread A melepas obs1 dan mengirim 1000 ke obs2 -> urutan [3000, 1000] (GAGAL).
    let mesin_b = Arc::clone(&mesin);
    let t_b = thread::spawn(move || {
        let _ = mesin_b.dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 2_000,
        });
    });
    // Beri waktu thread B menyelesaikan dispatch (atau mencoba mengirim ke obs2).
    thread::sleep(Duration::from_millis(40));
    let _ = lepas_tx.send(());
    let _ = t_a.join();
    let _ = t_b.join();

    let urutan = obs2
        .urutan_qty
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    assert!(!urutan.is_empty());
    assert_eq!(urutan, vec![1_000, 3_000]);
}

struct PengirimPanicSekali {
    panik_sekali: std::sync::atomic::AtomicBool,
    jumlah_kirim: Mutex<u32>,
}

impl PengirimSinkron for PengirimPanicSekali {
    fn tanya_status(
        &self,
        _tenant_id: &[u8; 16],
        device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        if self
            .panik_sekali
            .compare_exchange(
                true,
                false,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
        {
            std::panic::resume_unwind(Box::new("simulasi panic pengirim"));
        }
        Ok(BalasanStatusServer {
            device_id: *device_id,
            status: StatusPerangkatServer::Active,
            last_seq: 0,
            durable_seq: 0,
        })
    }

    fn kirim_perintah(&self, perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        if let Ok(mut g) = self.jumlah_kirim.lock() {
            *g += 1;
        }
        Ok(BalasanKirim {
            status: StatusBalasanServer::Accepted,
            last_seq: perintah.device_seq,
            durable_seq: 0,
            detail: None,
        })
    }
}

#[test]
fn pekerja_tetap_hidup_setelah_pengirim_panic() {
    let jam = Arc::new(JamMaju::baru(1_700_000_000_000));
    let mesin = siapkan_mesin_dengan_jam(jam.clone());
    let pengirim = Arc::new(PengirimPanicSekali {
        panik_sekali: std::sync::atomic::AtomicBool::new(true),
        jumlah_kirim: Mutex::new(0),
    });
    mesin.pasang_pengirim_sinkron(pengirim);

    // Transaksi memicu pekerja latar -> siklus pertama panic dan mencatat SENDER_PANIC.
    let s_jual = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        })
        .unwrap();
    let cart = s_jual.cart.unwrap();
    let _ = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 10_000,
        })
        .unwrap();
    assert!(mesin.tunggu_sinkron_selesai(Duration::from_secs(2)));
    let s1 = mesin.state_saat_ini().unwrap();
    assert_eq!(s1.sync.last_error_code.as_deref(), Some("SENDER_PANIC"));

    // Majukan jam melewati jadwal backoff, lalu picu siklus kedua lewat PayCash (hanya pekerja latar!).
    jam.maju(10_000);
    let s_jual2 = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        })
        .unwrap();
    let cart2 = s_jual2.cart.unwrap();
    let _ = mesin
        .dispatch(Action::PayCash {
            cart_id: cart2.cart_id,
            revision: cart2.revision,
            paid: 10_000,
        })
        .unwrap();
    assert!(mesin.tunggu_sinkron_selesai(Duration::from_secs(2)));
    let s2 = mesin.state_saat_ini().unwrap();
    assert_eq!(s2.sync.sent_seq, 3);
    assert_eq!(s2.sync.unsent_count, 0);
}

#[test]
fn sinkron_berjalan_lepas_jika_pengirim_panic() {
    let jam = Arc::new(JamMaju::baru(1_700_000_000_000));
    let mesin = siapkan_mesin_dengan_jam(jam.clone());
    let pengirim = Arc::new(PengirimPanicSekali {
        panik_sekali: std::sync::atomic::AtomicBool::new(true),
        jumlah_kirim: Mutex::new(0),
    });
    mesin.pasang_pengirim_sinkron(pengirim);

    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = mesin.picu_sinkron(PemicuSinkron::Manual);
    }));

    // Panggilan berikutnya harus tetap jalan (guard sudah lepas walau panic).
    jam.maju(10_000);
    let r = mesin.picu_sinkron(PemicuSinkron::Manual).unwrap();
    assert_ne!(
        r.status,
        ata_core::sinkron_naik::StatusHasilSinkron::DilewatiSedangBerjalan
    );
    assert_eq!(r.sent_seq, 1);
}

#[test]
fn drop_saat_kirim_perintah_tidak_memanggil_pengamat() {
    use ata_core::ui::{PengamatState, ViewState};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct PengirimTahanKirim {
        masuk_tx: Mutex<Option<mpsc::Sender<()>>>,
        lepas_rx: Mutex<mpsc::Receiver<()>>,
        sudah_tahan: std::sync::atomic::AtomicBool,
    }

    impl PengirimSinkron for PengirimTahanKirim {
        fn tanya_status(
            &self,
            _tenant_id: &[u8; 16],
            device_id: &[u8; 16],
        ) -> Result<BalasanStatusServer, ErrorKirim> {
            Ok(BalasanStatusServer {
                device_id: *device_id,
                status: StatusPerangkatServer::Active,
                last_seq: 0,
                durable_seq: 0,
            })
        }

        fn kirim_perintah(&self, perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
            if self
                .sudah_tahan
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                if let Ok(mut slot) = self.masuk_tx.lock()
                    && let Some(tx) = slot.take()
                {
                    let _ = tx.send(());
                }
                if let Ok(rx) = self.lepas_rx.lock() {
                    let _ = rx.recv_timeout(Duration::from_secs(2));
                }
            }
            Ok(BalasanKirim {
                status: StatusBalasanServer::Accepted,
                last_seq: perintah.device_seq,
                durable_seq: 0,
                detail: None,
            })
        }
    }

    struct PengamatHitung(Arc<AtomicUsize>);
    impl PengamatState for PengamatHitung {
        fn saat_berubah(&self, _state: ViewState) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    let mesin = Arc::try_unwrap(siapkan_mesin_siap_jual()).ok().unwrap();
    let hitungan = Arc::new(AtomicUsize::new(0));
    let _sub = mesin.subscribe(Arc::new(PengamatHitung(Arc::clone(&hitungan))));

    let (masuk_tx, masuk_rx) = mpsc::channel();
    let (lepas_tx, lepas_rx) = mpsc::channel();
    mesin.pasang_pengirim_sinkron(Arc::new(PengirimTahanKirim {
        masuk_tx: Mutex::new(Some(masuk_tx)),
        lepas_rx: Mutex::new(lepas_rx),
        sudah_tahan: std::sync::atomic::AtomicBool::new(false),
    }));

    let s_jual = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
        })
        .unwrap();
    let cart = s_jual.cart.unwrap();
    let _ = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 10_000,
        })
        .unwrap();

    // Tunggu pekerja benar-benar berada di dalam kirim_perintah.
    masuk_rx.recv_timeout(Duration::from_secs(1)).unwrap();

    let sebelum_drop = hitungan.load(Ordering::Acquire);
    drop(mesin);
    let _ = lepas_tx.send(());
    thread::sleep(Duration::from_millis(80));
    let sesudah_drop = hitungan.load(Ordering::Acquire);

    assert_eq!(
        sesudah_drop, sebelum_drop,
        "pengamat masih dipanggil setelah MesinKasir di-drop (sebelum={sebelum_drop}, sesudah={sesudah_drop})"
    );
}
