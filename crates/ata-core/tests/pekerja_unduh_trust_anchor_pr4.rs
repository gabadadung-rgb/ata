//! Tes pekerja unduh latar untuk gerbang *trust anchor* (`4P.2 PR-4`).
//!
//! Memastikan:
//! 1. Bila `ambil_trust_anchor()` mengembalikan error:
//!    - `unduh_halaman()` tidak pernah dipanggil,
//!    - `sync_cursor` tidak maju (tetap `0`),
//!    - pengiriman uplink (`picu_sinkron`) tetap berjalan dan terkirim.
//! 2. Bila `ambil_trust_anchor()` mengembalikan `Ok(None)` (server belum memakai kunci enkripsi):
//!    - produk dan harga tetap terunduh dan `sync_cursor` maju normal.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ata_core::db::{KunciDb, buka_db};
use ata_core::perintah::hash_awal;
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, ErrorKirim, PemicuSinkron, PengirimSinkron, PerintahKirim,
    StatusBalasanServer, StatusPerangkatServer,
};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    BarcodeChange, ChangeOperation, DownlinkChange, DownlinkPacket, PriceChange, ProductChange,
};
use ata_core::sinkron_turun::{ErrorUnduhJaringan, PengunduhSinkron, bungkus_paket_online_bytes};
use ata_core::ui::{MesinKasir, PembuatId, PemicuUnduh, SumberJam, ViewState};
use rusqlite::params;
use tempfile::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];
const EPOCH_1: [u8; 16] = [0x44; 16];
const TOKEN_1: [u8; 16] = [0x55; 16];
const PROD_1: [u8; 16] = [0x66; 16];
const WAKTU_AWAL_MS: i64 = 1_760_000_000_000;

struct JamTetap(AtomicU64);
impl JamTetap {
    fn baru(ms: i64) -> Self {
        Self(AtomicU64::new(ms.max(0) as u64))
    }
}
impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.0.load(Ordering::SeqCst) as i64)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20261229)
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

struct PengunduhUjiTrustAnchor {
    mode_error: bool,
    paket: Option<Vec<u8>>,
    panggilan_trust: AtomicUsize,
    panggilan_unduh: AtomicUsize,
}

impl PengunduhSinkron for PengunduhUjiTrustAnchor {
    fn ambil_trust_anchor(
        &self,
        _tenant_id: [u8; 16],
        _device_id: [u8; 16],
    ) -> Result<Option<[u8; 32]>, ErrorUnduhJaringan> {
        self.panggilan_trust.fetch_add(1, Ordering::SeqCst);
        if self.mode_error {
            Err(ErrorUnduhJaringan::Sementara(
                "TLS trust anchor gagal".to_owned(),
            ))
        } else {
            Ok(None)
        }
    }

    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        self.panggilan_unduh.fetch_add(1, Ordering::SeqCst);
        self.paket
            .clone()
            .ok_or_else(|| ErrorUnduhJaringan::Sementara("tidak ada paket uji".to_owned()))
    }
}

struct PengirimUji {
    panggilan_status: AtomicUsize,
    seq_terkirim: Mutex<Vec<u64>>,
}

impl PengirimSinkron for PengirimUji {
    fn tanya_status(
        &self,
        _tenant_id: &[u8; 16],
        _device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        self.panggilan_status.fetch_add(1, Ordering::SeqCst);
        Ok(BalasanStatusServer {
            device_id: DEVICE_ID,
            status: StatusPerangkatServer::Active,
            last_seq: 0,
            durable_seq: 0,
        })
    }

    fn kirim_perintah(&self, perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        if let Ok(mut log) = self.seq_terkirim.lock() {
            log.push(perintah.device_seq);
        }
        Ok(BalasanKirim {
            status: StatusBalasanServer::Accepted,
            last_seq: perintah.device_seq,
            durable_seq: perintah.device_seq,
            detail: None,
        })
    }
}

fn buat_mesin_terdaftar(
    antrekan_cmd: bool,
) -> TestResult<(TempDir, std::path::PathBuf, KunciDb, MesinKasir)> {
    let dir = TempDir::new()?;
    let path = dir.path().join("ata.db");
    let kunci = KunciDb::dari_bytes([0xAB; 32]);
    let db = buka_db(&path, &kunci)?;
    let head = hash_awal(&TENANT_ID, &DEVICE_ID);
    let next_seq: i64 = if antrekan_cmd { 2 } else { 1 };
    db.conn().execute(
        "INSERT INTO device_state \
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, \
          sync_cursor, initial_sync_done, server_restore_epoch, sync_cursor_token) \
         VALUES (1, ?1, ?2, ?3, 'TKA', 'KSR01', ?4, ?5, 0, 0, NULL, NULL)",
        params![
            &TENANT_ID[..],
            &STORE_ID[..],
            &DEVICE_ID[..],
            next_seq,
            &head[..]
        ],
    )?;
    if antrekan_cmd {
        let cmd_id = [0x88u8; 16];
        db.conn().execute(
            "INSERT INTO command (device_seq, command_id, header, body, prev_hash, hash) \
             VALUES (1, ?1, X'01', X'02', ?2, ?3)",
            params![&cmd_id[..], &head[..], &[0x99u8; 32][..]],
        )?;
    }
    drop(db);

    let jam = Arc::new(JamTetap::baru(WAKTU_AWAL_MS));
    let id_gen = Arc::new(IdUrut::baru());
    let mesin = MesinKasir::buka(&path, &kunci, jam, id_gen, 1)?;
    Ok((dir, path, kunci, mesin))
}

fn tunggu_kondisi<F>(mesin: &MesinKasir, batas: Duration, mut pred: F) -> TestResult<ViewState>
where
    F: FnMut(&ViewState) -> bool,
{
    let mulai = Instant::now();
    loop {
        let st = mesin.state_saat_ini()?;
        if pred(&st) {
            return Ok(st);
        }
        if mulai.elapsed() >= batas {
            return Err(format!("timeout menunggu kondisi; status terakhir: {st:?}").into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn ambil_trust_anchor_error_menahan_unduhan_cursor_dan_uplink_tetap_terkirim() -> TestResult {
    let (_dir, path, kunci, mesin) = buat_mesin_terdaftar(true)?;

    let pengunduh = Arc::new(PengunduhUjiTrustAnchor {
        mode_error: true,
        paket: None,
        panggilan_trust: AtomicUsize::new(0),
        panggilan_unduh: AtomicUsize::new(0),
    });
    let pengirim = Arc::new(PengirimUji {
        panggilan_status: AtomicUsize::new(0),
        seq_terkirim: Mutex::new(Vec::new()),
    });

    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.pasang_pengirim_sinkron(pengirim.clone());

    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    tunggu_kondisi(&mesin, Duration::from_secs(5), |st| {
        st.sync.downlink_last_error_code.as_deref() == Some("TRUST_ANCHOR_MISSING")
    })?;

    assert!(pengunduh.panggilan_trust.load(Ordering::SeqCst) >= 1);
    assert_eq!(
        pengunduh.panggilan_unduh.load(Ordering::SeqCst),
        0,
        "unduh_halaman tidak boleh dipanggil bila ambil_trust_anchor gagal"
    );

    // Uplink harus tetap berjalan dan mengirim perintah seq=1.
    let ringkasan = mesin.picu_sinkron(PemicuSinkron::Manual)?;
    assert!(pengirim.panggilan_status.load(Ordering::SeqCst) >= 1);
    assert_eq!(*pengirim.seq_terkirim.lock().map_err(|_| "mutex")?, vec![1]);
    assert_eq!(ringkasan.terkirim, 1);

    // Pastikan sync_cursor tetap 0 di database lokal.
    let db = buka_db(&path, &kunci)?;
    let cursor: i64 = db.conn().query_row(
        "SELECT sync_cursor FROM device_state WHERE one = 1",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(cursor, 0);
    Ok(())
}

#[test]
fn ambil_trust_anchor_ok_none_mengunduh_produk_dan_harga_pada_server_tanpa_kunci() -> TestResult {
    let (_dir, path, kunci, mesin) = buat_mesin_terdaftar(false)?;

    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor: 0,
        next_cursor: 3,
        has_more: false,
        generated_at_ms: WAKTU_AWAL_MS,
        changes: vec![
            DownlinkChange {
                change_seq: 1,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Product(ProductChange {
                    product_id: PROD_1.to_vec(),
                    sku: "SKU-NONE-1".to_owned(),
                    name: "Minyak Goreng".to_owned(),
                    active: true,
                    ..Default::default()
                })),
            },
            DownlinkChange {
                change_seq: 2,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Barcode(BarcodeChange {
                    code: "8991234567890".to_owned(),
                    product_id: PROD_1.to_vec(),
                })),
            },
            DownlinkChange {
                change_seq: 3,
                operation: ChangeOperation::ChangeOpUpsert as i32,
                entity: Some(Entity::Price(PriceChange {
                    product_id: PROD_1.to_vec(),
                    valid_from_ms: WAKTU_AWAL_MS - 1_000,
                    valid_to_ms: None,
                    amount_rp: 18_000,
                })),
            },
        ],
        restore_epoch: EPOCH_1.to_vec(),
        last_change_token: TOKEN_1.to_vec(),
    };
    let bytes = bungkus_paket_online_bytes(&paket)?;

    let pengunduh = Arc::new(PengunduhUjiTrustAnchor {
        mode_error: false,
        paket: Some(bytes),
        panggilan_trust: AtomicUsize::new(0),
        panggilan_unduh: AtomicUsize::new(0),
    });

    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;

    tunggu_kondisi(&mesin, Duration::from_secs(5), |st| {
        st.sync.initial_sync_done && !st.sync.downlink_in_progress
    })?;

    assert!(pengunduh.panggilan_trust.load(Ordering::SeqCst) >= 1);
    assert_eq!(pengunduh.panggilan_unduh.load(Ordering::SeqCst), 1);

    let db = buka_db(&path, &kunci)?;
    let cursor: i64 = db.conn().query_row(
        "SELECT sync_cursor FROM device_state WHERE one = 1",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(cursor, 3);

    let jml_produk: i64 = db.conn().query_row(
        "SELECT COUNT(*) FROM product WHERE sku = 'SKU-NONE-1'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(jml_produk, 1);

    let harga_rp: i64 = db.conn().query_row(
        "SELECT amount FROM price WHERE product_id = ?1",
        [&PROD_1[..]],
        |r| r.get(0),
    )?;
    assert_eq!(harga_rp, 18_000);
    Ok(())
}
