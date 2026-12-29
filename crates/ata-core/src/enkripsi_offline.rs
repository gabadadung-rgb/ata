//! Amplop enkripsi hibrida offline (`X25519` + `ML-KEM-768` + `HKDF-SHA256` + AEAD)
//! dan pengelolaan token sesi pemilik dengan *idle lock* (`RFC-0022`, `ADR-0042`, `ADR-0043`).
//!
//! Catatan keamanan:
//! - Memakai `aws-lc-rs = "=1.20.0"` tanpa pustaka AEAD baru.
//! - Kunci simetris dan plaintext sementara dibungkus `zeroize::Zeroizing` agar segera
//!   dibersihkan dari memori ketika keluar dari cakupan.
//! - Tidak menggunakan `unsafe`, `unwrap`, `expect`, maupun `panic!`.

use core::fmt;

use aws_lc_rs::aead::{AES_256_GCM, Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral};
use aws_lc_rs::hkdf::{HKDF_SHA256, Salt};
use aws_lc_rs::kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_768};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use zeroize::{Zeroize, Zeroizing};

/// ID algoritma: `X25519` + `ML-KEM-768` + `HKDF-SHA256` + `AES-256-GCM`.
pub const ALG_SUITE_X25519_MLKEM768_AES256GCM: u32 = 1;
/// ID algoritma: `X25519` + `ML-KEM-768` + `HKDF-SHA256` + `CHACHA20-POLY1305`.
pub const ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305: u32 = 2;

/// Label domain versi AAD sesuai `RFC-0022` bagian 7.
pub const LABEL_AAD_V1: &[u8] = b"ata.secret.aad.v1";
/// Label salt HKDF untuk penurunan kunci simetris sekali pakai.
pub const LABEL_HKDF_V1: &[u8] = b"ata.secret.hkdf.v1";
/// Panjang nonce AEAD (96-bit).
pub const PANJANG_NONCE: usize = 12;
/// Panjang plaintext nominal Rupiah (`i64` little-endian).
const PANJANG_NOMINAL_RP: usize = 8;

/// Jenis kesalahan operasi enkripsi offline dan sesi pemilik.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorEnkripsi {
    /// Nilai nominal harga beli atau harga setor tidak boleh negatif.
    NominalNegatif {
        /// Nilai yang ditolak.
        nilai: i64,
    },
    /// Nomor suite algoritma tidak didukung.
    AlgSuiteTidakDikenal {
        /// Nilai `alg_suite` yang ditolak.
        alg_suite: u32,
    },
    /// `enc_key_id` pada amplop tidak cocok dengan kunci privat yang dipakai.
    KunciTidakCocok,
    /// Byte kunci publik atau kunci privat tidak valid.
    KunciTidakValid,
    /// Nonce atau ciphertext tidak valid panjangnya.
    FormatAmplopTidakValid,
    /// Kegagalan internal kriptografi atau verifikasi tag AEAD/AAD gagal.
    KriptoGagal,
}

impl fmt::Display for ErrorEnkripsi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NominalNegatif { nilai } => {
                write!(f, "nominal sensitif tidak boleh negatif: {nilai}")
            }
            Self::AlgSuiteTidakDikenal { alg_suite } => {
                write!(f, "suite algoritma enkripsi tidak dikenal: {alg_suite}")
            }
            Self::KunciTidakCocok => write!(f, "enc_key_id amplop tidak cocok dengan kunci server"),
            Self::KunciTidakValid => write!(f, "format kunci enkripsi tidak valid"),
            Self::FormatAmplopTidakValid => write!(f, "format amplop terenkripsi tidak valid"),
            Self::KriptoGagal => write!(f, "operasi enkripsi/dekripsi atau verifikasi AAD gagal"),
        }
    }
}

impl std::error::Error for ErrorEnkripsi {}

/// Konteks AAD baku yang wajib mengikat setiap operasi AEAD (`RFC-0022` bag. 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KonteksAad {
    /// ID tenant (16 byte UUID).
    pub tenant_id: [u8; 16],
    /// ID perangkat pengirim (16 byte UUID).
    pub device_id: [u8; 16],
    /// ID perintah yang membawa amplop (16 byte UUID).
    pub command_id: [u8; 16],
    /// ID kunci publik enkripsi server (16 byte UUID).
    pub enc_key_id: [u8; 16],
    /// Nomor baris barang di dalam perintah.
    pub line_no: u32,
    /// ID produk terkait (16 byte UUID).
    pub product_id: [u8; 16],
}

impl KonteksAad {
    /// Mengubah konteks AAD menjadi urutan byte deterministik.
    #[must_use]
    pub fn ke_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(LABEL_AAD_V1.len() + 16 * 5 + 4);
        out.extend_from_slice(LABEL_AAD_V1);
        out.extend_from_slice(&self.tenant_id);
        out.extend_from_slice(&self.device_id);
        out.extend_from_slice(&self.command_id);
        out.extend_from_slice(&self.enc_key_id);
        out.extend_from_slice(&self.line_no.to_le_bytes());
        out.extend_from_slice(&self.product_id);
        out
    }
}

/// Kunci publik server untuk mengenkripsi `harga_beli` / `harga_setor` saat offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KunciPublikServer {
    /// ID kunci enkripsi server (16 byte UUID).
    pub enc_key_id: [u8; 16],
    /// Kunci publik `X25519` (32 byte).
    pub x25519_pub: [u8; 32],
    /// Kunci publik `ML-KEM-768` (`EncapsulationKey` raw bytes).
    pub mlkem768_pub: Vec<u8>,
}

/// Kunci privat server (hanya disimpan di server, tidak pernah dikirim ke HP).
pub struct KunciPrivatServer {
    /// ID kunci enkripsi server (16 byte UUID).
    enc_key_id: [u8; 16],
    /// Kunci privat `X25519` (raw scalar 32 byte, dibersihkan saat `Drop`).
    x25519_priv: Zeroizing<[u8; 32]>,
    /// Kunci privat `ML-KEM-768` (`DecapsulationKey` raw bytes, dibersihkan saat `Drop`).
    mlkem768_priv: Zeroizing<Vec<u8>>,
}

impl KunciPrivatServer {
    /// Menghasilkan pasangan kunci hibrida server baru untuk `enc_key_id` tertentu.
    pub fn buat_pasangan(enc_key_id: [u8; 16]) -> Result<(KunciPublikServer, Self), ErrorEnkripsi> {
        let rng = SystemRandom::new();

        let mut x25519_priv = Zeroizing::new([0u8; 32]);
        rng.fill(&mut *x25519_priv)
            .map_err(|_| ErrorEnkripsi::KriptoGagal)?;
        // Bangun public key X25519 dari scalar privat lewat PrivateKey X25519.
        let x25519_pub = turunkan_x25519_pub(&x25519_priv)?;

        let dk = DecapsulationKey::generate(&ML_KEM_768).map_err(|_| ErrorEnkripsi::KriptoGagal)?;
        let ek = dk
            .encapsulation_key()
            .map_err(|_| ErrorEnkripsi::KriptoGagal)?;
        let mlkem768_pub = ek
            .key_bytes()
            .map_err(|_| ErrorEnkripsi::KriptoGagal)?
            .as_ref()
            .to_vec();
        let mlkem768_priv = Zeroizing::new(
            dk.key_bytes()
                .map_err(|_| ErrorEnkripsi::KriptoGagal)?
                .as_ref()
                .to_vec(),
        );

        Ok((
            KunciPublikServer {
                enc_key_id,
                x25519_pub,
                mlkem768_pub,
            },
            Self {
                enc_key_id,
                x25519_priv,
                mlkem768_priv,
            },
        ))
    }

    /// Mengembalikan `enc_key_id` kunci privat ini.
    #[must_use]
    pub const fn enc_key_id(&self) -> [u8; 16] {
        self.enc_key_id
    }
}

/// Amplop terenkripsi yang disimpan di antrean HP dan dikirim ke server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmplopTerenkripsi {
    /// ID kunci server yang dipakai saat enkripsi.
    pub enc_key_id: [u8; 16],
    /// Suite algoritma (`ALG_SUITE_*`).
    pub alg_suite: u32,
    /// Kunci publik ephemeral `X25519` dari pengirim.
    pub x25519_ephemeral_pub: [u8; 32],
    /// Ciphertext enkapsulasi `ML-KEM-768`.
    pub mlkem_ciphertext: Vec<u8>,
    /// Nonce AEAD 12 byte (96-bit).
    pub nonce: [u8; PANJANG_NONCE],
    /// Ciphertext nominal Rupiah + tag autentikasi AEAD.
    pub ciphertext_and_tag: Vec<u8>,
}

fn pilih_alg_aead(alg_suite: u32) -> Result<&'static aws_lc_rs::aead::Algorithm, ErrorEnkripsi> {
    match alg_suite {
        ALG_SUITE_X25519_MLKEM768_AES256GCM => Ok(&AES_256_GCM),
        ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305 => Ok(&CHACHA20_POLY1305),
        _ => Err(ErrorEnkripsi::AlgSuiteTidakDikenal { alg_suite }),
    }
}

fn turunkan_x25519_pub(priv_bytes: &[u8; 32]) -> Result<[u8; 32], ErrorEnkripsi> {
    use aws_lc_rs::agreement::PrivateKey;
    let pk = PrivateKey::from_private_key(&X25519, priv_bytes)
        .map_err(|_| ErrorEnkripsi::KunciTidakValid)?;
    let pub_key = pk
        .compute_public_key()
        .map_err(|_| ErrorEnkripsi::KriptoGagal)?;
    let mut out = [0u8; 32];
    if pub_key.as_ref().len() != 32 {
        return Err(ErrorEnkripsi::KriptoGagal);
    }
    out.copy_from_slice(pub_key.as_ref());
    Ok(out)
}

fn turunkan_kunci_simetris(
    ss_x25519: &[u8],
    ss_mlkem: &[u8],
    aad_bytes: &[u8],
) -> Result<Zeroizing<[u8; 32]>, ErrorEnkripsi> {
    let mut ikm = Zeroizing::new(Vec::with_capacity(ss_x25519.len() + ss_mlkem.len()));
    ikm.extend_from_slice(ss_x25519);
    ikm.extend_from_slice(ss_mlkem);

    let salt = Salt::new(HKDF_SHA256, LABEL_HKDF_V1);
    let prk = salt.extract(&ikm);
    let mut key = Zeroizing::new([0u8; 32]);
    prk.expand(&[aad_bytes], HKDF_SHA256)
        .and_then(|okm| okm.fill(&mut *key))
        .map_err(|_| ErrorEnkripsi::KriptoGagal)?;
    Ok(key)
}

/// Mengenkripsi nominal Rupiah non-negatif (`harga_beli` / `harga_setor`) ke kunci publik server.
pub fn enkripsi_nominal_rupiah(
    kunci_publik: &KunciPublikServer,
    alg_suite: u32,
    aad: &KonteksAad,
    nominal_rp: i64,
) -> Result<AmplopTerenkripsi, ErrorEnkripsi> {
    if nominal_rp < 0 {
        return Err(ErrorEnkripsi::NominalNegatif { nilai: nominal_rp });
    }
    if kunci_publik.enc_key_id != aad.enc_key_id {
        return Err(ErrorEnkripsi::KunciTidakCocok);
    }
    let alg = pilih_alg_aead(alg_suite)?;
    let rng = SystemRandom::new();

    // 1. X25519 ephemeral agreement.
    let eph_priv =
        EphemeralPrivateKey::generate(&X25519, &rng).map_err(|_| ErrorEnkripsi::KriptoGagal)?;
    let eph_pub_bytes = eph_priv
        .compute_public_key()
        .map_err(|_| ErrorEnkripsi::KriptoGagal)?;
    let mut x25519_ephemeral_pub = [0u8; 32];
    if eph_pub_bytes.as_ref().len() != 32 {
        return Err(ErrorEnkripsi::KriptoGagal);
    }
    x25519_ephemeral_pub.copy_from_slice(eph_pub_bytes.as_ref());

    let peer_pub = UnparsedPublicKey::new(&X25519, &kunci_publik.x25519_pub);
    let ss_x25519 = agree_ephemeral(eph_priv, peer_pub, ErrorEnkripsi::KriptoGagal, |k| {
        Ok(Zeroizing::new(k.to_vec()))
    })?;

    // 2. ML-KEM-768 encapsulation.
    let ek = EncapsulationKey::new(&ML_KEM_768, &kunci_publik.mlkem768_pub)
        .map_err(|_| ErrorEnkripsi::KunciTidakValid)?;
    let (mlkem_ct, ss_mlkem_raw) = ek.encapsulate().map_err(|_| ErrorEnkripsi::KriptoGagal)?;
    let ss_mlkem = Zeroizing::new(ss_mlkem_raw.as_ref().to_vec());

    // 3. Turunkan kunci simetris unik sekali pakai lewat HKDF-SHA256.
    let aad_bytes = aad.ke_bytes();
    let sym_key = turunkan_kunci_simetris(&ss_x25519, &ss_mlkem, &aad_bytes)?;

    // 4. Enkripsi AEAD dengan nonce acak 96-bit dan AAD baku.
    let mut nonce = [0u8; PANJANG_NONCE];
    rng.fill(&mut nonce)
        .map_err(|_| ErrorEnkripsi::KriptoGagal)?;

    let unbound = UnboundKey::new(alg, &*sym_key).map_err(|_| ErrorEnkripsi::KriptoGagal)?;
    let aead_key = LessSafeKey::new(unbound);
    let mut buf = Zeroizing::new(nominal_rp.to_le_bytes().to_vec());
    aead_key
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(&aad_bytes),
            &mut *buf,
        )
        .map_err(|_| ErrorEnkripsi::KriptoGagal)?;

    Ok(AmplopTerenkripsi {
        enc_key_id: kunci_publik.enc_key_id,
        alg_suite,
        x25519_ephemeral_pub,
        mlkem_ciphertext: mlkem_ct.as_ref().to_vec(),
        nonce,
        ciphertext_and_tag: buf.to_vec(),
    })
}

/// Mendekripsi amplop terenkripsi menggunakan kunci privat server dan memverifikasi AAD.
pub fn dekripsi_nominal_rupiah(
    kunci_privat: &KunciPrivatServer,
    amplop: &AmplopTerenkripsi,
    aad: &KonteksAad,
) -> Result<i64, ErrorEnkripsi> {
    if amplop.enc_key_id != kunci_privat.enc_key_id || aad.enc_key_id != kunci_privat.enc_key_id {
        return Err(ErrorEnkripsi::KunciTidakCocok);
    }
    let alg = pilih_alg_aead(amplop.alg_suite)?;

    // 1. X25519 agreement dengan kunci privat server.
    let server_priv =
        aws_lc_rs::agreement::PrivateKey::from_private_key(&X25519, &*kunci_privat.x25519_priv)
            .map_err(|_| ErrorEnkripsi::KunciTidakValid)?;
    let peer_eph = UnparsedPublicKey::new(&X25519, &amplop.x25519_ephemeral_pub);
    let ss_x25519 =
        aws_lc_rs::agreement::agree(&server_priv, peer_eph, ErrorEnkripsi::KriptoGagal, |k| {
            Ok(Zeroizing::new(k.to_vec()))
        })?;

    // 2. ML-KEM-768 decapsulation.
    let dk = DecapsulationKey::new(&ML_KEM_768, &kunci_privat.mlkem768_priv)
        .map_err(|_| ErrorEnkripsi::KunciTidakValid)?;
    let ct = Ciphertext::from(amplop.mlkem_ciphertext.as_slice());
    let ss_mlkem_raw = dk.decapsulate(ct).map_err(|_| ErrorEnkripsi::KriptoGagal)?;
    let ss_mlkem = Zeroizing::new(ss_mlkem_raw.as_ref().to_vec());

    // 3. Turunkan ulang kunci simetris.
    let aad_bytes = aad.ke_bytes();
    let sym_key = turunkan_kunci_simetris(&ss_x25519, &ss_mlkem, &aad_bytes)?;

    // 4. Buka amplop AEAD dan verifikasi tag + AAD.
    let unbound = UnboundKey::new(alg, &*sym_key).map_err(|_| ErrorEnkripsi::KriptoGagal)?;
    let aead_key = LessSafeKey::new(unbound);
    let mut buf = Zeroizing::new(amplop.ciphertext_and_tag.clone());
    let plaintext = aead_key
        .open_in_place(
            Nonce::assume_unique_for_key(amplop.nonce),
            Aad::from(&aad_bytes),
            &mut buf,
        )
        .map_err(|_| ErrorEnkripsi::KriptoGagal)?;

    if plaintext.len() != PANJANG_NOMINAL_RP {
        return Err(ErrorEnkripsi::FormatAmplopTidakValid);
    }
    let mut raw = [0u8; PANJANG_NOMINAL_RP];
    raw.copy_from_slice(plaintext);
    let nilai = i64::from_le_bytes(raw);
    raw.zeroize();
    if nilai < 0 {
        return Err(ErrorEnkripsi::NominalNegatif { nilai });
    }
    Ok(nilai)
}

/// Token sesi pemilik berumur pendek dengan penguncian otomatis (*idle lock*).
pub struct SesiPemilik {
    actor_user_id: [u8; 16],
    token: Option<Zeroizing<Vec<u8>>>,
    terakhir_aktif_ms: i64,
    batas_idle_ms: i64,
    kadaluarsa_ms: i64,
}

impl SesiPemilik {
    /// Membuat sesi pemilik aktif baru.
    #[must_use]
    pub fn buka(
        actor_user_id: [u8; 16],
        token: Vec<u8>,
        sekarang_ms: i64,
        batas_idle_ms: i64,
        umur_maks_ms: i64,
    ) -> Self {
        Self {
            actor_user_id,
            token: Some(Zeroizing::new(token)),
            terakhir_aktif_ms: sekarang_ms,
            batas_idle_ms: batas_idle_ms.max(0),
            kadaluarsa_ms: sekarang_ms.saturating_add(umur_maks_ms.max(0)),
        }
    }

    /// Mengambil ID pemilik sesi ini.
    #[must_use]
    pub const fn actor_user_id(&self) -> [u8; 16] {
        self.actor_user_id
    }

    /// Mengembalikan token bila sesi masih aktif, atau mengunci & menghapus token jika idle/kedaluwarsa.
    pub fn ambil_token(&mut self, sekarang_ms: i64) -> Option<&[u8]> {
        let habis_umur = sekarang_ms >= self.kadaluarsa_ms;
        let idle_lewat = sekarang_ms.saturating_sub(self.terakhir_aktif_ms) >= self.batas_idle_ms;
        if habis_umur || idle_lewat {
            self.kunci();
            return None;
        }
        self.token.as_deref().map(Vec::as_slice)
    }

    /// Memperbarui waktu aktivitas bila sesi belum terkunci atau kedaluwarsa.
    pub fn sentuh(&mut self, sekarang_ms: i64) -> bool {
        if self.ambil_token(sekarang_ms).is_some() {
            self.terakhir_aktif_ms = sekarang_ms;
            true
        } else {
            false
        }
    }

    /// Mengunci layar pemilik secara manual dan menghapus token dari memori (`zeroize`).
    pub fn kunci(&mut self) {
        self.token = None;
    }

    /// Apakah sesi sedang terkunci.
    #[must_use]
    pub fn terkunci(&self) -> bool {
        self.token.is_none()
    }
}

impl Drop for SesiPemilik {
    fn drop(&mut self) {
        self.kunci();
    }
}
