//! Pemuatan dan penyimpanan berkas kunci privat server berizin `0600` (`ADR-0044`).
//!
//! Catatan keamanan:
//! - Berkas disimpan di luar repo git dan di luar database PostgreSQL.
//! - Lokasi berkas ditentukan lewat environment variable:
//!   - [`ENV_ENC_KEYS_FILE`] (`ATA_SERVER_ENC_KEYS_FILE`): daftar kunci privat `X25519`/`ML-KEM-768`.
//!   - [`ENV_ED25519_SEED_FILE`] (`ATA_SERVER_ED25519_SEED_FILE`): *seed* Ed25519 (32 byte).
//! - Pada sistem Unix/Linux, server **menolak start** jika berkas adalah *symlink* atau
//!   memiliki izin lebih longgar dari `0600` (`mode & 0o077 != 0`).
//! - Seluruh byte rahasia yang dimuat ke memori dibungkus `zeroize::Zeroizing`.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use ata_core::enkripsi_offline::{ErrorEnkripsi, KunciPrivatServer, RahasiaKunciPrivatServer};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use zeroize::Zeroizing;

/// Environment variable berisi path berkas kunci privat `X25519`/`ML-KEM-768`.
pub const ENV_ENC_KEYS_FILE: &str = "ATA_SERVER_ENC_KEYS_FILE";
/// Environment variable berisi path berkas *seed* Ed25519 (32 byte).
pub const ENV_ED25519_SEED_FILE: &str = "ATA_SERVER_ED25519_SEED_FILE";

const MAGIC_BERKAS_KUNCI: &[u8; 8] = b"ATAENCK1";
const BATAS_MAKS_KUNCI_PER_BERKAS: usize = 1_024;
const BATAS_MAKS_BLOB_KEM: usize = 16_384;

/// Hasil pemuatan pasangan berkas kunci server saat startup (`ADR-0044`).
///
/// Implementasi `Debug` sengaja menyembunyikan seluruh kunci privat dan seed agar
/// tidak mungkin bocor ke log.
pub struct KonfigKunciServer {
    /// Kunci privat enkripsi `X25519`/`ML-KEM-768` (aktif & pensiun).
    pub kunci_privat: Vec<KunciPrivatServer>,
    /// *Seed* Ed25519 (32 byte) milik server untuk menandatangani kunci publik v2.
    pub seed_ed25519: Zeroizing<[u8; 32]>,
    /// Kunci verifikasi publik Ed25519 (32 byte, *trust anchor* aman dikirim ke HP).
    pub verify_key_ed25519: [u8; 32],
}

impl core::fmt::Debug for KonfigKunciServer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("KonfigKunciServer")
            .field("jumlah_kunci_privat", &self.kunci_privat.len())
            .field("seed_ed25519", &"[disembunyikan]")
            .field("verify_key_ed25519", &"[publik 32 byte]")
            .finish()
    }
}

/// Memuat dan memvalidasi pasangan path berkas kunci server dari environment variable:
/// - Keduanya kosong/tidak diisi -> `Ok(None)` (server tetap jalan, fitur mati).
/// - Hanya salah satu yang diisi -> `Err(...)` (server menolak start).
/// - Berkas rusak, symlink, atau izin lebih longgar dari `0600` -> `Err(...)`.
pub fn muat_konfig_kunci_dari_env(
    enc_keys_raw: Option<&str>,
    ed25519_seed_raw: Option<&str>,
) -> Result<Option<KonfigKunciServer>, String> {
    let enc_opt = enc_keys_raw.map(str::trim).filter(|s| !s.is_empty());
    let seed_opt = ed25519_seed_raw.map(str::trim).filter(|s| !s.is_empty());

    match (enc_opt, seed_opt) {
        (None, None) => Ok(None),
        (Some(_), None) => Err(format!(
            "konfigurasi tidak lengkap: {ENV_ENC_KEYS_FILE} diisi tetapi {ENV_ED25519_SEED_FILE} kosong"
        )),
        (None, Some(_)) => Err(format!(
            "konfigurasi tidak lengkap: {ENV_ED25519_SEED_FILE} diisi tetapi {ENV_ENC_KEYS_FILE} kosong"
        )),
        (Some(enc_path), Some(seed_path)) => {
            let kunci_privat = muat_kunci_privat_dari_file(Path::new(enc_path))?;
            let seed_ed25519 = muat_seed_ed25519_dari_file(Path::new(seed_path))?;
            let verify_key_ed25519 = kunci_verifikasi_dari_seed(&seed_ed25519)
                .map_err(|e| format!("gagal menurunkan kunci verifikasi publik Ed25519: {e}"))?;
            Ok(Some(KonfigKunciServer {
                kunci_privat,
                seed_ed25519,
                verify_key_ed25519,
            }))
        }
    }
}

/// Memastikan berkas bukan symlink dan (pada Unix) tidak boleh dibaca/tulis oleh group atau other.
pub fn cek_izin_file_0600(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        format!(
            "gagal membaca metadata berkas kunci {}: {e}",
            path.display()
        )
    })?;
    if !meta.file_type().is_file() {
        return Err(format!(
            "berkas kunci {} harus berupa file biasa (bukan symlink/folder)",
            path.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(format!(
                "izin berkas kunci {} terlalu longgar ({mode:o}); wajib 0600",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Membuka/membuat berkas baru dengan izin ketat `0600` di Unix.
fn buat_file_0600(path: &Path) -> Result<fs::File, String> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts
        .open(path)
        .map_err(|e| format!("gagal membuat berkas kunci {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o600);
        fs::set_permissions(path, perms)
            .map_err(|e| format!("gagal mengatur izin 0600 pada {}: {e}", path.display()))?;
    }
    Ok(file)
}

/// Menyimpan *seed* Ed25519 (32 byte) ke berkas berizin `0600`.
pub fn simpan_seed_ed25519_0600(path: &Path, seed: &[u8; 32]) -> Result<(), String> {
    let mut file = buat_file_0600(path)?;
    file.write_all(seed)
        .map_err(|e| format!("gagal menulis seed Ed25519 ke {}: {e}", path.display()))?;
    file.sync_all().map_err(|e| {
        format!(
            "gagal sinkronisasi disk seed Ed25519 {}: {e}",
            path.display()
        )
    })?;
    Ok(())
}

/// Memuat *seed* Ed25519 (32 byte) dari berkas berizin `0600`.
pub fn muat_seed_ed25519_dari_file(path: &Path) -> Result<Zeroizing<[u8; 32]>, String> {
    cek_izin_file_0600(path)?;
    let isi = Zeroizing::new(
        fs::read(path)
            .map_err(|e| format!("gagal membaca seed Ed25519 {}: {e}", path.display()))?,
    );
    if isi.len() != 32 {
        return Err(format!(
            "panjang seed Ed25519 pada {} wajib 32 byte (ditemukan {})",
            path.display(),
            isi.len()
        ));
    }
    let mut seed = Zeroizing::new([0u8; 32]);
    seed.copy_from_slice(&isi);
    Ok(seed)
}

/// Menurunkan kunci verifikasi publik Ed25519 (32 byte, *trust anchor*) dari *seed* server.
pub fn kunci_verifikasi_dari_seed(seed: &[u8; 32]) -> Result<[u8; 32], ErrorEnkripsi> {
    let kp =
        Ed25519KeyPair::from_seed_unchecked(seed).map_err(|_| ErrorEnkripsi::KunciTidakValid)?;
    let pk = kp.public_key().as_ref();
    if pk.len() != 32 {
        return Err(ErrorEnkripsi::KriptoGagal);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(pk);
    Ok(out)
}

/// Menyimpan daftar kunci privat `X25519`/`ML-KEM-768` ke berkas biner berizin `0600`.
pub fn simpan_kunci_privat_0600(path: &Path, daftar: &[KunciPrivatServer]) -> Result<(), String> {
    if daftar.is_empty() || daftar.len() > BATAS_MAKS_KUNCI_PER_BERKAS {
        return Err(format!(
            "jumlah kunci wajib antara 1 dan {BATAS_MAKS_KUNCI_PER_BERKAS}"
        ));
    }
    let mut buf = Zeroizing::new(Vec::new());
    buf.extend_from_slice(MAGIC_BERKAS_KUNCI);
    let jumlah_u32 =
        u32::try_from(daftar.len()).map_err(|_| "jumlah kunci melebihi batas u32".to_owned())?;
    buf.extend_from_slice(&jumlah_u32.to_le_bytes());

    let mut id_terlihat = HashSet::with_capacity(daftar.len());
    for kunci in daftar {
        let rahasia = kunci.ekspor_rahasia();
        if !id_terlihat.insert(rahasia.enc_key_id()) {
            return Err("enc_key_id duplikat tidak boleh disimpan dalam satu berkas".to_owned());
        }
        let len_priv = u32::try_from(rahasia.mlkem768_priv().len())
            .map_err(|_| "panjang mlkem768_priv melebihi batas u32".to_owned())?;
        let len_pub = u32::try_from(rahasia.mlkem768_pub().len())
            .map_err(|_| "panjang mlkem768_pub melebihi batas u32".to_owned())?;
        buf.extend_from_slice(&rahasia.enc_key_id());
        buf.extend_from_slice(rahasia.x25519_priv());
        buf.extend_from_slice(&len_priv.to_le_bytes());
        buf.extend_from_slice(rahasia.mlkem768_priv());
        buf.extend_from_slice(&len_pub.to_le_bytes());
        buf.extend_from_slice(rahasia.mlkem768_pub());
    }

    let mut file = buat_file_0600(path)?;
    file.write_all(&buf)
        .map_err(|e| format!("gagal menulis berkas kunci {}: {e}", path.display()))?;
    file.sync_all().map_err(|e| {
        format!(
            "gagal sinkronisasi disk berkas kunci {}: {e}",
            path.display()
        )
    })?;
    Ok(())
}

/// Memuat daftar kunci privat `X25519`/`ML-KEM-768` dari berkas berizin `0600`.
pub fn muat_kunci_privat_dari_file(path: &Path) -> Result<Vec<KunciPrivatServer>, String> {
    cek_izin_file_0600(path)?;
    let isi = Zeroizing::new(
        fs::read(path)
            .map_err(|e| format!("gagal membaca berkas kunci {}: {e}", path.display()))?,
    );
    if isi.len() < 12 || &isi[0..8] != MAGIC_BERKAS_KUNCI {
        return Err(format!(
            "format berkas kunci {} tidak valid",
            path.display()
        ));
    }
    let jumlah = u32::from_le_bytes([isi[8], isi[9], isi[10], isi[11]]) as usize;
    if jumlah == 0 || jumlah > BATAS_MAKS_KUNCI_PER_BERKAS {
        return Err(format!(
            "jumlah kunci di {} tidak valid: {jumlah}",
            path.display()
        ));
    }

    let mut pos: usize = 12;
    let mut hasil = Vec::with_capacity(jumlah);
    let mut id_terlihat = HashSet::with_capacity(jumlah);

    for _ in 0..jumlah {
        let enc_key_id = baca_tetap::<16>(&isi, &mut pos, "enc_key_id")?;
        if !id_terlihat.insert(enc_key_id) {
            return Err("berkas kunci memuat enc_key_id duplikat".to_owned());
        }
        let x25519_priv = Zeroizing::new(baca_tetap::<32>(&isi, &mut pos, "x25519_priv")?);
        let mlkem_priv = Zeroizing::new(baca_blob(&isi, &mut pos, "mlkem768_priv")?);
        let mlkem_pub = baca_blob(&isi, &mut pos, "mlkem768_pub")?;
        let rahasia =
            RahasiaKunciPrivatServer::baru(enc_key_id, x25519_priv, mlkem_priv, mlkem_pub);
        let kunci = KunciPrivatServer::muat_dari_rahasia(&rahasia)
            .map_err(|e| format!("kunci privat pada berkas tidak valid: {e}"))?;
        hasil.push(kunci);
    }

    if pos != isi.len() {
        return Err("berkas kunci memiliki byte sisa tidak dikenal".to_owned());
    }
    Ok(hasil)
}

fn baca_tetap<const N: usize>(buf: &[u8], pos: &mut usize, nama: &str) -> Result<[u8; N], String> {
    let akhir = pos
        .checked_add(N)
        .ok_or_else(|| format!("overflow saat membaca {nama}"))?;
    let irisan = buf
        .get(*pos..akhir)
        .ok_or_else(|| format!("berkas kunci terpotong saat membaca {nama}"))?;
    let mut out = [0u8; N];
    out.copy_from_slice(irisan);
    *pos = akhir;
    Ok(out)
}

fn baca_blob(buf: &[u8], pos: &mut usize, nama: &str) -> Result<Vec<u8>, String> {
    let len_bytes = baca_tetap::<4>(buf, pos, nama)?;
    let len = u32::from_le_bytes(len_bytes) as usize;
    if len == 0 || len > BATAS_MAKS_BLOB_KEM {
        return Err(format!("panjang {nama} tidak valid: {len}"));
    }
    let akhir = pos
        .checked_add(len)
        .ok_or_else(|| format!("overflow saat membaca {nama}"))?;
    let irisan = buf
        .get(*pos..akhir)
        .ok_or_else(|| format!("berkas kunci terpotong saat membaca {nama}"))?;
    *pos = akhir;
    Ok(irisan.to_vec())
}
