//! Fungsi uji runtime khusus feature Cargo `uji-runtime` (Pilihan B).
//!
//! Tidak pernah dikompilasi ke build default/rilis (`#[cfg(feature = "uji-runtime")]`).
//! Memungkinkan `androidTest` memuat `libata_ffi.so` di dalam proses aplikasi Android
//! lalu menguji `SQLCipher` + `aws-lc-rs` + `Ed25519` (`verify_strict`) dalam satu proses.

use std::fs;
use std::path::{Path, PathBuf};

use ata_core::db::{KunciDb, buka_db};
use ata_core::enkripsi_offline::{
    ALG_SUITE_X25519_MLKEM768_AES256GCM, ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305, ErrorEnkripsi,
    KonteksAad, KunciPrivatServer, KunciPublikServerBertanda, dekripsi_nominal_rupiah,
    enkripsi_nominal_rupiah_terverifikasi,
};
use ata_core::kunci_server_lokal::{
    TabelKunciPublik, muat_kunci_publik_aktif_terverifikasi, muat_trust_anchor,
    simpan_trust_anchor, terapkan_server_enc_key_tx,
};
use ata_core::sinkron_turun::proto::{ChangeOperation, ServerEncKeyChange};
use ed25519_dalek::{Signature, Signer, SigningKey};

use crate::{FfiUiError, FfiUiErrorCode};

fn err_uji(pesan: impl Into<String>) -> FfiUiError {
    FfiUiError::dari(FfiUiErrorCode::DeviceNotReady, Some(pesan.into()))
}

fn bersihkan_berkas_db(path: &Path) {
    for ekstensi in ["", "-wal", "-shm"] {
        let p = PathBuf::from(format!("{}{ekstensi}", path.display()));
        let _ = fs::remove_file(p);
    }
}

/// Menjalankan uji integrasi `SQLCipher` + `aws-lc-rs` + `Ed25519` di dalam proses pemanggil.
///
/// Hanya tersedia bila `ata-ffi` dibangun dengan `--features uji-runtime`.
#[uniffi::export]
pub fn uji_runtime_kripto_dan_sqlcipher(db_path: String) -> Result<String, FfiUiError> {
    let path = PathBuf::from(&db_path);
    bersihkan_berkas_db(&path);

    let hasil = jalankan_uji_inti(&path);
    bersihkan_berkas_db(&path);
    hasil
}

fn jalankan_uji_inti(path: &Path) -> Result<String, FfiUiError> {
    let kunci = KunciDb::dari_bytes([0x5Au8; 32]);
    let tenant_id = [0x11u8; 16];
    let key_id = [0x22u8; 16];
    let now_ms = 1_767_000_000_000_i64;

    let mut db =
        buka_db(path, &kunci).map_err(|e| err_uji(format!("buka SQLCipher gagal: {e}")))?;

    let signing_key = SigningKey::from_bytes(&[0x33u8; 32]);
    let verify_key = signing_key.verifying_key();
    let verify_key_bytes = verify_key.to_bytes();

    // Verifikasi Ed25519 ketat (verify_strict).
    let pesan_uji = b"ata-uji-instrumentasi-android-ed25519";
    let sig_uji = signing_key.sign(pesan_uji);
    verify_key
        .verify_strict(pesan_uji, &sig_uji)
        .map_err(|_| err_uji("verify_strict menolak tanda tangan sah"))?;
    let mut sig_palsu = sig_uji.to_bytes();
    sig_palsu[0] ^= 0x01;
    if verify_key
        .verify_strict(pesan_uji, &Signature::from_bytes(&sig_palsu))
        .is_ok()
    {
        return Err(err_uji("verify_strict menerima tanda tangan palsu"));
    }

    let (pub_k, priv_k) = KunciPrivatServer::buat_pasangan(key_id)
        .map_err(|e| err_uji(format!("buat pasangan kunci hibrida gagal: {e:?}")))?;

    let suite_aes = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    let payload_v2 = KunciPublikServerBertanda::payload_tanda_tangan(&tenant_id, suite_aes, &pub_k);
    let sig_v2 = signing_key.sign(&payload_v2).to_bytes();

    simpan_trust_anchor(db.conn(), &tenant_id, &verify_key_bytes, now_ms)
        .map_err(|e| err_uji(format!("simpan trust anchor gagal: {e:?}")))?;

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| err_uji(format!("buka transaksi SQLCipher gagal: {e}")))?;
    terapkan_server_enc_key_tx(
        &tx,
        ChangeOperation::ChangeOpUpsert,
        &ServerEncKeyChange {
            enc_key_id: key_id.to_vec(),
            alg_suite: suite_aes,
            x25519_pub: pub_k.x25519_pub.to_vec(),
            mlkem768_pub: pub_k.mlkem768_pub.clone(),
            signature_ed25519: sig_v2.to_vec(),
        },
        &tenant_id,
        TabelKunciPublik::Aktif,
    )
    .map_err(|e| err_uji(format!("simpan kunci publik server gagal: {e:?}")))?;
    tx.commit()
        .map_err(|e| err_uji(format!("commit transaksi SQLCipher gagal: {e}")))?;

    let anchor = muat_trust_anchor(db.conn())
        .map_err(|e| err_uji(format!("baca trust anchor gagal: {e:?}")))?
        .ok_or_else(|| err_uji("trust anchor tidak ditemukan sesudah disimpan"))?;
    let aktif_bertanda = muat_kunci_publik_aktif_terverifikasi(db.conn(), &tenant_id)
        .map_err(|e| err_uji(format!("baca kunci publik aktif gagal: {e:?}")))?
        .ok_or_else(|| err_uji("kunci publik aktif tidak ditemukan sesudah disimpan"))?;

    let aad = KonteksAad {
        tenant_id,
        device_id: [0x44u8; 16],
        command_id: [0x55u8; 16],
        enc_key_id: key_id,
        line_no: 1,
        product_id: [0x66u8; 16],
    };

    let amplop_aes = enkripsi_nominal_rupiah_terverifikasi(
        &aktif_bertanda,
        &anchor.verify_key_ed25519,
        suite_aes,
        &aad,
        125_500,
    )
    .map_err(|e| err_uji(format!("enkripsi AES-256-GCM gagal: {e:?}")))?;
    if dekripsi_nominal_rupiah(&priv_k, &amplop_aes, &aad) != Ok(125_500) {
        return Err(err_uji("dekripsi AES-256-GCM tidak cocok"));
    }

    let suite_chacha = ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305;
    let payload_chacha =
        KunciPublikServerBertanda::payload_tanda_tangan(&tenant_id, suite_chacha, &pub_k);
    let bertanda_chacha = KunciPublikServerBertanda {
        tenant_id,
        alg_suite: suite_chacha,
        kunci_publik: pub_k,
        tanda_tangan_ed25519: signing_key.sign(&payload_chacha).to_bytes(),
    };
    let amplop_chacha = enkripsi_nominal_rupiah_terverifikasi(
        &bertanda_chacha,
        &anchor.verify_key_ed25519,
        suite_chacha,
        &aad,
        88_000,
    )
    .map_err(|e| err_uji(format!("enkripsi CHACHA20-POLY1305 gagal: {e:?}")))?;
    if dekripsi_nominal_rupiah(&priv_k, &amplop_chacha, &aad) != Ok(88_000) {
        return Err(err_uji("dekripsi CHACHA20-POLY1305 tidak cocok"));
    }

    let mut aad_tenant_lain = aad;
    aad_tenant_lain.tenant_id = [0x99u8; 16];
    if enkripsi_nominal_rupiah_terverifikasi(
        &aktif_bertanda,
        &anchor.verify_key_ed25519,
        suite_aes,
        &aad_tenant_lain,
        1_000,
    ) != Err(ErrorEnkripsi::KunciTidakCocok)
    {
        return Err(err_uji("enkripsi tidak menolak tenant lain"));
    }

    drop(db);

    let isi_awal = fs::read(path).map_err(|e| err_uji(format!("baca file DB gagal: {e}")))?;
    if isi_awal.len() < 16 || &isi_awal[..16] == b"SQLite format 3\0" {
        return Err(err_uji("berkas DB tampak seperti SQLite polos"));
    }

    if buka_db(path, &KunciDb::dari_bytes([0x01u8; 32])).is_ok() {
        return Err(err_uji("SQLCipher menerima kunci salah"));
    }

    let db_ulang =
        buka_db(path, &kunci).map_err(|e| err_uji(format!("buka ulang SQLCipher gagal: {e}")))?;
    let baca_ulang = muat_kunci_publik_aktif_terverifikasi(db_ulang.conn(), &tenant_id)
        .map_err(|e| err_uji(format!("baca ulang kunci aktif gagal: {e:?}")))?
        .ok_or_else(|| err_uji("kunci aktif hilang sesudah buka ulang"))?;
    if baca_ulang.kunci_publik.enc_key_id != key_id {
        return Err(err_uji("enc_key_id berbeda sesudah buka ulang"));
    }

    Ok("OK:sqlcipher+aws-lc-rs+ed25519".to_owned())
}
