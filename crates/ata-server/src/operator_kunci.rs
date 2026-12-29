//! Logika operator CLI `ata-kunci` untuk membuat, memasang, merotasi, dan memeriksa
//! berkas kunci enkripsi server (`X25519`/`ML-KEM-768`) serta *seed* Ed25519 (`PR-3b`).
//!
//! Acuan: `docs/runbook/rotasi-dan-pemulihan-kunci.md`, `RFC-0022`, dan `ADR-0044`.
//!
//! Prinsip pengaman:
//! - Berkas kunci baru ditulis eksklusif (`O_CREAT | O_EXCL`) berizin `0600` + `fsync` file & direktori.
//! - `pasang` dan `rotasi` memegang kunci file eksklusif (`flock(LOCK_EX)`) dari **sebelum membaca
//!   berkas kunci** sampai **transaksi PostgreSQL selesai (commit/rollback)**.
//! - Saat `rotasi`, **berkas diperbarui lebih dulu** (menyimpan seluruh kunci lama & pensiun + backup
//!   `.bak.<ts>`), baru transaksi DB dijalankan.
//! - Tidak pernah mencetak atau mengembalikan byte *seed* atau kunci privat ke stdout/stderr/log.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ata_core::enkripsi_offline::{KunciPrivatServer, KunciPublikServer, KunciPublikServerBertanda};
use aws_lc_rs::rand::fill as isi_acak_csprng;
use deadpool_postgres::{Pool, Transaction};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::downlink::ke_hex;
use crate::kunci_enkripsi::{
    ganti_kunci_aktif_tx, simpan_dan_siarkan_kunci_aktif_tx, tandatangani_kunci_publik_ed25519,
};
use crate::kunci_file::{
    ambil_kunci_file_eksklusif, ganti_kunci_privat_atomik_0600, kunci_verifikasi_dari_seed,
    muat_kunci_privat_dari_file, muat_seed_ed25519_dari_file, simpan_kunci_privat_baru_0600,
    simpan_seed_ed25519_baru_0600,
};

/// Hasil pembuatan *seed* Ed25519 baru (hanya info publik, tanpa *seed*).
#[derive(Debug)]
pub struct HasilBuatSeed {
    pub path: PathBuf,
    pub verify_key_ed25519_hex: String,
}

/// Hasil pembuatan berkas kunci privat pertama (hanya info publik).
#[derive(Debug)]
pub struct HasilBuatKunci {
    pub path: PathBuf,
    pub enc_key_id: Uuid,
    pub x25519_pub_hex: String,
    pub mlkem768_pub_len: usize,
}

/// Parameter untuk subperintah `ata-kunci pasang`.
#[derive(Debug)]
pub struct ParamPasang {
    pub tenant_id: Uuid,
    pub alg_suite: i32,
    pub keys_file: PathBuf,
    pub seed_file: PathBuf,
    pub key_id: Uuid,
    pub expected_verify_key_hex: Option<String>,
    pub ya: bool,
}

/// Hasil subperintah `ata-kunci pasang`.
#[derive(Debug)]
pub struct HasilPasang {
    pub diterapkan: bool,
    pub tenant_id: Uuid,
    pub alg_suite: i32,
    pub enc_key_id: Uuid,
    pub verify_key_ed25519_hex: String,
    pub seq_upsert: Option<i64>,
}

/// Parameter untuk subperintah `ata-kunci rotasi`.
#[derive(Debug)]
pub struct ParamRotasi {
    pub tenant_id: Uuid,
    pub alg_suite: i32,
    pub keys_file: PathBuf,
    pub seed_file: PathBuf,
    pub kunci_lama_id: Uuid,
    pub expected_verify_key_hex: Option<String>,
    pub use_existing_key_id: Option<Uuid>,
    pub ya: bool,
}

/// Hasil subperintah `ata-kunci rotasi`.
#[derive(Debug)]
pub struct HasilRotasi {
    pub diterapkan: bool,
    pub tenant_id: Uuid,
    pub alg_suite: i32,
    pub kunci_lama_id: Uuid,
    pub kunci_baru_id: Uuid,
    pub verify_key_ed25519_hex: String,
    pub jumlah_kunci_di_berkas: usize,
    pub backup_path: Option<PathBuf>,
    pub seq_delete: Option<i64>,
    pub seq_upsert: Option<i64>,
}

/// Ringkasan pemeriksaan lokal dan (opsional) PostgreSQL.
#[derive(Debug)]
pub struct HasilCek {
    pub jumlah_kunci_di_berkas: usize,
    pub enc_key_ids_berkas: Vec<Uuid>,
    pub verify_key_ed25519_hex: String,
    pub jumlah_baris_db_diverifikasi: Option<usize>,
}

/// Baris kunci yang dibaca dari PostgreSQL untuk verifikasi ulang tanda tangan v2.
struct BarisKunciDb {
    enc_key_id: Uuid,
    status: String,
    alg_suite: i32,
    x25519_pub: [u8; 32],
    mlkem768_pub: Vec<u8>,
    signature_ed25519: [u8; 64],
}

/// Membuat *seed* Ed25519 acak 32 byte ke berkas baru berizin `0600`.
pub fn buat_seed_ke_file(out: &Path) -> Result<HasilBuatSeed, String> {
    let mut seed = Zeroizing::new([0u8; 32]);
    isi_acak_csprng(&mut *seed)
        .map_err(|_| "gagal membuat byte acak CSPRNG untuk seed Ed25519".to_owned())?;
    let verify_key = kunci_verifikasi_dari_seed(&seed)
        .map_err(|e| format!("gagal menurunkan kunci verifikasi Ed25519: {e}"))?;
    simpan_seed_ed25519_baru_0600(out, &seed)?;
    Ok(HasilBuatSeed {
        path: out.to_path_buf(),
        verify_key_ed25519_hex: ke_hex(&verify_key),
    })
}

/// Membuat pasangan kunci privat `X25519`/`ML-KEM-768` pertama ke berkas baru berizin `0600`.
pub fn buat_kunci_pertama_ke_file(out: &Path) -> Result<HasilBuatKunci, String> {
    let enc_key_id = Uuid::now_v7();
    let (kunci_pub, kunci_priv) = KunciPrivatServer::buat_pasangan(*enc_key_id.as_bytes())
        .map_err(|e| format!("gagal membuat pasangan kunci enkripsi server: {e}"))?;
    simpan_kunci_privat_baru_0600(out, &[kunci_priv])?;
    Ok(HasilBuatKunci {
        path: out.to_path_buf(),
        enc_key_id,
        x25519_pub_hex: ke_hex(&kunci_pub.x25519_pub),
        mlkem768_pub_len: kunci_pub.mlkem768_pub.len(),
    })
}

/// Memasang kunci publik aktif pertama untuk `tenant_id` (memegang kunci file eksklusif
/// sampai transaksi PostgreSQL selesai).
pub async fn pasang_kunci_ke_db(pool: &Pool, param: &ParamPasang) -> Result<HasilPasang, String> {
    let alg_u32 = validasi_alg_suite(param.alg_suite)?;
    let _kunci_lock = ambil_kunci_eksklusif_async(&param.keys_file).await?;

    let daftar_kunci = muat_kunci_privat_dari_file(&param.keys_file)?;
    let seed = muat_seed_ed25519_dari_file(&param.seed_file)?;
    let verify_key = kunci_verifikasi_dari_seed(&seed)
        .map_err(|e| format!("gagal menurunkan kunci verifikasi Ed25519: {e}"))?;
    let verify_hex = ke_hex(&verify_key);

    let target_kunci = daftar_kunci
        .iter()
        .find(|k| k.kunci_publik().enc_key_id == *param.key_id.as_bytes())
        .ok_or_else(|| {
            format!(
                "enc_key_id {} tidak ditemukan di berkas kunci",
                param.key_id
            )
        })?;

    let mut client = pool
        .get()
        .await
        .map_err(|e| format!("gagal mengambil koneksi PostgreSQL: {e}"))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| format!("gagal memulai transaksi PostgreSQL: {e}"))?;
    atur_tenant_tx(&tx, param.tenant_id).await?;

    let baris_db = baca_baris_kunci_db_tx(&tx, param.tenant_id).await?;
    verifikasi_seed_terhadap_db_dan_expected(
        param.tenant_id,
        &baris_db,
        &verify_key,
        param.expected_verify_key_hex.as_deref(),
    )?;

    let (kunci_bertanda, pub_verif) = tandatangani_kunci_publik_ed25519(
        param.tenant_id,
        alg_u32,
        target_kunci.kunci_publik(),
        &seed,
    )
    .map_err(|e| format!("gagal menandatangani kunci publik v2: {e}"))?;
    verifikasi_ulang_kunci_baru(&kunci_bertanda, &pub_verif, param.tenant_id, alg_u32)?;

    if !param.ya {
        tx.rollback()
            .await
            .map_err(|e| format!("gagal rollback transaksi pratinjau: {e}"))?;
        return Ok(HasilPasang {
            diterapkan: false,
            tenant_id: param.tenant_id,
            alg_suite: param.alg_suite,
            enc_key_id: param.key_id,
            verify_key_ed25519_hex: verify_hex,
            seq_upsert: None,
        });
    }

    let seq_upsert =
        simpan_dan_siarkan_kunci_aktif_tx(&tx, param.tenant_id, param.alg_suite, &kunci_bertanda)
            .await?;
    tx.commit()
        .await
        .map_err(|e| format!("gagal commit transaksi pasang kunci: {e}"))?;

    Ok(HasilPasang {
        diterapkan: true,
        tenant_id: param.tenant_id,
        alg_suite: param.alg_suite,
        enc_key_id: param.key_id,
        verify_key_ed25519_hex: verify_hex,
        seq_upsert: Some(seq_upsert),
    })
}

/// Merotasi kunci enkripsi aktif:
/// 1. Memegang kunci file eksklusif dari sebelum baca berkas sampai transaksi DB selesai.
/// 2. Memverifikasi *seed* terhadap seluruh baris `active`/`retired` di DB dan `--expected-verify-key`.
/// 3. Menulis berkas kunci baru (menyimpan seluruh kunci lama & pensiun + backup `.bak.<ts>` +
///    `rename` atomik + `fsync` direktori) **SEBELUM** memperbarui DB.
/// 4. Memanggil `ganti_kunci_aktif_tx` (`delete` kunci lama sebelum `upsert` kunci baru) & commit.
pub async fn rotasi_kunci_di_file_dan_db(
    pool: &Pool,
    param: &ParamRotasi,
) -> Result<HasilRotasi, String> {
    let alg_u32 = validasi_alg_suite(param.alg_suite)?;
    let _kunci_lock = ambil_kunci_eksklusif_async(&param.keys_file).await?;

    let daftar_lama = muat_kunci_privat_dari_file(&param.keys_file)?;
    let seed = muat_seed_ed25519_dari_file(&param.seed_file)?;
    let verify_key = kunci_verifikasi_dari_seed(&seed)
        .map_err(|e| format!("gagal menurunkan kunci verifikasi Ed25519: {e}"))?;
    let verify_hex = ke_hex(&verify_key);

    let mut client = pool
        .get()
        .await
        .map_err(|e| format!("gagal mengambil koneksi PostgreSQL: {e}"))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| format!("gagal memulai transaksi PostgreSQL: {e}"))?;
    atur_tenant_tx(&tx, param.tenant_id).await?;

    let baris_db = baca_baris_kunci_db_tx(&tx, param.tenant_id).await?;
    verifikasi_seed_terhadap_db_dan_expected(
        param.tenant_id,
        &baris_db,
        &verify_key,
        param.expected_verify_key_hex.as_deref(),
    )?;

    let ada_lama_aktif = baris_db
        .iter()
        .any(|b| b.enc_key_id == param.kunci_lama_id && b.status == "active");
    if !ada_lama_aktif {
        return Err(format!(
            "kunci lama {} tidak berstatus 'active' untuk tenant {}",
            param.kunci_lama_id, param.tenant_id
        ));
    }

    let (kunci_baru_id, kunci_baru_pub, daftar_baru_opt) = match param.use_existing_key_id {
        Some(existing_id) => {
            if existing_id == param.kunci_lama_id {
                return Err(
                    "--use-existing-key-id tidak boleh sama dengan --kunci-lama-id".to_owned(),
                );
            }
            let kunci_ada = daftar_lama
                .iter()
                .find(|k| k.kunci_publik().enc_key_id == *existing_id.as_bytes())
                .ok_or_else(|| {
                    format!("--use-existing-key-id {existing_id} tidak ditemukan di berkas kunci")
                })?;
            (existing_id, kunci_ada.kunci_publik(), None)
        }
        None => {
            let new_id = Uuid::now_v7();
            let (k_pub, k_priv) = KunciPrivatServer::buat_pasangan(*new_id.as_bytes())
                .map_err(|e| format!("gagal membuat pasangan kunci baru: {e}"))?;
            let mut daftar_baru = Vec::with_capacity(daftar_lama.len() + 1);
            for k in &daftar_lama {
                let rahasia = k.ekspor_rahasia();
                let salinan = KunciPrivatServer::muat_dari_rahasia(&rahasia)
                    .map_err(|e| format!("gagal menyalin kunci lama untuk rotasi: {e}"))?;
                daftar_baru.push(salinan);
            }
            daftar_baru.push(k_priv);
            (new_id, k_pub, Some(daftar_baru))
        }
    };

    let (kunci_bertanda, pub_verif) =
        tandatangani_kunci_publik_ed25519(param.tenant_id, alg_u32, kunci_baru_pub, &seed)
            .map_err(|e| format!("gagal menandatangani kunci publik baru v2: {e}"))?;
    verifikasi_ulang_kunci_baru(&kunci_bertanda, &pub_verif, param.tenant_id, alg_u32)?;

    let jumlah_baru = daftar_baru_opt.as_ref().map_or(daftar_lama.len(), Vec::len);

    if !param.ya {
        tx.rollback()
            .await
            .map_err(|e| format!("gagal rollback transaksi pratinjau rotasi: {e}"))?;
        return Ok(HasilRotasi {
            diterapkan: false,
            tenant_id: param.tenant_id,
            alg_suite: param.alg_suite,
            kunci_lama_id: param.kunci_lama_id,
            kunci_baru_id,
            verify_key_ed25519_hex: verify_hex,
            jumlah_kunci_di_berkas: jumlah_baru,
            backup_path: None,
            seq_delete: None,
            seq_upsert: None,
        });
    }

    // Urutan wajib: perbarui file (+ backup + fsync file + rename + fsync dir) DULU,
    // baru jalankan pembaruan DB.
    let backup_path = if let Some(ref daftar_baru) = daftar_baru_opt {
        Some(ganti_kunci_privat_atomik_0600(
            &param.keys_file,
            &daftar_lama,
            daftar_baru,
        )?)
    } else {
        None
    };

    let hasil_db = ganti_kunci_aktif_tx(
        &tx,
        param.tenant_id,
        param.kunci_lama_id,
        param.alg_suite,
        &kunci_bertanda,
    )
    .await;

    let (seq_delete, seq_upsert) = match hasil_db {
        Ok(seqs) => seqs,
        Err(err) => {
            let _ = tx.rollback().await;
            return Err(format!(
                "transaksi DB rotasi gagal (berkas kunci lama & pensiun tetap aman): {err}. \
                 Jika berkas sudah diperbarui, jalankan ulang dengan --use-existing-key-id {kunci_baru_id}"
            ));
        }
    };

    if let Err(err) = tx.commit().await {
        return Err(format!(
            "commit DB rotasi gagal (berkas kunci lama & pensiun tetap aman): {err}. \
             Jika berkas sudah diperbarui, jalankan ulang dengan --use-existing-key-id {kunci_baru_id}"
        ));
    }

    Ok(HasilRotasi {
        diterapkan: true,
        tenant_id: param.tenant_id,
        alg_suite: param.alg_suite,
        kunci_lama_id: param.kunci_lama_id,
        kunci_baru_id,
        verify_key_ed25519_hex: verify_hex,
        jumlah_kunci_di_berkas: jumlah_baru,
        backup_path,
        seq_delete: Some(seq_delete),
        seq_upsert: Some(seq_upsert),
    })
}

/// Memeriksa berkas kunci lokal (hanya baca) dan opsional memverifikasi ulang baris DB `active`/`retired`.
pub async fn cek_kunci_lokal_dan_db(
    keys_file: &Path,
    seed_file: &Path,
    pool_opt: Option<&Pool>,
    tenant_id: Option<Uuid>,
) -> Result<HasilCek, String> {
    let daftar_kunci = muat_kunci_privat_dari_file(keys_file)?;
    let seed = muat_seed_ed25519_dari_file(seed_file)?;
    let verify_key = kunci_verifikasi_dari_seed(&seed)
        .map_err(|e| format!("gagal menurunkan kunci verifikasi Ed25519: {e}"))?;
    let verify_hex = ke_hex(&verify_key);

    let enc_key_ids_berkas: Vec<Uuid> = daftar_kunci
        .iter()
        .map(|k| Uuid::from_bytes(k.kunci_publik().enc_key_id))
        .collect();
    let set_berkas: HashSet<Uuid> = enc_key_ids_berkas.iter().copied().collect();

    let jumlah_baris_db_diverifikasi = match (pool_opt, tenant_id) {
        (Some(pool), Some(tid)) => {
            let mut client = pool
                .get()
                .await
                .map_err(|e| format!("gagal mengambil koneksi PostgreSQL: {e}"))?;
            let tx = client
                .transaction()
                .await
                .map_err(|e| format!("gagal memulai transaksi cek DB: {e}"))?;
            atur_tenant_tx(&tx, tid).await?;
            let baris_db = baca_baris_kunci_db_tx(&tx, tid).await?;
            verifikasi_tanda_tangan_baris_db(tid, &baris_db, &verify_key)?;
            for baris in &baris_db {
                if !set_berkas.contains(&baris.enc_key_id) {
                    return Err(format!(
                        "kunci DB {} (status={}) tidak ditemukan di berkas kunci lokal",
                        baris.enc_key_id, baris.status
                    ));
                }
            }
            tx.rollback()
                .await
                .map_err(|e| format!("gagal menutup transaksi baca cek DB: {e}"))?;
            Some(baris_db.len())
        }
        (None, Some(_)) => {
            return Err("ATA_DATABASE_URL wajib diisi saat memakai --tenant-id".to_owned());
        }
        _ => None,
    };

    Ok(HasilCek {
        jumlah_kunci_di_berkas: daftar_kunci.len(),
        enc_key_ids_berkas,
        verify_key_ed25519_hex: verify_hex,
        jumlah_baris_db_diverifikasi,
    })
}

fn validasi_alg_suite(alg_suite: i32) -> Result<u32, String> {
    if alg_suite != 1 && alg_suite != 2 {
        return Err(format!(
            "--alg-suite tidak didukung: {alg_suite} (gunakan 1 atau 2)"
        ));
    }
    u32::try_from(alg_suite).map_err(|_| format!("--alg-suite tidak valid: {alg_suite}"))
}

async fn atur_tenant_tx(tx: &Transaction<'_>, tenant_id: Uuid) -> Result<(), String> {
    tx.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&tenant_id.to_string()],
    )
    .await
    .map_err(|e| format!("gagal mengatur app.tenant_id: {e}"))?;
    Ok(())
}

async fn baca_baris_kunci_db_tx(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
) -> Result<Vec<BarisKunciDb>, String> {
    let rows = tx
        .query(
            "SELECT enc_key_id, status, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519 \
             FROM server_encryption_key \
             WHERE tenant_id = $1 AND status IN ('active', 'retired') \
             ORDER BY created_at DESC",
            &[&tenant_id],
        )
        .await
        .map_err(|e| format!("gagal membaca server_encryption_key: {e}"))?;

    let mut hasil = Vec::with_capacity(rows.len());
    for row in rows {
        let enc_key_id: Uuid = row
            .try_get("enc_key_id")
            .map_err(|e| format!("kolom enc_key_id tidak terbaca: {e}"))?;
        let status: String = row
            .try_get("status")
            .map_err(|e| format!("kolom status tidak terbaca: {e}"))?;
        let alg_suite: i32 = row
            .try_get("alg_suite")
            .map_err(|e| format!("kolom alg_suite tidak terbaca: {e}"))?;
        let x_vec: Vec<u8> = row
            .try_get("x25519_pub")
            .map_err(|e| format!("kolom x25519_pub tidak terbaca: {e}"))?;
        let x25519_pub: [u8; 32] = x_vec
            .try_into()
            .map_err(|_| "panjang x25519_pub di DB bukan 32 byte".to_owned())?;
        let mlkem768_pub: Vec<u8> = row
            .try_get("mlkem768_pub")
            .map_err(|e| format!("kolom mlkem768_pub tidak terbaca: {e}"))?;
        let sig_vec: Vec<u8> = row
            .try_get("signature_ed25519")
            .map_err(|e| format!("kolom signature_ed25519 tidak terbaca: {e}"))?;
        let signature_ed25519: [u8; 64] = sig_vec
            .try_into()
            .map_err(|_| "panjang signature_ed25519 di DB bukan 64 byte".to_owned())?;
        hasil.push(BarisKunciDb {
            enc_key_id,
            status,
            alg_suite,
            x25519_pub,
            mlkem768_pub,
            signature_ed25519,
        });
    }
    Ok(hasil)
}

fn verifikasi_tanda_tangan_baris_db(
    tenant_id: Uuid,
    baris_db: &[BarisKunciDb],
    verify_key: &[u8; 32],
) -> Result<(), String> {
    for baris in baris_db {
        let alg_u32 = u32::try_from(baris.alg_suite)
            .map_err(|_| format!("alg_suite di DB tidak valid: {}", baris.alg_suite))?;
        let paket = KunciPublikServerBertanda {
            tenant_id: *tenant_id.as_bytes(),
            alg_suite: alg_u32,
            kunci_publik: KunciPublikServer {
                enc_key_id: *baris.enc_key_id.as_bytes(),
                x25519_pub: baris.x25519_pub,
                mlkem768_pub: baris.mlkem768_pub.clone(),
            },
            tanda_tangan_ed25519: baris.signature_ed25519,
        };
        paket
            .verifikasi(verify_key, tenant_id.as_bytes(), alg_u32)
            .map_err(|e| {
                format!(
                    "seed Ed25519 tidak cocok dengan tanda tangan v2 baris {} (status={}): {e}",
                    baris.enc_key_id, baris.status
                )
            })?;
    }
    Ok(())
}

fn verifikasi_seed_terhadap_db_dan_expected(
    tenant_id: Uuid,
    baris_db: &[BarisKunciDb],
    verify_key: &[u8; 32],
    expected_verify_key_hex: Option<&str>,
) -> Result<(), String> {
    if baris_db.is_empty() && expected_verify_key_hex.is_none() {
        return Err(
            "belum ada baris kunci di database untuk tenant ini; --expected-verify-key WAJIB diisi"
                .to_owned(),
        );
    }
    if let Some(hex_raw) = expected_verify_key_hex {
        let expected = parse_hex_32(hex_raw.trim())?;
        if expected != *verify_key {
            return Err(
                "kunci verifikasi dari --seed-file TIDAK cocok dengan --expected-verify-key"
                    .to_owned(),
            );
        }
    }
    verifikasi_tanda_tangan_baris_db(tenant_id, baris_db, verify_key)
}

fn verifikasi_ulang_kunci_baru(
    kunci_bertanda: &KunciPublikServerBertanda,
    pub_verif: &[u8; 32],
    tenant_id: Uuid,
    alg_u32: u32,
) -> Result<(), String> {
    if kunci_bertanda.tenant_id != *tenant_id.as_bytes() || kunci_bertanda.alg_suite != alg_u32 {
        return Err("metadata tenant_id atau alg_suite kunci bertanda tidak cocok".to_owned());
    }
    kunci_bertanda
        .verifikasi(pub_verif, tenant_id.as_bytes(), alg_u32)
        .map_err(|e| format!("verifikasi ulang tanda tangan kunci baru gagal: {e}"))?;
    Ok(())
}

fn parse_hex_32(hex_str: &str) -> Result<[u8; 32], String> {
    if hex_str.len() != 64 {
        return Err(format!(
            "--expected-verify-key harus 64 karakter hex (32 byte), ditemukan {}",
            hex_str.len()
        ));
    }
    let bytes = hex_str.as_bytes();
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = nilai_nibble(bytes[i * 2])?;
        let lo = nilai_nibble(bytes[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Ok(out)
}

fn nilai_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err("--expected-verify-key memuat karakter bukan hex".to_owned()),
    }
}

async fn ambil_kunci_eksklusif_async(
    keys_file: &Path,
) -> Result<crate::kunci_file::KunciFileEksklusif, String> {
    let path = keys_file.to_path_buf();
    tokio::task::spawn_blocking(move || ambil_kunci_file_eksklusif(&path))
        .await
        .map_err(|e| format!("task kunci file eksklusif terputus: {e}"))?
}
