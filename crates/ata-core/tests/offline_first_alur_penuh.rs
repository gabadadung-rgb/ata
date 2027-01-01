//! Tes alur penuh OFFLINE-FIRST (ADR-0049):
//! Login -> Buka Kasir -> Tambah Barang -> Bayar Tunai -> Tutup Kasir
//! tetap berjalan mulus tanpa menunggu jaringan pada kondisi:
//! 1. Jaringan mati (`ErrorKirim::Jaringan`).
//! 2. Server menggantung (thread sinkron latar tertahan di channel).
//! 3. Server menolak (`StatusBalasanServer::Rejected`).
//! 4. Jam HP salah (dimundurkan ekstrem saat sedang berjualan).
//!
//! Semua transaksi wajib tetap tersimpan di database lokal (`command` / `unsent_count`).

use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use ata_core::db::{KunciDb, buka_db};
use ata_core::jam_sistem::ErrorJam;
use ata_core::perintah::hash_awal;
use ata_core::sesi::buat_hash_pin;
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, ErrorKirim, PemicuSinkron, PengirimSinkron, PerintahKirim,
    StatusBalasanServer, StatusPerangkatServer,
};
use ata_core::tanggal::tanggal_bisnis_wib_dari_ms;
use ata_core::ui::{Action, MesinKasir, PembuatId, Screen, SumberJam};

const KUNCI: [u8; 32] = [0x88; 32];
const ID_TENANT: [u8; 16] = [1; 16];
const ID_STORE: [u8; 16] = [2; 16];
const ID_DEVICE: [u8; 16] = [3; 16];
const ID_KASIR: [u8; 16] = [10; 16];
const ID_PRODUK: [u8; 16] = [20; 16];
const PIN: &str = "123456";

struct JamUji {
    wall_ms: AtomicI64,
    boot_ms: AtomicI64,
}

impl JamUji {
    fn baru(wall_ms: i64, boot_ms: i64) -> Self {
        Self {
            wall_ms: AtomicI64::new(wall_ms),
            boot_ms: AtomicI64::new(boot_ms),
        }
    }
    fn atur_wall(&self, wall_ms: i64) {
        self.wall_ms.store(wall_ms, Ordering::SeqCst);
    }
}

impl SumberJam for JamUji {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.wall_ms.load(Ordering::SeqCst))
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(tanggal_bisnis_wib_dari_ms(self.sekarang_ms()?))
    }
    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        Ok(self.boot_ms.load(Ordering::SeqCst))
    }
}

struct IdUji(AtomicU8);
impl PembuatId for IdUji {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({ [self.0.fetch_add(1, Ordering::SeqCst); 16] })
    }
}

struct PengirimMati;
impl PengirimSinkron for PengirimMati {
    fn tanya_status(
        &self,
        _tenant_id: &[u8; 16],
        _device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        Err(ErrorKirim::Jaringan("offline".to_owned()))
    }
    fn kirim_perintah(&self, _perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        Err(ErrorKirim::Jaringan("offline".to_owned()))
    }
}

struct PengirimMenolak;
impl PengirimSinkron for PengirimMenolak {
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
        Ok(BalasanKirim {
            status: StatusBalasanServer::DeviceRejected,
            last_seq: perintah.device_seq.saturating_sub(1),
            durable_seq: 0,
            detail: Some("ditolak_server_uji".to_owned()),
        })
    }
}

struct PengirimGantung {
    masuk_tx: Mutex<Option<mpsc::Sender<()>>>,
    lepas_rx: Mutex<mpsc::Receiver<()>>,
}

impl PengirimSinkron for PengirimGantung {
    fn tanya_status(
        &self,
        _tenant_id: &[u8; 16],
        device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        if let Ok(mut slot) = self.masuk_tx.lock()
            && let Some(tx) = slot.take()
        {
            let _ = tx.send(());
        }
        if let Ok(rx) = self.lepas_rx.lock() {
            let _ = rx.recv_timeout(Duration::from_secs(5));
        }
        Ok(BalasanStatusServer {
            device_id: *device_id,
            status: StatusPerangkatServer::Active,
            last_seq: 0,
            durable_seq: 0,
        })
    }
    fn kirim_perintah(&self, _perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        Err(ErrorKirim::Jaringan("timeout".to_owned()))
    }
}

fn siapkan_db(jalur: &Path) -> Result<(), String> {
    let db = buka_db(jalur, &KunciDb::dari_bytes(KUNCI)).map_err(|e| format!("buka db: {e}"))?;
    let c = db.conn();
    let head = hash_awal(&ID_TENANT, &ID_DEVICE);
    c.execute(
        "INSERT INTO device_state
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
         VALUES (1, ?1, ?2, ?3, 'TK-OFF', 'KSR-OFF', 1, ?4, 1)",
        (&ID_TENANT[..], &ID_STORE[..], &ID_DEVICE[..], &head[..]),
    )
    .map_err(|e| format!("device_state: {e}"))?;
    let hash = buat_hash_pin(PIN).map_err(|e| format!("hash pin: {e}"))?;
    c.execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Kasir Offline', 'cashier', ?2, 1)",
        (&ID_KASIR[..], &hash),
    )
    .map_err(|e| format!("app_user: {e}"))?;
    c.execute(
        "INSERT INTO product (product_id, sku, name, active)
         VALUES (?1, 'SKU-OFF', 'Kopi Sachet', 1)",
        [&ID_PRODUK[..]],
    )
    .map_err(|e| format!("product: {e}"))?;
    c.execute(
        "INSERT INTO product_unit
         (unit_id, product_id, unit_name, conversion_milli, sell_price_rp, is_base, active, allow_fraction)
         VALUES (?1, ?2, 'Pcs', 1000, 5000, 1, 1, 0)",
        (&[21u8; 16][..], &ID_PRODUK[..]),
    )
    .map_err(|e| format!("product_unit: {e}"))?;
    c.execute(
        "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 0, NULL, 5000)",
        [&ID_PRODUK[..]],
    )
    .map_err(|e| format!("price: {e}"))?;
    Ok(())
}

fn jalankan_alur_penuh_dan_verifikasi(
    mesin: &MesinKasir,
    jam: &JamUji,
    jalur: &Path,
) -> Result<(), String> {
    let mulai = Instant::now();
    // 1. Login
    let st_login = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .map_err(|e| format!("login gagal: {e:?}"))?;
    if st_login.screen != Screen::BukaKasir {
        return Err(format!("harap BukaKasir, dapat {:?}", st_login.screen));
    }
    // 2. Buka kasir
    let _ = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .map_err(|e| format!("buka kasir gagal: {e:?}"))?;
    // Simulasikan jam HP dimundurkan 3 tahun di tengah transaksi.
    jam.atur_wall(1_767_000_000_000 - 3 * 365 * 86_400_000);
    // 3. Tambah barang & bayar tunai
    let st_keranjang = mesin
        .dispatch(Action::AddItem {
            product_id: ID_PRODUK,
            qty_milli: 2_000,
        })
        .map_err(|e| format!("tambah barang gagal: {e:?}"))?;
    let Some(cart) = st_keranjang.cart else {
        return Err("keranjang tidak ditemukan setelah AddItem".to_owned());
    };
    let _ = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 20_000,
        })
        .map_err(|e| format!("bayar tunai gagal: {e:?}"))?;
    // 4. Tutup kasir
    let st_tutup = mesin
        .dispatch(Action::CloseSession {
            counted_cash: 110_000,
            deposited_cash: 0,
            pin: PIN.to_owned(),
        })
        .map_err(|e| format!("tutup kasir gagal: {e:?}"))?;
    if st_tutup.session.is_some() {
        return Err("sesi seharusnya sudah tertutup".to_owned());
    }
    if mulai.elapsed() > Duration::from_secs(3) {
        return Err(format!(
            "alur offline tidak boleh menunggu jaringan: {:?}",
            mulai.elapsed()
        ));
    }

    // Minimal 3 perintah tersimpan lokal (SESSION_OPEN, SALE_FINALIZE, SESSION_CLOSE).
    let db = buka_db(jalur, &KunciDb::dari_bytes(KUNCI)).map_err(|e| format!("buka db: {e}"))?;
    let jumlah_perintah: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM command", [], |r| r.get(0))
        .map_err(|e| format!("hitung command: {e}"))?;
    if jumlah_perintah < 3 {
        return Err(format!(
            "harap >= 3 perintah tersimpan lokal, dapat {jumlah_perintah}"
        ));
    }
    Ok(())
}

#[test]
fn alur_penuh_tetap_jalan_saat_jaringan_mati() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("mati.db");
    siapkan_db(&jalur).expect("siapkan db");
    let jam = Arc::new(JamUji::baru(1_767_000_000_000, 10_000));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(30))),
        1,
    )
    .expect("buka mesin");
    mesin.pasang_pengirim_sinkron(Arc::new(PengirimMati));
    let _ = mesin.picu_sinkron(PemicuSinkron::Manual);
    jalankan_alur_penuh_dan_verifikasi(&mesin, &jam, &jalur).expect("alur penuh jaringan mati");
}

#[test]
fn alur_penuh_tetap_jalan_saat_server_menggantung() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("gantung.db");
    siapkan_db(&jalur).expect("siapkan db");
    let jam = Arc::new(JamUji::baru(1_767_000_000_000, 10_000));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(50))),
        1,
    )
    .expect("buka mesin");
    let (masuk_tx, masuk_rx) = mpsc::channel();
    let (lepas_tx, lepas_rx) = mpsc::channel();
    mesin.pasang_pengirim_sinkron(Arc::new(PengirimGantung {
        masuk_tx: Mutex::new(Some(masuk_tx)),
        lepas_rx: Mutex::new(lepas_rx),
    }));
    let _ = mesin.picu_sinkron(PemicuSinkron::Manual);
    let _ = masuk_rx.recv_timeout(Duration::from_secs(2));
    // Sementara server menggantung, seluruh alur kasir selesai tanpa menunggu.
    let hasil = jalankan_alur_penuh_dan_verifikasi(&mesin, &jam, &jalur);
    let _ = lepas_tx.send(());
    hasil.expect("alur penuh server menggantung");
}

#[test]
fn alur_penuh_tetap_jalan_saat_server_menolak() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("tolak.db");
    siapkan_db(&jalur).expect("siapkan db");
    let jam = Arc::new(JamUji::baru(1_767_000_000_000, 10_000));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(70))),
        1,
    )
    .expect("buka mesin");
    mesin.pasang_pengirim_sinkron(Arc::new(PengirimMenolak));
    let _ = mesin.picu_sinkron(PemicuSinkron::Manual);
    jalankan_alur_penuh_dan_verifikasi(&mesin, &jam, &jalur).expect("alur penuh server menolak");
}
