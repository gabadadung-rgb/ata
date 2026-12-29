//! Tes unit dan CLI (tanpa PostgreSQL) untuk `ata-kunci` (`PR-3b`).
//!
//! Mencakup syarat wajib:
//! - Berkas yang sudah ada tidak pernah tertimpa (`O_CREAT | O_EXCL`).
//! - Izin berkas selalu `0600` di Unix.
//! - Tidak ada byte *seed* atau kunci privat yang muncul di layar (stdout/stderr) atau `Debug`.
//! - Rotasi berkas atomik menyimpan backup `.bak.*` dan menolak bila ada kunci lama hilang.
//! - Kunci file eksklusif (`flock(LOCK_EX)`) menyerialkan dua penulis paralel sehingga tidak
//!   ada kunci yang saling menimpa.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use ata_core::enkripsi_offline::KunciPrivatServer;
use ata_server::downlink::ke_hex;
use ata_server::kunci_file::{
    ambil_kunci_file_eksklusif, ganti_kunci_privat_atomik_0600, muat_kunci_privat_dari_file,
    muat_seed_ed25519_dari_file, simpan_kunci_privat_baru_0600,
};
use ata_server::operator_kunci::{
    buat_kunci_pertama_ke_file, buat_seed_ke_file, cek_kunci_lokal_dan_db,
};
use tempfile::tempdir;
use uuid::Uuid;

fn bin_ata_kunci() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ata-kunci"))
}

#[test]
fn buat_seed_dan_kunci_tidak_menimpa_file_dan_berizin_0600() {
    let dir = tempdir().unwrap();
    let seed_path = dir.path().join("ed25519.seed");
    let keys_path = dir.path().join("enc_keys.bin");

    let hasil_seed = buat_seed_ke_file(&seed_path).unwrap();
    assert_eq!(hasil_seed.verify_key_ed25519_hex.len(), 64);

    // Mencoba membuat ulang di path yang sama WAJIB gagal (tidak menimpa).
    let isi_seed_awal = fs::read(&seed_path).unwrap();
    let err_seed = buat_seed_ke_file(&seed_path).unwrap_err();
    assert!(err_seed.contains("sudah ada"), "pesan error: {err_seed}");
    assert_eq!(fs::read(&seed_path).unwrap(), isi_seed_awal);

    let hasil_kunci = buat_kunci_pertama_ke_file(&keys_path).unwrap();
    assert_eq!(hasil_kunci.x25519_pub_hex.len(), 64);
    assert!(hasil_kunci.mlkem768_pub_len > 0);

    // Mencoba membuat ulang berkas kunci di path yang sama WAJIB gagal (tidak menimpa).
    let isi_kunci_awal = fs::read(&keys_path).unwrap();
    let err_kunci = buat_kunci_pertama_ke_file(&keys_path).unwrap_err();
    assert!(err_kunci.contains("sudah ada"), "pesan error: {err_kunci}");
    assert_eq!(fs::read(&keys_path).unwrap(), isi_kunci_awal);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode_seed = fs::metadata(&seed_path).unwrap().permissions().mode() & 0o777;
        let mode_kunci = fs::metadata(&keys_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode_seed, 0o600);
        assert_eq!(mode_kunci, 0o600);
    }
}

#[test]
fn cli_tidak_membocorkan_seed_atau_kunci_privat_ke_layar() {
    let dir = tempdir().unwrap();
    let seed_path = dir.path().join("ed25519.seed");
    let keys_path = dir.path().join("enc_keys.bin");

    let out_seed = Command::new(bin_ata_kunci())
        .args(["buat-seed", "--out"])
        .arg(&seed_path)
        .output()
        .unwrap();
    assert!(
        out_seed.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_seed.stderr)
    );

    let out_kunci = Command::new(bin_ata_kunci())
        .args(["buat-kunci", "--out"])
        .arg(&keys_path)
        .output()
        .unwrap();
    assert!(
        out_kunci.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_kunci.stderr)
    );

    let out_cek = Command::new(bin_ata_kunci())
        .args(["cek", "--keys-file"])
        .arg(&keys_path)
        .arg("--seed-file")
        .arg(&seed_path)
        .output()
        .unwrap();
    assert!(
        out_cek.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_cek.stderr)
    );

    let seed_bytes = muat_seed_ed25519_dari_file(&seed_path).unwrap();
    let seed_hex = ke_hex(&*seed_bytes);
    let daftar_kunci = muat_kunci_privat_dari_file(&keys_path).unwrap();
    let x25519_priv_hex = ke_hex(daftar_kunci[0].ekspor_rahasia().x25519_priv());

    let semua_output = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        String::from_utf8_lossy(&out_seed.stdout),
        String::from_utf8_lossy(&out_seed.stderr),
        String::from_utf8_lossy(&out_kunci.stdout),
        String::from_utf8_lossy(&out_kunci.stderr),
        String::from_utf8_lossy(&out_cek.stdout),
        String::from_utf8_lossy(&out_cek.stderr),
    );
    let semua_output_lower = semua_output.to_ascii_lowercase();
    assert!(
        !semua_output_lower.contains(&seed_hex),
        "seed Ed25519 bocor ke output CLI!"
    );
    assert!(
        !semua_output_lower.contains(&x25519_priv_hex),
        "x25519_priv bocor ke output CLI!"
    );
}

#[test]
fn cli_buat_seed_dan_kunci_gagal_tanpa_menimpa_file_lama() {
    let dir = tempdir().unwrap();
    let seed_path = dir.path().join("sudah_ada.seed");
    fs::write(&seed_path, b"isi-lama-dummy").unwrap();

    let out = Command::new(bin_ata_kunci())
        .args(["buat-seed", "--out"])
        .arg(&seed_path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(fs::read(&seed_path).unwrap(), b"isi-lama-dummy");
}

#[test]
fn ganti_kunci_atomik_membuat_backup_dan_menolak_kunci_lama_hilang() {
    let dir = tempdir().unwrap();
    let keys_path = dir.path().join("enc_keys.bin");

    let id1 = Uuid::now_v7();
    let (_, k1) = KunciPrivatServer::buat_pasangan(*id1.as_bytes()).unwrap();
    simpan_kunci_privat_baru_0600(&keys_path, &[k1]).unwrap();

    let id2 = Uuid::now_v7();
    let (_, k2) = KunciPrivatServer::buat_pasangan(*id2.as_bytes()).unwrap();

    let daftar_lama = muat_kunci_privat_dari_file(&keys_path).unwrap();
    // Jika kunci lama (id1) tidak disertakan, WAJIB ditolak.
    let err_hilang = ganti_kunci_privat_atomik_0600(&keys_path, &daftar_lama, &[k2]).unwrap_err();
    assert!(err_hilang.contains("hilang"), "pesan error: {err_hilang}");
    assert_eq!(muat_kunci_privat_dari_file(&keys_path).unwrap().len(), 1);

    // Rotasi sah: id1 + id2.
    let (_, k1_lagi) = {
        let r = daftar_lama[0].ekspor_rahasia();
        ((), KunciPrivatServer::muat_dari_rahasia(&r).unwrap())
    };
    let (_, k2_baru) = KunciPrivatServer::buat_pasangan(*id2.as_bytes()).unwrap();
    let bak_path =
        ganti_kunci_privat_atomik_0600(&keys_path, &daftar_lama, &[k1_lagi, k2_baru]).unwrap();

    assert!(bak_path.exists());
    assert_eq!(muat_kunci_privat_dari_file(&bak_path).unwrap().len(), 1);
    assert_eq!(muat_kunci_privat_dari_file(&keys_path).unwrap().len(), 2);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&bak_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&keys_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn kunci_file_eksklusif_menyerialkan_dua_thread() {
    let dir = tempdir().unwrap();
    let keys_path = dir.path().join("enc_keys.bin");
    let barrier = Arc::new(Barrier::new(2));

    let path_a = keys_path.clone();
    let b_a = Arc::clone(&barrier);
    let t1 = thread::spawn(move || {
        let _lock = ambil_kunci_file_eksklusif(&path_a).unwrap();
        let mulai = Instant::now();
        b_a.wait();
        thread::sleep(Duration::from_millis(120));
        mulai.elapsed()
    });

    let path_b = keys_path;
    let b_b = Arc::clone(&barrier);
    let t2 = thread::spawn(move || {
        b_b.wait();
        let mulai = Instant::now();
        let _lock = ambil_kunci_file_eksklusif(&path_b).unwrap();
        mulai.elapsed()
    });

    let dur_t1 = t1.join().unwrap();
    let dur_t2 = t2.join().unwrap();
    assert!(dur_t1 >= Duration::from_millis(100));
    assert!(
        dur_t2 >= Duration::from_millis(90),
        "thread kedua harus menunggu lock dilepas (tunggu aktual: {dur_t2:?})"
    );
}

#[tokio::test]
async fn cek_lokal_memverifikasi_file_dan_seed() {
    let dir = tempdir().unwrap();
    let seed_path = dir.path().join("ed25519.seed");
    let keys_path = dir.path().join("enc_keys.bin");

    let hasil_seed = buat_seed_ke_file(&seed_path).unwrap();
    let hasil_kunci = buat_kunci_pertama_ke_file(&keys_path).unwrap();

    let hasil_cek = cek_kunci_lokal_dan_db(&keys_path, &seed_path, None, None)
        .await
        .unwrap();
    assert_eq!(hasil_cek.jumlah_kunci_di_berkas, 1);
    assert_eq!(hasil_cek.enc_key_ids_berkas, vec![hasil_kunci.enc_key_id]);
    assert_eq!(
        hasil_cek.verify_key_ed25519_hex,
        hasil_seed.verify_key_ed25519_hex
    );
    assert_eq!(hasil_cek.jumlah_baris_db_diverifikasi, None);
}
