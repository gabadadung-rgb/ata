//! Tes prasyarat PR-1 (`4.2b.5a`, `ADR-0029`) di sisi `ata-ffi`.

use std::sync::Arc;

use ata_core::pendaftaran::{hash_kode_daftar, pesan_bukti_kunci};
use ata_ffi::{
    FfiIdentitasPerangkatBaru, FfiMesinKasir, FfiPembuatId, FfiSumberJam, FfiUiError,
    FfiUiErrorCode, buat_bukti_daftar_ed25519,
};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use tempfile::tempdir;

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

#[test]
fn buat_bukti_daftar_ed25519_valid_dan_tolak_masukan_salah() {
    let seed = vec![0x42_u8; 32];
    let tenant_id = [0x11_u8; 16];
    let kode_raw = [0xAB_u8; 16];
    let kode_hex = kode_raw
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();

    let bukti = buat_bukti_daftar_ed25519(seed.clone(), tenant_id.to_vec(), kode_hex.clone())
        .expect("buat bukti daftar valid");
    assert_eq!(bukti.public_key.len(), 32);
    assert_eq!(bukti.proof_signature.len(), 64);

    let pk_arr: [u8; 32] = bukti.public_key.as_slice().try_into().expect("32 byte");
    let sig_arr: [u8; 64] = bukti
        .proof_signature
        .as_slice()
        .try_into()
        .expect("64 byte");
    let verifying = VerifyingKey::from_bytes(&pk_arr).expect("public key valid");
    let sig = Signature::from_bytes(&sig_arr);
    let code_hash = hash_kode_daftar(&kode_raw);
    let pesan = pesan_bukti_kunci(&tenant_id, &code_hash, &pk_arr);
    assert!(verifying.verify(&pesan, &sig).is_ok());

    let err_seed = buat_bukti_daftar_ed25519(vec![1_u8; 16], tenant_id.to_vec(), kode_hex.clone())
        .expect_err("seed != 32 byte wajib ditolak");
    assert!(matches!(
        err_seed,
        FfiUiError::Kode {
            code: FfiUiErrorCode::InvalidInput,
            ..
        }
    ));

    let err_tenant = buat_bukti_daftar_ed25519(seed.clone(), vec![1_u8; 15], kode_hex)
        .expect_err("tenant_id != 16 byte wajib ditolak");
    assert!(matches!(
        err_tenant,
        FfiUiError::Kode {
            code: FfiUiErrorCode::InvalidInput,
            ..
        }
    ));

    let err_kode = buat_bukti_daftar_ed25519(seed, tenant_id.to_vec(), "bukan-hex".to_owned())
        .expect_err("enrollment_code rusak wajib ditolak");
    assert!(matches!(
        err_kode,
        FfiUiError::Kode {
            code: FfiUiErrorCode::InvalidInput,
            ..
        }
    ));
}

#[test]
fn ffi_already_registered_dan_field_progres_sync_view() {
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

    let awal = mesin.state_saat_ini().expect("state awal valid");
    assert_eq!(awal.sync.downlink_pages_done, 0);
    assert_eq!(awal.sync.downlink_changes_done, 0);

    let identitas = FfiIdentitasPerangkatBaru {
        tenant_id: vec![0x11_u8; 16],
        store_id: vec![0x22_u8; 16],
        device_id: vec![0x33_u8; 16],
        store_code: "T01".to_owned(),
        device_code: "KSR-01".to_owned(),
    };
    assert!(mesin.simpan_identitas_perangkat(identitas.clone()).is_ok());

    let err = mesin
        .simpan_identitas_perangkat(identitas)
        .expect_err("simpan kedua kali wajib AlreadyRegistered");
    assert!(matches!(
        err,
        FfiUiError::Kode {
            code: FfiUiErrorCode::AlreadyRegistered,
            ..
        }
    ));
}
