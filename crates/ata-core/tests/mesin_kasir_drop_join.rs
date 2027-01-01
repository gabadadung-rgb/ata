//! Tes penguatan `Drop for MesinKasir`: memastikan sinyal berhenti dikirim lebih dulu
//! lalu `join()` menunggu `ata-sync-worker` & `ata-downlink-worker` selesai tanpa macet.
//!
//! Catatan jujur: ini adalah penguatan siklus hidup thread, **bukan** bukti bahwa
//! `BUG-0067` sudah terpecahkan (lihat `docs/BUG.md`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ata_core::db::{KunciDb, buka_db};
use ata_core::sinkron_turun::{
    ErrorUnduhJaringan, IdentitasPerangkatBaru, PengunduhSinkron, simpan_identitas_perangkat,
};
use ata_core::ui::{MesinKasir, PembuatId, SumberJam};
use tempfile::tempdir;

const KUNCI_UJI: [u8; 32] = [0x42; 32];
const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];

struct JamTetap;
impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(1_767_000_000_000)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20_261_230)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdUji(AtomicUsize);
impl PembuatId for IdUji {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({
            let v = self.0.fetch_add(1, Ordering::SeqCst) as u64;
            let mut id = [0u8; 16];
            id[8..].copy_from_slice(&v.to_be_bytes());
            id
        })
    }
}

struct PengunduhSedangBerjalan {
    masuk: Arc<AtomicBool>,
    selesai: Arc<AtomicBool>,
    tunggu_ms: u64,
}

impl PengunduhSinkron for PengunduhSedangBerjalan {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        self.masuk.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(self.tunggu_ms));
        self.selesai.store(true, Ordering::SeqCst);
        Err(ErrorUnduhJaringan::Sementara("simulasi gagal".to_owned()))
    }
}

#[test]
fn drop_menunggu_unduhan_berjalan_tanpa_macet() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("drop_berjalan.db");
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

    let masuk = Arc::new(AtomicBool::new(false));
    let selesai = Arc::new(AtomicBool::new(false));
    let mesin = MesinKasir::buka(
        &db_path,
        &kunci,
        Arc::new(JamTetap),
        Arc::new(IdUji(AtomicUsize::new(1))),
        1,
    )
    .map_err(|e| format!("{e:?}"))?;
    mesin.pasang_pengunduh_sinkron(Arc::new(PengunduhSedangBerjalan {
        masuk: Arc::clone(&masuk),
        selesai: Arc::clone(&selesai),
        tunggu_ms: 150,
    }));
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;

    // Tunggu sampai pekerja benar-benar masuk ke callback unduh.
    let mulai = Instant::now();
    while !masuk.load(Ordering::SeqCst) {
        if mulai.elapsed() > Duration::from_secs(2) {
            return Err("pekerja unduh tidak mulai dalam 2 detik".to_owned());
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    let t_drop = Instant::now();
    drop(mesin);
    let durasi_drop = t_drop.elapsed();

    assert!(
        selesai.load(Ordering::SeqCst),
        "drop(MesinKasir) harus menunggu callback unduhan selesai lewat join()"
    );
    assert!(
        durasi_drop < Duration::from_secs(2),
        "drop(MesinKasir) tidak boleh macet, selesai dalam {durasi_drop:?}"
    );
    Ok(())
}

#[test]
fn ulangi_buka_picu_dan_drop_100_kali_tanpa_macet() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("drop_100x.db");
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

    for i in 0..100 {
        let mesin = MesinKasir::buka(
            &db_path,
            &kunci,
            Arc::new(JamTetap),
            Arc::new(IdUji(AtomicUsize::new(i * 10 + 1))),
            1,
        )
        .map_err(|e| format!("gagal buka iterasi {i}: {e:?}"))?;
        let masuk = Arc::new(AtomicBool::new(false));
        let selesai = Arc::new(AtomicBool::new(false));
        mesin.pasang_pengunduh_sinkron(Arc::new(PengunduhSedangBerjalan {
            masuk,
            selesai,
            tunggu_ms: 0,
        }));
        mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
        let t0 = Instant::now();
        drop(mesin);
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "drop macet pada iterasi {i}"
        );
    }
    Ok(())
}

#[test]
fn minta_berhenti_langsung_kembali_saat_unduhan_berjalan() -> Result<(), String> {
    let dir = tempdir().map_err(|e| e.to_string())?;
    let db_path = dir.path().join("minta_berhenti.db");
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

    let masuk = Arc::new(AtomicBool::new(false));
    let selesai = Arc::new(AtomicBool::new(false));
    let mesin = MesinKasir::buka(
        &db_path,
        &kunci,
        Arc::new(JamTetap),
        Arc::new(IdUji(AtomicUsize::new(1))),
        1,
    )
    .map_err(|e| format!("{e:?}"))?;
    mesin.pasang_pengunduh_sinkron(Arc::new(PengunduhSedangBerjalan {
        masuk: Arc::clone(&masuk),
        selesai: Arc::clone(&selesai),
        tunggu_ms: 300,
    }));
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;

    let mulai = Instant::now();
    while !masuk.load(Ordering::SeqCst) {
        if mulai.elapsed() > Duration::from_secs(2) {
            return Err("pekerja unduh tidak mulai dalam 2 detik".to_owned());
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    // minta_berhenti() harus langsung kembali tanpa menunggu callback 300 ms selesai.
    let t_sinyal = Instant::now();
    mesin.minta_berhenti();
    let durasi_sinyal = t_sinyal.elapsed();
    assert!(
        durasi_sinyal < Duration::from_millis(50),
        "minta_berhenti() harus non-blocking, memakan waktu {durasi_sinyal:?}"
    );
    assert!(
        !selesai.load(Ordering::SeqCst),
        "callback unduhan seharusnya masih berjalan saat minta_berhenti() kembali"
    );

    // drop() di thread ini tetap menunggu callback sampai selesai.
    drop(mesin);
    assert!(selesai.load(Ordering::SeqCst));
    Ok(())
}
