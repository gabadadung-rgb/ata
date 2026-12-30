//! Tes FFI PR-2 (`4.2b.5b`): memastikan `FfiSyncView.downlink_pages_done` dan
//! `FfiSyncView.downlink_changes_done` bernilai > 0 diteruskan dengan benar dari `ata-core`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ata_core::sinkron_turun::bungkus_paket_online_bytes;
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    ChangeOperation, DownlinkChange, DownlinkPacket, ProductChange,
};
use ata_ffi::{
    FfiErrorUnduhJaringan, FfiIdentitasPerangkatBaru, FfiMesinKasir, FfiPembuatId,
    FfiPengunduhSinkron, FfiSumberJam,
};
use tempfile::tempdir;

const TENANT_ID: [u8; 16] = [0x11; 16];
const STORE_ID: [u8; 16] = [0x22; 16];
const DEVICE_ID: [u8; 16] = [0x33; 16];

struct JamFfi;

impl FfiSumberJam for JamFfi {
    fn sekarang_ms(&self) -> i64 {
        1_700_000_000_000
    }

    fn tanggal_bisnis(&self) -> u32 {
        20_261_227
    }
}

struct IdFfi;

impl FfiPembuatId for IdFfi {
    fn id_baru(&self) -> Vec<u8> {
        vec![0x01; 16]
    }
}

struct PengunduhFfiAntrean {
    halaman: Mutex<Vec<Vec<u8>>>,
    idx: AtomicUsize,
}

impl FfiPengunduhSinkron for PengunduhFfiAntrean {
    fn unduh_halaman(
        &self,
        _tenant_id: Vec<u8>,
        _store_id: Vec<u8>,
        _cursor: i64,
        _limit: u32,
        _epoch: Option<Vec<u8>>,
        _cursor_token: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, FfiErrorUnduhJaringan> {
        let i = self.idx.fetch_add(1, Ordering::SeqCst);
        let guard = self
            .halaman
            .lock()
            .map_err(|_| FfiErrorUnduhJaringan::Sementara {
                pesan: "lock".to_owned(),
            })?;
        guard
            .get(i)
            .cloned()
            .ok_or_else(|| FfiErrorUnduhJaringan::Sementara {
                pesan: "antrean habis".to_owned(),
            })
    }

    fn ambil_trust_anchor(
        &self,
        _tenant_id: Vec<u8>,
        _device_id: Vec<u8>,
    ) -> Result<Option<Vec<u8>>, FfiErrorUnduhJaringan> {
        Ok(None)
    }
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

fn buat_amplop(
    from_cursor: i64,
    next_cursor: i64,
    has_more: bool,
    changes: Vec<DownlinkChange>,
) -> Result<Vec<u8>, String> {
    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        from_cursor,
        next_cursor,
        has_more,
        changes,
        generated_at_ms: 1_700_000_000_000,
        restore_epoch: vec![0x11; 16],
        last_change_token: vec![0xA1; 16],
    };
    bungkus_paket_online_bytes(&paket).map_err(|e| e.to_string())
}

#[test]
fn ffi_meneruskan_progres_unduhan_lebih_dari_nol() {
    let dir = tempdir().expect("tempdir berhasil");
    let db_path = dir.path().join("ata_toko.db");
    let mesin = FfiMesinKasir::buka(
        db_path.to_string_lossy().into_owned(),
        vec![0x55_u8; 32],
        Arc::new(JamFfi),
        Arc::new(IdFfi),
        1,
    )
    .expect("buka FfiMesinKasir berhasil");

    let identitas = FfiIdentitasPerangkatBaru {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        device_id: DEVICE_ID.to_vec(),
        store_code: "T01".to_owned(),
        device_code: "KSR-01".to_owned(),
    };
    mesin
        .simpan_identitas_perangkat(identitas)
        .expect("simpan identitas berhasil");

    let hal1 = buat_amplop(0, 2, true, vec![perubahan_produk(1), perubahan_produk(2)])
        .expect("amplop hal1 valid");
    let hal2 = buat_amplop(2, 3, false, vec![perubahan_produk(3)]).expect("amplop hal2 valid");

    mesin.pasang_pengunduh_sinkron(Arc::new(PengunduhFfiAntrean {
        halaman: Mutex::new(vec![hal1, hal2]),
        idx: AtomicUsize::new(0),
    }));

    mesin.picu_unduh().expect("picu unduh berhasil");
    assert!(mesin.tunggu_unduh_selesai(5_000));

    let akhir = mesin.state_saat_ini().expect("state akhir valid");
    assert!(akhir.sync.initial_sync_done);
    assert_eq!(akhir.sync.downlink_pages_done, 2);
    assert_eq!(akhir.sync.downlink_changes_done, 3);
}
