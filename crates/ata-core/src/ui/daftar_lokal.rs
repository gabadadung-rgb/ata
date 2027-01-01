//! Pendaftaran akun lokal sementara khusus APK DEBUG (`feature = "daftar-lokal"`).
//!
//! Tidak pernah dikompilasi pada build rilis.
//! Nama toko dan email disimpan di tabel khusus `daftar_lokal_profil` yang dibuat
//! saat fitur ini aktif, sehingga file migrasi lama tidak perlu diubah.

use rusqlite::OptionalExtension;

use super::MesinKasir;
use super::error::{UiError, UiErrorCode, peta_error_sesi, peta_error_sqlite};
use super::tampilan::susun_view_state;
use super::tipe::{Screen, ViewState};
#[cfg(test)]
use crate::perintah::PANJANG_ID;
use crate::sesi::{PenggunaAktif, Peran, buat_hash_pin};

const PANJANG_MAKS_NAMA: usize = 100;
const PANJANG_MAKS_EMAIL: usize = 200;

/// Memvalidasi input pendaftaran akun lokal di `ata-core`.
fn validasi_input_daftar(
    nama_toko: &str,
    nama_lengkap: &str,
    email: &str,
    pin: &str,
) -> Result<(String, String, Option<String>, String), UiError> {
    let toko = nama_toko.trim();
    if toko.is_empty() {
        return Err(UiError::dengan_detail(
            UiErrorCode::InvalidInput,
            "Lengkapi nama toko dan nama lengkap".to_owned(),
        ));
    }
    if toko.chars().count() > PANJANG_MAKS_NAMA || toko.chars().any(char::is_control) {
        return Err(UiError::dengan_detail(
            UiErrorCode::InvalidInput,
            "Nama toko tidak valid.".to_owned(),
        ));
    }

    let nama = nama_lengkap.trim();
    if nama.is_empty() {
        return Err(UiError::dengan_detail(
            UiErrorCode::InvalidInput,
            "Lengkapi nama toko dan nama lengkap".to_owned(),
        ));
    }
    if nama.chars().count() > PANJANG_MAKS_NAMA || nama.chars().any(char::is_control) {
        return Err(UiError::dengan_detail(
            UiErrorCode::InvalidInput,
            "Nama lengkap tidak valid.".to_owned(),
        ));
    }

    let email_trim = email.trim();
    let email_opsional = if email_trim.is_empty() {
        None
    } else if validasi_email_sederhana(email_trim) {
        Some(email_trim.to_owned())
    } else {
        return Err(UiError::dengan_detail(
            UiErrorCode::InvalidInput,
            "Format email tidak valid".to_owned(),
        ));
    };

    let pin_trim = pin.trim();
    if pin_trim.len() != 6 || !pin_trim.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UiError::dengan_detail(
            UiErrorCode::InvalidInput,
            "PIN harus berupa 6 digit angka".to_owned(),
        ));
    }

    Ok((
        toko.to_owned(),
        nama.to_owned(),
        email_opsional,
        pin_trim.to_owned(),
    ))
}

fn validasi_email_sederhana(email: &str) -> bool {
    if email.len() > PANJANG_MAKS_EMAIL
        || email.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let mut bagian = email.split('@');
    let (Some(lokal), Some(domain), None) = (bagian.next(), bagian.next(), bagian.next()) else {
        return false;
    };
    if lokal.is_empty() || domain.is_empty() {
        return false;
    }
    let Some((d_kiri, d_kanan)) = domain.split_once('.') else {
        return false;
    };
    !d_kiri.is_empty() && !d_kanan.is_empty() && !d_kanan.ends_with('.') && !domain.contains("..")
}

fn pastikan_tabel_profil(conn: &rusqlite::Connection) -> Result<(), UiError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS daftar_lokal_profil (
            user_id    BLOB PRIMARY KEY,
            store_name TEXT NOT NULL,
            email      TEXT
        ) STRICT;",
    )
    .map_err(peta_error_sqlite)
}

impl MesinKasir {
    /// Mendaftarkan akun pemilik toko baru secara lokal (sementara tanpa server),
    /// menyimpan nama toko dan email pada tabel khusus `daftar_lokal_profil`,
    /// lalu langsung memasukkan akun baru ke layar `BukaKasir`.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila masukan tidak valid, gagal membuat hash PIN,
    /// atau gagal menulis database.
    #[cfg(feature = "daftar-lokal")]
    pub fn daftar_akun_lokal(
        &self,
        _tiket: crate::otorisasi::TiketAksi<crate::otorisasi::DaftarLokal>,
        nama_toko: &str,
        nama_lengkap: &str,
        email: &str,
        pin: &str,
    ) -> Result<ViewState, UiError> {
        let (toko, nama, email_opsional, pin_valid) =
            validasi_input_daftar(nama_toko, nama_lengkap, email, pin)?;

        let pin_hash = buat_hash_pin(&pin_valid).map_err(peta_error_sesi)?;
        let user_id = self
            .inti
            .id_gen
            .id_baru()
            .map_err(|e| UiError::dengan_detail(UiErrorCode::DeviceNotReady, e.to_string()))?;

        let mut dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;

        // Buat tabel khusus daftar-lokal sebelum transaksi agar skema lama tetap utuh.
        pastikan_tabel_profil(dalam.db.conn())?;

        let sudah_ada_device: Option<i64> = dalam
            .db
            .conn()
            .query_row("SELECT 1 FROM device_state WHERE one = 1", [], |r| r.get(0))
            .optional()
            .map_err(peta_error_sqlite)?;

        let device_baru =
            if sudah_ada_device.is_none() {
                let tenant_id = self.inti.id_gen.id_baru().map_err(|e| {
                    UiError::dengan_detail(UiErrorCode::DeviceNotReady, e.to_string())
                })?;
                let store_id = self.inti.id_gen.id_baru().map_err(|e| {
                    UiError::dengan_detail(UiErrorCode::DeviceNotReady, e.to_string())
                })?;
                let device_id = self.inti.id_gen.id_baru().map_err(|e| {
                    UiError::dengan_detail(UiErrorCode::DeviceNotReady, e.to_string())
                })?;
                Some((tenant_id, store_id, device_id))
            } else {
                None
            };

        let tx = dalam
            .db
            .conn_mut()
            .transaction()
            .map_err(peta_error_sqlite)?;

        if let Some((tenant_id, store_id, device_id)) = device_baru {
            let head_hash: [u8; 32] = crate::perintah::hash_awal(&tenant_id, &device_id);
            tx.execute(
                "INSERT INTO device_state
                 (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                 VALUES (1, ?1, ?2, ?3, 'LOKAL-01', 'LOKAL', 1, ?4, 0, 0, 0)",
                (&tenant_id[..], &store_id[..], &device_id[..], &head_hash[..]),
            )
            .map_err(peta_error_sqlite)?;
        }

        tx.execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, ?2, ?3, ?4, 1)",
            (&user_id[..], &nama, Peran::Owner.ke_str(), &pin_hash),
        )
        .map_err(peta_error_sqlite)?;

        tx.execute(
            "INSERT INTO daftar_lokal_profil (user_id, store_name, email)
             VALUES (?1, ?2, ?3)",
            (&user_id[..], &toko, email_opsional.as_deref()),
        )
        .map_err(peta_error_sqlite)?;

        tx.commit().map_err(peta_error_sqlite)?;

        dalam.cashier = Some(PenggunaAktif {
            user_id,
            name: nama,
            role: Peran::Owner,
            hanya_tutup_shift: false,
        });
        dalam.active_cart_id = None;
        dalam.last_price_changes.clear();
        dalam.last_payment = None;
        dalam.screen = Screen::BukaKasir;

        susun_view_state(&dalam, self.inti.jam.as_ref())
    }

    /// Membaca profil toko dan email dari tabel khusus `daftar_lokal_profil`.
    #[cfg(test)]
    pub(crate) fn baca_profil_daftar_lokal(
        &self,
        user_id: &[u8; PANJANG_ID],
    ) -> Result<Option<(String, Option<String>)>, UiError> {
        let dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        pastikan_tabel_profil(dalam.db.conn())?;
        dalam
            .db
            .conn()
            .query_row(
                "SELECT store_name, email FROM daftar_lokal_profil WHERE user_id = ?1",
                [&user_id[..]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(peta_error_sqlite)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::db::KunciDb;
    use crate::id_uuid::ErrorUuid;
    use crate::jam_sistem::ErrorJam;
    use crate::ui::{Action, PembuatId, SumberJam};

    struct JamTetap;
    impl SumberJam for JamTetap {
        fn sekarang_ms(&self) -> Result<i64, ErrorJam> {
            Ok(1_700_000_000_000)
        }
        fn tanggal_bisnis(&self) -> Result<u32, ErrorJam> {
            Ok(20_261_231)
        }
        fn boot_ms(&self) -> Result<i64, ErrorJam> {
            Ok(10_000)
        }
    }

    struct IdUrut(AtomicU64);
    impl PembuatId for IdUrut {
        fn id_baru(&self) -> Result<[u8; PANJANG_ID], ErrorUuid> {
            let n = self.0.fetch_add(1, Ordering::Relaxed);
            let mut out = [0u8; PANJANG_ID];
            out[8..16].copy_from_slice(&n.to_be_bytes());
            Ok(out)
        }
    }

    fn buka_mesin_uji() -> MesinKasir {
        let kunci = KunciDb::dari_bytes([7u8; 32]);
        MesinKasir::buka_memori(
            &kunci,
            Arc::new(JamTetap),
            Arc::new(IdUrut(AtomicU64::new(1))),
            1,
        )
        .expect("buka memori")
    }

    #[test]
    fn daftar_akun_lokal_menyimpan_profil_dan_langsung_masuk_buka_kasir() {
        let mesin = buka_mesin_uji();
        let st = mesin
            .daftar_akun_lokal(
                crate::otorisasi::terbitkan_tiket_daftar_lokal(),
                "Warung Maju Jaya",
                "Rina Wijaya",
                "rina@toko.id",
                "482913",
            )
            .expect("daftar akun lokal");

        assert_eq!(st.screen, Screen::BukaKasir);
        let kasir = st.cashier.expect("kasir aktif");
        assert_eq!(kasir.name, "Rina Wijaya");
        assert_eq!(kasir.role, Peran::Owner);

        let profil = mesin
            .baca_profil_daftar_lokal(&kasir.user_id)
            .expect("baca profil")
            .expect("profil ada");
        assert_eq!(profil.0, "Warung Maju Jaya");
        assert_eq!(profil.1.as_deref(), Some("rina@toko.id"));

        // Keluar lalu masuk kembali memakai akun dan PIN yang baru didaftarkan.
        let st_keluar = mesin.dispatch(Action::Logout).expect("logout");
        assert_eq!(st_keluar.screen, Screen::Masuk);
        assert_eq!(st_keluar.users.len(), 1);
        assert_eq!(st_keluar.users[0].name, "Rina Wijaya");

        let st_masuk = mesin
            .dispatch(Action::Login {
                user_id: kasir.user_id,
                pin: "482913".to_owned(),
            })
            .expect("login ulang");
        assert_eq!(st_masuk.screen, Screen::BukaKasir);
    }

    #[test]
    fn daftar_akun_lokal_terkunci_melaporkan_sisa_menit_dari_rust() {
        let mesin = buka_mesin_uji();
        let st = mesin
            .daftar_akun_lokal(
                crate::otorisasi::terbitkan_tiket_daftar_lokal(),
                "Warung Uji",
                "Budi Uji",
                "",
                "482913",
            )
            .expect("daftar akun lokal");
        let uid = st.cashier.expect("kasir aktif").user_id;
        mesin.dispatch(Action::Logout).expect("logout");

        for _ in 0..5 {
            let _ = mesin.dispatch(Action::Login {
                user_id: uid,
                pin: "000000".to_owned(),
            });
        }
        let st_kunci = mesin.state_saat_ini().expect("state terkunci");
        let u = st_kunci
            .users
            .iter()
            .find(|u| u.user_id == uid)
            .expect("pengguna ada");
        assert!(u.is_locked);
        assert!(u.locked_remaining_minutes.unwrap_or(0) >= 1);
    }

    #[test]
    fn daftar_akun_lokal_menolak_input_tidak_valid() {
        let mesin = buka_mesin_uji();
        assert!(
            mesin
                .daftar_akun_lokal(
                    crate::otorisasi::terbitkan_tiket_daftar_lokal(),
                    "",
                    "Rina",
                    "",
                    "482913",
                )
                .is_err()
        );
        assert!(
            mesin
                .daftar_akun_lokal(
                    crate::otorisasi::terbitkan_tiket_daftar_lokal(),
                    "Toko",
                    "",
                    "",
                    "482913",
                )
                .is_err()
        );
        assert!(
            mesin
                .daftar_akun_lokal(
                    crate::otorisasi::terbitkan_tiket_daftar_lokal(),
                    "Toko",
                    "Rina",
                    "bukan-email",
                    "482913",
                )
                .is_err()
        );
        assert!(
            mesin
                .daftar_akun_lokal(
                    crate::otorisasi::terbitkan_tiket_daftar_lokal(),
                    "Toko",
                    "Rina",
                    "",
                    "12345",
                )
                .is_err()
        );
        assert!(
            mesin
                .daftar_akun_lokal(
                    crate::otorisasi::terbitkan_tiket_daftar_lokal(),
                    "Toko",
                    "Rina",
                    "",
                    "abcdef",
                )
                .is_err()
        );
    }
}
