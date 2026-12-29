//! Tes reproduksi `BUG-0058`: banyak thread membuka database SQLCipher bersamaan
//! pada **proses baru** (ketika SQLCipher belum pernah diinisialisasi di proses itu).

use std::process::Command;
use std::sync::{Arc, Barrier};
use std::thread;

use ata_core::db::{KunciDb, buka_db, buka_db_memori};

const ENV_ANAK: &str = "ATA_BUG_0058_CHILD";
const ENV_ANAK_FILE: &str = "ATA_BUG_0058_CHILD_FILE";
const JUMLAH_PROSES: usize = 30;
const JUMLAH_THREAD: usize = 16;

fn jalankan_pekerja_anak() {
    let barrier = Arc::new(Barrier::new(JUMLAH_THREAD));
    let mut handles = Vec::with_capacity(JUMLAH_THREAD);

    for i in 0..JUMLAH_THREAD {
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let kunci = KunciDb::dari_bytes([u8::try_from(i + 1).unwrap_or(1); 32]);
            b.wait();
            buka_db_memori(&kunci)
                .map(|_| ())
                .map_err(|e| format!("thread {i}: {e}"))
        }));
    }

    let mut gagal = Vec::new();
    for h in handles {
        match h.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => gagal.push(e),
            Err(_) => gagal.push("thread panic".to_owned()),
        }
    }

    assert!(
        gagal.is_empty(),
        "ditemukan {} kegagalan buka_db_memori paralel: {}",
        gagal.len(),
        gagal.join(" | ")
    );
}

fn jalankan_pekerja_anak_file() {
    let dir = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => {
            assert_eq!(e.to_string(), "", "gagal membuat tempdir: {e}");
            return;
        }
    };
    let barrier = Arc::new(Barrier::new(JUMLAH_THREAD));
    let mut handles = Vec::with_capacity(JUMLAH_THREAD);

    for i in 0..JUMLAH_THREAD {
        let b = Arc::clone(&barrier);
        let jalur = dir.path().join(format!("db_{i}.sqlite"));
        handles.push(thread::spawn(move || {
            let kunci = KunciDb::dari_bytes([u8::try_from(i + 1).unwrap_or(1); 32]);
            b.wait();
            buka_db(&jalur, &kunci)
                .map(|_| ())
                .map_err(|e| format!("thread {i}: {e}"))
        }));
    }

    let mut gagal = Vec::new();
    for h in handles {
        match h.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => gagal.push(e),
            Err(_) => gagal.push("thread panic".to_owned()),
        }
    }

    assert!(
        gagal.is_empty(),
        "ditemukan {} kegagalan buka_db file paralel: {}",
        gagal.len(),
        gagal.join(" | ")
    );
}

#[test]
fn bug_0058_banyak_thread_buka_sqlcipher_di_proses_baru() {
    if std::env::var_os(ENV_ANAK).is_some() {
        jalankan_pekerja_anak();
        return;
    }

    let exe = std::env::current_exe().unwrap();
    let mut gagal_proses = 0usize;
    let mut contoh_error = String::new();

    for iterasi in 1..=JUMLAH_PROSES {
        let out = Command::new(&exe)
            .arg("--exact")
            .arg("bug_0058_banyak_thread_buka_sqlcipher_di_proses_baru")
            .arg("--nocapture")
            .env(ENV_ANAK, "1")
            .output()
            .unwrap();

        if !out.status.success() {
            gagal_proses += 1;
            if contoh_error.is_empty() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let stdout = String::from_utf8_lossy(&out.stdout);
                contoh_error = format!("iterasi {iterasi}:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}");
            }
        }
    }

    assert_eq!(
        gagal_proses, 0,
        "BUG-0058 terulang pada {gagal_proses}/{JUMLAH_PROSES} proses baru:\n{contoh_error}"
    );
}

#[test]
fn bug_0058_banyak_thread_buka_db_file_di_proses_baru() {
    if std::env::var_os(ENV_ANAK_FILE).is_some() {
        jalankan_pekerja_anak_file();
        return;
    }

    let exe = std::env::current_exe().unwrap();
    let mut gagal_proses = 0usize;
    let mut contoh_error = String::new();

    for iterasi in 1..=JUMLAH_PROSES {
        let out = Command::new(&exe)
            .arg("--exact")
            .arg("bug_0058_banyak_thread_buka_db_file_di_proses_baru")
            .arg("--nocapture")
            .env(ENV_ANAK_FILE, "1")
            .output()
            .unwrap();

        if !out.status.success() {
            gagal_proses += 1;
            if contoh_error.is_empty() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let stdout = String::from_utf8_lossy(&out.stdout);
                contoh_error = format!("iterasi {iterasi}:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}");
            }
        }
    }

    assert_eq!(
        gagal_proses, 0,
        "BUG-0058 (file DB) terulang pada {gagal_proses}/{JUMLAH_PROSES} proses baru:\n{contoh_error}"
    );
}
