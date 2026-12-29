//! Penyimpanan/rotasi kunci privat server, verifikasi tanda tangan Ed25519
//! atas kunci publik server, dan `SesiPemilik` dengan *idle lock* + penguncian jam mundur.

use ed25519_dalek::{Signature, VerifyingKey};
use zeroize::Zeroizing;

use crate::enkripsi_offline::{
    AmplopTerenkripsi, ErrorEnkripsi, KonteksAad, KunciPrivatServer, KunciPublikServer,
    dekripsi_nominal_rupiah, enkripsi_nominal_rupiah,
};

/// Label domain tanda tangan Ed25519 v2 atas kunci publik enkripsi server (`RFC-0022`, `ADR-0044`).
pub const LABEL_TANDA_TANGAN_KUNCI_SERVER_V2: &[u8] = b"ata.server_enc_key.v2";

/// Representasi rahasia kunci privat server untuk disimpan di penyimpanan aman server
/// (berkas `0600` di luar repo & di luar database, `ADR-0044`).
///
/// Seluruh buffer rahasia dibersihkan otomatis dari memori saat `Drop`.
pub struct RahasiaKunciPrivatServer {
    enc_key_id: [u8; 16],
    x25519_priv: Zeroizing<[u8; 32]>,
    mlkem768_priv: Zeroizing<Vec<u8>>,
    mlkem768_pub: Vec<u8>,
}

impl RahasiaKunciPrivatServer {
    /// Membentuk paket rahasia kunci privat server.
    #[must_use]
    pub const fn baru(
        enc_key_id: [u8; 16],
        x25519_priv: Zeroizing<[u8; 32]>,
        mlkem768_priv: Zeroizing<Vec<u8>>,
        mlkem768_pub: Vec<u8>,
    ) -> Self {
        Self {
            enc_key_id,
            x25519_priv,
            mlkem768_priv,
            mlkem768_pub,
        }
    }

    /// ID kunci enkripsi server.
    #[must_use]
    pub const fn enc_key_id(&self) -> [u8; 16] {
        self.enc_key_id
    }

    /// Raw bytes kunci privat `X25519`.
    #[must_use]
    pub fn x25519_priv(&self) -> &[u8; 32] {
        &self.x25519_priv
    }

    /// Raw bytes kunci privat `ML-KEM-768`.
    #[must_use]
    pub fn mlkem768_priv(&self) -> &[u8] {
        &self.mlkem768_priv
    }

    /// Raw bytes kunci publik `ML-KEM-768`.
    #[must_use]
    pub fn mlkem768_pub(&self) -> &[u8] {
        &self.mlkem768_pub
    }
}

/// Kunci publik enkripsi server yang disertai tanda tangan Ed25519 v2 dari server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KunciPublikServerBertanda {
    /// ID tenant pemilik kunci ini (diikat di tanda tangan v2).
    pub tenant_id: [u8; 16],
    /// Suite algoritma yang diizinkan untuk kunci ini (`1` atau `2`, diikat di tanda tangan v2).
    pub alg_suite: u32,
    /// Kunci publik hibrida server.
    pub kunci_publik: KunciPublikServer,
    /// Tanda tangan Ed25519 atas [`Self::payload_tanda_tangan`].
    pub tanda_tangan_ed25519: [u8; 64],
}

impl KunciPublikServerBertanda {
    /// Membentuk urutan byte baku v2 yang ditandatangani server (`ata.server_enc_key.v2`).
    #[must_use]
    pub fn payload_tanda_tangan(
        tenant_id: &[u8; 16],
        alg_suite: u32,
        kunci_publik: &KunciPublikServer,
    ) -> Vec<u8> {
        let len_pub = u32::try_from(kunci_publik.mlkem768_pub.len()).unwrap_or(0);
        let mut out = Vec::with_capacity(
            LABEL_TANDA_TANGAN_KUNCI_SERVER_V2.len()
                + 16
                + 16
                + 4
                + 32
                + 4
                + kunci_publik.mlkem768_pub.len(),
        );
        out.extend_from_slice(LABEL_TANDA_TANGAN_KUNCI_SERVER_V2);
        out.extend_from_slice(tenant_id);
        out.extend_from_slice(&kunci_publik.enc_key_id);
        out.extend_from_slice(&alg_suite.to_le_bytes());
        out.extend_from_slice(&kunci_publik.x25519_pub);
        out.extend_from_slice(&len_pub.to_le_bytes());
        out.extend_from_slice(&kunci_publik.mlkem768_pub);
        out
    }

    /// Memverifikasi kecocokan `tenant_id`, `alg_suite`, dan tanda tangan Ed25519 ketat
    /// (`verify_strict`, menutup `BUG-0065`) memakai kunci publik verifikasi server terpercaya.
    pub fn verifikasi(
        &self,
        kunci_verifikasi_ed25519: &[u8; 32],
        tenant_id_diharapkan: &[u8; 16],
        alg_suite_diharapkan: u32,
    ) -> Result<(), ErrorEnkripsi> {
        if self.tenant_id != *tenant_id_diharapkan || self.alg_suite != alg_suite_diharapkan {
            return Err(ErrorEnkripsi::KunciTidakCocok);
        }
        let vk = VerifyingKey::from_bytes(kunci_verifikasi_ed25519)
            .map_err(|_| ErrorEnkripsi::KunciTidakValid)?;
        let sig = Signature::from_bytes(&self.tanda_tangan_ed25519);
        let payload =
            Self::payload_tanda_tangan(&self.tenant_id, self.alg_suite, &self.kunci_publik);
        vk.verify_strict(&payload, &sig)
            .map_err(|_| ErrorEnkripsi::TandaTanganTidakSah)
    }
}

/// Memverifikasi kecocokan `tenant_id`, `alg_suite`, dan tanda tangan Ed25519 v2 kunci publik
/// server terlebih dahulu, lalu mengenkripsi nominal Rupiah.
pub fn enkripsi_nominal_rupiah_terverifikasi(
    kunci_bertanda: &KunciPublikServerBertanda,
    kunci_verifikasi_ed25519: &[u8; 32],
    alg_suite: u32,
    aad: &KonteksAad,
    nominal_rp: i64,
) -> Result<AmplopTerenkripsi, ErrorEnkripsi> {
    kunci_bertanda.verifikasi(kunci_verifikasi_ed25519, &aad.tenant_id, alg_suite)?;
    enkripsi_nominal_rupiah(&kunci_bertanda.kunci_publik, alg_suite, aad, nominal_rp)
}

/// Pengelola rotasi kunci privat server (1 kunci aktif + daftar kunci pensiun masa transisi).
///
/// Saat kunci dirotasi, kunci lama dipindah ke `pensiun` agar antrean offline dari HP yang lama
/// tidak terhubung tetap bisa didekripsi.
pub struct RotasiKunciServer {
    aktif: KunciPrivatServer,
    pensiun: Vec<KunciPrivatServer>,
}

impl RotasiKunciServer {
    /// Membuat pengelola dengan satu kunci aktif awal.
    #[must_use]
    pub const fn baru(aktif: KunciPrivatServer) -> Self {
        Self {
            aktif,
            pensiun: Vec::new(),
        }
    }

    /// Kunci aktif yang dipakai untuk enkripsi baru.
    #[must_use]
    pub const fn aktif(&self) -> &KunciPrivatServer {
        &self.aktif
    }

    /// Memasang kunci aktif baru dan memindahkan kunci aktif lama ke daftar pensiun.
    pub fn rotasi(&mut self, kunci_baru: KunciPrivatServer) -> Result<(), ErrorEnkripsi> {
        if kunci_baru.enc_key_id == self.aktif.enc_key_id
            || self
                .pensiun
                .iter()
                .any(|k| k.enc_key_id == kunci_baru.enc_key_id)
        {
            return Err(ErrorEnkripsi::KunciTidakCocok);
        }
        let lama = core::mem::replace(&mut self.aktif, kunci_baru);
        self.pensiun.push(lama);
        Ok(())
    }

    /// Menghapus kunci pensiun sesudah masa transisi selesai (`zeroize` otomatis saat `Drop`).
    #[must_use]
    pub fn hapus_pensiun(&mut self, enc_key_id: [u8; 16]) -> bool {
        let sebelum = self.pensiun.len();
        self.pensiun.retain(|k| k.enc_key_id != enc_key_id);
        self.pensiun.len() < sebelum
    }

    /// Jumlah kunci pensiun yang masih disimpan.
    #[must_use]
    pub fn jumlah_pensiun(&self) -> usize {
        self.pensiun.len()
    }

    /// Mendekripsi amplop menggunakan kunci aktif atau salah satu kunci pensiun sesuai `enc_key_id`.
    pub fn dekripsi_nominal_rupiah(
        &self,
        amplop: &AmplopTerenkripsi,
        aad: &KonteksAad,
    ) -> Result<i64, ErrorEnkripsi> {
        if self.aktif.enc_key_id == amplop.enc_key_id {
            return dekripsi_nominal_rupiah(&self.aktif, amplop, aad);
        }
        let kunci = self
            .pensiun
            .iter()
            .find(|k| k.enc_key_id == amplop.enc_key_id)
            .ok_or(ErrorEnkripsi::KunciTidakDitemukan)?;
        dekripsi_nominal_rupiah(kunci, amplop, aad)
    }
}

/// Token sesi pemilik berumur pendek dengan *idle lock*.
///
/// **WAJIB memakai jam monotonik:** seluruh parameter `*_ms` harus berasal dari sumber monotonik
/// (`android.os.SystemClock.elapsedRealtime()` di Android, `std::time::Instant` di Rust/tes) —
/// **bukan** jam dinding (`System.currentTimeMillis()` / `SystemTime::now()`).
/// Sebagai pengaman tambahan (*fail-closed*), jika nilai yang masuk ternyata mundur di bawah
/// `terakhir_aktif_ms`, sesi langsung dikunci dan token dihapus dari memori (`zeroize`).
pub struct SesiPemilik {
    actor_user_id: [u8; 16],
    token: Option<Zeroizing<Vec<u8>>>,
    terakhir_aktif_ms: i64,
    batas_idle_ms: i64,
    kadaluarsa_ms: i64,
}

impl SesiPemilik {
    /// Membuat sesi pemilik aktif baru memakai stempel **jam monotonik** (`elapsedRealtime`).
    #[must_use]
    pub fn buka(
        actor_user_id: [u8; 16],
        token: Vec<u8>,
        sekarang_monotonik_ms: i64,
        batas_idle_ms: i64,
        umur_maks_ms: i64,
    ) -> Self {
        Self {
            actor_user_id,
            token: Some(Zeroizing::new(token)),
            terakhir_aktif_ms: sekarang_monotonik_ms,
            batas_idle_ms: batas_idle_ms.max(0),
            kadaluarsa_ms: sekarang_monotonik_ms.saturating_add(umur_maks_ms.max(0)),
        }
    }

    /// Mengambil ID pemilik sesi ini.
    #[must_use]
    pub const fn actor_user_id(&self) -> [u8; 16] {
        self.actor_user_id
    }

    /// Mengembalikan token bila sesi masih aktif, atau mengunci & menghapus token jika:
    /// - jam mundur (`sekarang_monotonik_ms < terakhir_aktif_ms`),
    /// - token sudah kedaluwarsa (`sekarang_monotonik_ms >= kadaluarsa_ms`), atau
    /// - melewati batas idle (`sekarang_monotonik_ms - terakhir_aktif_ms >= batas_idle_ms`).
    pub fn ambil_token(&mut self, sekarang_monotonik_ms: i64) -> Option<&[u8]> {
        let jam_mundur = sekarang_monotonik_ms < self.terakhir_aktif_ms;
        let habis_umur = sekarang_monotonik_ms >= self.kadaluarsa_ms;
        let idle_lewat =
            sekarang_monotonik_ms.saturating_sub(self.terakhir_aktif_ms) >= self.batas_idle_ms;
        if jam_mundur || habis_umur || idle_lewat {
            self.kunci();
            return None;
        }
        self.token.as_deref().map(Vec::as_slice)
    }

    /// Memperbarui waktu aktivitas (jam monotonik) bila sesi belum terkunci dan belum kedaluwarsa.
    pub fn sentuh(&mut self, sekarang_monotonik_ms: i64) -> bool {
        if self.ambil_token(sekarang_monotonik_ms).is_some() {
            self.terakhir_aktif_ms = sekarang_monotonik_ms;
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
