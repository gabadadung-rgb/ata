//! PR 5: Margin owner dengan amplop kedua (`X25519` + `blake3::derive_key` + `AES-256-GCM`
//! dari `aws-lc-rs`) sesuai `ADR-0055`.
//!
//! - Karyawan dengan izin `isi_harga_beli` hanya memakai `owner_pubkey_x25519` (write-only)
//!   sehingga dapat mengisi harga beli tanpa pernah bisa membaca angka lama maupun baru.
//! - Kunci privat owner **tidak pernah disimpan polos** di disk: dibungkus gabungan
//!   KEK Android Keystore dan kunci turunan `Argon2id` dari PIN owner.
//! - Mengganti PIN owner membungkus ulang kunci privat secara atomik.
//! - Harga beli lama tanpa amplop kedua dikembalikan sebagai `StatusMarginOwner::BelumBisaDibaca`
//!   (`"belum bisa dibaca"`).

use core::fmt;

use argon2::Argon2;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{
    EphemeralPrivateKey, PrivateKey, UnparsedPublicKey, X25519, agree_ephemeral,
};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use zeroize::Zeroizing;

use crate::db::Database;
use crate::otorisasi::{TambahBarang, TiketAksi};
use crate::perintah::PANJANG_ID;

const AAD_WRAP_KEY: &[u8] = b"ata-owner-margin-wrap-v1";
const AAD_AMPLOP_OWNER: &[u8] = b"ata-harga-beli-owner-env-v1";

/// Pesan resmi saat barang lama belum memiliki amplop kedua margin owner.
pub const PESAN_BELUM_BISA_DIBACA: &str = "belum bisa dibaca";

/// Kesalahan pengelolaan kunci dan amplop kedua margin owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorMarginOwner {
    BelumDisiapkan,
    SudahDisiapkan,
    KekTidakValid,
    PinSalahAtauKunciRusak,
    AmplopRusak,
    HargaTidakValid(String),
    Kripto(String),
    Database(String),
}

impl fmt::Display for ErrorMarginOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BelumDisiapkan => {
                f.write_str("Kunci margin owner belum disiapkan pada perangkat ini.")
            }
            Self::SudahDisiapkan => f.write_str("Kunci margin owner sudah pernah disiapkan."),
            Self::KekTidakValid => {
                f.write_str("Kunci perangkat (Android Keystore KEK) wajib tepat 32 byte.")
            }
            Self::PinSalahAtauKunciRusak => {
                f.write_str("PIN owner salah, kunci perangkat tidak cocok, atau data kunci rusak.")
            }
            Self::AmplopRusak => {
                f.write_str("Amplop harga beli owner rusak atau tidak cocok konteksnya.")
            }
            Self::HargaTidakValid(m) => f.write_str(m),
            Self::Kripto(m) => write!(f, "Kesalahan kriptografi: {m}"),
            Self::Database(m) => write!(f, "Kesalahan database: {m}"),
        }
    }
}

impl std::error::Error for ErrorMarginOwner {}

/// Hasil pembacaan harga beli dan margin khusus owner setelah verifikasi PIN.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusMarginOwner {
    Tersedia {
        harga_beli_rp: i64,
        harga_jual_rp: i64,
        margin_rp: i64,
    },
    BelumBisaDibaca {
        keterangan: String,
    },
}

fn acak_bytes<const N: usize>() -> Result<[u8; N], ErrorMarginOwner> {
    let mut out = [0u8; N];
    SystemRandom::new()
        .fill(&mut out)
        .map_err(|_| ErrorMarginOwner::Kripto("gagal menghasilkan byte acak".to_owned()))?;
    Ok(out)
}

fn validasi_kek(kek_keystore: &[u8]) -> Result<&[u8; 32], ErrorMarginOwner> {
    kek_keystore
        .try_into()
        .map_err(|_| ErrorMarginOwner::KekTidakValid)
}

fn turunkan_kunci_bungkus(
    kek_keystore: &[u8; 32],
    pin_owner: &str,
    salt_pin: &[u8; 16],
) -> Result<Zeroizing<[u8; 32]>, ErrorMarginOwner> {
    let mut pin_key = Zeroizing::new([0u8; 32]);
    Argon2::default()
        .hash_password_into(pin_owner.as_bytes(), salt_pin, &mut *pin_key)
        .map_err(|e| ErrorMarginOwner::Kripto(format!("argon2id gagal: {e}")))?;
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(kek_keystore);
    ikm[32..].copy_from_slice(&*pin_key);
    let derived = blake3::derive_key("ata-owner-margin-wrap-v1", &*ikm);
    Ok(Zeroizing::new(derived))
}

fn enkripsi_aes_gcm(
    key_bytes: &[u8; 32],
    nonce_bytes: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, ErrorMarginOwner> {
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| ErrorMarginOwner::Kripto("gagal membuat kunci AES-256-GCM".to_owned()))?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(*nonce_bytes);
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::from(aad), &mut in_out)
        .map_err(|_| ErrorMarginOwner::Kripto("gagal mengenkripsi AES-256-GCM".to_owned()))?;
    Ok(in_out)
}

fn dekripsi_aes_gcm(
    key_bytes: &[u8; 32],
    nonce_bytes: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ErrorMarginOwner> {
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| ErrorMarginOwner::Kripto("gagal membuat kunci AES-256-GCM".to_owned()))?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(*nonce_bytes);
    let mut in_out = ciphertext.to_vec();
    let plain = key
        .open_in_place(nonce, Aad::from(aad), &mut in_out)
        .map_err(|_| ErrorMarginOwner::PinSalahAtauKunciRusak)?;
    let out = Zeroizing::new(plain.to_vec());
    Ok(out)
}

fn aad_amplop_produk(product_id: &[u8; PANJANG_ID], command_id: &[u8; PANJANG_ID]) -> Vec<u8> {
    let mut out = Vec::with_capacity(AAD_AMPLOP_OWNER.len() + PANJANG_ID * 2);
    out.extend_from_slice(AAD_AMPLOP_OWNER);
    out.extend_from_slice(product_id);
    out.extend_from_slice(command_id);
    out
}

/// Menyiapkan pasangan kunci `X25519` margin owner sekali per toko/perangkat.
/// Kunci privat hanya disimpan terbungkus oleh gabungan KEK Android Keystore dan PIN owner.
pub fn siapkan_kunci_margin_owner(
    db: &mut Database,
    tiket_owner: TiketAksi<TambahBarang>,
    kek_keystore: &[u8],
    pin_owner: &str,
    sekarang_ms: i64,
) -> Result<[u8; 32], ErrorMarginOwner> {
    let _ = tiket_owner;
    let kek = validasi_kek(kek_keystore)?;
    let sudah_ada: Option<i64> = db
        .conn()
        .query_row(
            "SELECT one FROM owner_margin_key_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    if sudah_ada.is_some() {
        return Err(ErrorMarginOwner::SudahDisiapkan);
    }

    let seed = Zeroizing::new(acak_bytes::<32>()?);
    let priv_key = PrivateKey::from_private_key(&X25519, &*seed)
        .map_err(|_| ErrorMarginOwner::Kripto("gagal membentuk kunci privat X25519".to_owned()))?;
    let pub_bytes: [u8; 32] = priv_key
        .compute_public_key()
        .map_err(|_| ErrorMarginOwner::Kripto("gagal menghitung kunci publik X25519".to_owned()))?
        .as_ref()
        .try_into()
        .map_err(|_| ErrorMarginOwner::Kripto("panjang kunci publik X25519 salah".to_owned()))?;

    let salt_pin = acak_bytes::<16>()?;
    let nonce = acak_bytes::<12>()?;
    let wrap_key = turunkan_kunci_bungkus(kek, pin_owner, &salt_pin)?;
    let wrapped = enkripsi_aes_gcm(&wrap_key, &nonce, AAD_WRAP_KEY, &*seed)?;

    let rec_pk: Option<Vec<u8>> = db
        .conn()
        .query_row(
            "SELECT recovery_pubkey_x25519 FROM recovery_key_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    let (rec_eph_pub, rec_nonce, rec_ct) = if let Some(pk_v) = rec_pk {
        let pk_r: [u8; 32] = pk_v.try_into().map_err(|_| {
            ErrorMarginOwner::Kripto("kunci publik pemulihan tidak valid".to_owned())
        })?;
        let (ep, rn, ct) = bungkus_seed_ke_pemulihan(&pk_r, &*seed)?;
        (Some(ep.to_vec()), Some(rn.to_vec()), Some(ct))
    } else {
        (None, None, None)
    };

    db.conn()
        .execute(
            "INSERT INTO owner_margin_key_state (
                one, owner_pubkey_x25519, wrapped_privkey_keystore_and_pin,
                salt_pin, nonce, created_at_ms, updated_at_ms,
                recovery_eph_pub, recovery_wrap_nonce, recovery_wrapped_privkey
             ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8)",
            params![
                &pub_bytes[..],
                wrapped,
                &salt_pin[..],
                &nonce[..],
                sekarang_ms,
                rec_eph_pub,
                rec_nonce,
                rec_ct,
            ],
        )
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    Ok(pub_bytes)
}

const AAD_RECOVERY_MARGIN_WRAP: &[u8] = b"ata-owner-margin-recovery-v1";

type AmplopPemulihanMargin = ([u8; 32], [u8; 12], Vec<u8>);

fn bungkus_seed_ke_pemulihan(
    pk_recovery: &[u8; 32],
    seed_priv: &[u8],
) -> Result<AmplopPemulihanMargin, ErrorMarginOwner> {
    let rng = SystemRandom::new();
    let eph = EphemeralPrivateKey::generate(&X25519, &rng).map_err(|_| {
        ErrorMarginOwner::Kripto("gagal buat ephemeral pemulihan margin".to_owned())
    })?;
    let eph_pub: [u8; 32] = eph
        .compute_public_key()
        .map_err(|_| ErrorMarginOwner::Kripto("gagal hitung eph_pub pemulihan margin".to_owned()))?
        .as_ref()
        .try_into()
        .map_err(|_| ErrorMarginOwner::Kripto("panjang eph_pub pemulihan salah".to_owned()))?;
    let peer = UnparsedPublicKey::new(&X25519, pk_recovery);
    let shared = agree_ephemeral(
        eph,
        peer,
        ErrorMarginOwner::Kripto("ecdh pemulihan margin gagal".to_owned()),
        |s| {
            Ok(Zeroizing::new(blake3::derive_key(
                "ata-owner-margin-recovery-v1",
                s,
            )))
        },
    )?;
    let nonce = acak_bytes::<12>()?;
    let ct = enkripsi_aes_gcm(&shared, &nonce, AAD_RECOVERY_MARGIN_WRAP, seed_priv)?;
    Ok((eph_pub, nonce, ct))
}

/// Membungkus ulang kunci privat margin owner secara atomik saat PIN owner diganti.
/// Bila PIN lama atau KEK salah, transaksi dibatalkan tanpa mengubah database.
pub fn bungkus_ulang_kunci_margin_ganti_pin(
    db: &mut Database,
    tiket_owner: TiketAksi<TambahBarang>,
    kek_keystore: &[u8],
    pin_lama: &str,
    pin_baru: &str,
    sekarang_ms: i64,
) -> Result<(), ErrorMarginOwner> {
    let _ = tiket_owner;
    let kek = validasi_kek(kek_keystore)?;
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;

    let baris: Option<(Vec<u8>, Vec<u8>, Vec<u8>)> = tx
        .query_row(
            "SELECT wrapped_privkey_keystore_and_pin, salt_pin, nonce
             FROM owner_margin_key_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    let (wrapped_lama, salt_vec, nonce_vec) = baris.ok_or(ErrorMarginOwner::BelumDisiapkan)?;
    let salt_lama: [u8; 16] = salt_vec
        .try_into()
        .map_err(|_| ErrorMarginOwner::PinSalahAtauKunciRusak)?;
    let nonce_lama: [u8; 12] = nonce_vec
        .try_into()
        .map_err(|_| ErrorMarginOwner::PinSalahAtauKunciRusak)?;

    let wrap_lama = turunkan_kunci_bungkus(kek, pin_lama, &salt_lama)?;
    let seed_priv = dekripsi_aes_gcm(&wrap_lama, &nonce_lama, AAD_WRAP_KEY, &wrapped_lama)?;
    if seed_priv.len() != 32 {
        return Err(ErrorMarginOwner::PinSalahAtauKunciRusak);
    }

    let salt_baru = acak_bytes::<16>()?;
    let nonce_baru = acak_bytes::<12>()?;
    let wrap_baru = turunkan_kunci_bungkus(kek, pin_baru, &salt_baru)?;
    let wrapped_baru = enkripsi_aes_gcm(&wrap_baru, &nonce_baru, AAD_WRAP_KEY, &seed_priv)?;

    tx.execute(
        "UPDATE owner_margin_key_state
         SET wrapped_privkey_keystore_and_pin = ?1, salt_pin = ?2, nonce = ?3, updated_at_ms = ?4
         WHERE one = 1",
        params![wrapped_baru, &salt_baru[..], &nonce_baru[..], sekarang_ms],
    )
    .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    tx.commit()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    Ok(())
}

/// Menyimpan amplop kedua `harga_beli` yang dienkripsi ke kunci publik owner (**write-only**).
/// Fungsi ini tidak pernah membaca kunci privat maupun amplop sebelumnya.
pub fn simpan_amplop_harga_beli_owner(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    product_id: [u8; PANJANG_ID],
    command_id: [u8; PANJANG_ID],
    harga_beli_rp: i64,
    sekarang_ms: i64,
) -> Result<(), ErrorMarginOwner> {
    let _ = tiket;
    if harga_beli_rp <= 0 {
        return Err(ErrorMarginOwner::HargaTidakValid(
            "Harga beli wajib lebih dari 0.".to_owned(),
        ));
    }
    let pk_vec: Option<Vec<u8>> = db
        .conn()
        .query_row(
            "SELECT owner_pubkey_x25519 FROM owner_margin_key_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    let pk_vec = pk_vec.ok_or(ErrorMarginOwner::BelumDisiapkan)?;
    let pk_owner: [u8; 32] = pk_vec
        .try_into()
        .map_err(|_| ErrorMarginOwner::Kripto("kunci publik owner tidak valid".to_owned()))?;

    let rng = SystemRandom::new();
    let eph_priv = EphemeralPrivateKey::generate(&X25519, &rng)
        .map_err(|_| ErrorMarginOwner::Kripto("gagal membuat kunci ephemeral X25519".to_owned()))?;
    let eph_pub: [u8; 32] = eph_priv
        .compute_public_key()
        .map_err(|_| {
            ErrorMarginOwner::Kripto("gagal menghitung kunci publik ephemeral".to_owned())
        })?
        .as_ref()
        .try_into()
        .map_err(|_| ErrorMarginOwner::Kripto("panjang kunci publik ephemeral salah".to_owned()))?;

    let peer = UnparsedPublicKey::new(&X25519, &pk_owner);
    let shared = agree_ephemeral(
        eph_priv,
        peer,
        ErrorMarginOwner::Kripto("ecdh gagal".to_owned()),
        |s| {
            Ok(Zeroizing::new(blake3::derive_key(
                "ata-harga-beli-owner-env-v1",
                s,
            )))
        },
    )?;

    let nonce = acak_bytes::<12>()?;
    let aad = aad_amplop_produk(&product_id, &command_id);
    let plain = Zeroizing::new(harga_beli_rp.to_le_bytes());
    let ciphertext = enkripsi_aes_gcm(&shared, &nonce, &aad, &*plain)?;

    db.conn()
        .execute(
            "INSERT INTO harga_beli_amplop_owner (
                product_id, command_id, eph_pub, nonce, ciphertext_and_tag, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                &product_id[..],
                &command_id[..],
                &eph_pub[..],
                &nonce[..],
                ciphertext,
                sekarang_ms
            ],
        )
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    Ok(())
}

/// Membuka amplop kedua `harga_beli` dan menghitung `margin` khusus untuk **owner**.
/// Barang lama tanpa amplop kedua dikembalikan sebagai `StatusMarginOwner::BelumBisaDibaca`.
pub fn baca_harga_beli_dan_margin_owner(
    db: &Database,
    tiket_owner: TiketAksi<TambahBarang>,
    kek_keystore: &[u8],
    pin_owner: &str,
    product_id: [u8; PANJANG_ID],
) -> Result<StatusMarginOwner, ErrorMarginOwner> {
    let _ = tiket_owner;
    let kek = validasi_kek(kek_keystore)?;

    type BarisAmplopOwner = (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>);
    let baris_amplop: Option<BarisAmplopOwner> = db
        .conn()
        .query_row(
            "SELECT command_id, eph_pub, nonce, ciphertext_and_tag
             FROM harga_beli_amplop_owner
             WHERE product_id = ?1
             ORDER BY id DESC
             LIMIT 1",
            [&product_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;

    let Some((cmd_vec, eph_vec, nonce_vec, ct)) = baris_amplop else {
        return Ok(StatusMarginOwner::BelumBisaDibaca {
            keterangan: PESAN_BELUM_BISA_DIBACA.to_owned(),
        });
    };

    let key_row: Option<(Vec<u8>, Vec<u8>, Vec<u8>)> = db
        .conn()
        .query_row(
            "SELECT wrapped_privkey_keystore_and_pin, salt_pin, nonce
             FROM owner_margin_key_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    let (wrapped, salt_vec, wrap_nonce_vec) = key_row.ok_or(ErrorMarginOwner::BelumDisiapkan)?;
    let salt: [u8; 16] = salt_vec
        .try_into()
        .map_err(|_| ErrorMarginOwner::PinSalahAtauKunciRusak)?;
    let wrap_nonce: [u8; 12] = wrap_nonce_vec
        .try_into()
        .map_err(|_| ErrorMarginOwner::PinSalahAtauKunciRusak)?;

    let wrap_key = turunkan_kunci_bungkus(kek, pin_owner, &salt)?;
    let seed_priv = dekripsi_aes_gcm(&wrap_key, &wrap_nonce, AAD_WRAP_KEY, &wrapped)?;
    if seed_priv.len() != 32 {
        return Err(ErrorMarginOwner::PinSalahAtauKunciRusak);
    }

    let command_id: [u8; PANJANG_ID] = cmd_vec
        .try_into()
        .map_err(|_| ErrorMarginOwner::AmplopRusak)?;
    let eph_pub: [u8; 32] = eph_vec
        .try_into()
        .map_err(|_| ErrorMarginOwner::AmplopRusak)?;
    let nonce: [u8; 12] = nonce_vec
        .try_into()
        .map_err(|_| ErrorMarginOwner::AmplopRusak)?;

    let priv_key = PrivateKey::from_private_key(&X25519, &seed_priv)
        .map_err(|_| ErrorMarginOwner::PinSalahAtauKunciRusak)?;
    let peer = UnparsedPublicKey::new(&X25519, &eph_pub);
    let shared = aws_lc_rs::agreement::agree(
        &priv_key,
        peer,
        ErrorMarginOwner::Kripto("ecdh gagal".to_owned()),
        |s| {
            Ok(Zeroizing::new(blake3::derive_key(
                "ata-harga-beli-owner-env-v1",
                s,
            )))
        },
    )?;

    let aad = aad_amplop_produk(&product_id, &command_id);
    let plain =
        dekripsi_aes_gcm(&shared, &nonce, &aad, &ct).map_err(|_| ErrorMarginOwner::AmplopRusak)?;
    let harga_beli_bytes: [u8; 8] = plain
        .as_slice()
        .try_into()
        .map_err(|_| ErrorMarginOwner::AmplopRusak)?;
    let harga_beli_rp = i64::from_le_bytes(harga_beli_bytes);

    let harga_jual_rp: i64 = db
        .conn()
        .query_row(
            "SELECT COALESCE(sell_price_rp, 0) FROM product_unit
             WHERE product_id = ?1 AND is_base = 1 LIMIT 1",
            [&product_id[..]],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?
        .unwrap_or(0);

    Ok(StatusMarginOwner::Tersedia {
        harga_beli_rp,
        harga_jual_rp,
        margin_rp: harga_jual_rp.saturating_sub(harga_beli_rp),
    })
}

/// Memeriksa apakah pasangan kunci margin owner sudah disiapkan pada perangkat ini.
pub fn status_kunci_margin_owner(db: &Database) -> Result<bool, ErrorMarginOwner> {
    let ada: Option<i64> = db
        .conn()
        .query_row(
            "SELECT one FROM owner_margin_key_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    Ok(ada.is_some())
}

/// Menyalin kunci privat margin owner ke slot terenkripsi kunci publik pemulihan.
pub fn salin_kunci_margin_untuk_pemulihan(
    db: &mut Database,
    tiket_owner: TiketAksi<TambahBarang>,
    kek_keystore: &[u8],
    pin_owner: &str,
) -> Result<(), ErrorMarginOwner> {
    let _ = tiket_owner;
    let kek = validasi_kek(kek_keystore)?;
    let rec_pk: Option<Vec<u8>> = db
        .conn()
        .query_row(
            "SELECT recovery_pubkey_x25519 FROM recovery_key_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    let pk_r: [u8; 32] = rec_pk
        .ok_or_else(|| ErrorMarginOwner::Kripto("Kode Pemulihan belum diterbitkan.".to_owned()))?
        .try_into()
        .map_err(|_| ErrorMarginOwner::Kripto("kunci publik pemulihan tidak valid".to_owned()))?;

    type BarisWrap = (Vec<u8>, Vec<u8>, Vec<u8>);
    let baris: Option<BarisWrap> = db
        .conn()
        .query_row(
            "SELECT wrapped_privkey_keystore_and_pin, salt_pin, nonce
             FROM owner_margin_key_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    let (wrapped, salt_v, nonce_v) = baris.ok_or(ErrorMarginOwner::BelumDisiapkan)?;
    let salt: [u8; 16] = salt_v
        .try_into()
        .map_err(|_| ErrorMarginOwner::PinSalahAtauKunciRusak)?;
    let nonce: [u8; 12] = nonce_v
        .try_into()
        .map_err(|_| ErrorMarginOwner::PinSalahAtauKunciRusak)?;

    let wrap_key = turunkan_kunci_bungkus(kek, pin_owner, &salt)?;
    let seed_priv = dekripsi_aes_gcm(&wrap_key, &nonce, AAD_WRAP_KEY, &wrapped)?;
    let (rec_eph, rec_nonce, rec_ct) = bungkus_seed_ke_pemulihan(&pk_r, &seed_priv)?;

    db.conn()
        .execute(
            "UPDATE owner_margin_key_state
             SET recovery_eph_pub = ?1, recovery_wrap_nonce = ?2, recovery_wrapped_privkey = ?3
             WHERE one = 1",
            params![&rec_eph[..], &rec_nonce[..], rec_ct],
        )
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    Ok(())
}

/// Membuka salinan kunci margin owner dengan **Kode Pemulihan** lalu membungkus ulang
/// secara atomik memakai `kek_keystore_baru` + `pin_baru` (untuk lupa PIN maupun HP baru).
pub fn pulihkan_kunci_margin_dengan_kode(
    db: &mut Database,
    tiket_pemulihan: TiketAksi<crate::otorisasi::PemulihanKode>,
    kode_pemulihan: &str,
    kek_keystore_baru: &[u8],
    pin_baru: &str,
    sekarang_ms: i64,
) -> Result<(), ErrorMarginOwner> {
    let _ = tiket_pemulihan;
    let kek = validasi_kek(kek_keystore_baru)?;
    let entropi = crate::kode_pemulihan::urai_dan_cek_kode_pemulihan(kode_pemulihan)
        .map_err(|e| ErrorMarginOwner::Kripto(e.to_string()))?;
    let (sk_rec, _pk_rec) = crate::kode_pemulihan::turunkan_sk_dan_pk_x25519(&entropi)
        .map_err(|e| ErrorMarginOwner::Kripto(e.to_string()))?;

    type BarisRec = (Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>);
    let baris: Option<BarisRec> = db
        .conn()
        .query_row(
            "SELECT recovery_eph_pub, recovery_wrap_nonce, recovery_wrapped_privkey
             FROM owner_margin_key_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    let Some((Some(eph_v), Some(rn_v), Some(ct))) = baris else {
        return Err(ErrorMarginOwner::BelumDisiapkan);
    };
    let eph_pub: [u8; 32] = eph_v
        .try_into()
        .map_err(|_| ErrorMarginOwner::AmplopRusak)?;
    let rec_nonce: [u8; 12] = rn_v.try_into().map_err(|_| ErrorMarginOwner::AmplopRusak)?;

    let priv_rec = PrivateKey::from_private_key(&X25519, &sk_rec[..])
        .map_err(|_| ErrorMarginOwner::Kripto("kunci pemulihan X25519 rusak".to_owned()))?;
    let peer = UnparsedPublicKey::new(&X25519, &eph_pub);
    let shared = aws_lc_rs::agreement::agree(
        &priv_rec,
        peer,
        ErrorMarginOwner::Kripto("ecdh buka pemulihan margin gagal".to_owned()),
        |s| {
            Ok(Zeroizing::new(blake3::derive_key(
                "ata-owner-margin-recovery-v1",
                s,
            )))
        },
    )?;
    let seed_priv = dekripsi_aes_gcm(&shared, &rec_nonce, AAD_RECOVERY_MARGIN_WRAP, &ct)?;

    let salt_baru = acak_bytes::<16>()?;
    let nonce_baru = acak_bytes::<12>()?;
    let wrap_baru = turunkan_kunci_bungkus(kek, pin_baru, &salt_baru)?;
    let wrapped_baru = enkripsi_aes_gcm(&wrap_baru, &nonce_baru, AAD_WRAP_KEY, &seed_priv)?;

    db.conn()
        .execute(
            "UPDATE owner_margin_key_state
             SET wrapped_privkey_keystore_and_pin = ?1, salt_pin = ?2, nonce = ?3, updated_at_ms = ?4
             WHERE one = 1",
            params![wrapped_baru, &salt_baru[..], &nonce_baru[..], sekarang_ms],
        )
        .map_err(|e| ErrorMarginOwner::Database(e.to_string()))?;
    Ok(())
}
