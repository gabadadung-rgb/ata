//! Sesi Kelola Barang 5 menit berbasis jam monotonik di `ata-core` (`ADR-0050`).
//!
//! Pemilik memasukkan PIN 6 digit sekali untuk membuka sesi kelola barang.
//! Sesi otomatis terkunci ketika:
//! - 5 menit diam (`300_000` ms) dihitung dengan jam monotonik (`boot_ms`).
//! - Jam monotonik mundur (*fail-closed*).
//! - Keluar dari menu `Barang`.
//! - Aplikasi masuk ke latar belakang (`ON_STOP` diteruskan Kotlin ke Rust).
//! - Pengguna logout.
//!
//! UI Kotlin **tidak** menjalankan timer sendiri; Kotlin hanya meneruskan peristiwa
//! dan merender status sesi yang dikembalikan Rust.

use crate::otorisasi::{ErrorOtorisasi, TambahBarang, TiketAksi};
use crate::perintah::PANJANG_ID;
use crate::sesi::{PenggunaAktif, Peran};

/// Batas waktu diam sesi Kelola Barang: 5 menit (300.000 ms) jam monotonik.
pub const BATAS_DIAM_KELOLA_BARANG_MS: i64 = 300_000;

/// Bukti internal bertipe bahwa `SesiKelolaBarang` sedang aktif dan valid.
/// Hanya dapat dibuat di dalam modul ini setelah pemeriksaan peran & jam monotonik.
pub(crate) struct BuktiSesiKelolaBarang {
    pub(crate) user_id: [u8; PANJANG_ID],
}

#[derive(Debug, Clone, Copy)]
struct SesiAktif {
    user_id: [u8; PANJANG_ID],
    terakhir_aktif_boot_ms: i64,
}

/// Penjaga sesi Kelola Barang di dalam `ata-core`.
#[derive(Debug, Default)]
pub struct SesiKelolaBarang {
    aktif: Option<SesiAktif>,
}

impl SesiKelolaBarang {
    /// Membuat penjaga sesi baru dalam keadaan terkunci.
    #[must_use]
    pub const fn baru() -> Self {
        Self { aktif: None }
    }

    /// Membuka sesi setelah PIN Pemilik berhasil diverifikasi oleh `otorisasi`.
    pub fn buka(
        &mut self,
        tiket: &TiketAksi<TambahBarang>,
        pengguna: &PenggunaAktif,
        sekarang_boot_ms: i64,
    ) -> Result<(), ErrorOtorisasi> {
        let _ = tiket;
        if pengguna.role != Peran::Owner || pengguna.hanya_tutup_shift {
            self.aktif = None;
            return Err(ErrorOtorisasi::PeranDitolak {
                diperlukan: Peran::Owner,
                aktual: pengguna.role,
            });
        }
        self.aktif = Some(SesiAktif {
            user_id: pengguna.user_id,
            terakhir_aktif_boot_ms: sekarang_boot_ms,
        });
        Ok(())
    }

    /// Mengunci sesi seketika (keluar menu, aplikasi ke latar, logout, atau kedaluwarsa).
    pub fn kunci(&mut self) {
        self.aktif = None;
    }

    /// Memeriksa apakah sesi masih aktif. Bila tidak valid/kedaluwarsa/jam mundur,
    /// sesi langsung dikunci (*fail-closed*).
    pub fn apakah_aktif(
        &mut self,
        pengguna: Option<&PenggunaAktif>,
        sekarang_boot_ms: i64,
    ) -> bool {
        let (Some(aktif), Some(p)) = (self.aktif, pengguna) else {
            self.aktif = None;
            return false;
        };
        if p.role != Peran::Owner || p.hanya_tutup_shift || p.user_id != aktif.user_id {
            self.aktif = None;
            return false;
        }
        // Jam monotonik mundur wajib dianggap tidak sah dan mengunci sesi.
        if sekarang_boot_ms < aktif.terakhir_aktif_boot_ms {
            self.aktif = None;
            return false;
        }
        if sekarang_boot_ms.saturating_sub(aktif.terakhir_aktif_boot_ms)
            >= BATAS_DIAM_KELOLA_BARANG_MS
        {
            self.aktif = None;
            return false;
        }
        true
    }

    /// Mengambil bukti sesi sah sekaligus memperbarui waktu aktivitas terakhir (`boot_ms`).
    pub(crate) fn ambil_bukti_dan_sentuh(
        &mut self,
        pengguna: Option<&PenggunaAktif>,
        sekarang_boot_ms: i64,
    ) -> Option<BuktiSesiKelolaBarang> {
        if !self.apakah_aktif(pengguna, sekarang_boot_ms) {
            return None;
        }
        let aktif = self.aktif.as_mut()?;
        aktif.terakhir_aktif_boot_ms = sekarang_boot_ms;
        Some(BuktiSesiKelolaBarang {
            user_id: aktif.user_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(id: u8) -> PenggunaAktif {
        PenggunaAktif {
            user_id: [id; PANJANG_ID],
            name: "Pemilik".to_owned(),
            role: Peran::Owner,
            hanya_tutup_shift: false,
        }
    }

    fn kasir(id: u8) -> PenggunaAktif {
        PenggunaAktif {
            user_id: [id; PANJANG_ID],
            name: "Kasir".to_owned(),
            role: Peran::Cashier,
            hanya_tutup_shift: false,
        }
    }

    fn tiket_uji(id: u8) -> TiketAksi<TambahBarang> {
        TiketAksi::buat_internal_uji(
            [id; PANJANG_ID],
            Peran::Owner,
            [0x11; PANJANG_ID],
            [0x22; PANJANG_ID],
            0,
            600_000,
        )
    }

    #[test]
    fn sesi_kedaluwarsa_setelah_5_menit_diam() {
        let mut sesi = SesiKelolaBarang::baru();
        let o = owner(1);
        let t = tiket_uji(1);
        assert!(sesi.buka(&t, &o, 10_000).is_ok());
        assert!(sesi.apakah_aktif(Some(&o), 10_000 + BATAS_DIAM_KELOLA_BARANG_MS - 1));
        assert!(!sesi.apakah_aktif(Some(&o), 10_000 + BATAS_DIAM_KELOLA_BARANG_MS));
        // Sudah terkunci, tidak aktif lagi walau jam kembali di bawah batas.
        assert!(!sesi.apakah_aktif(Some(&o), 10_001));
    }

    #[test]
    fn jam_monotonik_mundur_mengunci_sesi() {
        let mut sesi = SesiKelolaBarang::baru();
        let o = owner(1);
        let t = tiket_uji(1);
        assert!(sesi.buka(&t, &o, 50_000).is_ok());
        assert!(!sesi.apakah_aktif(Some(&o), 49_999));
        assert!(!sesi.apakah_aktif(Some(&o), 50_001));
    }

    #[test]
    fn non_owner_dan_hanya_tutup_shift_ditolak() {
        let mut sesi = SesiKelolaBarang::baru();
        let k = kasir(2);
        let t = tiket_uji(2);
        assert!(matches!(
            sesi.buka(&t, &k, 1_000),
            Err(ErrorOtorisasi::PeranDitolak { .. })
        ));
        let mut owner_tutup = owner(3);
        owner_tutup.hanya_tutup_shift = true;
        let t3 = tiket_uji(3);
        assert!(matches!(
            sesi.buka(&t3, &owner_tutup, 1_000),
            Err(ErrorOtorisasi::PeranDitolak { .. })
        ));
    }

    #[test]
    fn sentuh_memperpanjang_sesi_dan_kunci_langsung_menutup() {
        let mut sesi = SesiKelolaBarang::baru();
        let o = owner(1);
        let t = tiket_uji(1);
        assert!(sesi.buka(&t, &o, 1_000).is_ok());
        assert!(sesi.ambil_bukti_dan_sentuh(Some(&o), 200_000).is_some());
        // 200_000 + 299_999 masih aktif karena tadi disentuh.
        assert!(sesi.apakah_aktif(Some(&o), 499_999));
        sesi.kunci();
        assert!(!sesi.apakah_aktif(Some(&o), 499_999));
    }

    #[test]
    fn pengguna_berbeda_mengunci_sesi() {
        let mut sesi = SesiKelolaBarang::baru();
        let o1 = owner(1);
        let o2 = owner(2);
        let t1 = tiket_uji(1);
        assert!(sesi.buka(&t1, &o1, 1_000).is_ok());
        assert!(!sesi.apakah_aktif(Some(&o2), 2_000));
        assert!(!sesi.apakah_aktif(Some(&o1), 2_000));
    }
}
