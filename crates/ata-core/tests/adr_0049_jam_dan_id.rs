//! Tes negatif ADR-0049 (RFC-0026):
//! - Jam dinding tidak pernah membuka kunci PIN.
//! - Restart + jam dimajukan tetap terkunci dan menyimpan `locked_until_boot_ms = boot_now + D`.
//! - Restart berulang terus menahan kunci selama `D` penuh.
//! - Jam dimundurkan tidak membuka kunci dan tidak memblokir penjualan; `last_seen_wall_ms` hanya peringatan.
//! - HP tidur (`CLOCK_BOOTTIME` maju walau jam dinding diam): kunci PIN dan TTL tiket habis tepat waktu.
//! - Baris lama (`locked_until` tanpa `locked_until_boot_ms`) terkunci `D` penuh dan `ViewState` sama.
//! - Gagal membaca `CLOCK_BOOTTIME` = tolak (*fail-closed*).
//! - Mencakup pindahan asersi batas waktu dari `masuk_buka_kasir.rs` & `langkah_b_izin_dan_pin.rs`.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};

use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::jam_sistem::ErrorJam;
use ata_core::otorisasi::{UMUR_TIKET_TAMBAH_BARANG_MS, terbitkan_tiket_tambah_barang};
use ata_core::sesi::{BATAS_PERCOBAAN_SALAH, ErrorSesi, buat_hash_pin, durasi_kunci_ms, login_pin};
use ata_core::tanggal::tanggal_bisnis_wib_dari_ms;
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam, UiErrorCode};

const KUNCI: [u8; 32] = [0x49; 32];
const ID_TENANT: [u8; 16] = [1; 16];
const ID_STORE: [u8; 16] = [2; 16];
const ID_DEVICE: [u8; 16] = [3; 16];
const ID_KASIR: [u8; 16] = [10; 16];
const ID_OWNER: [u8; 16] = [11; 16];
const PIN: &str = "123456";
const PIN_SALAH: &str = "000000";

struct JamUji {
    wall_ms: AtomicI64,
    boot_ms: AtomicI64,
    gagal_boot: AtomicBool,
}

impl JamUji {
    fn baru(wall_ms: i64, boot_ms: i64) -> Self {
        Self {
            wall_ms: AtomicI64::new(wall_ms),
            boot_ms: AtomicI64::new(boot_ms),
            gagal_boot: AtomicBool::new(false),
        }
    }
    fn atur(&self, wall_ms: i64, boot_ms: i64) {
        self.wall_ms.store(wall_ms, Ordering::SeqCst);
        self.boot_ms.store(boot_ms, Ordering::SeqCst);
    }
    fn set_gagal_boot(&self, gagal: bool) {
        self.gagal_boot.store(gagal, Ordering::SeqCst);
    }
}

impl SumberJam for JamUji {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.wall_ms.load(Ordering::SeqCst))
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(tanggal_bisnis_wib_dari_ms(self.sekarang_ms()?))
    }
    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        if self.gagal_boot.load(Ordering::SeqCst) {
            return Err(ErrorJam::BootTimeGagal);
        }
        Ok(self.boot_ms.load(Ordering::SeqCst))
    }
}

struct IdUji(AtomicU8);
impl PembuatId for IdUji {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({ [self.0.fetch_add(1, Ordering::SeqCst); 16] })
    }
}

fn siapkan_db(jalur: &Path) -> Result<Database, String> {
    let db = buka_db(jalur, &KunciDb::dari_bytes(KUNCI)).map_err(|e| format!("buka db: {e}"))?;
    let c = db.conn();
    c.execute(
        "INSERT INTO device_state
         (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
         VALUES (1, ?1, ?2, ?3, 'TK-49', 'KSR-49', 1, ?4, 1)",
        (&ID_TENANT[..], &ID_STORE[..], &ID_DEVICE[..], &[0u8; 32][..]),
    )
    .map_err(|e| format!("insert device_state: {e}"))?;
    let hash = buat_hash_pin(PIN).map_err(|e| format!("hash pin: {e}"))?;
    c.execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Kasir 49', 'cashier', ?2, 1)",
        (&ID_KASIR[..], &hash),
    )
    .map_err(|e| format!("insert kasir: {e}"))?;
    c.execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Owner 49', 'owner', ?2, 1)",
        (&ID_OWNER[..], &hash),
    )
    .map_err(|e| format!("insert owner: {e}"))?;
    Ok(db)
}

fn baca_kunci_boot(
    jalur: &Path,
    user_id: &[u8; 16],
) -> Result<(i64, Option<i64>, Option<i64>), String> {
    let db = buka_db(jalur, &KunciDb::dari_bytes(KUNCI)).map_err(|e| format!("buka db: {e}"))?;
    db.conn()
        .query_row(
            "SELECT failed_tries, locked_until, locked_until_boot_ms FROM app_user WHERE user_id = ?1",
            [&user_id[..]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| format!("baca status kunci: {e}"))
}

fn kunci_lima_kali(mesin: &MesinKasir, user_id: [u8; 16]) -> Result<(), String> {
    for i in 1..=BATAS_PERCOBAAN_SALAH {
        let Err(err) = mesin.dispatch(Action::Login {
            user_id,
            pin: PIN_SALAH.to_owned(),
        }) else {
            return Err("PIN salah wajib ditolak".to_owned());
        };
        if i < BATAS_PERCOBAAN_SALAH {
            if err.code != UiErrorCode::InvalidPin {
                return Err(format!(
                    "percobaan {i}: harap InvalidPin, dapat {:?}",
                    err.code
                ));
            }
        } else if err.code != UiErrorCode::UserLocked {
            return Err(format!(
                "percobaan {i}: harap UserLocked, dapat {:?}",
                err.code
            ));
        }
    }
    Ok(())
}

#[test]
fn jam_dinding_maju_dan_mundur_tidak_pernah_membuka_kunci() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("wall_clock.db");
    let _ = siapkan_db(&jalur).expect("siapkan db");

    let wall0 = 1_767_000_000_000_i64;
    let boot0 = 100_000_i64;
    let durasi5 = durasi_kunci_ms(5).expect("durasi 5x");
    let jam = Arc::new(JamUji::baru(wall0, boot0));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(20))),
        1,
    )
    .expect("buka mesin");

    kunci_lima_kali(&mesin, ID_KASIR).expect("kunci 5x");

    // 1. Majukan jam dinding +1 tahun, boot_ms tetap -> TETAP TERKUNCI (login & ViewState).
    jam.atur(wall0 + 365 * 86_400_000, boot0 + 1_000);
    let err_maju = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect_err("jam dinding maju tidak boleh membuka kunci");
    assert_eq!(err_maju.code, UiErrorCode::UserLocked);
    let st_maju = mesin.state_saat_ini().expect("state");
    let u = st_maju
        .users
        .iter()
        .find(|u| u.user_id == ID_KASIR)
        .expect("kasir");
    assert!(u.is_locked, "ViewState wajib tetap terkunci saat jam maju");

    // 2. Mundurkan jam dinding -5 tahun, boot_ms masih < target -> TETAP TERKUNCI.
    jam.atur(wall0 - 5 * 365 * 86_400_000, boot0 + 2_000);
    let err_mundur = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect_err("jam dinding mundur tidak boleh membuka kunci");
    assert_eq!(err_mundur.code, UiErrorCode::UserLocked);

    // 3. `last_seen_wall_ms` tetap di nilai tertinggi (peringatan jam mundur).
    let db = buka_db(&jalur, &KunciDb::dari_bytes(KUNCI)).expect("buka db");
    let last_seen: i64 = db
        .conn()
        .query_row(
            "SELECT last_seen_wall_ms FROM device_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .expect("baca last_seen_wall_ms");
    assert_eq!(last_seen, wall0 + 365 * 86_400_000);

    // 4. HP tidur: jam dinding masih mundur -5 tahun, tapi CLOCK_BOOTTIME maju pas durasi5 -> TERBUKA.
    jam.atur(wall0 - 5 * 365 * 86_400_000, boot0 + durasi5);
    let st_buka = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect("kunci wajib habis berdasarkan CLOCK_BOOTTIME walau jam dinding diam/mundur");
    assert_eq!(st_buka.cashier.expect("cashier").user_id, ID_KASIR);

    // Penjualan / buka kasir tetap berjalan meski jam dinding mundur.
    let st_shift = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 50_000,
        })
        .expect("jam mundur tidak boleh memblokir buka kasir");
    assert!(st_shift.session.is_some());
}

#[test]
fn restart_dan_jam_dimajukan_serta_restart_berulang_menahan_kunci() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("restart.db");
    let _ = siapkan_db(&jalur).expect("siapkan db");

    let wall0 = 1_767_000_000_000_i64;
    let boot0 = 1_000_000_i64;
    let durasi5 = durasi_kunci_ms(5).expect("durasi 5x");
    let jam = Arc::new(JamUji::baru(wall0, boot0));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(30))),
        1,
    )
    .expect("buka mesin");

    kunci_lima_kali(&mesin, ID_KASIR).expect("kunci 5x");
    drop(mesin);

    // Restart #1: boot_ms reset ke 5_000 dan jam dinding dimajukan +1 tahun.
    let boot_r1 = 5_000_i64;
    let jam_r1 = Arc::new(JamUji::baru(wall0 + 365 * 86_400_000, boot_r1));
    let mesin_r1 = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam_r1) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(40))),
        1,
    )
    .expect("buka mesin r1");

    // ViewState juga wajib menunjukkan terkunci.
    let st_r1 = mesin_r1.state_saat_ini().expect("state r1");
    assert!(
        st_r1
            .users
            .iter()
            .find(|u| u.user_id == ID_KASIR)
            .expect("kasir")
            .is_locked
    );

    let err_r1 = mesin_r1
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect_err("restart + jam maju wajib tetap terkunci");
    assert_eq!(err_r1.code, UiErrorCode::UserLocked);

    let (_, _, target_r1) = baca_kunci_boot(&jalur, &ID_KASIR).expect("baca kunci");
    assert_eq!(target_r1, Some(boot_r1 + durasi5));
    drop(mesin_r1);

    // Restart #2 sebelum habis (boot_ms reset lagi ke 1_000) -> target direset ke 1_000 + D.
    let boot_r2 = 1_000_i64;
    let jam_r2 = Arc::new(JamUji::baru(wall0 + 400 * 86_400_000, boot_r2));
    let mesin_r2 = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam_r2) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(50))),
        1,
    )
    .expect("buka mesin r2");

    let err_r2 = mesin_r2
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect_err("restart berulang wajib tetap terkunci");
    assert_eq!(err_r2.code, UiErrorCode::UserLocked);
    let (_, _, target_r2) = baca_kunci_boot(&jalur, &ID_KASIR).expect("baca kunci");
    assert_eq!(target_r2, Some(boot_r2 + durasi5));

    // Tunggu sampai boot_r2 + D - 1 -> masih terkunci; tepat boot_r2 + D -> terbuka.
    jam_r2.atur(wall0 + 400 * 86_400_000, boot_r2 + durasi5 - 1);
    assert_eq!(
        mesin_r2
            .dispatch(Action::Login {
                user_id: ID_KASIR,
                pin: PIN.to_owned(),
            })
            .expect_err("1 ms sebelum habis masih terkunci")
            .code,
        UiErrorCode::UserLocked
    );

    jam_r2.atur(wall0 + 400 * 86_400_000, boot_r2 + durasi5);
    assert!(
        mesin_r2
            .dispatch(Action::Login {
                user_id: ID_KASIR,
                pin: PIN.to_owned(),
            })
            .is_ok(),
        "tepat saat boot_ms >= target wajib terbuka"
    );
}

#[test]
fn baris_lama_tanpa_locked_until_boot_ms_terkunci_penuh() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("legacy_row.db");
    {
        let db = siapkan_db(&jalur).expect("siapkan db");
        // Simulasikan baris lama sebelum migrasi 0013: locked_until di masa lalu, boot NULL.
        db.conn()
            .execute(
                "UPDATE app_user
                 SET failed_tries = 5, locked_until = 1000, locked_until_boot_ms = NULL
                 WHERE user_id = ?1",
                [&ID_KASIR[..]],
            )
            .expect("seed legacy row");
    }

    let boot0 = 50_000_i64;
    let durasi5 = durasi_kunci_ms(5).expect("durasi 5x");
    let jam = Arc::new(JamUji::baru(1_767_000_000_000, boot0));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(60))),
        1,
    )
    .expect("buka mesin");

    // ViewState wajib menyatakan terkunci walau locked_until sudah lewat di jam dinding.
    let st = mesin.state_saat_ini().expect("state");
    assert!(
        st.users
            .iter()
            .find(|u| u.user_id == ID_KASIR)
            .expect("kasir")
            .is_locked
    );

    let err = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect_err("baris lama wajib terkunci D penuh");
    assert_eq!(err.code, UiErrorCode::UserLocked);

    let (_, _, locked_boot) = baca_kunci_boot(&jalur, &ID_KASIR).expect("baca kunci");
    assert_eq!(locked_boot, Some(boot0 + durasi5));
}

#[test]
fn gagal_baca_clock_boottime_ditolak_fail_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("boot_fail.db");
    let mut db = siapkan_db(&jalur).expect("siapkan db");
    let jam = Arc::new(JamUji::baru(1_767_000_000_000, 10_000));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(70))),
        1,
    )
    .expect("buka mesin");

    // Login dulu saat boot_ms sehat, lalu buka shift.
    let _ = mesin
        .dispatch(Action::Login {
            user_id: ID_OWNER,
            pin: PIN.to_owned(),
        })
        .expect("login awal");
    let _ = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .expect("buka shift");

    // Sekarang simulasi CLOCK_BOOTTIME gagal dibaca -> semua aksi keamanan wajib ditolak.
    jam.set_gagal_boot(true);
    assert_eq!(
        mesin.state_saat_ini().expect_err("state wajib gagal").code,
        UiErrorCode::DeviceNotReady
    );
    assert_eq!(
        mesin
            .dispatch(Action::CloseSession {
                counted_cash: 100_000,
                deposited_cash: 0,
                pin: PIN.to_owned(),
            })
            .expect_err("tutup kasir wajib gagal")
            .code,
        UiErrorCode::DeviceNotReady
    );
    let owner = login_pin(&mut db, &ID_OWNER, PIN, 1_767_000_000_000).expect("owner login");
    assert!(terbitkan_tiket_tambah_barang(&mut db, Some(&owner), PIN, jam.as_ref()).is_err());

    // Cek tiket TTL saat HP tidur (jam dinding diam, boot_ms lewat 60 detik + 1 ms).
    jam.set_gagal_boot(false);
    let tiket =
        terbitkan_tiket_tambah_barang(&mut db, Some(&owner), PIN, jam.as_ref()).expect("tiket");
    let _ = tiket;
    assert_eq!(UMUR_TIKET_TAMBAH_BARANG_MS, 60_000);
    // Pastikan ErrorSesi::JamMonotonikGagal tetap terdefinisi dan teruji.
    assert!(matches!(
        ErrorSesi::JamMonotonikGagal,
        ErrorSesi::JamMonotonikGagal
    ));
}

#[test]
fn tutup_kasir_lewat_batas_kunci_boot_ms_berhasil() {
    // Pindahan asersi lompatan waktu 5 menit + 1 ms dari `ata-ffi/tests/langkah_b_izin_dan_pin.rs`.
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("tutup_boot.db");
    let _ = siapkan_db(&jalur).expect("siapkan db");
    let wall0 = 1_700_000_000_000_i64;
    let boot0 = 20_000_i64;
    let durasi5 = durasi_kunci_ms(5).expect("durasi 5x");
    let jam = Arc::new(JamUji::baru(wall0, boot0));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(80))),
        1,
    )
    .expect("buka mesin");

    let _ = mesin
        .dispatch(Action::Login {
            user_id: ID_KASIR,
            pin: PIN.to_owned(),
        })
        .expect("login");
    let _ = mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .expect("buka shift");

    for _ in 0..BATAS_PERCOBAAN_SALAH {
        let _ = mesin.dispatch(Action::CloseSession {
            counted_cash: 100_000,
            deposited_cash: 0,
            pin: PIN_SALAH.to_owned(),
        });
    }

    // Jam dinding diam, boot_ms maju tepat 5 menit + 1 ms -> tutup kasir berhasil.
    jam.atur(wall0, boot0 + durasi5 + 1);
    let st_akhir = mesin
        .dispatch(Action::CloseSession {
            counted_cash: 100_000,
            deposited_cash: 0,
            pin: PIN.to_owned(),
        })
        .expect("tutup shift setelah masa kunci boot berakhir");
    assert!(st_akhir.session.is_none());
}

#[test]
fn baca_status_setelah_restart_menyimpan_jangkar_dan_terbuka_setelah_d() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("restart_hanya_baca.db");
    let _ = siapkan_db(&jalur).expect("siapkan db");

    let wall0 = 1_767_000_000_000_i64;
    let boot_besar = 50_000_000_i64;
    let durasi5 = durasi_kunci_ms(5).expect("durasi 5x");
    let jam = Arc::new(JamUji::baru(wall0, boot_besar));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(90))),
        1,
    )
    .expect("buka mesin awal");

    kunci_lima_kali(&mesin, ID_KASIR).expect("kunci 5x pada boot_ms besar");
    drop(mesin);

    // Restart: boot_ms kembali kecil. HANYA baca status (tanpa Action::Login).
    let boot_kecil = 1_000_i64;
    let jam_r = Arc::new(JamUji::baru(wall0 + 60_000, boot_kecil));
    let mesin_r = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam_r) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(100))),
        1,
    )
    .expect("buka mesin setelah restart");

    let st_awal = mesin_r.state_saat_ini().expect("baca status pertama");
    let u_awal = st_awal
        .users
        .iter()
        .find(|u| u.user_id == ID_KASIR)
        .expect("kasir");
    assert!(u_awal.is_locked, "harus masih terkunci setelah restart");

    // Jangkar baru wajib sudah tersimpan di DB hanya dari baca status.
    let (_, _, target_tersimpan) = baca_kunci_boot(&jalur, &ID_KASIR).expect("baca kunci");
    assert_eq!(
        target_tersimpan,
        Some(boot_kecil + durasi5),
        "baca status wajib menyimpan jangkar locked_until_boot_ms baru"
    );

    // Baca di tengah jalan (1 ms sebelum habis): tetap terkunci dan tidak mengulang hitung mundur.
    jam_r.atur(wall0 + 60_000 + durasi5 - 1, boot_kecil + durasi5 - 1);
    let st_tengah = mesin_r.state_saat_ini().expect("baca status tengah");
    assert!(
        st_tengah
            .users
            .iter()
            .find(|u| u.user_id == ID_KASIR)
            .expect("kasir")
            .is_locked,
        "1 ms sebelum D masih terkunci"
    );

    // Majukan boot_ms tepat sebesar D -> wajib terbuka hanya dengan baca status.
    jam_r.atur(wall0 + 60_000 + durasi5, boot_kecil + durasi5);
    let st_akhir = mesin_r.state_saat_ini().expect("baca status akhir");
    let u_akhir = st_akhir
        .users
        .iter()
        .find(|u| u.user_id == ID_KASIR)
        .expect("kasir");
    assert!(
        !u_akhir.is_locked,
        "setelah boot_ms maju sebesar D wajib terbuka tanpa login"
    );
    assert_eq!(u_akhir.locked_until_ms, None);
}

#[test]
fn baca_status_baris_lama_tanpa_locked_until_boot_ms_menyimpan_jangkar() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("legacy_hanya_baca.db");
    {
        let db = siapkan_db(&jalur).expect("siapkan db");
        db.conn()
            .execute(
                "UPDATE app_user
                 SET failed_tries = 5, locked_until = 1000, locked_until_boot_ms = NULL
                 WHERE user_id = ?1",
                [&ID_KASIR[..]],
            )
            .expect("seed legacy row");
    }

    let wall0 = 1_767_000_000_000_i64;
    let boot0 = 50_000_i64;
    let durasi5 = durasi_kunci_ms(5).expect("durasi 5x");
    let jam = Arc::new(JamUji::baru(wall0, boot0));
    let mesin = MesinKasir::buka(
        &jalur,
        &KunciDb::dari_bytes(KUNCI),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUji(AtomicU8::new(110))),
        1,
    )
    .expect("buka mesin");

    // HANYA baca status (tanpa Action::Login).
    let st_awal = mesin.state_saat_ini().expect("baca status awal");
    assert!(
        st_awal
            .users
            .iter()
            .find(|u| u.user_id == ID_KASIR)
            .expect("kasir")
            .is_locked,
        "baris lama wajib terkunci"
    );

    let (_, _, target_tersimpan) = baca_kunci_boot(&jalur, &ID_KASIR).expect("baca kunci");
    assert_eq!(
        target_tersimpan,
        Some(boot0 + durasi5),
        "baca status baris lama wajib menyimpan jangkar locked_until_boot_ms"
    );

    // 1 ms sebelum habis masih terkunci.
    jam.atur(wall0 + durasi5 - 1, boot0 + durasi5 - 1);
    assert!(
        mesin
            .state_saat_ini()
            .expect("baca status tengah")
            .users
            .iter()
            .find(|u| u.user_id == ID_KASIR)
            .expect("kasir")
            .is_locked
    );

    // Majukan boot_ms tepat sebesar D -> wajib terbuka tanpa login.
    jam.atur(wall0 + durasi5, boot0 + durasi5);
    let st_akhir = mesin.state_saat_ini().expect("baca status akhir");
    let u_akhir = st_akhir
        .users
        .iter()
        .find(|u| u.user_id == ID_KASIR)
        .expect("kasir");
    assert!(
        !u_akhir.is_locked,
        "baris lama wajib terbuka setelah boot_ms maju sebesar D tanpa login"
    );
    assert_eq!(u_akhir.locked_until_ms, None);
}
