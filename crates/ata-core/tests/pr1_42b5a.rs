//! Tes prasyarat PR-1 (`4.2b.5a`, `ADR-0029`) — ditulis terlebih dahulu sebelum kode produksi.
//!
//! Mencakup:
//! 1. `BUG-0039`: `ata_core::pendaftaran::{hash_kode_daftar, pesan_bukti_kunci}` memakai
//!    `tenant_id: &[u8; 16]` tanpa crate `uuid` baru di `ata-core`.
//! 2. `BUG-0042`: validasi `store_code`/`device_code` -> `InvalidInput`,
//!    `device_state` sudah ada -> `AlreadyRegistered`, tanpa membocorkan SQL/path mentah.
//! 3. Progres unduhan `SyncView`: `downlink_pages_done` dan `downlink_changes_done`
//!    terakumulasi sejak `MesinKasir` dibuka (tidak reset per gelombang 50 halaman),
//!    tidak naik saat `TidakAdaPerubahan`/error jaringan, dan diteruskan ke `subscribe`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ata_core::pendaftaran::{
    DOMAIN_BUKTI_KUNCI, DOMAIN_KODE_DAFTAR, PANJANG_HASH_KODE, PANJANG_KODE_BYTE,
    PANJANG_KUNCI_PUBLIK_ED25519, hash_kode_daftar, pesan_bukti_kunci,
};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    ChangeOperation, DownlinkChange, DownlinkPacket, ProductChange,
};
use ata_core::sinkron_turun::{
    ErrorUnduhJaringan, IdentitasPerangkatBaru, PengunduhSinkron, bungkus_paket_online,
};
use ata_core::ui::{MesinKasir, PembuatId, PengamatState, SumberJam, UiErrorCode, ViewState};
use prost::Message;
use tempfile::tempdir;

const KUNCI_UJI: [u8; 32] = [0x42; 32];
const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];

struct JamUji;

impl SumberJam for JamUji {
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

struct IdUji {
    n: AtomicUsize,
}

impl IdUji {
    fn baru() -> Self {
        Self {
            n: AtomicUsize::new(1),
        }
    }
}

impl PembuatId for IdUji {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({
            let v = self.n.fetch_add(1, Ordering::SeqCst) as u64;
            let mut id = [0u8; 16];
            id[8..].copy_from_slice(&v.to_be_bytes());
            id
        })
    }
}

struct PengamatRekam {
    rekaman: Mutex<Vec<(u64, u64)>>,
}

impl PengamatRekam {
    fn baru() -> Self {
        Self {
            rekaman: Mutex::new(Vec::new()),
        }
    }
}

impl PengamatState for PengamatRekam {
    fn saat_berubah(&self, state: ViewState) {
        if let Ok(mut g) = self.rekaman.lock() {
            g.push((
                state.sync.downlink_pages_done,
                state.sync.downlink_changes_done,
            ));
        }
    }
}

fn buat_amplop(
    from_cursor: i64,
    next_cursor: i64,
    has_more: bool,
    changes: Vec<DownlinkChange>,
) -> Result<Vec<u8>, String> {
    let last_change_token = if next_cursor > 0 || !changes.is_empty() {
        vec![0xA1; 16]
    } else {
        Vec::new()
    };
    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor,
        next_cursor,
        has_more,
        changes,
        generated_at_ms: 1_700_000_000_000,
        restore_epoch: vec![0x11; 16],
        last_change_token,
    };
    bungkus_paket_online(&paket)
        .map(|a| a.encode_to_vec())
        .map_err(|e| e.to_string())
}

fn perubahan_produk(seq: i64) -> DownlinkChange {
    let mut product_id = [0u8; 16];
    product_id[8..].copy_from_slice(&(seq as u64).to_be_bytes());
    DownlinkChange {
        change_seq: seq,
        operation: ChangeOperation::ChangeOpUpsert as i32,
        entity: Some(Entity::Product(ProductChange {
            product_id: product_id.to_vec(),
            sku: format!("SKU-{seq}"),
            name: format!("Produk {seq}"),
            active: true,
            ..Default::default()
        })),
    }
}

struct PengunduhAntrean {
    halaman: Mutex<Vec<Result<Vec<u8>, ErrorUnduhJaringan>>>,
    idx: AtomicUsize,
}

impl PengunduhAntrean {
    fn baru(halaman: Vec<Result<Vec<u8>, ErrorUnduhJaringan>>) -> Self {
        Self {
            halaman: Mutex::new(halaman),
            idx: AtomicUsize::new(0),
        }
    }
}

impl PengunduhSinkron for PengunduhAntrean {
    fn unduh_halaman(
        &self,
        _tenant_id: [u8; 16],
        _store_id: [u8; 16],
        _cursor: i64,
        _limit: u32,
        _epoch: Option<[u8; 16]>,
        _cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan> {
        let i = self.idx.fetch_add(1, Ordering::SeqCst);
        let guard = self
            .halaman
            .lock()
            .map_err(|_| ErrorUnduhJaringan::Sementara("lock".to_owned()))?;
        guard
            .get(i)
            .cloned()
            .unwrap_or_else(|| Err(ErrorUnduhJaringan::Sementara("antrean habis".to_owned())))
    }
}

fn buka_mesin_kosong() -> Result<(tempfile::TempDir, MesinKasir), String> {
    let dir = tempdir().map_err(|e| format!("tempdir gagal: {e}"))?;
    let path = dir.path().join("ata_toko.db");
    let mesin = MesinKasir::buka(
        &path,
        &ata_core::db::KunciDb::dari_bytes(KUNCI_UJI),
        Arc::new(JamUji),
        Arc::new(IdUji::baru()),
        1,
    )
    .map_err(|e| format!("buka MesinKasir gagal: {e:?}"))?;
    Ok((dir, mesin))
}

fn identitas_valid() -> IdentitasPerangkatBaru {
    IdentitasPerangkatBaru {
        tenant_id: TENANT_ID,
        store_id: STORE_ID,
        device_id: DEVICE_ID,
        store_code: "T01".to_owned(),
        device_code: "KSR-01".to_owned(),
    }
}

#[test]
fn bug0039_hash_kode_daftar_dan_pesan_bukti_kunci_vektor_tetap() {
    assert_eq!(DOMAIN_KODE_DAFTAR, "ata.enroll.code.v1");
    assert_eq!(DOMAIN_BUKTI_KUNCI, b"ata.enroll.pop.v1");
    assert_eq!(PANJANG_KODE_BYTE, 16);
    assert_eq!(PANJANG_HASH_KODE, 32);
    assert_eq!(PANJANG_KUNCI_PUBLIK_ED25519, 32);

    let kode_raw = [0xA5_u8; 16];
    let hash_a = hash_kode_daftar(&kode_raw);
    let hash_b = blake3::derive_key("ata.enroll.code.v1", &kode_raw);
    assert_eq!(hash_a, hash_b);

    let mut kode_ubah = kode_raw;
    kode_ubah[0] ^= 0x01;
    assert_ne!(hash_kode_daftar(&kode_ubah), hash_a);

    let tenant = [0x22_u8; 16];
    let pub_key = [0x33_u8; 32];
    let pesan = pesan_bukti_kunci(&tenant, &hash_a, &pub_key);
    assert_eq!(pesan.len(), 17 + 16 + 32 + 32);
    assert_eq!(&pesan[..17], b"ata.enroll.pop.v1");
    assert_eq!(&pesan[17..33], &tenant);
    assert_eq!(&pesan[33..65], &hash_a);
    assert_eq!(&pesan[65..97], &pub_key);
}

#[test]
fn bug0042_pemetaan_error_identitas_perangkat_bersih() {
    let (_dir, mesin) = buka_mesin_kosong().expect("buka mesin berhasil");

    let mut store_kosong = identitas_valid();
    store_kosong.store_code = "   ".to_owned();
    let err = mesin
        .simpan_identitas_perangkat(&store_kosong)
        .expect_err("store_code kosong wajib ditolak");
    assert_eq!(err.code, UiErrorCode::InvalidInput);

    let mut device_ilegal = identitas_valid();
    device_ilegal.device_code = "KSR/01!".to_owned();
    let err = mesin
        .simpan_identitas_perangkat(&device_ilegal)
        .expect_err("device_code ilegal wajib ditolak");
    assert_eq!(err.code, UiErrorCode::InvalidInput);

    let mut device_panjang = identitas_valid();
    device_panjang.device_code = "KSR-123456789012345".to_owned();
    let err = mesin
        .simpan_identitas_perangkat(&device_panjang)
        .expect_err("device_code > 16 wajib ditolak");
    assert_eq!(err.code, UiErrorCode::InvalidInput);

    assert!(mesin.simpan_identitas_perangkat(&identitas_valid()).is_ok());

    let err_duplikat = mesin
        .simpan_identitas_perangkat(&identitas_valid())
        .expect_err("identitas kedua wajib ditolak");
    assert_eq!(err_duplikat.code, UiErrorCode::AlreadyRegistered);
    let detail = err_duplikat.detail.unwrap_or_default().to_lowercase();
    assert!(!detail.contains("select "));
    assert!(!detail.contains("insert "));
    assert!(!detail.contains("ata_toko.db"));
}

#[test]
fn progres_unduhan_akumulatif_dan_tidak_naik_saat_kosong_atau_gagal() {
    let (_dir, mesin) = buka_mesin_kosong().expect("buka mesin berhasil");
    mesin
        .simpan_identitas_perangkat(&identitas_valid())
        .expect("simpan identitas berhasil");

    let awal = mesin.state_saat_ini().expect("state awal tersedia");
    assert_eq!(awal.sync.downlink_pages_done, 0);
    assert_eq!(awal.sync.downlink_changes_done, 0);

    let pengamat = Arc::new(PengamatRekam::baru());
    let _sub_id = mesin.subscribe(pengamat.clone());

    let hal1 = buat_amplop(0, 2, true, vec![perubahan_produk(1), perubahan_produk(2)])
        .expect("amplop hal1 valid");
    let hal2 = buat_amplop(2, 3, false, vec![perubahan_produk(3)]).expect("amplop hal2 valid");
    let hal_kosong = buat_amplop(3, 3, false, vec![]).expect("amplop kosong valid");

    mesin.pasang_pengunduh_sinkron(Arc::new(PengunduhAntrean::baru(vec![
        Ok(hal1),
        Ok(hal2),
        Ok(hal_kosong),
        Err(ErrorUnduhJaringan::Sementara("putus".to_owned())),
    ])));

    mesin.picu_unduh().expect("picu unduh berhasil");
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(5)));

    let setelah_2 = mesin.state_saat_ini().expect("state sesudah 2 halaman");
    assert!(setelah_2.sync.initial_sync_done);
    assert_eq!(setelah_2.sync.downlink_pages_done, 2);
    assert_eq!(setelah_2.sync.downlink_changes_done, 3);

    // Halaman kosong (TidakAdaPerubahan) tidak menambah hitungan.
    mesin.picu_unduh().expect("picu unduh berhasil");
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(5)));
    let setelah_kosong = mesin.state_saat_ini().expect("state sesudah kosong");
    assert_eq!(setelah_kosong.sync.downlink_pages_done, 2);
    assert_eq!(setelah_kosong.sync.downlink_changes_done, 3);

    // Gagal jaringan tidak menambah hitungan.
    mesin.picu_unduh().expect("picu unduh berhasil");
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(5)));
    let setelah_gagal = mesin.state_saat_ini().expect("state sesudah gagal");
    assert_eq!(setelah_gagal.sync.downlink_pages_done, 2);
    assert_eq!(setelah_gagal.sync.downlink_changes_done, 3);

    let rekaman = pengamat.rekaman.lock().expect("lock rekaman");
    assert!(rekaman.contains(&(1, 2)));
    assert!(rekaman.contains(&(2, 3)));
}

#[test]
fn progres_unduhan_tidak_reset_melewati_gelombang_50_halaman() {
    let (_dir, mesin) = buka_mesin_kosong().expect("buka mesin berhasil");
    mesin
        .simpan_identitas_perangkat(&identitas_valid())
        .expect("simpan identitas berhasil");

    let total_halaman: i64 = 52;
    let mut daftar = Vec::with_capacity(total_halaman as usize);
    for seq in 1..=total_halaman {
        let has_more = seq < total_halaman;
        let bytes =
            buat_amplop(seq - 1, seq, has_more, vec![perubahan_produk(seq)]).expect("amplop valid");
        daftar.push(Ok(bytes));
    }

    mesin.pasang_pengunduh_sinkron(Arc::new(PengunduhAntrean::baru(daftar)));

    mesin.picu_unduh().expect("picu unduh berhasil");
    assert!(mesin.tunggu_unduh_selesai(Duration::from_secs(15)));

    let akhir = mesin.state_saat_ini().expect("state akhir tersedia");
    assert!(akhir.sync.initial_sync_done);
    assert_eq!(akhir.sync.downlink_pages_done, 52);
    assert_eq!(akhir.sync.downlink_changes_done, 52);
}
