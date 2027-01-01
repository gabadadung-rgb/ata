//! Tes tahap merah (TDD) untuk perubahan `ata-core` pada tugas `4.2b.4`:
//! - `BUG-0038`: `SyncView::device_registered` membedakan HP belum terdaftar dari belum sinkron.
//! - `BUG-0048`: `jeda_unduh` menahan retry & gelombang baru, `lanjutkan_unduh` meneruskannya.
//! - Syarat #6: panic pada callback `PengamatState` tidak menghentikan pengamat lain maupun pekerja.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use ata_core::db::KunciDb;
use ata_core::sinkron_turun::{ErrorUnduhJaringan, IdentitasPerangkatBaru, PengunduhSinkron};
use ata_core::ui::{MesinKasir, PembuatId, PengamatState, SumberJam, ViewState};
use tempfile::tempdir;

struct JamUji {
    ms: AtomicI64,
}

impl JamUji {
    fn baru(awal_ms: i64) -> Arc<Self> {
        Arc::new(Self {
            ms: AtomicI64::new(awal_ms),
        })
    }

    fn maju(&self, delta_ms: i64) {
        self.ms.fetch_add(delta_ms, Ordering::SeqCst);
    }
}

impl SumberJam for JamUji {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.ms.load(Ordering::SeqCst))
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20_261_227)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdUrut(AtomicUsize);

impl IdUrut {
    fn baru() -> Arc<Self> {
        Arc::new(Self(AtomicUsize::new(1)))
    }
}

impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({
            let n = self.0.fetch_add(1, Ordering::SeqCst) as u64;
            let mut out = [0u8; 16];
            out[8..].copy_from_slice(&n.to_be_bytes());
            out
        })
    }
}

struct PengunduhSelaluGagal {
    panggilan: AtomicUsize,
}

impl PengunduhSelaluGagal {
    fn baru() -> Arc<Self> {
        Arc::new(Self {
            panggilan: AtomicUsize::new(0),
        })
    }

    fn jumlah(&self) -> usize {
        self.panggilan.load(Ordering::SeqCst)
    }
}

impl PengunduhSinkron for PengunduhSelaluGagal {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        self.panggilan.fetch_add(1, Ordering::SeqCst);
        Err(ErrorUnduhJaringan::Sementara("jaringan putus".to_owned()))
    }
}

struct PengamatPanic;

impl PengamatState for PengamatPanic {
    fn saat_berubah(&self, _state: ViewState) {
        std::panic::resume_unwind(Box::new("simulasi error callback kotlin"));
    }
}

struct PengamatHitung(AtomicUsize);

impl PengamatState for PengamatHitung {
    fn saat_berubah(&self, _state: ViewState) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn buka_mesin(dir: &Path, jam: Arc<JamUji>) -> Result<MesinKasir, String> {
    let db_path = dir.join("uji_42b4.db");
    let kunci = KunciDb::dari_bytes([0x19; 32]);
    MesinKasir::buka(&db_path, &kunci, jam, IdUrut::baru(), 1).map_err(|e| format!("{e:?}"))
}

fn identitas_uji() -> IdentitasPerangkatBaru {
    IdentitasPerangkatBaru {
        tenant_id: [1u8; 16],
        store_id: [2u8; 16],
        device_id: [3u8; 16],
        store_code: "T01".to_owned(),
        device_code: "K01".to_owned(),
    }
}

#[test]
fn bug0038_device_registered_membedakan_belum_terdaftar_dan_sudah_terdaftar()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempdir()?;
    let jam = JamUji::baru(1_760_000_000_000);
    let mesin = buka_mesin(tmp.path(), jam).map_err(std::io::Error::other)?;

    let awal = mesin.state_saat_ini().map_err(|e| format!("{e:?}"))?;
    assert!(!awal.sync.device_registered);
    assert!(!awal.sync.initial_sync_done);

    let sesudah = mesin
        .simpan_identitas_perangkat(&identitas_uji())
        .map_err(|e| format!("{e:?}"))?;
    assert!(sesudah.sync.device_registered);
    assert!(!sesudah.sync.initial_sync_done);
    Ok(())
}

#[test]
fn bug0048_jeda_unduh_menahan_retry_dan_gelombang_lalu_lanjutkan()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempdir()?;
    let jam = JamUji::baru(1_760_000_000_000);
    let mesin = buka_mesin(tmp.path(), Arc::clone(&jam)).map_err(std::io::Error::other)?;
    mesin
        .simpan_identitas_perangkat(&identitas_uji())
        .map_err(|e| format!("{e:?}"))?;

    let pengunduh = PengunduhSelaluGagal::baru();
    let p_ref = Arc::clone(&pengunduh);
    mesin.pasang_pengunduh_sinkron(pengunduh);

    // Picu 1 kali -> gagal jaringan -> jadwalkan backoff (~2–2.5 detik).
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));
    assert_eq!(p_ref.jumlah(), 1);

    // Jeda pekerja (seperti MainActivity.onStop()).
    mesin.jeda_unduh().map_err(|e| format!("{e:?}"))?;

    // Maju waktu melewati backoff dan kirim pemicu baru -> tetap tidak boleh jalan.
    jam.maju(10_000);
    mesin.picu_unduh().map_err(|e| format!("{e:?}"))?;
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(p_ref.jumlah(), 1);

    // Lanjutkan pekerja (seperti MainActivity.onStart()) -> langsung menjalankan yang tertunda.
    mesin.lanjutkan_unduh().map_err(|e| format!("{e:?}"))?;
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(3)));
    assert!(p_ref.jumlah() >= 2);
    Ok(())
}

#[test]
fn syarat6_panic_pengamat_tidak_menghentikan_pengamat_lain()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempdir()?;
    let jam = JamUji::baru(1_760_000_000_000);
    let mesin = buka_mesin(tmp.path(), jam).map_err(std::io::Error::other)?;

    let pengamat_sehat = Arc::new(PengamatHitung(AtomicUsize::new(0)));
    let pengamat_sehat_dyn: Arc<dyn PengamatState> =
        Arc::clone(&pengamat_sehat) as Arc<dyn PengamatState>;
    let _id1 = mesin.subscribe(Arc::new(PengamatPanic));
    let _id2 = mesin.subscribe(pengamat_sehat_dyn);

    // Perubahan state tetap selesai dan pengamat kedua tetap dipanggil walau pengamat pertama panic.
    let _ = mesin
        .simpan_identitas_perangkat(&identitas_uji())
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(pengamat_sehat.0.load(Ordering::SeqCst), 1);
    Ok(())
}
