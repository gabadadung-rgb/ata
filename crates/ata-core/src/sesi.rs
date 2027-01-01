//! Login PIN Argon2id, batas percobaan, buka kasir, kas masuk/keluar, dan tutup kasir.
//!
//! Mengikuti `docs/Rancangan_Ata_teknis.md` bagian 2.3 & 3,
//! `docs/Rancangan_Ata_revisi.md` bagian 8 & 13.1, serta `ADR-0004`.

use core::fmt;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

use crate::db::Database;
use crate::perintah::{
    CashMoveBody, CashMoveCategory, CommandHeader, CommandType, ErrorPerintah, PANJANG_HASH,
    PANJANG_ID, SessionCloseBody, SessionOpenBody, VERSI_FORMAT_V1, buat_perintah,
};

/// Jumlah percobaan PIN salah berturut-turut sebelum akun mulai dikunci (aturan A1).
pub const BATAS_PERCOBAAN_SALAH: i64 = 5;

/// Empat peran baku pengguna sesuai `docs/Rancangan_Ata_revisi.md` bagian 8 & 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Peran {
    /// Kasir toko.
    Cashier,
    /// Supervisor toko.
    Supervisor,
    /// Manajer toko.
    Manager,
    /// Pemilik usaha.
    Owner,
}

impl Peran {
    /// Representasi teks baku untuk disimpan di database.
    #[must_use]
    pub const fn ke_str(self) -> &'static str {
        match self {
            Self::Cashier => "cashier",
            Self::Supervisor => "supervisor",
            Self::Manager => "manager",
            Self::Owner => "owner",
        }
    }

    /// Membaca peran dari teks baku database.
    #[must_use]
    pub fn dari_str_baku(nilai: &str) -> Option<Self> {
        match nilai {
            "cashier" => Some(Self::Cashier),
            "supervisor" => Some(Self::Supervisor),
            "manager" => Some(Self::Manager),
            "owner" => Some(Self::Owner),
            _ => None,
        }
    }

    /// Aturan B1: hanya supervisor, manajer, atau pemilik yang boleh membuka kunci akun lain.
    #[must_use]
    pub const fn boleh_buka_kunci(self) -> bool {
        matches!(self, Self::Supervisor | Self::Manager | Self::Owner)
    }
}

/// Menghitung lama penguncian akun (milidetik) sesuai aturan A1.
#[must_use]
pub const fn durasi_kunci_ms(failed_tries: i64) -> Option<i64> {
    if failed_tries < BATAS_PERCOBAAN_SALAH {
        None
    } else if failed_tries == BATAS_PERCOBAAN_SALAH {
        Some(5 * 60_000)
    } else if failed_tries == BATAS_PERCOBAAN_SALAH + 1 {
        Some(15 * 60_000)
    } else if failed_tries == BATAS_PERCOBAAN_SALAH + 2 {
        Some(30 * 60_000)
    } else {
        Some(60 * 60_000)
    }
}

/// Ringkasan pengguna yang berhasil login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PenggunaAktif {
    /// ID pengguna (16 byte UUID).
    pub user_id: [u8; PANJANG_ID],
    /// Nama tampilan pengguna.
    pub name: String,
    /// Peran baku pengguna.
    pub role: Peran,
    /// `true` hanya untuk pengguna nonaktif pemilik shift terbuka (`ADR-0036`).
    pub hanya_tutup_shift: bool,
}

/// Masukan untuk membuka sesi kasir (`SESSION_OPEN`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBukaKasir {
    pub command_id: [u8; PANJANG_ID],
    pub session_id: [u8; PANJANG_ID],
    pub actor_user_id: [u8; PANJANG_ID],
    pub business_date: u32,
    pub occurred_at_ms: i64,
    pub catalog_version: u64,
    pub opening_cash: i64,
}

/// Hasil berhasil membuka sesi kasir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilBukaKasir {
    pub session_id: [u8; PANJANG_ID],
    pub device_seq: u64,
    pub hash: [u8; PANJANG_HASH],
}

/// Masukan untuk mencatat kas masuk/keluar (`CASH_MOVE`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputKasGerak {
    pub command_id: [u8; PANJANG_ID],
    pub movement_id: [u8; PANJANG_ID],
    pub actor_user_id: [u8; PANJANG_ID],
    pub occurred_at_ms: i64,
    pub catalog_version: u64,
    /// Rupiah bulat: positif = kas masuk, negatif = kas keluar.
    pub amount: i64,
    pub category: CashMoveCategory,
    pub reason: String,
}

/// Hasil berhasil mencatat kas masuk/keluar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilKasGerak {
    pub movement_id: [u8; PANJANG_ID],
    pub session_id: [u8; PANJANG_ID],
    pub device_seq: u64,
    pub hash: [u8; PANJANG_HASH],
}

/// Masukan untuk menutup sesi kasir (`SESSION_CLOSE`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputTutupKasir {
    pub command_id: [u8; PANJANG_ID],
    pub actor_user_id: [u8; PANJANG_ID],
    pub occurred_at_ms: i64,
    pub catalog_version: u64,
    pub counted_cash: i64,
    pub deposited_cash: i64,
}

/// Hasil berhasil menutup sesi kasir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilTutupKasir {
    pub session_id: [u8; PANJANG_ID],
    pub expected_cash: i64,
    pub counted_cash: i64,
    pub difference: i64,
    pub deposited_cash: i64,
    pub device_seq: u64,
    pub hash: [u8; PANJANG_HASH],
}

/// Kesalahan yang mungkin terjadi pada login PIN dan operasi sesi kasir.
#[derive(Debug)]
pub enum ErrorSesi {
    /// PIN kosong atau gagal di-hash.
    PinTidakValid(String),
    /// Format hash Argon2id yang tersimpan tidak valid.
    HashPinRusak(String),
    /// Pengguna tidak ditemukan di database lokal.
    PenggunaTidakDitemukan,
    /// Pengguna sudah dinonaktifkan (`active = 0`).
    AkunNonaktif,
    /// Nilai `role` di database bukan salah satu dari 4 peran baku.
    PeranTidakDikenal(String),
    /// PIN yang dimasukkan salah.
    PinSalah { sisa_percobaan: i64 },
    /// Akun sedang terkunci karena terlalu banyak salah PIN.
    AkunTerkunci { terkunci_sampai_ms: i64 },
    /// Peran tidak memiliki izin untuk tindakan ini.
    IzinDitolak,
    /// Atasan mencoba membuka kunci akunnya sendiri.
    TidakBolehBukaKunciSendiri,
    /// Status perangkat (`device_state`) belum diinisialisasi.
    PerangkatBelumSiap,
    /// Panjang ID atau hash pada `device_state` tidak sesuai.
    DataPerangkatRusak(String),
    /// Sudah ada sesi kasir yang masih terbuka.
    SesiSudahTerbuka,
    /// Tidak ada sesi kasir yang sedang terbuka.
    TidakAdaSesiTerbuka,
    /// Nominal uang tidak valid (negatif, nol, atau melebihi batas).
    NominalTidakValid(String),
    /// Kategori kas `Lainnya` wajib disertai alasan.
    AlasanWajib,
    /// Perhitungan uang mengalami overflow `i64`.
    LuapanAritmetika,
    /// Gagal membaca jam monotonik (`CLOCK_BOOTTIME`) sehingga operasi ditolak (*fail-closed*).
    JamMonotonikGagal,
    /// Gagal membuat atau memverifikasi perintah Protobuf/BLAKE3.
    Perintah(ErrorPerintah),
    /// Kesalahan SQLite/SQLCipher.
    Sqlite(rusqlite::Error),
}

impl fmt::Display for ErrorSesi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PinTidakValid(p) => write!(f, "PIN tidak valid: {p}"),
            Self::HashPinRusak(p) => write!(f, "hash PIN rusak: {p}"),
            Self::PenggunaTidakDitemukan => write!(f, "pengguna tidak ditemukan"),
            Self::AkunNonaktif => write!(f, "akun pengguna tidak aktif"),
            Self::PeranTidakDikenal(p) => write!(f, "peran tidak dikenal: {p}"),
            Self::PinSalah { sisa_percobaan } => {
                write!(
                    f,
                    "PIN salah (sisa percobaan sebelum terkunci: {sisa_percobaan})"
                )
            }
            Self::AkunTerkunci { terkunci_sampai_ms } => {
                write!(f, "akun terkunci sampai {terkunci_sampai_ms}")
            }
            Self::IzinDitolak => write!(f, "izin ditolak untuk peran ini"),
            Self::TidakBolehBukaKunciSendiri => {
                write!(f, "tidak boleh membuka kunci akun sendiri")
            }
            Self::PerangkatBelumSiap => write!(f, "device_state belum diinisialisasi"),
            Self::DataPerangkatRusak(p) => write!(f, "data device_state rusak: {p}"),
            Self::SesiSudahTerbuka => write!(f, "sudah ada sesi kasir yang terbuka"),
            Self::TidakAdaSesiTerbuka => write!(f, "tidak ada sesi kasir yang terbuka"),
            Self::NominalTidakValid(p) => write!(f, "nominal tidak valid: {p}"),
            Self::AlasanWajib => write!(f, "alasan wajib diisi untuk kategori Lainnya"),
            Self::LuapanAritmetika => write!(f, "perhitungan uang melebihi batas i64"),
            Self::JamMonotonikGagal => {
                write!(f, "jam keamanan perangkat gagal dibaca")
            }
            Self::Perintah(e) => write!(f, "kesalahan perintah: {e}"),
            Self::Sqlite(e) => write!(f, "kesalahan database: {e}"),
        }
    }
}

impl std::error::Error for ErrorSesi {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Perintah(e) => Some(e),
            Self::Sqlite(e) => Some(e),
            _ => None,
        }
    }
}

impl From<ErrorPerintah> for ErrorSesi {
    fn from(value: ErrorPerintah) -> Self {
        Self::Perintah(value)
    }
}

impl From<rusqlite::Error> for ErrorSesi {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sqlite(value)
    }
}

/// Menghasilkan hash Argon2id dalam format string PHC dengan garam acak.
///
/// Sesuai `RFC-0025` (Opsi B) dan `ADR-0048`, PIN wajib tepat 6 digit angka ASCII (`0-9`).
///
/// # Errors
/// Mengembalikan [`ErrorSesi::PinTidakValid`] jika PIN bukan tepat 6 digit angka ASCII atau gagal di-hash.
pub fn buat_hash_pin(pin: &str) -> Result<String, ErrorSesi> {
    let panjang = crate::pin_dan_bawaan::BATAS_PANJANG_PIN;
    if pin.len() != panjang || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ErrorSesi::PinTidakValid(format!(
            "PIN harus tepat {panjang} digit angka"
        )));
    }
    let argon2 = Argon2::default();
    let hash = argon2
        .hash_password(pin.as_bytes())
        .map_err(|e| ErrorSesi::PinTidakValid(e.to_string()))?;
    Ok(hash.to_string())
}

/// Memverifikasi PIN terhadap string hash Argon2id (format PHC).
///
/// # Errors
/// Mengembalikan [`ErrorSesi::HashPinRusak`] jika string hash tidak valid.
pub fn verifikasi_pin(pin: &str, pin_hash: &str) -> Result<bool, ErrorSesi> {
    let parsed = PasswordHash::new(pin_hash).map_err(|e| ErrorSesi::HashPinRusak(e.to_string()))?;
    Ok(Argon2::default()
        .verify_password(pin.as_bytes(), &parsed)
        .is_ok())
}

/// Memverifikasi login PIN dengan batas percobaan salah dan penguncian bertahap (aturan A1).
///
/// Selama masa kunci aktif, bahkan PIN yang benar tetap ditolak.
/// Jika PIN benar setelah masa kunci berakhir, `failed_tries` direset ke `0`
/// dan `locked_until` dikosongkan.
///
/// # Errors
/// Mengembalikan [`ErrorSesi`] jika akun tidak ditemukan, nonaktif, terkunci,
/// peran tidak baku, atau PIN salah.
/// Hasil evaluasi status kunci PIN berbasis `CLOCK_BOOTTIME` (ADR-0049).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusKunciEvaluasi {
    /// Akun tidak sedang terkunci atau masa kunci sudah berakhir.
    Terbuka,
    /// Akun masih terkunci hingga `locked_until_boot_ms`.
    Terkunci {
        locked_until_boot_ms: i64,
        /// Bernilai `true` bila `locked_until_boot_ms` baru dipasang/direset (baris lama atau restart)
        /// sehingga wajib disimpan ke database.
        perlu_simpan: bool,
    },
}

/// Mengevaluasi status kunci PIN hanya menggunakan `CLOCK_BOOTTIME` (`boot_now`).
///
/// Aturan ADR-0049:
/// - Jam dinding (`locked_until_wall`) **tidak pernah** membuka kunci.
/// - `D = durasi_kunci_ms(failed_tries)` (bila korup `< 5`, konservatif 60 menit).
/// - Baris lama yang punya `locked_until_wall` tanpa `locked_until_boot_ms`:
///   set `boot_now + D`, simpan, terkunci.
/// - `boot_now >= locked_until_boot_ms`: terbuka.
/// - `boot_now < locked_until_boot_ms - D`: set `boot_now + D`, simpan, terkunci.
/// - Selain itu: terkunci.
#[must_use]
pub(crate) fn evaluasi_kunci_pengguna(
    failed_tries: i64,
    locked_until_wall: Option<i64>,
    locked_until_boot_ms: Option<i64>,
    boot_now: i64,
) -> StatusKunciEvaluasi {
    if locked_until_wall.is_none() && locked_until_boot_ms.is_none() {
        return StatusKunciEvaluasi::Terbuka;
    }
    let durasi = durasi_kunci_ms(failed_tries).unwrap_or(60 * 60_000);
    let Some(target) = locked_until_boot_ms else {
        return StatusKunciEvaluasi::Terkunci {
            locked_until_boot_ms: boot_now.saturating_add(durasi),
            perlu_simpan: true,
        };
    };
    if boot_now >= target {
        return StatusKunciEvaluasi::Terbuka;
    }
    if boot_now < target.saturating_sub(durasi) {
        return StatusKunciEvaluasi::Terkunci {
            locked_until_boot_ms: boot_now.saturating_add(durasi),
            perlu_simpan: true,
        };
    }
    StatusKunciEvaluasi::Terkunci {
        locked_until_boot_ms: target,
        perlu_simpan: false,
    }
}

/// Menyimpan jangkar `locked_until_boot_ms` baru saat baris lama atau pasca-restart dievaluasi.
///
/// # Errors
/// Mengembalikan [`rusqlite::Error`] bila penulisan ke `app_user` gagal.
pub(crate) fn simpan_jangkar_kunci_conn(
    conn: &rusqlite::Connection,
    user_id: &[u8; PANJANG_ID],
    target_boot_ms: i64,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE app_user SET locked_until_boot_ms = ?1 WHERE user_id = ?2",
        (target_boot_ms, &user_id[..]),
    )?;
    Ok(())
}

/// Memperbarui `device_state.last_seen_wall_ms` secara monotonik hanya untuk peringatan jam mundur.
/// Tidak pernah memblokir transaksi maupun membuka kunci PIN.
pub(crate) fn perbarui_last_seen_wall_ms_peringatan_tx(
    tx: &Transaction<'_>,
    sekarang_ms: i64,
) -> Result<(), rusqlite::Error> {
    tx.execute(
        "UPDATE device_state SET last_seen_wall_ms = MAX(last_seen_wall_ms, ?1) WHERE one = 1",
        [sekarang_ms],
    )?;
    Ok(())
}

/// Memverifikasi login PIN dengan membaca `CLOCK_BOOTTIME` produksi di dalam Rust (ADR-0049).
///
/// # Errors
/// Mengembalikan [`ErrorSesi`] jika `CLOCK_BOOTTIME` gagal dibaca, akun tidak ditemukan,
/// nonaktif, terkunci, peran tidak baku, atau PIN salah.
pub fn login_pin(
    db: &mut Database,
    user_id: &[u8; PANJANG_ID],
    pin: &str,
    sekarang_ms: i64,
) -> Result<PenggunaAktif, ErrorSesi> {
    let boot_ms =
        crate::jam_sistem::sekarang_boot_ms().map_err(|_| ErrorSesi::JamMonotonikGagal)?;
    login_pin_dengan_boot(db, user_id, pin, sekarang_ms, boot_ms)
}

/// Memverifikasi login PIN dengan nilai `CLOCK_BOOTTIME` (`boot_ms`) eksplisit.
///
/// # Errors
/// Mengembalikan [`ErrorSesi`] jika akun tidak ditemukan, nonaktif, terkunci,
/// peran tidak baku, atau PIN salah.
pub(crate) fn login_pin_dengan_boot(
    db: &mut Database,
    user_id: &[u8; PANJANG_ID],
    pin: &str,
    sekarang_ms: i64,
    boot_ms: i64,
) -> Result<PenggunaAktif, ErrorSesi> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let pengguna = verifikasi_login_tx(&tx, user_id, pin, sekarang_ms, boot_ms, true);
    let _ = perbarui_last_seen_wall_ms_peringatan_tx(&tx, sekarang_ms);
    tx.commit()?;
    pengguna
}

pub(crate) fn verifikasi_login_tx(
    tx: &Transaction<'_>,
    user_id: &[u8; PANJANG_ID],
    pin: &str,
    sekarang_ms: i64,
    boot_ms: i64,
    izinkan_nonaktif_pemilik_shift: bool,
) -> Result<PenggunaAktif, ErrorSesi> {
    struct BarisLoginPengguna {
        name: String,
        role_str: String,
        pin_hash: String,
        failed_tries: i64,
        locked_until: Option<i64>,
        locked_until_boot_ms: Option<i64>,
        active: i64,
    }

    let baris: Option<BarisLoginPengguna> = tx
        .query_row(
            "SELECT name, role, pin_hash, failed_tries, locked_until, locked_until_boot_ms, active
             FROM app_user WHERE user_id = ?1",
            [&user_id[..]],
            |r| {
                Ok(BarisLoginPengguna {
                    name: r.get(0)?,
                    role_str: r.get(1)?,
                    pin_hash: r.get(2)?,
                    failed_tries: r.get(3)?,
                    locked_until: r.get(4)?,
                    locked_until_boot_ms: r.get(5)?,
                    active: r.get(6)?,
                })
            },
        )
        .optional()?;

    let Some(BarisLoginPengguna {
        name,
        role_str,
        pin_hash,
        failed_tries,
        locked_until,
        locked_until_boot_ms,
        active,
    }) = baris
    else {
        return Err(ErrorSesi::PenggunaTidakDitemukan);
    };

    let hanya_tutup_shift = if active == 0 {
        if !izinkan_nonaktif_pemilik_shift || !adalah_pemilik_shift_terbuka_tx(tx, user_id)? {
            return Err(ErrorSesi::AkunNonaktif);
        }
        true
    } else {
        false
    };

    let role = if hanya_tutup_shift {
        // ADR-0036 syarat b: bila peran ikut berubah/terhapus pasca-atomic swap,
        // tetap izinkan sesi terbatas tutup shift sebagai Peran::Kasir.
        Peran::dari_str_baku(&role_str).unwrap_or(Peran::Cashier)
    } else {
        Peran::dari_str_baku(&role_str).ok_or(ErrorSesi::PeranTidakDikenal(role_str))?
    };

    if let StatusKunciEvaluasi::Terkunci {
        locked_until_boot_ms: target_baru,
        perlu_simpan,
    } = evaluasi_kunci_pengguna(failed_tries, locked_until, locked_until_boot_ms, boot_ms)
    {
        if perlu_simpan {
            simpan_jangkar_kunci_conn(tx, user_id, target_baru)?;
        }
        let sisa_ms = target_baru.saturating_sub(boot_ms);
        let tampil_wall_ms = sekarang_ms.saturating_add(sisa_ms);
        return Err(ErrorSesi::AkunTerkunci {
            terkunci_sampai_ms: tampil_wall_ms,
        });
    }

    let cocok = verifikasi_pin(pin, &pin_hash)?;
    if cocok {
        tx.execute(
            "UPDATE app_user
             SET failed_tries = 0, locked_until = NULL, locked_until_boot_ms = NULL
             WHERE user_id = ?1",
            [&user_id[..]],
        )?;
        return Ok(PenggunaAktif {
            user_id: *user_id,
            name,
            role,
            hanya_tutup_shift,
        });
    }

    let gagal_baru = failed_tries.saturating_add(1);
    if let Some(durasi) = durasi_kunci_ms(gagal_baru) {
        let sampai_wall = sekarang_ms.saturating_add(durasi);
        let sampai_boot = boot_ms.saturating_add(durasi);
        tx.execute(
            "UPDATE app_user
             SET failed_tries = ?1, locked_until = ?2, locked_until_boot_ms = ?3
             WHERE user_id = ?4",
            (gagal_baru, sampai_wall, sampai_boot, &user_id[..]),
        )?;
        Err(ErrorSesi::AkunTerkunci {
            terkunci_sampai_ms: sampai_wall,
        })
    } else {
        tx.execute(
            "UPDATE app_user
             SET failed_tries = ?1, locked_until = NULL, locked_until_boot_ms = NULL
             WHERE user_id = ?2",
            (gagal_baru, &user_id[..]),
        )?;
        Err(ErrorSesi::PinSalah {
            sisa_percobaan: BATAS_PERCOBAAN_SALAH.saturating_sub(gagal_baru),
        })
    }
}

fn adalah_pemilik_shift_terbuka_tx(
    tx: &Transaction<'_>,
    user_id: &[u8; PANJANG_ID],
) -> Result<bool, ErrorSesi> {
    let ada: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM cash_session WHERE closed_at IS NULL AND cashier_id = ?1 LIMIT 1",
            [&user_id[..]],
            |r| r.get(0),
        )
        .optional()?;
    Ok(ada.is_some())
}

/// Membuka kunci akun pengguna lain secara offline oleh supervisor/manajer/pemilik (aturan B1).
///
/// # Errors
/// Mengembalikan [`ErrorSesi`] jika `CLOCK_BOOTTIME` gagal dibaca, membuka kunci diri sendiri,
/// PIN atasan salah, peran atasan tidak berwenang, atau akun target tidak ditemukan.
pub fn buka_kunci_pengguna(
    db: &mut Database,
    actor_user_id: &[u8; PANJANG_ID],
    actor_pin: &str,
    target_user_id: &[u8; PANJANG_ID],
    sekarang_ms: i64,
) -> Result<(), ErrorSesi> {
    let boot_ms =
        crate::jam_sistem::sekarang_boot_ms().map_err(|_| ErrorSesi::JamMonotonikGagal)?;
    buka_kunci_pengguna_dengan_boot(
        db,
        actor_user_id,
        actor_pin,
        target_user_id,
        sekarang_ms,
        boot_ms,
    )
}

/// Versi [`buka_kunci_pengguna`] dengan `boot_ms` eksplisit (untuk tes deterministik di `ata-core`).
///
/// # Errors
/// Sama seperti [`buka_kunci_pengguna`].
pub(crate) fn buka_kunci_pengguna_dengan_boot(
    db: &mut Database,
    actor_user_id: &[u8; PANJANG_ID],
    actor_pin: &str,
    target_user_id: &[u8; PANJANG_ID],
    sekarang_ms: i64,
    boot_ms: i64,
) -> Result<(), ErrorSesi> {
    if actor_user_id == target_user_id {
        return Err(ErrorSesi::TidakBolehBukaKunciSendiri);
    }

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    // ADR-0036 syarat a: buka_kunci_pengguna wajib tetap menolak semua pengguna active == 0.
    let hasil_actor =
        verifikasi_login_tx(&tx, actor_user_id, actor_pin, sekarang_ms, boot_ms, false);
    let actor = match hasil_actor {
        Ok(pengguna) => pengguna,
        Err(err) => {
            tx.commit()?;
            return Err(err);
        }
    };

    if !actor.role.boleh_buka_kunci() {
        return Err(ErrorSesi::IzinDitolak);
    }

    let berubah = tx.execute(
        "UPDATE app_user
         SET failed_tries = 0, locked_until = NULL, locked_until_boot_ms = NULL
         WHERE user_id = ?1",
        [&target_user_id[..]],
    )?;
    if berubah == 0 {
        return Err(ErrorSesi::PenggunaTidakDitemukan);
    }

    tx.commit()?;
    Ok(())
}

/// Membuka satu sesi kasir baru (`SESSION_OPEN`) dalam satu transaksi database.
///
/// Sesuai aturan C1, semua 4 peran baku boleh membuka kasir.
///
/// # Errors
/// Mengembalikan [`ErrorSesi`] jika pelaku tidak aktif, modal negatif,
/// sudah ada sesi terbuka, atau `device_state` belum siap.
pub fn buka_kasir(db: &mut Database, input: &InputBukaKasir) -> Result<HasilBukaKasir, ErrorSesi> {
    if input.opening_cash < 0 {
        return Err(ErrorSesi::NominalTidakValid(
            "modal awal tidak boleh negatif".to_owned(),
        ));
    }

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    pastikan_pengguna_aktif(&tx, &input.actor_user_id)?;

    let ada_sesi: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM cash_session WHERE closed_at IS NULL LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if ada_sesi.is_some() {
        return Err(ErrorSesi::SesiSudahTerbuka);
    }

    let state = baca_device_state(&tx)?;
    let header = CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: state.tenant_id.to_vec(),
        store_id: state.store_id.to_vec(),
        device_id: state.device_id.to_vec(),
        device_seq: state.next_seq,
        command_id: input.command_id.to_vec(),
        command_type: CommandType::SessionOpen as i32,
        occurred_at_ms: input.occurred_at_ms,
        business_date: input.business_date,
        catalog_version: input.catalog_version,
        actor_user_id: input.actor_user_id.to_vec(),
    };
    let body = SessionOpenBody {
        session_id: input.session_id.to_vec(),
        opening_cash: input.opening_cash,
    };
    let perintah = buat_perintah(&header, &body, state.head_hash)?;

    tx.execute(
        "INSERT INTO cash_session
         (session_id, business_date, cashier_id, opened_at, opening_cash)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            &input.session_id[..],
            i64::from(input.business_date),
            &input.actor_user_id[..],
            input.occurred_at_ms,
            input.opening_cash,
        ),
    )?;

    simpan_perintah_dan_majukan_state(&tx, state.next_seq, &input.command_id, &perintah)?;
    tx.commit()?;

    Ok(HasilBukaKasir {
        session_id: input.session_id,
        device_seq: state.next_seq,
        hash: perintah.hash,
    })
}

/// Mencatat mutasi kas masuk/keluar (`CASH_MOVE`) pada sesi kasir yang sedang terbuka.
///
/// Sesuai aturan C1, semua 4 peran baku boleh mencatat kas masuk/keluar.
///
/// # Errors
/// Mengembalikan [`ErrorSesi`] jika pelaku tidak aktif, tidak ada sesi terbuka,
/// nominal nol, kategori tidak valid, atau alasan kosong untuk kategori `Lainnya`.
pub fn catat_kas(db: &mut Database, input: &InputKasGerak) -> Result<HasilKasGerak, ErrorSesi> {
    if input.amount == 0 {
        return Err(ErrorSesi::NominalTidakValid(
            "nominal kas masuk/keluar tidak boleh nol".to_owned(),
        ));
    }
    if input.category == CashMoveCategory::Unspecified {
        return Err(ErrorSesi::Perintah(ErrorPerintah::KategoriKasTidakDikenal(
            input.category as i32,
        )));
    }
    if input.category == CashMoveCategory::Lainnya && input.reason.trim().is_empty() {
        return Err(ErrorSesi::AlasanWajib);
    }

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    pastikan_pengguna_aktif(&tx, &input.actor_user_id)?;
    let (session_id, business_date, _) = baca_sesi_terbuka(&tx)?;
    let state = baca_device_state(&tx)?;

    let header = CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: state.tenant_id.to_vec(),
        store_id: state.store_id.to_vec(),
        device_id: state.device_id.to_vec(),
        device_seq: state.next_seq,
        command_id: input.command_id.to_vec(),
        command_type: CommandType::CashMove as i32,
        occurred_at_ms: input.occurred_at_ms,
        business_date,
        catalog_version: input.catalog_version,
        actor_user_id: input.actor_user_id.to_vec(),
    };
    let body = CashMoveBody {
        movement_id: input.movement_id.to_vec(),
        session_id: session_id.to_vec(),
        amount: input.amount,
        category: input.category as i32,
        reason: input.reason.clone(),
    };
    let perintah = buat_perintah(&header, &body, state.head_hash)?;

    tx.execute(
        "INSERT INTO cash_movement (movement_id, session_id, amount, category, reason)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            &input.movement_id[..],
            &session_id[..],
            input.amount,
            nama_kategori_kas(input.category),
            &input.reason,
        ),
    )?;

    simpan_perintah_dan_majukan_state(&tx, state.next_seq, &input.command_id, &perintah)?;
    tx.commit()?;

    Ok(HasilKasGerak {
        movement_id: input.movement_id,
        session_id,
        device_seq: state.next_seq,
        hash: perintah.hash,
    })
}

/// Menutup sesi kasir yang sedang terbuka (`SESSION_CLOSE`) dalam satu transaksi database.
///
/// Menghitung:
/// - `expected_cash = opening_cash + SUM(sale.total) + SUM(cash_movement.amount)`
/// - `difference = counted_cash - expected_cash`
///
/// Sesuai aturan C1, semua 4 peran baku boleh menutup kasir.
///
/// # Errors
/// Mengembalikan [`ErrorSesi`] jika pelaku tidak aktif, tidak ada sesi terbuka,
/// nominal negatif, setoran melebihi uang yang dihitung, atau terjadi overflow.
pub fn tutup_kasir(
    db: &mut Database,
    input: &InputTutupKasir,
) -> Result<HasilTutupKasir, ErrorSesi> {
    if input.counted_cash < 0 {
        return Err(ErrorSesi::NominalTidakValid(
            "uang dihitung tidak boleh negatif".to_owned(),
        ));
    }
    if input.deposited_cash < 0 {
        return Err(ErrorSesi::NominalTidakValid(
            "uang disetor tidak boleh negatif".to_owned(),
        ));
    }
    if input.deposited_cash > input.counted_cash {
        return Err(ErrorSesi::NominalTidakValid(
            "uang disetor tidak boleh melebihi uang dihitung".to_owned(),
        ));
    }

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let (session_id, business_date, opening_cash, pemilik_shift) =
        baca_sesi_terbuka_dengan_pemilik(&tx)?;
    pastikan_pengguna_aktif_atau_pemilik_shift(&tx, &input.actor_user_id, &pemilik_shift)?;

    let total_penjualan: i64 = tx.query_row(
        "SELECT COALESCE(SUM(total), 0) FROM sale WHERE session_id = ?1",
        [&session_id[..]],
        |r| r.get(0),
    )?;
    let total_kas: i64 = tx.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM cash_movement WHERE session_id = ?1",
        [&session_id[..]],
        |r| r.get(0),
    )?;

    let expected_cash = opening_cash
        .checked_add(total_penjualan)
        .and_then(|v| v.checked_add(total_kas))
        .ok_or(ErrorSesi::LuapanAritmetika)?;
    let difference = input
        .counted_cash
        .checked_sub(expected_cash)
        .ok_or(ErrorSesi::LuapanAritmetika)?;

    let state = baca_device_state(&tx)?;
    let header = CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: state.tenant_id.to_vec(),
        store_id: state.store_id.to_vec(),
        device_id: state.device_id.to_vec(),
        device_seq: state.next_seq,
        command_id: input.command_id.to_vec(),
        command_type: CommandType::SessionClose as i32,
        occurred_at_ms: input.occurred_at_ms,
        business_date,
        catalog_version: input.catalog_version,
        actor_user_id: input.actor_user_id.to_vec(),
    };
    let body = SessionCloseBody {
        session_id: session_id.to_vec(),
        counted_cash: input.counted_cash,
        difference,
        deposited_cash: input.deposited_cash,
    };
    let perintah = buat_perintah(&header, &body, state.head_hash)?;

    let berubah = tx.execute(
        "UPDATE cash_session
         SET closed_at = ?1, counted_cash = ?2, deposited_cash = ?3
         WHERE session_id = ?4 AND closed_at IS NULL",
        (
            input.occurred_at_ms,
            input.counted_cash,
            input.deposited_cash,
            &session_id[..],
        ),
    )?;
    if berubah == 0 {
        return Err(ErrorSesi::TidakAdaSesiTerbuka);
    }

    // BUG-0021 (pilihan C): batalkan semua keranjang open saat tutup kasir.
    // Keranjang held dibiarkan tetap held dan harganya disegarkan saat dilanjutkan.
    tx.execute(
        "UPDATE cart SET state = 'dropped', revision = revision + 1 WHERE state = 'open'",
        [],
    )?;

    simpan_perintah_dan_majukan_state(&tx, state.next_seq, &input.command_id, &perintah)?;
    tx.commit()?;

    Ok(HasilTutupKasir {
        session_id,
        expected_cash,
        counted_cash: input.counted_cash,
        difference,
        deposited_cash: input.deposited_cash,
        device_seq: state.next_seq,
        hash: perintah.hash,
    })
}

pub(crate) struct StatePerangkat {
    pub(crate) tenant_id: [u8; PANJANG_ID],
    pub(crate) store_id: [u8; PANJANG_ID],
    pub(crate) device_id: [u8; PANJANG_ID],
    pub(crate) device_code: String,
    pub(crate) store_code: String,
    pub(crate) next_seq: u64,
    pub(crate) head_hash: [u8; PANJANG_HASH],
}

pub(crate) fn pastikan_pengguna_aktif(
    tx: &Transaction<'_>,
    user_id: &[u8; PANJANG_ID],
) -> Result<Peran, ErrorSesi> {
    let baris: Option<(String, i64)> = tx
        .query_row(
            "SELECT role, active FROM app_user WHERE user_id = ?1",
            [&user_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let Some((role_str, active)) = baris else {
        return Err(ErrorSesi::PenggunaTidakDitemukan);
    };
    if active == 0 {
        return Err(ErrorSesi::AkunNonaktif);
    }
    Peran::dari_str_baku(&role_str).ok_or(ErrorSesi::PeranTidakDikenal(role_str))
}

fn pastikan_pengguna_aktif_atau_pemilik_shift(
    tx: &Transaction<'_>,
    actor_user_id: &[u8; PANJANG_ID],
    pemilik_shift: &[u8; PANJANG_ID],
) -> Result<Peran, ErrorSesi> {
    let baris: Option<(String, i64)> = tx
        .query_row(
            "SELECT role, active FROM app_user WHERE user_id = ?1",
            [&actor_user_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let Some((role_str, active)) = baris else {
        return Err(ErrorSesi::PenggunaTidakDitemukan);
    };
    if active == 0 && actor_user_id != pemilik_shift {
        return Err(ErrorSesi::AkunNonaktif);
    }
    Peran::dari_str_baku(&role_str).ok_or(ErrorSesi::PeranTidakDikenal(role_str))
}

pub(crate) fn baca_sesi_terbuka(
    tx: &Transaction<'_>,
) -> Result<([u8; PANJANG_ID], u32, i64), ErrorSesi> {
    let (session_id, business_date, opening_cash, _) = baca_sesi_terbuka_dengan_pemilik(tx)?;
    Ok((session_id, business_date, opening_cash))
}

fn baca_sesi_terbuka_dengan_pemilik(
    tx: &Transaction<'_>,
) -> Result<([u8; PANJANG_ID], u32, i64, [u8; PANJANG_ID]), ErrorSesi> {
    let baris: Option<(Vec<u8>, i64, i64, Vec<u8>)> = tx
        .query_row(
            "SELECT session_id, business_date, opening_cash, cashier_id
             FROM cash_session WHERE closed_at IS NULL LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;

    let Some((session_vec, business_date_i64, opening_cash, cashier_vec)) = baris else {
        return Err(ErrorSesi::TidakAdaSesiTerbuka);
    };

    let session_id = slice_ke_16(&session_vec, "session_id")?;
    let cashier_id = slice_ke_16(&cashier_vec, "cashier_id")?;
    let business_date = u32::try_from(business_date_i64)
        .map_err(|_| ErrorSesi::DataPerangkatRusak("business_date tidak valid".to_owned()))?;
    Ok((session_id, business_date, opening_cash, cashier_id))
}

pub(crate) fn baca_device_state(tx: &Transaction<'_>) -> Result<StatePerangkat, ErrorSesi> {
    struct BarisState {
        tenant_vec: Vec<u8>,
        store_vec: Vec<u8>,
        device_vec: Vec<u8>,
        device_code: String,
        store_code: String,
        next_seq_i64: i64,
        head_vec: Vec<u8>,
    }

    let baris: Option<BarisState> = tx
        .query_row(
            "SELECT tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash
             FROM device_state WHERE one = 1",
            [],
            |r| {
                Ok(BarisState {
                    tenant_vec: r.get(0)?,
                    store_vec: r.get(1)?,
                    device_vec: r.get(2)?,
                    device_code: r.get(3)?,
                    store_code: r.get(4)?,
                    next_seq_i64: r.get(5)?,
                    head_vec: r.get(6)?,
                })
            },
        )
        .optional()?;

    let Some(b) = baris else {
        return Err(ErrorSesi::PerangkatBelumSiap);
    };

    let next_seq = u64::try_from(b.next_seq_i64)
        .map_err(|_| ErrorSesi::DataPerangkatRusak("next_seq negatif".to_owned()))?;
    if next_seq == 0 {
        return Err(ErrorSesi::DataPerangkatRusak(
            "next_seq bernilai 0".to_owned(),
        ));
    }

    Ok(StatePerangkat {
        tenant_id: slice_ke_16(&b.tenant_vec, "tenant_id")?,
        store_id: slice_ke_16(&b.store_vec, "store_id")?,
        device_id: slice_ke_16(&b.device_vec, "device_id")?,
        device_code: b.device_code,
        store_code: b.store_code,
        next_seq,
        head_hash: slice_ke_32(&b.head_vec, "head_hash")?,
    })
}

pub(crate) fn simpan_perintah_dan_majukan_state(
    tx: &Transaction<'_>,
    device_seq: u64,
    command_id: &[u8; PANJANG_ID],
    perintah: &crate::perintah::PerintahTersandi,
) -> Result<(), ErrorSesi> {
    let seq_i64 = i64::try_from(device_seq).map_err(|_| ErrorSesi::LuapanAritmetika)?;
    let next_seq_i64 = device_seq
        .checked_add(1)
        .and_then(|v| i64::try_from(v).ok())
        .ok_or(ErrorSesi::LuapanAritmetika)?;

    tx.execute(
        "INSERT INTO command (device_seq, command_id, header, body, prev_hash, hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (
            seq_i64,
            &command_id[..],
            &perintah.header,
            &perintah.body,
            &perintah.prev_hash[..],
            &perintah.hash[..],
        ),
    )?;
    tx.execute(
        "UPDATE device_state SET next_seq = ?1, head_hash = ?2 WHERE one = 1",
        (next_seq_i64, &perintah.hash[..]),
    )?;
    Ok(())
}

fn slice_ke_16(data: &[u8], nama: &str) -> Result<[u8; PANJANG_ID], ErrorSesi> {
    data.try_into()
        .map_err(|_| ErrorSesi::DataPerangkatRusak(format!("panjang {nama} bukan 16 byte")))
}

fn slice_ke_32(data: &[u8], nama: &str) -> Result<[u8; PANJANG_HASH], ErrorSesi> {
    data.try_into()
        .map_err(|_| ErrorSesi::DataPerangkatRusak(format!("panjang {nama} bukan 32 byte")))
}

const fn nama_kategori_kas(kategori: CashMoveCategory) -> &'static str {
    match kategori {
        CashMoveCategory::ListrikAir => "listrik_air",
        CashMoveCategory::Gaji => "gaji",
        CashMoveCategory::Sewa => "sewa",
        CashMoveCategory::Perlengkapan => "perlengkapan",
        CashMoveCategory::AmbilPribadi => "ambil_pribadi",
        CashMoveCategory::SetorBank => "setor_bank",
        CashMoveCategory::Lainnya => "lainnya",
        CashMoveCategory::Unspecified => "tidak_ditentukan",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{KunciDb, buka_db_memori};
    use crate::perintah::{PerintahTersandi, hash_awal, verifikasi_rantai};

    const TENANT: [u8; 16] = [1u8; 16];
    const STORE: [u8; 16] = [2u8; 16];
    const DEVICE: [u8; 16] = [3u8; 16];
    const KASIR: [u8; 16] = [10u8; 16];
    const SUPERVISOR: [u8; 16] = [11u8; 16];
    const OWNER: [u8; 16] = [12u8; 16];

    fn siapkan_db() -> Database {
        let db = buka_db_memori(&KunciDb::dari_bytes([0x55; 32])).unwrap();
        let awal = hash_awal(&TENANT, &DEVICE);
        db.conn()
            .execute(
                "INSERT INTO device_state
                 (one, tenant_id, store_id, device_id, device_code, next_seq, head_hash)
                 VALUES (1, ?1, ?2, ?3, 'K01', 1, ?4)",
                (&TENANT[..], &STORE[..], &DEVICE[..], &awal[..]),
            )
            .unwrap();
        db
    }

    fn tambah_pengguna(
        db: &Database,
        id: &[u8; 16],
        nama: &str,
        role: Peran,
        pin: &str,
        active: i64,
    ) {
        let hash = buat_hash_pin(pin).unwrap();
        db.conn()
            .execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                (&id[..], nama, role.ke_str(), hash, active),
            )
            .unwrap();
    }

    fn baca_semua_perintah(db: &Database) -> Vec<PerintahTersandi> {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT header, body, prev_hash, hash
                 FROM command ORDER BY device_seq ASC",
            )
            .unwrap();
        stmt.query_map([], |row| {
            let header: Vec<u8> = row.get(0)?;
            let body: Vec<u8> = row.get(1)?;
            let prev_vec: Vec<u8> = row.get(2)?;
            let hash_vec: Vec<u8> = row.get(3)?;
            let prev_hash: [u8; 32] = prev_vec.try_into().unwrap();
            let hash: [u8; 32] = hash_vec.try_into().unwrap();
            Ok(PerintahTersandi {
                header,
                body,
                prev_hash,
                hash,
            })
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
    }

    #[test]
    fn hash_dan_verifikasi_pin_argon2id() {
        let h1 = buat_hash_pin("123456").unwrap();
        let h2 = buat_hash_pin("123456").unwrap();
        assert!(h1.starts_with("$argon2id$"));
        // Garam acak harus membuat hash berbeda walau PIN sama.
        assert_ne!(h1, h2);
        assert!(verifikasi_pin("123456", &h1).unwrap());
        assert!(!verifikasi_pin("654321", &h1).unwrap());
        assert!(verifikasi_pin("123456", "bukan-hash-phc").is_err());
        for pin_buruk in [
            "",
            "1234",
            "12345",
            "1234567",
            "123456789012",
            "12345a",
            "12 345",
            "-12345",
            "١٢٣٤٥٦",
        ] {
            assert!(
                buat_hash_pin(pin_buruk).is_err(),
                "buat_hash_pin wajib menolak '{pin_buruk}'"
            );
        }
    }

    #[test]
    fn pin_salah_berulang_mengunci_bertahap_dan_reset_saat_benar() {
        let mut db = siapkan_db();
        tambah_pengguna(&db, &KASIR, "Budi", Peran::Cashier, "246810", 1);

        let t0: i64 = 1_766_650_000_000;
        let b0: i64 = 10_000;

        // 4 kali salah pertama belum mengunci.
        for i in 1..=4 {
            let err =
                login_pin_dengan_boot(&mut db, &KASIR, "000000", t0 + i * 1000, b0 + i * 1000)
                    .unwrap_err();
            assert!(matches!(
                err,
                ErrorSesi::PinSalah { sisa_percobaan } if sisa_percobaan == 5 - i
            ));
        }

        // Kesalahan ke-5 mengunci 5 menit.
        let err5 =
            login_pin_dengan_boot(&mut db, &KASIR, "000000", t0 + 5_000, b0 + 5_000).unwrap_err();
        let kunci1 = t0 + 5_000 + 5 * 60_000;
        let boot_kunci1 = b0 + 5_000 + 5 * 60_000;
        assert!(matches!(
            err5,
            ErrorSesi::AkunTerkunci { terkunci_sampai_ms } if terkunci_sampai_ms == kunci1
        ));

        // Selama terkunci, bahkan PIN BENAR wajib ditolak.
        // Waktu buka kunci yang dilaporkan selalu sekarang_ms + sisa boot (1 ms), bukan jam lama.
        let wall_maju = kunci1 + 86_400_000;
        let err_benar_saat_kunci =
            login_pin_dengan_boot(&mut db, &KASIR, "246810", wall_maju, boot_kunci1 - 1)
                .unwrap_err();
        assert!(matches!(
            err_benar_saat_kunci,
            ErrorSesi::AkunTerkunci { terkunci_sampai_ms } if terkunci_sampai_ms == wall_maju + 1
        ));

        // Setelah masa kunci boot lewat, salah lagi mengunci 15 menit.
        let err6 =
            login_pin_dengan_boot(&mut db, &KASIR, "999999", kunci1, boot_kunci1).unwrap_err();
        let kunci2 = kunci1 + 15 * 60_000;
        let boot_kunci2 = boot_kunci1 + 15 * 60_000;
        assert!(matches!(
            err6,
            ErrorSesi::AkunTerkunci { terkunci_sampai_ms } if terkunci_sampai_ms == kunci2
        ));

        // Setelah boot_kunci2 lewat, PIN benar membuka dan mereset failed_tries + locked_until_boot_ms.
        let ok = login_pin_dengan_boot(&mut db, &KASIR, "246810", kunci2, boot_kunci2).unwrap();
        assert_eq!(ok.user_id, KASIR);
        assert_eq!(ok.role, Peran::Cashier);

        let (tries, locked, locked_boot): (i64, Option<i64>, Option<i64>) = db
            .conn()
            .query_row(
                "SELECT failed_tries, locked_until, locked_until_boot_ms FROM app_user WHERE user_id = ?1",
                [&KASIR[..]],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(tries, 0);
        assert_eq!(locked, None);
        assert_eq!(locked_boot, None);
    }

    #[test]
    fn akun_nonaktif_ditolak() {
        let mut db = siapkan_db();
        tambah_pengguna(&db, &KASIR, "Sari", Peran::Cashier, "112233", 0);

        let err = login_pin(&mut db, &KASIR, "112233", 1_766_650_000_000).unwrap_err();
        assert!(matches!(err, ErrorSesi::AkunNonaktif));
    }

    #[test]
    fn buka_kunci_offline_oleh_atasan() {
        let mut db = siapkan_db();
        tambah_pengguna(&db, &KASIR, "Budi", Peran::Cashier, "123456", 1);
        tambah_pengguna(&db, &SUPERVISOR, "Dina", Peran::Supervisor, "999999", 1);
        tambah_pengguna(&db, &OWNER, "Pak Eko", Peran::Owner, "888888", 1);

        let t0: i64 = 1_766_650_000_000;
        for _ in 0..5 {
            let _ = login_pin(&mut db, &KASIR, "000000", t0);
        }

        // Kasir tidak boleh membuka kunci siapa pun.
        let err_kasir =
            buka_kunci_pengguna(&mut db, &KASIR, "123456", &SUPERVISOR, t0 + 10).unwrap_err();
        assert!(matches!(err_kasir, ErrorSesi::AkunTerkunci { .. }));

        // Atasan tidak boleh membuka kunci dirinya sendiri.
        let err_sendiri =
            buka_kunci_pengguna(&mut db, &SUPERVISOR, "999999", &SUPERVISOR, t0 + 10).unwrap_err();
        assert!(matches!(err_sendiri, ErrorSesi::TidakBolehBukaKunciSendiri));

        // PIN atasan salah ditolak.
        let err_pin =
            buka_kunci_pengguna(&mut db, &SUPERVISOR, "111111", &KASIR, t0 + 10).unwrap_err();
        assert!(matches!(err_pin, ErrorSesi::PinSalah { .. }));

        // Supervisor dengan PIN benar membuka kunci kasir.
        buka_kunci_pengguna(&mut db, &SUPERVISOR, "999999", &KASIR, t0 + 20).unwrap();

        // Kasir sekarang bisa langsung login dengan PIN benar.
        let ok = login_pin(&mut db, &KASIR, "123456", t0 + 30).unwrap();
        assert_eq!(ok.user_id, KASIR);
    }

    #[test]
    fn siklus_buka_kas_tutup_dan_hanya_satu_sesi_terbuka() {
        let mut db = siapkan_db();
        tambah_pengguna(&db, &KASIR, "Budi", Peran::Cashier, "123456", 1);
        tambah_pengguna(&db, &OWNER, "Pak Eko", Peran::Owner, "888888", 1);

        let t0: i64 = 1_766_650_000_000;

        // Kas gerak dan tutup kasir sebelum ada sesi terbuka wajib gagal.
        let err_kas_awal = catat_kas(
            &mut db,
            &InputKasGerak {
                command_id: [20u8; 16],
                movement_id: [21u8; 16],
                actor_user_id: KASIR,
                occurred_at_ms: t0,
                catalog_version: 1,
                amount: -10_000,
                category: CashMoveCategory::Perlengkapan,
                reason: "Beli lakban".to_owned(),
            },
        )
        .unwrap_err();
        assert!(matches!(err_kas_awal, ErrorSesi::TidakAdaSesiTerbuka));

        // Buka kasir pertama oleh kasir.
        let buka = buka_kasir(
            &mut db,
            &InputBukaKasir {
                command_id: [30u8; 16],
                session_id: [31u8; 16],
                actor_user_id: KASIR,
                business_date: 20261225,
                occurred_at_ms: t0,
                catalog_version: 1,
                opening_cash: 200_000,
            },
        )
        .unwrap();
        assert_eq!(buka.device_seq, 1);

        // Buka kasir kedua saat sesi pertama masih terbuka wajib ditolak.
        let err_ganda = buka_kasir(
            &mut db,
            &InputBukaKasir {
                command_id: [32u8; 16],
                session_id: [33u8; 16],
                actor_user_id: OWNER,
                business_date: 20261225,
                occurred_at_ms: t0 + 1000,
                catalog_version: 1,
                opening_cash: 100_000,
            },
        )
        .unwrap_err();
        assert!(matches!(err_ganda, ErrorSesi::SesiSudahTerbuka));

        // Kas nominal 0 dan kategori Lainnya tanpa alasan ditolak.
        let err_nol = catat_kas(
            &mut db,
            &InputKasGerak {
                command_id: [40u8; 16],
                movement_id: [41u8; 16],
                actor_user_id: KASIR,
                occurred_at_ms: t0 + 2000,
                catalog_version: 1,
                amount: 0,
                category: CashMoveCategory::Perlengkapan,
                reason: "kosong".to_owned(),
            },
        )
        .unwrap_err();
        assert!(matches!(err_nol, ErrorSesi::NominalTidakValid(_)));

        let err_alasan = catat_kas(
            &mut db,
            &InputKasGerak {
                command_id: [42u8; 16],
                movement_id: [43u8; 16],
                actor_user_id: KASIR,
                occurred_at_ms: t0 + 2500,
                catalog_version: 1,
                amount: -5_000,
                category: CashMoveCategory::Lainnya,
                reason: "   ".to_owned(),
            },
        )
        .unwrap_err();
        assert!(matches!(err_alasan, ErrorSesi::AlasanWajib));

        // Kas keluar Rp25.000 dan kas masuk Rp50.000.
        let keluar = catat_kas(
            &mut db,
            &InputKasGerak {
                command_id: [44u8; 16],
                movement_id: [45u8; 16],
                actor_user_id: KASIR,
                occurred_at_ms: t0 + 3000,
                catalog_version: 1,
                amount: -25_000,
                category: CashMoveCategory::Perlengkapan,
                reason: "Kantong plastik".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(keluar.device_seq, 2);

        let masuk = catat_kas(
            &mut db,
            &InputKasGerak {
                command_id: [46u8; 16],
                movement_id: [47u8; 16],
                actor_user_id: OWNER,
                occurred_at_ms: t0 + 4000,
                catalog_version: 1,
                amount: 50_000,
                category: CashMoveCategory::Lainnya,
                reason: "Tambahan uang kembalian".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(masuk.device_seq, 3);

        // Sisipkan satu penjualan tunai Rp75.000 untuk menguji hitungan tutup kasir.
        db.conn()
            .execute(
                "INSERT INTO sale
                 (sale_id, session_id, device_seq, receipt_no, total, paid, change_due, created_at)
                 VALUES (?1, ?2, 99, 'T1-K01-20261225-001', 75000, 100000, 25000, ?3)",
                (&[50u8; 16][..], &[31u8; 16][..], t0 + 5000),
            )
            .unwrap();

        // Uang seharusnya = 200.000 - 25.000 + 50.000 + 75.000 = 300.000.
        // Setoran melebihi uang dihitung ditolak.
        let err_setor = tutup_kasir(
            &mut db,
            &InputTutupKasir {
                command_id: [60u8; 16],
                actor_user_id: KASIR,
                occurred_at_ms: t0 + 6000,
                catalog_version: 1,
                counted_cash: 295_000,
                deposited_cash: 300_000,
            },
        )
        .unwrap_err();
        assert!(matches!(err_setor, ErrorSesi::NominalTidakValid(_)));

        // Tutup kasir dengan selisih kurang Rp5.000 (dihitung 295.000, disetor 250.000).
        let tutup = tutup_kasir(
            &mut db,
            &InputTutupKasir {
                command_id: [61u8; 16],
                actor_user_id: KASIR,
                occurred_at_ms: t0 + 7000,
                catalog_version: 1,
                counted_cash: 295_000,
                deposited_cash: 250_000,
            },
        )
        .unwrap();
        assert_eq!(tutup.expected_cash, 300_000);
        assert_eq!(tutup.difference, -5_000);
        assert_eq!(tutup.deposited_cash, 250_000);
        assert_eq!(tutup.device_seq, 4);

        // Tutup ulang wajib ditolak.
        let err_tutup_ulang = tutup_kasir(
            &mut db,
            &InputTutupKasir {
                command_id: [62u8; 16],
                actor_user_id: KASIR,
                occurred_at_ms: t0 + 8000,
                catalog_version: 1,
                counted_cash: 295_000,
                deposited_cash: 250_000,
            },
        )
        .unwrap_err();
        assert!(matches!(err_tutup_ulang, ErrorSesi::TidakAdaSesiTerbuka));

        // Setelah ditutup, sesi baru boleh dibuka kembali dan rantai hash tetap tersambung.
        let buka2 = buka_kasir(
            &mut db,
            &InputBukaKasir {
                command_id: [70u8; 16],
                session_id: [71u8; 16],
                actor_user_id: OWNER,
                business_date: 20261226,
                occurred_at_ms: t0 + 9000,
                catalog_version: 1,
                opening_cash: 150_000,
            },
        )
        .unwrap();
        assert_eq!(buka2.device_seq, 5);

        let rantai = baca_semua_perintah(&db);
        assert_eq!(rantai.len(), 5);
        verifikasi_rantai(&TENANT, &DEVICE, &rantai).unwrap();
    }
}
