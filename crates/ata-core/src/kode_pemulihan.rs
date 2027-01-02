//! PR 3: Kode Pemulihan tunggal (128-bit + checksum `blake3`), cadangan terenkripsi
//! berversi `ATABKP01` (`X25519` + `blake3::derive_key` + `AES-256-GCM` dari `aws-lc-rs`),
//! pulih ke DB kosong, reset PIN saat lupa (dibatasi 5 percobaan + audit log berantai hash),
//! dan pengingat cadangan berkala (`ADR-0053`).
//!
//! - HP hanya menyimpan kunci publik `X25519` dan hash Argon2id Kode Pemulihan.
//! - Kode Pemulihan dan kunci privat pemulihan **tidak pernah disimpan polos** di DB.
//! - Membuat cadangan tidak perlu mengetik apa pun; membukanya wajib Kode Pemulihan.

use core::fmt;

use argon2::Argon2;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{
    EphemeralPrivateKey, PrivateKey, UnparsedPublicKey, X25519, agree_ephemeral,
};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::db::Database;
use crate::otorisasi::{CadanganPublik, PemulihanKode, TambahBarang, TiketAksi};
use crate::sesi::{buat_hash_pin, verifikasi_pin};

/// Magic dan versi header file cadangan terenkripsi (`ADR-0053`).
pub const MAGIC_CADANGAN: &[u8; 8] = b"ATABKP02";
pub const VERSI_CADANGAN: u32 = 2;
const PANJANG_HEADER_CADANGAN: usize = 8 + 4 + 32 + 12; // magic + ver + eph_pub + nonce = 56

/// Alfabet Base32 aman (32 simbol tanpa `0`, `O`, `1`, `I`, `L` — mudah disalin).
const ALFABET_B32: &[u8; 32] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ=";
const HASH_GENESIS: [u8; 32] = [0u8; 32];

/// Batas percobaan salah untuk reset PIN dengan Kode Pemulihan.
pub const MAKS_PERCOBAAN_PEMULIHAN: i64 = 5;
/// Lama kunci sementara setelah 5 kali salah (15 menit).
pub const DURASI_KUNCI_PEMULIHAN_MS: i64 = 15 * 60 * 1000;
/// Batas pengingat cadangan (7 hari).
pub const BATAS_PENGINGAT_CADANGAN_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Pesan wajib setelah Kode Pemulihan dipakai.
pub const PESAN_SETELAH_PAKAI_KODE: &str = "Kode Pemulihan sudah digunakan. Segera terbitkan Kode Pemulihan baru dan buat file cadangan baru. Catatan: file cadangan lama tetap hanya bisa dibuka dengan Kode Pemulihan lama.";

/// Kesalahan operasional Kode Pemulihan dan cadangan terenkripsi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorPemulihan {
    KodeTidakValid(String),
    BelumDiterbitkan,
    Terkunci(String),
    CadanganRusak(String),
    DbTidakKosong,
    Kripto(String),
    Database(String),
}

impl fmt::Display for ErrorPemulihan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KodeTidakValid(m) | Self::Terkunci(m) | Self::CadanganRusak(m) => f.write_str(m),
            Self::BelumDiterbitkan => f.write_str(
                "Kode Pemulihan belum pernah diterbitkan. Terbitkan dulu sebelum mencadangkan.",
            ),
            Self::DbTidakKosong => f.write_str(
                "Pemulihan hanya boleh dilakukan ke database aplikasi yang masih kosong.",
            ),
            Self::Kripto(m) => write!(f, "Kesalahan kriptografi: {m}"),
            Self::Database(m) => write!(f, "Kesalahan database: {m}"),
        }
    }
}

impl std::error::Error for ErrorPemulihan {}

/// Muatan data toko terenkripsi di dalam file cadangan `ATABKP02`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MuatanCadangan {
    pub version: u32,
    pub created_at_ms: i64,
    pub products: Vec<BarisCadanganProduk>,
    pub units: Vec<BarisCadanganSatuan>,
    /// Slot kunci privat margin owner yang sudah terbungkus (dipakai mulai PR 5).
    pub wrapped_owner_margin_key: Option<Vec<u8>>,
    /// Snapshot seluruh tabel resmi toko (`ATABKP02`).
    #[serde(default)]
    pub tables: std::collections::BTreeMap<String, crate::cadangan_tabel::SnapshotTabel>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BarisCadanganProduk {
    pub product_id: Vec<u8>,
    pub sku: String,
    pub name: String,
    pub category: String,
    pub avatar_symbol: String,
    pub active: i64,
    pub min_stock_milli: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BarisCadanganSatuan {
    pub unit_id: Vec<u8>,
    pub product_id: Vec<u8>,
    pub unit_name: String,
    pub conversion_milli: i64,
    pub barcode: Option<String>,
    pub sell_price_rp: Option<i64>,
    pub wholesale_price_rp: Option<i64>,
    pub is_base: i64,
    pub active: i64,
    pub allow_fraction: i64,
}

fn encode_base32_aman(data: &[u8]) -> String {
    let mut out = String::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for &b in data {
        buf = (buf << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let idx = ((buf >> bits) & 0x1F) as usize;
            out.push(char::from(ALFABET_B32[idx]));
        }
    }
    if bits > 0 {
        let idx = ((buf << (5 - bits)) & 0x1F) as usize;
        out.push(char::from(ALFABET_B32[idx]));
    }
    out
}

fn decode_base32_aman(teks: &str) -> Result<Vec<u8>, ErrorPemulihan> {
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for ch in teks.chars() {
        let upper = ch.to_ascii_uppercase();
        if upper == '-' || upper == ' ' || upper == '\n' || upper == '\r' || upper == '\t' {
            continue;
        }
        let pos = ALFABET_B32
            .iter()
            .position(|&c| char::from(c) == upper)
            .ok_or_else(|| {
                ErrorPemulihan::KodeTidakValid(
                    "Kode Pemulihan mengandung karakter tidak dikenal.".to_owned(),
                )
            })?;
        buf = (buf << 5) | (pos as u32);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn hitung_checksum(entropi: &[u8; 16]) -> [u8; 2] {
    let derived = blake3::derive_key("ata-recovery-checksum-v1", entropi);
    [derived[0], derived[1]]
}

fn format_kelompok(raw: &str) -> String {
    raw.as_bytes()
        .chunks(5)
        .map(|c| std::str::from_utf8(c).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("-")
}

/// Memvalidasi format dan checksum Kode Pemulihan lalu mengembalikan entropi 128-bit.
pub fn urai_dan_cek_kode_pemulihan(kode: &str) -> Result<Zeroizing<[u8; 16]>, ErrorPemulihan> {
    let bytes = decode_base32_aman(kode)?;
    if bytes.len() != 18 {
        return Err(ErrorPemulihan::KodeTidakValid(
            "Panjang Kode Pemulihan tidak sesuai.".to_owned(),
        ));
    }
    let mut entropi = Zeroizing::new([0u8; 16]);
    entropi.copy_from_slice(&bytes[..16]);
    let cs_aktual = [bytes[16], bytes[17]];
    let cs_diharapkan = hitung_checksum(&entropi);
    if cs_aktual != cs_diharapkan {
        return Err(ErrorPemulihan::KodeTidakValid(
            "Checksum Kode Pemulihan salah (mungkin ada salah ketik).".to_owned(),
        ));
    }
    Ok(entropi)
}

fn kanonik_kode_dari_entropi(entropi: &[u8; 16]) -> String {
    let cs = hitung_checksum(entropi);
    let mut gabung = [0u8; 18];
    gabung[..16].copy_from_slice(entropi);
    gabung[16..].copy_from_slice(&cs);
    encode_base32_aman(&gabung)
}

pub(crate) fn turunkan_sk_dan_pk_x25519(
    entropi: &[u8; 16],
) -> Result<(Zeroizing<[u8; 32]>, [u8; 32]), ErrorPemulihan> {
    let mut seed = Zeroizing::new(blake3::derive_key("ata-recovery-x25519-v1", entropi));
    // Clamp scalar RFC 7748 untuk konsistensi lintas platform.
    seed[0] &= 248;
    seed[31] &= 127;
    seed[31] |= 64;
    let priv_key = PrivateKey::from_private_key(&X25519, &seed[..])
        .map_err(|_| ErrorPemulihan::Kripto("gagal membentuk kunci X25519".to_owned()))?;
    let pub_key = priv_key
        .compute_public_key()
        .map_err(|_| ErrorPemulihan::Kripto("gagal menghitung kunci publik X25519".to_owned()))?;
    let pk: [u8; 32] = pub_key
        .as_ref()
        .try_into()
        .map_err(|_| ErrorPemulihan::Kripto("panjang kunci publik tidak 32 byte".to_owned()))?;
    Ok((seed, pk))
}

fn hash_kode_argon2(kanonik: &str) -> Result<String, ErrorPemulihan> {
    use argon2::password_hash::PasswordHasher;
    let a2 = Argon2::default();
    let hash = a2
        .hash_password(kanonik.as_bytes())
        .map_err(|_| ErrorPemulihan::Kripto("gagal hash kode pemulihan".to_owned()))?;
    Ok(hash.to_string())
}

fn verifikasi_kode_argon2(kanonik: &str, phc: &str) -> Result<bool, ErrorPemulihan> {
    use argon2::password_hash::{PasswordVerifier, phc::PasswordHash};
    let parsed = PasswordHash::new(phc)
        .map_err(|_| ErrorPemulihan::Kripto("format hash kode pemulihan rusak".to_owned()))?;
    Ok(Argon2::default()
        .verify_password(kanonik.as_bytes(), &parsed)
        .is_ok())
}

pub(crate) fn verifikasi_kode_pemulihan_internal(kode: &str, hash_tersimpan: &str) -> bool {
    let Ok(entropi) = urai_dan_cek_kode_pemulihan(kode) else {
        return false;
    };
    let kanonik = kanonik_kode_dari_entropi(&entropi);
    verifikasi_kode_argon2(&kanonik, hash_tersimpan).unwrap_or(false)
}

fn hitung_hash_audit(
    prev_hash: &[u8; 32],
    event_kind: &str,
    note: &str,
    created_at_ms: i64,
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ata-recovery-audit-v1");
    h.update(prev_hash);
    h.update(&(event_kind.len() as u32).to_le_bytes());
    h.update(event_kind.as_bytes());
    h.update(&(note.len() as u32).to_le_bytes());
    h.update(note.as_bytes());
    h.update(&created_at_ms.to_le_bytes());
    *h.finalize().as_bytes()
}

fn catat_audit_tx(
    tx: &Transaction<'_>,
    event_kind: &str,
    note: &str,
    created_at_ms: i64,
) -> Result<(), ErrorPemulihan> {
    let opt: Option<Vec<u8>> = tx
        .query_row(
            "SELECT row_hash FROM recovery_audit_log ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal baca prev_hash audit: {e}")))?;
    let prev: [u8; 32] = match opt {
        None => HASH_GENESIS,
        Some(v) => v
            .try_into()
            .map_err(|_| ErrorPemulihan::Database("panjang prev_hash audit rusak".to_owned()))?,
    };
    let row_hash = hitung_hash_audit(&prev, event_kind, note, created_at_ms);
    tx.execute(
        "INSERT INTO recovery_audit_log (event_kind, note, created_at_ms, prev_hash, row_hash)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            event_kind,
            note,
            created_at_ms,
            prev.as_slice(),
            row_hash.as_slice()
        ],
    )
    .map_err(|e| ErrorPemulihan::Database(format!("gagal tulis audit pemulihan: {e}")))?;
    Ok(())
}

/// Menerbitkan Kode Pemulihan baru (hanya owner). HP hanya menyimpan `pk_rec` dan hash Argon2id.
pub fn terbitkan_kode_pemulihan(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    sekarang_ms: i64,
) -> Result<String, ErrorPemulihan> {
    let _ = tiket;
    let mut entropi = Zeroizing::new([0u8; 16]);
    aws_lc_rs::rand::fill(&mut *entropi)
        .map_err(|_| ErrorPemulihan::Kripto("gagal membangkitkan entropi CSPRNG".to_owned()))?;
    let kanonik = kanonik_kode_dari_entropi(&entropi);
    let tampil = format_kelompok(&kanonik);
    let (_sk, pk) = turunkan_sk_dan_pk_x25519(&entropi)?;
    let hash = hash_kode_argon2(&kanonik)?;

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal transaksi kode pemulihan: {e}")))?;
    tx.execute(
        "INSERT INTO recovery_key_state
         (one, recovery_pubkey_x25519, recovery_code_hash, failed_tries, locked_until_ms, created_at_ms, needs_rotation)
         VALUES (1, ?1, ?2, 0, 0, ?3, 0)
         ON CONFLICT(one) DO UPDATE SET
           recovery_pubkey_x25519 = excluded.recovery_pubkey_x25519,
           recovery_code_hash = excluded.recovery_code_hash,
           failed_tries = 0,
           locked_until_ms = 0,
           created_at_ms = excluded.created_at_ms,
           needs_rotation = 0",
        params![pk.as_slice(), hash, sekarang_ms],
    )
    .map_err(|e| ErrorPemulihan::Database(format!("gagal simpan recovery_key_state: {e}")))?;
    catat_audit_tx(&tx, "rotate", "Terbitkan Kode Pemulihan baru", sekarang_ms)?;
    tx.commit()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal commit kode pemulihan: {e}")))?;
    Ok(tampil)
}

fn kunci_dek_cadangan(shared: &[u8], eph_pub: &[u8; 32], pk_rec: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    let mut ikm = Zeroizing::new(Vec::with_capacity(shared.len() + 64));
    ikm.extend_from_slice(shared);
    ikm.extend_from_slice(eph_pub);
    ikm.extend_from_slice(pk_rec);
    Zeroizing::new(blake3::derive_key("ata-backup-dek-v1", &ikm))
}

/// Membuat file cadangan terenkripsi **tanpa perlu mengetik sandi/kode apa pun**.
pub fn buat_cadangan_terenkripsi(
    db: &mut Database,
    tiket: TiketAksi<CadanganPublik>,
    sekarang_ms: i64,
    wrapped_owner_margin_key: Option<Vec<u8>>,
) -> Result<Vec<u8>, ErrorPemulihan> {
    let _ = tiket;
    let pk_vec: Option<Vec<u8>> = db
        .conn()
        .query_row(
            "SELECT recovery_pubkey_x25519 FROM recovery_key_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal baca pubkey pemulihan: {e}")))?;
    let pk_rec: [u8; 32] = pk_vec
        .ok_or(ErrorPemulihan::BelumDiterbitkan)?
        .try_into()
        .map_err(|_| ErrorPemulihan::Database("panjang pubkey pemulihan rusak".to_owned()))?;

    let products = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT product_id, sku, name, category, avatar_symbol, active, min_stock_milli
                 FROM product ORDER BY sku ASC",
            )
            .map_err(|e| ErrorPemulihan::Database(format!("gagal baca produk: {e}")))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(BarisCadanganProduk {
                    product_id: r.get(0)?,
                    sku: r.get(1)?,
                    name: r.get(2)?,
                    category: r.get(3)?,
                    avatar_symbol: r.get(4)?,
                    active: r.get(5)?,
                    min_stock_milli: r.get(6)?,
                })
            })
            .map_err(|e| ErrorPemulihan::Database(format!("gagal query produk: {e}")))?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r.map_err(|e| ErrorPemulihan::Database(format!("baris produk rusak: {e}")))?);
        }
        v
    };

    let units = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT unit_id, product_id, unit_name, conversion_milli, barcode,
                        sell_price_rp, wholesale_price_rp, is_base, active, allow_fraction
                 FROM product_unit ORDER BY product_id ASC, is_base DESC",
            )
            .map_err(|e| ErrorPemulihan::Database(format!("gagal baca satuan: {e}")))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(BarisCadanganSatuan {
                    unit_id: r.get(0)?,
                    product_id: r.get(1)?,
                    unit_name: r.get(2)?,
                    conversion_milli: r.get(3)?,
                    barcode: r.get(4)?,
                    sell_price_rp: r.get(5)?,
                    wholesale_price_rp: r.get(6)?,
                    is_base: r.get(7)?,
                    active: r.get(8)?,
                    allow_fraction: r.get(9)?,
                })
            })
            .map_err(|e| ErrorPemulihan::Database(format!("gagal query satuan: {e}")))?;
        let mut v = Vec::new();
        for r in rows {
            v.push(r.map_err(|e| ErrorPemulihan::Database(format!("baris satuan rusak: {e}")))?);
        }
        v
    };

    let tables = crate::cadangan_tabel::ambil_snapshot_semua_tabel(db)?;
    let muatan = MuatanCadangan {
        version: VERSI_CADANGAN,
        created_at_ms: sekarang_ms,
        products,
        units,
        wrapped_owner_margin_key,
        tables,
    };
    let mut plaintext = serde_json::to_vec(&muatan)
        .map_err(|e| ErrorPemulihan::Kripto(format!("gagal serialisasi cadangan: {e}")))?;

    let rng = SystemRandom::new();
    let eph = EphemeralPrivateKey::generate(&X25519, &rng)
        .map_err(|_| ErrorPemulihan::Kripto("gagal buat kunci ephemeral".to_owned()))?;
    let eph_pub_obj = eph
        .compute_public_key()
        .map_err(|_| ErrorPemulihan::Kripto("gagal hitung pubkey ephemeral".to_owned()))?;
    let eph_pub: [u8; 32] = eph_pub_obj
        .as_ref()
        .try_into()
        .map_err(|_| ErrorPemulihan::Kripto("panjang eph_pub salah".to_owned()))?;
    let peer = UnparsedPublicKey::new(&X25519, &pk_rec);
    let dek = agree_ephemeral(eph, peer, (), |shared| {
        Ok(kunci_dek_cadangan(shared, &eph_pub, &pk_rec))
    })
    .map_err(|_| ErrorPemulihan::Kripto("gagal ECDH X25519 cadangan".to_owned()))?;

    let mut nonce_bytes = [0u8; 12];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| ErrorPemulihan::Kripto("gagal buat nonce GCM".to_owned()))?;

    let mut header = Vec::with_capacity(PANJANG_HEADER_CADANGAN);
    header.extend_from_slice(MAGIC_CADANGAN);
    header.extend_from_slice(&VERSI_CADANGAN.to_le_bytes());
    header.extend_from_slice(&eph_pub);
    header.extend_from_slice(&nonce_bytes);

    let unbound = UnboundKey::new(&AES_256_GCM, &*dek)
        .map_err(|_| ErrorPemulihan::Kripto("gagal bentuk kunci AES-256-GCM".to_owned()))?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    key.seal_in_place_append_tag(nonce, Aad::from(&header), &mut plaintext)
        .map_err(|_| ErrorPemulihan::Kripto("gagal enkripsi AEAD cadangan".to_owned()))?;

    let mut out = header;
    out.extend_from_slice(&plaintext);

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal transaksi catat cadangan: {e}")))?;
    tx.execute(
        "UPDATE recovery_key_state SET last_backup_at_ms = ?1 WHERE one = 1",
        params![sekarang_ms],
    )
    .map_err(|e| ErrorPemulihan::Database(format!("gagal update last_backup_at_ms: {e}")))?;
    catat_audit_tx(
        &tx,
        "backup_created",
        "Cadangan terenkripsi dibuat",
        sekarang_ms,
    )?;
    tx.commit()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal commit catat cadangan: {e}")))?;
    Ok(out)
}

/// Membuka dan memverifikasi integritas file cadangan memakai Kode Pemulihan.
pub fn buka_cadangan_terenkripsi(
    berkas: &[u8],
    kode_pemulihan: &str,
) -> Result<MuatanCadangan, ErrorPemulihan> {
    if berkas.len() < PANJANG_HEADER_CADANGAN + 16 {
        return Err(ErrorPemulihan::CadanganRusak(
            "File cadangan terlalu pendek atau rusak.".to_owned(),
        ));
    }
    let header = &berkas[..PANJANG_HEADER_CADANGAN];
    if &header[0..8] != MAGIC_CADANGAN {
        return Err(ErrorPemulihan::CadanganRusak(
            "Format file cadangan tidak dikenali.".to_owned(),
        ));
    }
    let versi = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    if versi != VERSI_CADANGAN {
        return Err(ErrorPemulihan::CadanganRusak(format!(
            "Versi file cadangan tidak didukung: {versi}"
        )));
    }
    let eph_pub: [u8; 32] = header[12..44]
        .try_into()
        .map_err(|_| ErrorPemulihan::CadanganRusak("Header eph_pub rusak.".to_owned()))?;
    let nonce_bytes: [u8; 12] = header[44..56]
        .try_into()
        .map_err(|_| ErrorPemulihan::CadanganRusak("Header nonce rusak.".to_owned()))?;

    let entropi = urai_dan_cek_kode_pemulihan(kode_pemulihan)?;
    let (sk_rec, pk_rec) = turunkan_sk_dan_pk_x25519(&entropi)?;

    let priv_key = PrivateKey::from_private_key(&X25519, &sk_rec[..])
        .map_err(|_| ErrorPemulihan::Kripto("gagal memuat kunci privat pemulihan".to_owned()))?;
    let peer = UnparsedPublicKey::new(&X25519, &eph_pub);
    let shared_dek = aws_lc_rs::agreement::agree(&priv_key, peer, (), |shared| {
        Ok(kunci_dek_cadangan(shared, &eph_pub, &pk_rec))
    })
    .map_err(|_| ErrorPemulihan::CadanganRusak("Gagal membuka kunci cadangan.".to_owned()))?;

    let unbound = UnboundKey::new(&AES_256_GCM, &*shared_dek)
        .map_err(|_| ErrorPemulihan::Kripto("gagal bentuk kunci dekripsi".to_owned()))?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut buf = berkas[PANJANG_HEADER_CADANGAN..].to_vec();
    let plain = key
        .open_in_place(nonce, Aad::from(header), &mut buf)
        .map_err(|_| {
            ErrorPemulihan::CadanganRusak(
                "Kode Pemulihan salah atau file cadangan sudah diubah.".to_owned(),
            )
        })?;
    serde_json::from_slice(plain)
        .map_err(|_| ErrorPemulihan::CadanganRusak("Isi cadangan tidak valid.".to_owned()))
}

/// Memulihkan file cadangan ke DB aplikasi yang masih kosong (atomik).
pub fn pulihkan_cadangan_ke_db_kosong(
    db: &mut Database,
    tiket: TiketAksi<PemulihanKode>,
    berkas: &[u8],
    kode_pemulihan: &str,
    sekarang_ms: i64,
) -> Result<(MuatanCadangan, String), ErrorPemulihan> {
    let _ = tiket;
    let muatan = buka_cadangan_terenkripsi(berkas, kode_pemulihan)?;
    let jumlah_user: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM app_user", [], |r| r.get(0))
        .map_err(|e| ErrorPemulihan::Database(format!("gagal cek user kosong: {e}")))?;
    let jumlah_produk: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0))
        .map_err(|e| ErrorPemulihan::Database(format!("gagal cek DB kosong: {e}")))?;
    let jumlah_sale: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM sale", [], |r| r.get(0))
        .map_err(|e| ErrorPemulihan::Database(format!("gagal cek transaksi kosong: {e}")))?;
    if jumlah_user > 0 || jumlah_produk > 0 || jumlah_sale > 0 {
        return Err(ErrorPemulihan::DbTidakKosong);
    }

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal transaksi pulih: {e}")))?;
    if !muatan.tables.is_empty() {
        crate::cadangan_tabel::pulihkan_snapshot_semua_tabel_tx(
            &tx,
            &muatan.tables,
            true,
            sekarang_ms,
        )?;
    } else {
        for p in &muatan.products {
            tx.execute(
                "INSERT INTO product (product_id, sku, name, category, avatar_symbol, active, min_stock_milli, local_pending_sync)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                params![
                    p.product_id.as_slice(),
                    p.sku,
                    p.name,
                    p.category,
                    p.avatar_symbol,
                    p.active,
                    p.min_stock_milli
                ],
            )
            .map_err(|e| ErrorPemulihan::Database(format!("gagal pulih produk: {e}")))?;
        }
        for u in &muatan.units {
            tx.execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, wholesale_price_rp, is_base, active, allow_fraction, local_pending_sync)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1)",
                params![
                    u.unit_id.as_slice(),
                    u.product_id.as_slice(),
                    u.unit_name,
                    u.conversion_milli,
                    u.barcode,
                    u.sell_price_rp,
                    u.wholesale_price_rp,
                    u.is_base,
                    u.active,
                    u.allow_fraction
                ],
            )
            .map_err(|e| ErrorPemulihan::Database(format!("gagal pulih satuan: {e}")))?;
        }
    }
    catat_audit_tx(
        &tx,
        "restore_ok",
        "Cadangan penuh ATABKP02 dipulihkan ke DB kosong (device_id baru, next_seq = 1)",
        sekarang_ms,
    )?;
    tx.commit()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal commit pulih: {e}")))?;

    Ok((muatan, PESAN_SETELAH_PAKAI_KODE.to_owned()))
}

/// Mengatur ulang PIN owner dengan Kode Pemulihan (dibatasi 5 percobaan + audit log).
pub fn reset_pin_dengan_kode_pemulihan(
    db: &mut Database,
    tiket: TiketAksi<PemulihanKode>,
    owner_user_id: [u8; 16],
    kode_pemulihan: &str,
    pin_baru: &str,
    sekarang_ms: i64,
) -> Result<String, ErrorPemulihan> {
    let _ = tiket;
    let pin_hash_baru = buat_hash_pin(pin_baru)
        .map_err(|e| ErrorPemulihan::KodeTidakValid(format!("PIN baru tidak valid: {e}")))?;

    let state: Option<(String, i64, i64)> = db
        .conn()
        .query_row(
            "SELECT recovery_code_hash, failed_tries, locked_until_ms
             FROM recovery_key_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal baca state pemulihan: {e}")))?;
    let (hash_tersimpan, failed_tries, locked_until_ms) =
        state.ok_or(ErrorPemulihan::BelumDiterbitkan)?;

    if locked_until_ms > sekarang_ms {
        return Err(ErrorPemulihan::Terkunci(
            "Terlalu banyak percobaan Kode Pemulihan salah. Coba lagi nanti.".to_owned(),
        ));
    }

    let entropi_res = urai_dan_cek_kode_pemulihan(kode_pemulihan);
    let cocok = match entropi_res {
        Ok(entropi) => {
            let kanonik = kanonik_kode_dari_entropi(&entropi);
            verifikasi_kode_argon2(&kanonik, &hash_tersimpan)?
        }
        Err(_) => false,
    };

    if !cocok {
        let gagal_baru = failed_tries.saturating_add(1);
        let kunci_sampai = if gagal_baru >= MAKS_PERCOBAAN_PEMULIHAN {
            sekarang_ms.saturating_add(DURASI_KUNCI_PEMULIHAN_MS)
        } else {
            0
        };
        let tx = db
            .conn_mut()
            .transaction()
            .map_err(|e| ErrorPemulihan::Database(format!("gagal transaksi catat gagal: {e}")))?;
        tx.execute(
            "UPDATE recovery_key_state SET failed_tries = ?1, locked_until_ms = ?2 WHERE one = 1",
            params![gagal_baru, kunci_sampai],
        )
        .map_err(|e| ErrorPemulihan::Database(format!("gagal update failed_tries: {e}")))?;
        let event = if kunci_sampai > 0 {
            "reset_locked"
        } else {
            "reset_fail"
        };
        catat_audit_tx(
            &tx,
            event,
            "Kode Pemulihan salah saat reset PIN",
            sekarang_ms,
        )?;
        tx.commit()
            .map_err(|e| ErrorPemulihan::Database(format!("gagal commit gagal reset: {e}")))?;
        return Err(ErrorPemulihan::KodeTidakValid(
            "Kode Pemulihan salah.".to_owned(),
        ));
    }

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal transaksi reset PIN: {e}")))?;
    let diubah = tx
        .execute(
            "UPDATE app_user SET pin_hash = ?1, failed_tries = 0, locked_until = NULL
             WHERE user_id = ?2 AND role = 'owner' AND active = 1",
            params![pin_hash_baru, owner_user_id.as_slice()],
        )
        .map_err(|e| ErrorPemulihan::Database(format!("gagal update pin_hash: {e}")))?;
    if diubah == 0 {
        return Err(ErrorPemulihan::KodeTidakValid(
            "Akun owner aktif tidak ditemukan.".to_owned(),
        ));
    }
    tx.execute(
        "UPDATE recovery_key_state
         SET failed_tries = 0, locked_until_ms = 0, needs_rotation = 1
         WHERE one = 1",
        [],
    )
    .map_err(|e| ErrorPemulihan::Database(format!("gagal tandai needs_rotation: {e}")))?;
    catat_audit_tx(
        &tx,
        "reset_ok",
        "PIN owner direset dengan Kode Pemulihan",
        sekarang_ms,
    )?;
    tx.commit()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal commit reset PIN: {e}")))?;

    // Pastikan verifikasi_pin bisa dipakai kembali (no unused warning).
    let _ = verifikasi_pin;
    Ok(PESAN_SETELAH_PAKAI_KODE.to_owned())
}

/// Mengembalikan pesan pengingat bila owner belum pernah mencadangkan atau sudah > 7 hari.
pub fn pengingat_cadangan(
    db: &Database,
    sekarang_ms: i64,
) -> Result<Option<String>, ErrorPemulihan> {
    let opt: Option<(Option<i64>, i64)> = db
        .conn()
        .query_row(
            "SELECT last_backup_at_ms, needs_rotation FROM recovery_key_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal cek pengingat cadangan: {e}")))?;
    match opt {
        None => Ok(Some(
            "Terbitkan Kode Pemulihan dan buat cadangan pertama agar data toko aman bila HP hilang."
                .to_owned(),
        )),
        Some((_, 1)) => Ok(Some(PESAN_SETELAH_PAKAI_KODE.to_owned())),
        Some((None, _)) => Ok(Some(
            "Anda belum pernah membuat file cadangan terenkripsi. Segera buat cadangan sekarang."
                .to_owned(),
        )),
        Some((Some(last_ms), _))
            if sekarang_ms.saturating_sub(last_ms) >= BATAS_PENGINGAT_CADANGAN_MS =>
        {
            Ok(Some(
                "Sudah lebih dari 7 hari sejak cadangan terakhir. Segera buat cadangan baru."
                    .to_owned(),
            ))
        }
        Some(_) => Ok(None),
    }
}
