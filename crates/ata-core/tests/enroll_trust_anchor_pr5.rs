//! Tes penyimpanan atomik *trust anchor* Ed25519 saat pendaftaran perangkat (`PR-5`).
//!
//! Memastikan:
//! 1. Setelah enroll dengan kunci: `server_enc_verify_key` tersimpan memakai `tenant_id`
//!    pendaftaran HP sendiri, dan pekerja unduh **tidak** memanggil endpoint `trust-anchor`.
//! 2. Tanpa kunci (`None`): enroll tetap sukses dan `device_state` tersimpan normal.
//! 3. Mendaftar ulang tidak bisa menimpa `device_state` maupun `server_enc_verify_key`.
//! 4. Bila penyimpanan `server_enc_verify_key` gagal (trigger satu-kali-tulis), seluruh
//!    transaksi di-*rollback* sehingga `device_state` tidak tersimpan setengah jadi.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ata_core::db::{KunciDb, buka_db};
use ata_core::kunci_server_lokal::muat_trust_anchor;
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    ChangeOperation, DownlinkChange, DownlinkPacket, ProductChange,
};
use ata_core::sinkron_turun::{
    ErrorUnduh, ErrorUnduhJaringan, IdentitasPerangkatBaru, PengunduhSinkron,
    bungkus_paket_online_bytes, simpan_identitas_perangkat_dengan_trust_anchor,
};
use ata_core::ui::{MesinKasir, PembuatId, PemicuUnduh, SumberJam, ViewState};
use tempfile::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const TENANT_A: [u8; 16] = [0x11; 16];
const STORE_A: [u8; 16] = [0x22; 16];
const DEVICE_A: [u8; 16] = [0x33; 16];
const EPOCH_1: [u8; 16] = [0x44; 16];
const TOKEN_1: [u8; 16] = [0x55; 16];
const VK_ASLI: [u8; 32] = [0xA1; 32];
const VK_BARU: [u8; 32] = [0xB2; 32];
const WAKTU_MS: i64 = 1_760_000_000_000;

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
        Ok(20261230)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdUrut(AtomicU64);
impl IdUrut {
    fn baru() -> Self {
        Self(AtomicU64::new(1))
    }
}
impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            let mut out = [0u8; 16];
            out[8..].copy_from_slice(&n.to_be_bytes());
            out
        })
    }
}

struct PengunduhPenghitung {
    paket: Vec<u8>,
    panggilan_trust: AtomicUsize,
    panggilan_unduh: AtomicUsize,
}

impl PengunduhSinkron for PengunduhPenghitung {
    fn ambil_trust_anchor(
        &self,
        _tenant_id: [u8; 16],
        _device_id: [u8; 16],
    ) -> Result<Option<[u8; 32]>, ErrorUnduhJaringan> {
        self.panggilan_trust.fetch_add(1, Ordering::SeqCst);
        Err(ErrorUnduhJaringan::Sementara(
            "endpoint trust-anchor seharusnya tidak dipanggil setelah enroll".to_owned(),
        ))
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
        Ok(self.paket.clone())
    }
}

fn identitas_a() -> IdentitasPerangkatBaru {
    IdentitasPerangkatBaru {
        tenant_id: TENANT_A,
        store_id: STORE_A,
        device_id: DEVICE_A,
        store_code: "TKA".to_owned(),
        device_code: "KSR01".to_owned(),
    }
}

fn tunggu_sampai(mesin: &MesinKasir, pred: impl Fn(&ViewState) -> bool) -> TestResult {
    let batas = Instant::now() + Duration::from_secs(5);
    while Instant::now() < batas {
        let s = mesin.state_saat_ini()?;
        if pred(&s) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Err("timeout menunggu kondisi pekerja unduh".into())
}

#[test]
fn enroll_dengan_kunci_menyimpan_trust_anchor_dan_tidak_memanggil_endpoint() -> TestResult {
    let dir = TempDir::new()?;
    let path = dir.path().join("ata.db");
    let kunci = KunciDb::dari_bytes([0xAB; 32]);
    let jam = Arc::new(JamTetap::baru(WAKTU_MS));
    let id_gen = Arc::new(IdUrut::baru());
    let mesin = MesinKasir::buka(&path, &kunci, jam, id_gen, 1)?;

    mesin.simpan_identitas_perangkat_dengan_trust_anchor(&identitas_a(), Some(&VK_ASLI))?;

    // Verifikasi tersimpan dengan tenant_id pendaftaran HP sendiri.
    {
        let db = buka_db(&path, &kunci)?;
        let anchor = muat_trust_anchor(db.conn())?.ok_or("trust anchor wajib tersimpan")?;
        assert_eq!(anchor.tenant_id, TENANT_A);
        assert_eq!(anchor.verify_key_ed25519, VK_ASLI);
    }

    // Mendaftar ulang dengan kunci berbeda WAJIB gagal dan tidak menimpa kunci lama.
    let err_ulang =
        mesin.simpan_identitas_perangkat_dengan_trust_anchor(&identitas_a(), Some(&VK_BARU));
    assert!(err_ulang.is_err());
    {
        let db = buka_db(&path, &kunci)?;
        let anchor = muat_trust_anchor(db.conn())?.ok_or("trust anchor harus tetap ada")?;
        assert_eq!(anchor.verify_key_ed25519, VK_ASLI);
    }

    // Pekerja unduh tidak boleh memanggil endpoint trust-anchor lagi.
    let paket = DownlinkPacket {
        tenant_id: TENANT_A.to_vec(),
        store_id: STORE_A.to_vec(),
        from_cursor: 0,
        next_cursor: 1,
        has_more: false,
        generated_at_ms: WAKTU_MS,
        changes: vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Product(ProductChange {
                product_id: vec![0x77; 16],
                sku: "SKU-E1".to_owned(),
                name: "Teh".to_owned(),
                active: true,
                ..Default::default()
            })),
        }],
        restore_epoch: EPOCH_1.to_vec(),
        last_change_token: TOKEN_1.to_vec(),
    };
    let pengunduh = Arc::new(PengunduhPenghitung {
        paket: bungkus_paket_online_bytes(&paket)?,
        panggilan_trust: AtomicUsize::new(0),
        panggilan_unduh: AtomicUsize::new(0),
    });
    mesin.pasang_pengunduh_sinkron(pengunduh.clone());
    mesin.picu_unduh_dengan_pemicu(PemicuUnduh::AplikasiDibuka)?;
    tunggu_sampai(&mesin, |s| {
        s.sync.initial_sync_done && !s.sync.downlink_in_progress
    })?;

    assert_eq!(
        pengunduh.panggilan_trust.load(Ordering::SeqCst),
        0,
        "endpoint trust-anchor tidak boleh dipanggil bila sudah tersimpan saat enroll"
    );
    assert_eq!(pengunduh.panggilan_unduh.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn enroll_tanpa_kunci_tetap_sukses() -> TestResult {
    let dir = TempDir::new()?;
    let path = dir.path().join("ata.db");
    let kunci = KunciDb::dari_bytes([0xAC; 32]);
    let mut db = buka_db(&path, &kunci)?;

    simpan_identitas_perangkat_dengan_trust_anchor(db.conn_mut(), &identitas_a(), None, WAKTU_MS)?;

    let jml_dev: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM device_state", [], |r| r.get(0))?;
    assert_eq!(jml_dev, 1);
    assert!(muat_trust_anchor(db.conn())?.is_none());
    Ok(())
}

#[test]
fn gagal_simpan_trust_anchor_me_rollback_device_state() -> TestResult {
    let dir = TempDir::new()?;
    let path = dir.path().join("ata.db");
    let kunci = KunciDb::dari_bytes([0xAD; 32]);
    let mut db = buka_db(&path, &kunci)?;

    // Isi server_enc_verify_key terlebih dahulu agar INSERT di dalam transaksi enroll gagal
    // oleh trigger trg_server_enc_verify_key_only_once.
    db.conn().execute(
        "INSERT INTO server_enc_verify_key (one, tenant_id, verify_key_ed25519, installed_at_ms) \
         VALUES (1, ?1, ?2, ?3)",
        (&TENANT_A[..], &VK_ASLI[..], WAKTU_MS),
    )?;

    let err = simpan_identitas_perangkat_dengan_trust_anchor(
        db.conn_mut(),
        &identitas_a(),
        Some(&VK_BARU),
        WAKTU_MS + 1,
    )
    .unwrap_err();
    assert!(matches!(err, ErrorUnduh::Database(_)));

    // device_state TIDAK boleh tersimpan setengah jadi.
    let jml_dev: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM device_state", [], |r| r.get(0))?;
    assert_eq!(jml_dev, 0);

    // Trust anchor awal tetap utuh.
    let anchor = muat_trust_anchor(db.conn())?.ok_or("anchor awal harus utuh")?;
    assert_eq!(anchor.verify_key_ed25519, VK_ASLI);
    Ok(())
}
