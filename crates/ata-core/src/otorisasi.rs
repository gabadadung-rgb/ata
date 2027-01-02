//! Tiket izin bertipe (`TiketAksi<A>`) dan penerbit tiket di `ata-core`.
//!
//! Mengikuti `docs/RANCANGAN-KEAMANAN.md` bagian A dan keputusan pemilik PR-K2 (Opsi A):
//! - Hanya modul `otorisasi` di `ata-core` yang dapat menerbitkan `TiketAksi<A>` (konstruktor privat).
//! - `TiketAksi<A>` tidak `Clone`, tidak `Copy`, dan dikonsumsi dengan *move* (sekali pakai).
//! - Berumur pendek (`UMUR_TIKET_TAMBAH_BARANG_MS = 60_000` ms / 60 detik).
//! - Khusus PR-K2, `TambahBarang` hanya diizinkan untuk `Peran::Owner`.
//!   Delegasi izin staf dicatat sebagai pekerjaan menyusul di `docs/RANCANGAN-KEAMANAN.md`.

use core::fmt;
use core::marker::PhantomData;

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

use crate::db::Database;
use crate::perintah::PANJANG_ID;
use crate::sesi::{
    ErrorSesi, PenggunaAktif, Peran, StatePerangkat, baca_device_state, verifikasi_login_tx,
};
use crate::ui::SumberJam;

/// Masa berlaku tiket tambah barang (60 detik).
pub const UMUR_TIKET_TAMBAH_BARANG_MS: i64 = 60_000;

/// Penanda jenis aksi: menambah barang baru (`PRODUCT_CREATE = 23`).
#[derive(Debug)]
pub struct TambahBarang;

/// Penanda jenis aksi: membuat file cadangan terenkripsi memakai kunci publik pemulihan (tanpa PIN).
#[derive(Debug)]
pub struct CadanganPublik;

/// Penanda jenis aksi: pemulihan cadangan ke DB kosong atau reset PIN memakai Kode Pemulihan.
#[derive(Debug)]
pub struct PemulihanKode;

/// Menerbitkan tiket sekali pakai untuk membuat file cadangan terenkripsi.
/// Hanya **Owner** yang sedang login dengan PIN terverifikasi di `ata-core` yang diizinkan.
pub fn terbitkan_tiket_cadangan_owner(
    db: &mut Database,
    pengguna_aktif: Option<&PenggunaAktif>,
    pin: &str,
    jam: &dyn SumberJam,
) -> Result<TiketAksi<CadanganPublik>, ErrorOtorisasi> {
    let tiket_owner = terbitkan_tiket_tambah_barang(db, pengguna_aktif, pin, jam)?;
    Ok(TiketAksi::buat_internal(
        tiket_owner.user_id,
        tiket_owner.role,
        tiket_owner.tenant_id,
        tiket_owner.device_id,
        tiket_owner.diterbitkan_pada_ms,
        tiket_owner.berlaku_sampai_ms,
    ))
}

/// Menerbitkan tiket sekali pakai untuk memulihkan cadangan ke HP baru.
/// Ditolak bila database tidak kosong (pengguna, produk, atau transaksi sudah ada).
pub fn terbitkan_tiket_pemulihan_db_kosong(
    db: &Database,
) -> Result<TiketAksi<PemulihanKode>, ErrorOtorisasi> {
    let jml_user: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM app_user", [], |r| r.get(0))
        .map_err(|e| ErrorOtorisasi::Database(e.to_string()))?;
    let jml_produk: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0))
        .map_err(|e| ErrorOtorisasi::Database(e.to_string()))?;
    let jml_sale: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM sale", [], |r| r.get(0))
        .map_err(|e| ErrorOtorisasi::Database(e.to_string()))?;
    if jml_user > 0 || jml_produk > 0 || jml_sale > 0 {
        return Err(ErrorOtorisasi::PeranDitolak {
            diperlukan: Peran::Owner,
            aktual: Peran::Cashier,
        });
    }
    Ok(TiketAksi::buat_internal(
        [0u8; PANJANG_ID],
        Peran::Owner,
        [0u8; PANJANG_ID],
        [0u8; PANJANG_ID],
        0,
        i64::MAX,
    ))
}

/// Menerbitkan tiket sekali pakai untuk alur Lupa PIN hanya **sesudah** Kode Pemulihan
/// terbukti cocok terhadap hash Argon2id pada `recovery_key_state` dan tidak terkunci.
pub fn terbitkan_tiket_pemulihan_terverifikasi(
    db: &mut Database,
    kode_pemulihan: &str,
    sekarang_ms: i64,
) -> Result<TiketAksi<PemulihanKode>, ErrorOtorisasi> {
    let state: Option<(String, i64, i64)> = db
        .conn()
        .query_row(
            "SELECT recovery_code_hash, failed_tries, locked_until_ms
             FROM recovery_key_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| ErrorOtorisasi::Database(e.to_string()))?;
    let Some((hash_tersimpan, failed_tries, locked_until_ms)) = state else {
        return Err(ErrorOtorisasi::AkunTidakDitemukan);
    };
    if locked_until_ms > sekarang_ms {
        return Err(ErrorOtorisasi::AkunTerkunci {
            terkunci_sampai_ms: locked_until_ms,
        });
    }
    let cocok =
        crate::kode_pemulihan::verifikasi_kode_pemulihan_internal(kode_pemulihan, &hash_tersimpan);
    if !cocok {
        let gagal_baru = failed_tries.saturating_add(1);
        let kunci_sampai = if gagal_baru >= crate::kode_pemulihan::MAKS_PERCOBAAN_PEMULIHAN {
            sekarang_ms.saturating_add(crate::kode_pemulihan::DURASI_KUNCI_PEMULIHAN_MS)
        } else {
            0
        };
        let _ = db.conn().execute(
            "UPDATE recovery_key_state SET failed_tries = ?1, locked_until_ms = ?2 WHERE one = 1",
            rusqlite::params![gagal_baru, kunci_sampai],
        );
        if kunci_sampai > 0 {
            return Err(ErrorOtorisasi::AkunTerkunci {
                terkunci_sampai_ms: kunci_sampai,
            });
        }
        return Err(ErrorOtorisasi::PinSalah {
            sisa_percobaan: crate::kode_pemulihan::MAKS_PERCOBAAN_PEMULIHAN
                .saturating_sub(gagal_baru),
        });
    }
    Ok(TiketAksi::buat_internal(
        [0u8; PANJANG_ID],
        Peran::Owner,
        [0u8; PANJANG_ID],
        [0u8; PANJANG_ID],
        sekarang_ms,
        sekarang_ms.saturating_add(UMUR_TIKET_TAMBAH_BARANG_MS),
    ))
}

/// Penanda jenis aksi khusus APK DEBUG (`feature = "daftar-lokal"`):
/// pendaftaran akun lokal sementara tanpa server. Tidak ada pada build rilis.
#[cfg(feature = "daftar-lokal")]
#[derive(Debug)]
pub struct DaftarLokal;

/// Menerbitkan tiket sekali pakai untuk alur pendaftaran lokal khusus APK DEBUG.
#[cfg(feature = "daftar-lokal")]
#[must_use]
pub const fn terbitkan_tiket_daftar_lokal() -> TiketAksi<DaftarLokal> {
    TiketAksi::buat_internal(
        [0u8; PANJANG_ID],
        Peran::Owner,
        [0u8; PANJANG_ID],
        [0u8; PANJANG_ID],
        0,
        i64::MAX,
    )
}

/// Tiket izin bertipe yang hanya dapat diterbitkan di dalam `ata-core`.
///
/// Tidak mengimplementasikan `Clone`, `Copy`, maupun `Default` sehingga:
/// - UI / `ata-ffi` / crate luar tidak dapat membuatnya atau menggandakannya.
/// - Fungsi tulis yang menerima `TiketAksi<A>` memindahkannya (*move*), sehingga sekali pakai.
#[derive(Debug)]
pub struct TiketAksi<A> {
    user_id: [u8; PANJANG_ID],
    role: Peran,
    tenant_id: [u8; PANJANG_ID],
    device_id: [u8; PANJANG_ID],
    diterbitkan_pada_ms: i64,
    berlaku_sampai_ms: i64,
    _aksi: PhantomData<A>,
}

impl<A> TiketAksi<A> {
    const fn buat_internal(
        user_id: [u8; PANJANG_ID],
        role: Peran,
        tenant_id: [u8; PANJANG_ID],
        device_id: [u8; PANJANG_ID],
        diterbitkan_pada_ms: i64,
        berlaku_sampai_ms: i64,
    ) -> Self {
        Self {
            user_id,
            role,
            tenant_id,
            device_id,
            diterbitkan_pada_ms,
            berlaku_sampai_ms,
            _aksi: PhantomData,
        }
    }

    #[cfg(test)]
    pub(crate) const fn buat_internal_uji(
        user_id: [u8; PANJANG_ID],
        role: Peran,
        tenant_id: [u8; PANJANG_ID],
        device_id: [u8; PANJANG_ID],
        diterbitkan_pada_ms: i64,
        berlaku_sampai_ms: i64,
    ) -> Self {
        Self::buat_internal(
            user_id,
            role,
            tenant_id,
            device_id,
            diterbitkan_pada_ms,
            berlaku_sampai_ms,
        )
    }

    pub(crate) const fn user_id(&self) -> [u8; PANJANG_ID] {
        self.user_id
    }

    #[cfg(test)]
    pub(crate) const fn role(&self) -> Peran {
        self.role
    }
}

/// Kesalahan penerbitan atau pemeriksaan ulang `TiketAksi`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorOtorisasi {
    /// Belum ada pengguna yang sedang login.
    BelumLogin,
    /// Akun tidak ditemukan di database lokal.
    AkunTidakDitemukan,
    /// Akun telah dinonaktifkan atau dicabut.
    AkunNonaktif,
    /// Peran pengguna tidak memenuhi syarat aksi.
    PeranDitolak { diperlukan: Peran, aktual: Peran },
    /// PIN salah; sisa percobaan sebelum akun terkunci sementara.
    PinSalah { sisa_percobaan: i64 },
    /// Akun terkunci sementara akibat terlalu banyak percobaan PIN salah.
    AkunTerkunci { terkunci_sampai_ms: i64 },
    /// Tiket sudah melewati batas waktu berlaku atau jam perangkat mundur.
    TiketKedaluwarsa {
        berlaku_sampai_ms: i64,
        sekarang_ms: i64,
    },
    /// Tiket diterbitkan untuk tenant/perangkat berbeda.
    PerangkatTidakCocok,
    /// Kesalahan pemeriksaan sesi/argon2.
    Sesi(String),
    /// Kesalahan database lokal.
    Database(String),
}

impl fmt::Display for ErrorOtorisasi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BelumLogin => write!(
                f,
                "Silakan masuk terlebih dahulu sebelum melakukan aksi ini."
            ),
            Self::AkunTidakDitemukan => write!(f, "Akun pengguna tidak ditemukan."),
            Self::AkunNonaktif => write!(f, "Akun pengguna sudah tidak aktif atau dicabut."),
            Self::PeranDitolak { .. } => {
                write!(f, "Hanya Pemilik yang diizinkan menambah barang baru.")
            }
            Self::PinSalah { sisa_percobaan } => {
                write!(f, "PIN salah. Sisa percobaan: {sisa_percobaan}.")
            }
            Self::AkunTerkunci { terkunci_sampai_ms } => {
                write!(
                    f,
                    "Akun terkunci sementara sampai waktu {terkunci_sampai_ms}."
                )
            }
            Self::TiketKedaluwarsa { .. } => {
                write!(f, "Tiket izin sudah kedaluwarsa. Masukkan PIN kembali.")
            }
            Self::PerangkatTidakCocok => {
                write!(f, "Tiket izin tidak cocok dengan perangkat atau toko ini.")
            }
            Self::Sesi(msg) => write!(f, "Kesalahan otorisasi sesi: {msg}"),
            Self::Database(msg) => write!(f, "Kesalahan database otorisasi: {msg}"),
        }
    }
}

impl std::error::Error for ErrorOtorisasi {}

fn peta_error_sesi(err: ErrorSesi) -> ErrorOtorisasi {
    match err {
        ErrorSesi::PenggunaTidakDitemukan => ErrorOtorisasi::AkunTidakDitemukan,
        ErrorSesi::AkunNonaktif => ErrorOtorisasi::AkunNonaktif,
        ErrorSesi::PinSalah { sisa_percobaan } => ErrorOtorisasi::PinSalah { sisa_percobaan },
        ErrorSesi::AkunTerkunci { terkunci_sampai_ms } => {
            ErrorOtorisasi::AkunTerkunci { terkunci_sampai_ms }
        }
        lain => ErrorOtorisasi::Sesi(lain.to_string()),
    }
}

fn periksa_pemilik_aktif_tx(
    tx: &Transaction<'_>,
    user_id: &[u8; PANJANG_ID],
) -> Result<Peran, ErrorOtorisasi> {
    let baris: Option<(String, i64)> = tx
        .query_row(
            "SELECT role, active FROM app_user WHERE user_id = ?1",
            [&user_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| ErrorOtorisasi::Database(format!("gagal membaca akun pengguna: {e}")))?;

    let Some((role_str, active)) = baris else {
        return Err(ErrorOtorisasi::AkunTidakDitemukan);
    };
    if active == 0 {
        return Err(ErrorOtorisasi::AkunNonaktif);
    }
    let role = Peran::dari_str_baku(&role_str)
        .ok_or_else(|| ErrorOtorisasi::Sesi(format!("peran tidak dikenal: {role_str}")))?;
    if role != Peran::Owner {
        return Err(ErrorOtorisasi::PeranDitolak {
            diperlukan: Peran::Owner,
            aktual: role,
        });
    }
    Ok(role)
}

/// Menerbitkan tiket izin sekali pakai `TiketAksi<TambahBarang>` setelah memverifikasi:
/// 1. Pengguna sedang login.
/// 2. Akun masih ada, aktif, dan berperan `Peran::Owner`.
/// 3. PIN benar (salah berulang mencatat `failed_tries` & mengunci `locked_until`).
///
/// Hanya kolom `failed_tries` dan `locked_until` pada `app_user` yang boleh berubah.
pub fn terbitkan_tiket_tambah_barang(
    db: &mut Database,
    pengguna_login: Option<&PenggunaAktif>,
    pin: &str,
    jam: &dyn SumberJam,
) -> Result<TiketAksi<TambahBarang>, ErrorOtorisasi> {
    let Some(pengguna) = pengguna_login else {
        return Err(ErrorOtorisasi::BelumLogin);
    };

    let sekarang_ms = jam
        .sekarang_ms()
        .map_err(|e| ErrorOtorisasi::Sesi(e.to_string()))?;
    let boot_ms = jam
        .boot_ms()
        .map_err(|e| ErrorOtorisasi::Sesi(e.to_string()))?;
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorOtorisasi::Database(format!("gagal buka transaksi otorisasi: {e}")))?;

    // Periksa akun aktif dan peran Pemilik sebelum verifikasi PIN.
    let role = periksa_pemilik_aktif_tx(&tx, &pengguna.user_id)?;

    let hasil_pin = verifikasi_login_tx(&tx, &pengguna.user_id, pin, sekarang_ms, boot_ms, false);
    match hasil_pin {
        Ok(terverifikasi) => {
            if terverifikasi.role != Peran::Owner {
                return Err(ErrorOtorisasi::PeranDitolak {
                    diperlukan: Peran::Owner,
                    aktual: terverifikasi.role,
                });
            }
            let state = baca_device_state(&tx)
                .map_err(|e| ErrorOtorisasi::Database(format!("gagal baca device_state: {e}")))?;
            tx.commit()
                .map_err(|e| ErrorOtorisasi::Database(format!("gagal commit otorisasi: {e}")))?;
            Ok(TiketAksi::buat_internal(
                terverifikasi.user_id,
                role,
                state.tenant_id,
                state.device_id,
                boot_ms,
                boot_ms.saturating_add(UMUR_TIKET_TAMBAH_BARANG_MS),
            ))
        }
        Err(err) => {
            // Wajib commit agar kenaikan `failed_tries` / `locked_until` tidak hilang akibat rollback.
            let wajib_commit = matches!(
                err,
                ErrorSesi::PinSalah { .. } | ErrorSesi::AkunTerkunci { .. }
            );
            if wajib_commit {
                tx.commit().map_err(|e| {
                    ErrorOtorisasi::Database(format!("gagal menyimpan percobaan gagal: {e}"))
                })?;
            }
            Err(peta_error_sesi(err))
        }
    }
}

/// Menerbitkan tiket `TiketAksi<TambahBarang>` dari `BuktiSesiKelolaBarang` yang sah
/// (sesi Owner sudah dibuka dengan PIN, jam monotonik tidak mundur, dan belum 5 menit diam).
/// Tetap memeriksa ulang status aktif dan peran Owner di database sebelum menerbitkan tiket.
pub(crate) fn terbitkan_tiket_tambah_barang_dari_sesi(
    db: &mut Database,
    bukti: &crate::sesi_kelola_barang::BuktiSesiKelolaBarang,
    jam: &dyn SumberJam,
) -> Result<TiketAksi<TambahBarang>, ErrorOtorisasi> {
    let boot_ms = jam
        .boot_ms()
        .map_err(|e| ErrorOtorisasi::Sesi(e.to_string()))?;
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorOtorisasi::Database(format!("gagal buka transaksi otorisasi: {e}")))?;
    let role = periksa_pemilik_aktif_tx(&tx, &bukti.user_id)?;
    if role != Peran::Owner {
        return Err(ErrorOtorisasi::PeranDitolak {
            diperlukan: Peran::Owner,
            aktual: role,
        });
    }
    let state = baca_device_state(&tx)
        .map_err(|e| ErrorOtorisasi::Database(format!("gagal baca device_state: {e}")))?;
    tx.commit()
        .map_err(|e| ErrorOtorisasi::Database(format!("gagal commit otorisasi: {e}")))?;
    Ok(TiketAksi::buat_internal(
        bukti.user_id,
        role,
        state.tenant_id,
        state.device_id,
        boot_ms,
        boot_ms.saturating_add(UMUR_TIKET_TAMBAH_BARANG_MS),
    ))
}

/// Memeriksa ulang keabsahan `TiketAksi<TambahBarang>` di dalam transaksi tulis database:
/// - Belum kedaluwarsa berbasis `CLOCK_BOOTTIME` (dan jam boot tidak mundur sebelum waktu terbit).
/// - Tenant dan perangkat masih cocok dengan `device_state`.
/// - Akun masih ada, aktif (`active != 0`), dan masih berperan `Peran::Owner`.
pub(crate) fn verifikasi_tiket_tambah_barang_tx(
    tx: &Transaction<'_>,
    tiket: &TiketAksi<TambahBarang>,
    state: &StatePerangkat,
    boot_ms: i64,
) -> Result<(), ErrorOtorisasi> {
    if boot_ms < tiket.diterbitkan_pada_ms || boot_ms > tiket.berlaku_sampai_ms {
        return Err(ErrorOtorisasi::TiketKedaluwarsa {
            berlaku_sampai_ms: tiket.berlaku_sampai_ms,
            sekarang_ms: boot_ms,
        });
    }
    if state.tenant_id != tiket.tenant_id || state.device_id != tiket.device_id {
        return Err(ErrorOtorisasi::PerangkatTidakCocok);
    }
    let role = periksa_pemilik_aktif_tx(tx, &tiket.user_id)?;
    if role != tiket.role {
        return Err(ErrorOtorisasi::PeranDitolak {
            diperlukan: tiket.role,
            aktual: role,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::*;
    use crate::db::{KunciDb, buka_db_memori};
    use crate::sesi::{BATAS_PERCOBAAN_SALAH, buat_hash_pin};
    use crate::tanggal::tanggal_bisnis_wib_dari_ms;

    struct JamPalsu {
        sekarang: AtomicI64,
    }

    impl JamPalsu {
        fn baru(ms: i64) -> Self {
            Self {
                sekarang: AtomicI64::new(ms),
            }
        }

        fn atur(&self, ms: i64) {
            self.sekarang.store(ms, Ordering::SeqCst);
        }
    }

    impl SumberJam for JamPalsu {
        fn sekarang_ms(&self) -> Result<i64, crate::jam_sistem::ErrorJam> {
            Ok(self.sekarang.load(Ordering::SeqCst))
        }

        fn tanggal_bisnis(&self) -> Result<u32, crate::jam_sistem::ErrorJam> {
            Ok(tanggal_bisnis_wib_dari_ms(self.sekarang_ms()?))
        }

        fn boot_ms(&self) -> Result<i64, crate::jam_sistem::ErrorJam> {
            self.sekarang_ms()
        }
    }

    fn id(b: u8) -> [u8; PANJANG_ID] {
        [b; PANJANG_ID]
    }

    fn siapkan_db() -> Database {
        let kunci = KunciDb::dari_bytes([0x42u8; 32]);
        let db = buka_db_memori(&kunci).unwrap();
        let conn = db.conn();
        conn.execute(
            "INSERT INTO device_state
             (one, tenant_id, store_id, device_id, device_code, next_seq, head_hash)
             VALUES (1, ?1, ?2, ?3, 'KSR1', 1, ?4)",
            (&id(1)[..], &id(2)[..], &id(3)[..], &[0u8; 32][..]),
        )
        .unwrap();
        let pin_hash = buat_hash_pin("123456").unwrap();
        conn.execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, 'Pemilik', 'owner', ?2, 1)",
            (&id(10)[..], &pin_hash),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, 'Kasir', 'cashier', ?2, 1)",
            (&id(11)[..], &pin_hash),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, 'Pemilik Nonaktif', 'owner', ?2, 0)",
            (&id(12)[..], &pin_hash),
        )
        .unwrap();
        db
    }

    fn pengguna(user_id: [u8; PANJANG_ID], nama: &str, role: Peran) -> PenggunaAktif {
        PenggunaAktif {
            user_id,
            name: nama.to_owned(),
            role,
            hanya_tutup_shift: false,
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    struct CuplikanUser {
        user_id: Vec<u8>,
        name: String,
        role: String,
        pin_hash: String,
        active: i64,
    }

    fn cuplik_db_non_percobaan(db: &Database) -> (Vec<CuplikanUser>, i64, i64) {
        let conn = db.conn();
        let mut stmt = conn
            .prepare("SELECT user_id, name, role, pin_hash, active FROM app_user ORDER BY user_id")
            .unwrap();
        let users = stmt
            .query_map([], |r| {
                Ok(CuplikanUser {
                    user_id: r.get(0)?,
                    name: r.get(1)?,
                    role: r.get(2)?,
                    pin_hash: r.get(3)?,
                    active: r.get(4)?,
                })
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let jumlah_cmd: i64 = conn
            .query_row("SELECT COUNT(*) FROM command", [], |r| r.get(0))
            .unwrap();
        let jumlah_prod: i64 = conn
            .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0))
            .unwrap();
        (users, jumlah_cmd, jumlah_prod)
    }

    #[test]
    fn terbitkan_tiket_tambah_barang_menolak_tanpa_login() {
        let mut db = siapkan_db();
        let jam = JamPalsu::baru(1_700_000_000_000);
        let sebelum = cuplik_db_non_percobaan(&db);
        let err = terbitkan_tiket_tambah_barang(&mut db, None, "123456", &jam).unwrap_err();
        assert_eq!(err, ErrorOtorisasi::BelumLogin);
        assert_eq!(cuplik_db_non_percobaan(&db), sebelum);
    }

    #[test]
    fn terbitkan_tiket_tambah_barang_menolak_peran_bukan_owner() {
        let mut db = siapkan_db();
        let jam = JamPalsu::baru(1_700_000_000_000);
        let kasir = pengguna(id(11), "Kasir", Peran::Cashier);
        let err = terbitkan_tiket_tambah_barang(&mut db, Some(&kasir), "123456", &jam).unwrap_err();
        assert_eq!(
            err,
            ErrorOtorisasi::PeranDitolak {
                diperlukan: Peran::Owner,
                aktual: Peran::Cashier,
            }
        );
    }

    #[test]
    fn terbitkan_tiket_tambah_barang_menolak_akun_nonaktif() {
        let mut db = siapkan_db();
        let jam = JamPalsu::baru(1_700_000_000_000);
        let nonaktif = pengguna(id(12), "Pemilik Nonaktif", Peran::Owner);
        let err =
            terbitkan_tiket_tambah_barang(&mut db, Some(&nonaktif), "123456", &jam).unwrap_err();
        assert_eq!(err, ErrorOtorisasi::AkunNonaktif);
    }

    #[test]
    fn terbitkan_tiket_tambah_barang_pin_salah_dan_terkunci_lima_kali() {
        let mut db = siapkan_db();
        let awal = 1_700_000_000_000;
        let jam = JamPalsu::baru(awal);
        let owner = pengguna(id(10), "Pemilik", Peran::Owner);
        let sebelum = cuplik_db_non_percobaan(&db);

        for i in 1..BATAS_PERCOBAAN_SALAH {
            let err =
                terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "000000", &jam).unwrap_err();
            assert_eq!(
                err,
                ErrorOtorisasi::PinSalah {
                    sisa_percobaan: BATAS_PERCOBAAN_SALAH - i,
                }
            );
        }

        let err_kunci =
            terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "000000", &jam).unwrap_err();
        assert!(matches!(err_kunci, ErrorOtorisasi::AkunTerkunci { .. }));

        // Meski PIN benar dimasukkan saat terkunci, tiket tetap ditolak.
        let err_saat_kunci =
            terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam).unwrap_err();
        assert!(matches!(
            err_saat_kunci,
            ErrorOtorisasi::AkunTerkunci { .. }
        ));

        // Hanya failed_tries dan locked_until yang berubah.
        assert_eq!(cuplik_db_non_percobaan(&db), sebelum);
        let (failed_tries, locked_until): (i64, Option<i64>) = db
            .conn()
            .query_row(
                "SELECT failed_tries, locked_until FROM app_user WHERE user_id = ?1",
                [&id(10)[..]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(failed_tries, BATAS_PERCOBAAN_SALAH);
        assert!(locked_until.is_some());
    }

    #[test]
    fn terbitkan_tiket_tambah_barang_sah_hanya_ubah_kolom_percobaan() {
        let mut db = siapkan_db();
        let awal = 1_700_000_000_000;
        let jam = JamPalsu::baru(awal);
        let owner = pengguna(id(10), "Pemilik", Peran::Owner);

        // Buat 1 gagal dulu agar kita buktikan sukses me-reset failed_tries ke 0.
        let _ = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "999999", &jam);
        let sebelum = cuplik_db_non_percobaan(&db);

        let tiket = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam).unwrap();
        assert_eq!(tiket.user_id(), id(10));
        assert_eq!(tiket.role(), Peran::Owner);
        assert_eq!(cuplik_db_non_percobaan(&db), sebelum);

        let (failed_tries, locked_until): (i64, Option<i64>) = db
            .conn()
            .query_row(
                "SELECT failed_tries, locked_until FROM app_user WHERE user_id = ?1",
                [&id(10)[..]],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(failed_tries, 0);
        assert_eq!(locked_until, None);

        // Pastikan cek kedaluwarsa menolak tiket yang melewati TTL dan jam mundur.
        jam.atur(awal + UMUR_TIKET_TAMBAH_BARANG_MS + 1);
        let tx = db.conn_mut().transaction().unwrap();
        let state = baca_device_state(&tx).unwrap();
        assert!(matches!(
            verifikasi_tiket_tambah_barang_tx(&tx, &tiket, &state, jam.sekarang_ms().unwrap()),
            Err(ErrorOtorisasi::TiketKedaluwarsa { .. })
        ));
        assert!(matches!(
            verifikasi_tiket_tambah_barang_tx(&tx, &tiket, &state, awal - 1),
            Err(ErrorOtorisasi::TiketKedaluwarsa { .. })
        ));
    }
}
