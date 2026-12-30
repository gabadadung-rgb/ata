//! Tes runtime satu proses untuk membuktikan `SQLCipher` + `aws-lc-rs` + `Ed25519`
//! dapat hidup berdampingan tanpa bentrok simbol atau crash (`4P.2`).
//!
//! Dijalankan di emulator Android `x86_64` lewat `.github/workflows/uji-runtime-android.yml`
//! (dan juga dapat dijalankan di host Linux untuk verifikasi cepat).
//! Uji **ARM64 di HP asli** tetap wajib sebelum rilis (`ROADMAP.md` 5.5).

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

fn buat_jalur_db_uji(nama: &str) -> PathBuf {
    let dir = std::env::var_os("ATA_UJI_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let _ = fs::create_dir_all(&dir);
    let path = dir.join(format!("{nama}_{}.db", std::process::id()));
    for ekstensi in ["", "-wal", "-shm"] {
        let p = PathBuf::from(format!("{}{ekstensi}", path.display()));
        let _ = fs::remove_file(p);
    }
    path
}

fn bersihkan_db_uji(path: &Path) {
    for ekstensi in ["", "-wal", "-shm"] {
        let p = PathBuf::from(format!("{}{ekstensi}", path.display()));
        let _ = fs::remove_file(p);
    }
}

#[test]
fn runtime_sqlcipher_aws_lc_rs_ed25519_satu_proses() {
    let path = buat_jalur_db_uji("ata_runtime_4p2");
    let kunci = KunciDb::dari_bytes([0x5Au8; 32]);
    let tenant_id = [0x11u8; 16];
    let key_id = [0x22u8; 16];
    let now_ms = 1_767_000_000_000_i64;

    // 1. Buka SQLCipher dan pastikan skema 0009 (trust anchor + kunci publik) aktif.
    let mut db = buka_db(&path, &kunci).expect("gagal membuka SQLCipher");

    // 2. Bangkitkan pasangan kunci Ed25519 & kunci hibrida X25519 + ML-KEM-768 (aws-lc-rs).
    let signing_key = SigningKey::from_bytes(&[0x33u8; 32]);
    let verify_key = signing_key.verifying_key();
    let verify_key_bytes = verify_key.to_bytes();

    // Verifikasi Ed25519 strict (sah diterima, pesan diubah atau tanda tangan palsu ditolak).
    let pesan_uji = b"ata-uji-runtime-android-ed25519";
    let sig_uji = signing_key.sign(pesan_uji);
    assert!(verify_key.verify_strict(pesan_uji, &sig_uji).is_ok());
    assert!(verify_key.verify_strict(b"pesan-diubah", &sig_uji).is_err());

    let mut sig_palsu = sig_uji.to_bytes();
    sig_palsu[0] ^= 0x01;
    assert!(
        verify_key
            .verify_strict(pesan_uji, &Signature::from_bytes(&sig_palsu))
            .is_err()
    );

    let (pub_k, priv_k) =
        KunciPrivatServer::buat_pasangan(key_id).expect("gagal buat pasangan kunci hibrida");

    let suite_aes = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    let payload_v2 = KunciPublikServerBertanda::payload_tanda_tangan(&tenant_id, suite_aes, &pub_k);
    let sig_v2 = signing_key.sign(&payload_v2).to_bytes();

    // 3. Simpan trust anchor & kunci publik bertanda ke SQLCipher lewat jalur produksi.
    simpan_trust_anchor(db.conn(), &tenant_id, &verify_key_bytes, now_ms)
        .expect("gagal simpan trust anchor");
    let tx = db
        .conn_mut()
        .transaction()
        .expect("gagal buka transaksi SQLCipher");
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
    .expect("gagal simpan kunci publik bertanda");
    tx.commit().expect("gagal commit transaksi SQLCipher");

    // 4. Baca kembali dari SQLCipher & lakukan enkripsi/dekripsi terverifikasi (AES-256-GCM).
    let anchor = muat_trust_anchor(db.conn())
        .expect("gagal baca trust anchor")
        .expect("trust anchor wajib ada");
    assert_eq!(anchor.verify_key_ed25519, verify_key_bytes);

    let aktif_bertanda = muat_kunci_publik_aktif_terverifikasi(db.conn(), &tenant_id)
        .expect("gagal baca kunci aktif")
        .expect("kunci aktif wajib ada");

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
    .expect("gagal enkripsi terverifikasi AES-256-GCM");
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &amplop_aes, &aad),
        Ok(125_500)
    );

    // 5. Uji juga suite CHACHA20-POLY1305 dalam proses yang sama.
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
    .expect("gagal enkripsi terverifikasi CHACHA20-POLY1305");
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &amplop_chacha, &aad),
        Ok(88_000)
    );

    // 6. Uji negatif: tenant tidak cocok wajib ditolak.
    let mut aad_tenant_lain = aad;
    aad_tenant_lain.tenant_id = [0x99u8; 16];
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &aktif_bertanda,
            &anchor.verify_key_ed25519,
            suite_aes,
            &aad_tenant_lain,
            1_000,
        ),
        Err(ErrorEnkripsi::KunciTidakCocok)
    );

    // 7. Pastikan file database di disk benar-benar terenkripsi (bukan SQLite polos).
    drop(db);
    let isi_awal = fs::read(&path).expect("gagal membaca berkas DB uji");
    assert!(isi_awal.len() >= 16);
    assert_ne!(
        &isi_awal[..16],
        b"SQLite format 3\0",
        "berkas DB tidak boleh berupa SQLite polos"
    );

    // 8. Buka ulang dengan kunci salah harus gagal; kunci benar harus berhasil membaca kembali.
    assert!(buka_db(&path, &KunciDb::dari_bytes([0x01u8; 32])).is_err());
    let db_ulang = buka_db(&path, &kunci).expect("gagal membuka ulang SQLCipher");
    let baca_ulang = muat_kunci_publik_aktif_terverifikasi(db_ulang.conn(), &tenant_id)
        .expect("gagal baca ulang kunci aktif")
        .expect("kunci aktif hilang sesudah dibuka ulang");
    assert_eq!(baca_ulang.kunci_publik.enc_key_id, key_id);
    drop(db_ulang);

    bersihkan_db_uji(&path);
}
