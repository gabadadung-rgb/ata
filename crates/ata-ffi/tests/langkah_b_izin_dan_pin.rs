//! Tes integrasi Langkah B:
//! - 5 metode `FfiMesinKasir` wajib menolak akses tanpa login dan saat `hanya_tutup_shift`.
//! - `FfiAction::CloseSession` (Q2) wajib PIN benar, menghitung salah PIN, mengunci 5x salah,
//!   dan menolak bahkan PIN benar saat akun sedang terkunci.
//! - `validasi_input_pin_ffi` membatasi panjang ketikan PIN ke 6 digit (`ADR-0046`).

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};

use ata_core::db::{KunciDb, buka_db};
use ata_core::sesi::buat_hash_pin;
use ata_core::tanggal::tanggal_bisnis_wib_dari_ms;
use ata_ffi::barang_satuan::FfiTambahBarisSatuanInput;
use ata_ffi::tampilan_thin_ui::{FfiModeJualSatuan, validasi_input_pin_ffi};
use ata_ffi::{
    FfiAction, FfiMesinKasir, FfiPembuatId, FfiScreen, FfiSumberJam, FfiUiError, FfiUiErrorCode,
};

struct JamUji(AtomicI64);
impl JamUji {
    fn baru(ms: i64) -> Self {
        Self(AtomicI64::new(ms))
    }
    fn atur(&self, ms: i64) {
        self.0.store(ms, Ordering::SeqCst);
    }
}
impl FfiSumberJam for JamUji {
    fn sekarang_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
    fn tanggal_bisnis(&self) -> u32 {
        tanggal_bisnis_wib_dari_ms(self.sekarang_ms())
    }
}

struct IdUji(AtomicU8);
impl FfiPembuatId for IdUji {
    fn id_baru(&self) -> Vec<u8> {
        vec![self.0.fetch_add(1, Ordering::SeqCst); 16]
    }
}

fn id(b: u8) -> Vec<u8> {
    vec![b; 16]
}

fn kode_err(err: FfiUiError) -> FfiUiErrorCode {
    match err {
        FfiUiError::Kode { code, .. } => code,
    }
}

fn siapkan_mesin_dan_db(
    jalur: &std::path::Path,
    jam: Arc<JamUji>,
) -> Result<Arc<FfiMesinKasir>, String> {
    let kunci = [0x61u8; 32];
    {
        let db =
            buka_db(jalur, &KunciDb::dari_bytes(kunci)).map_err(|e| format!("buka db: {e}"))?;
        let c = db.conn();
        c.execute(
            "INSERT INTO device_state
             (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
             VALUES (1, ?1, ?2, ?3, 'TK-B', 'KSR-B', 1, ?4, 1)",
            (&id(1)[..], &id(2)[..], &id(3)[..], &[0u8; 32][..]),
        )
        .map_err(|e| format!("device_state: {e}"))?;
        let hash = buat_hash_pin("123456").map_err(|e| format!("hash pin: {e}"))?;
        c.execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, 'Kasir B', 'cashier', ?2, 1)",
            (&id(10)[..], &hash),
        )
        .map_err(|e| format!("app_user: {e}"))?;
        c.execute(
            "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'BRG-1', 'Gula', 1)",
            [&id(20)[..]],
        )
        .map_err(|e| format!("product: {e}"))?;
        c.execute(
            "INSERT INTO product_unit
             (unit_id, product_id, unit_name, conversion_milli, sell_price_rp, is_base, active, allow_fraction)
             VALUES (?1, ?2, 'Kg', 1000, 18000, 1, 1, 1)",
            (&id(30)[..], &id(20)[..]),
        )
        .map_err(|e| format!("product_unit: {e}"))?;
    }

    FfiMesinKasir::buka(
        jalur.to_string_lossy().into_owned(),
        kunci.to_vec(),
        jam,
        Arc::new(IdUji(AtomicU8::new(100))),
        1,
    )
    .map_err(|e| format!("buka mesin: {e:?}"))
}

fn pastikan_ditolak_unauthorized<T>(
    hasil: Result<T, FfiUiError>,
    label: &str,
    nama_metode: &str,
) -> Result<(), String> {
    let Err(err) = hasil else {
        return Err(format!("{label}: {nama_metode} seharusnya ditolak"));
    };
    let kode = kode_err(err);
    if kode != FfiUiErrorCode::Unauthorized {
        return Err(format!(
            "{label}: {nama_metode} diharapkan Unauthorized, dapat {kode:?}"
        ));
    }
    Ok(())
}

fn pastikan_lima_metode_ditolak(mesin: &FfiMesinKasir, label: &str) -> Result<(), String> {
    pastikan_ditolak_unauthorized(
        mesin.daftar_barang_dengan_satuan(),
        label,
        "daftar_barang_dengan_satuan",
    )?;
    pastikan_ditolak_unauthorized(
        mesin.pratinjau_jual_satuan(id(20), id(30), FfiModeJualSatuan::Utuh, "1".to_owned()),
        label,
        "pratinjau_jual_satuan",
    )?;
    pastikan_ditolak_unauthorized(
        mesin.buat_keranjang_satuan(id(40), id(41)),
        label,
        "buat_keranjang_satuan",
    )?;
    pastikan_ditolak_unauthorized(
        mesin.tambah_baris_jual_satuan(FfiTambahBarisSatuanInput {
            cart_id: id(40),
            expected_revision: 1,
            product_id: id(20),
            unit_id: id(30),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
        }),
        label,
        "tambah_baris_jual_satuan",
    )?;
    pastikan_ditolak_unauthorized(
        mesin.langkah_jumlah_baris(1, 1, true),
        label,
        "langkah_jumlah_baris",
    )?;
    Ok(())
}

#[test]
fn lima_celah_ffi_ditolak_tanpa_login_dan_saat_hanya_tutup_shift() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("izin_b.db");
    let jam = Arc::new(JamUji::baru(1_700_000_000_000));
    let mesin = siapkan_mesin_dan_db(&jalur, Arc::clone(&jam)).expect("siapkan mesin");

    // 1. Belum login: semua 5 metode wajib ditolak.
    pastikan_lima_metode_ditolak(&mesin, "tanpa_login").expect("tanpa_login wajib ditolak");

    // 2. Login dan buka shift, lalu nonaktifkan akun agar masuk mode terbatas ADR-0036.
    mesin
        .dispatch(FfiAction::Login {
            user_id: id(10),
            pin: "123456".to_owned(),
        })
        .expect("login awal");
    mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 50_000,
        })
        .expect("buka shift");
    {
        let db = buka_db(&jalur, &KunciDb::dari_bytes([0x61u8; 32])).expect("buka db");
        db.conn()
            .execute(
                "UPDATE app_user SET active = 0 WHERE user_id = ?1",
                [&id(10)[..]],
            )
            .expect("nonaktifkan kasir");
    }

    // Logout & login ulang -> mode hanya_tutup_shift.
    let _ = mesin.dispatch(FfiAction::Logout).expect("logout");
    let st = mesin
        .dispatch(FfiAction::Login {
            user_id: id(10),
            pin: "123456".to_owned(),
        })
        .expect("login terbatas");
    assert_eq!(st.screen, FfiScreen::TutupKasir);

    // Semua 5 metode jual/katalog wajib ditolak pada mode hanya_tutup_shift.
    pastikan_lima_metode_ditolak(&mesin, "hanya_tutup_shift")
        .expect("hanya_tutup_shift wajib ditolak");

    // Tutup shift dengan PIN salah wajib ditolak dan shift tetap terbuka.
    assert_eq!(
        kode_err(
            mesin
                .dispatch(FfiAction::CloseSession {
                    counted_cash: 50_000,
                    deposited_cash: 0,
                    pin: "000000".to_owned(),
                })
                .expect_err("PIN salah tutup shift terbatas")
        ),
        FfiUiErrorCode::InvalidPin
    );

    // Tutup shift dengan PIN benar wajib berhasil dan langsung logout.
    let st_tutup = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 50_000,
            deposited_cash: 0,
            pin: "123456".to_owned(),
        })
        .expect("tutup shift terbatas sah");
    assert_eq!(st_tutup.screen, FfiScreen::Masuk);
    assert!(st_tutup.cashier.is_none());
}

#[test]
fn tutup_kasir_wajib_pin_dan_kunci_lima_kali_salah_serta_pin_6_digit() {
    assert!(validasi_input_pin_ffi("123456".to_owned()));
    assert!(!validasi_input_pin_ffi("1234567".to_owned()));

    let dir = tempfile::tempdir().expect("tempdir");
    let jalur = dir.path().join("q2_b.db");
    let awal = 1_700_000_000_000;
    let jam = Arc::new(JamUji::baru(awal));
    let mesin = siapkan_mesin_dan_db(&jalur, Arc::clone(&jam)).expect("siapkan mesin");

    mesin
        .dispatch(FfiAction::Login {
            user_id: id(10),
            pin: "123456".to_owned(),
        })
        .expect("login");
    mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 100_000,
        })
        .expect("buka shift");

    // PIN kosong ditolak.
    assert_eq!(
        kode_err(
            mesin
                .dispatch(FfiAction::CloseSession {
                    counted_cash: 100_000,
                    deposited_cash: 0,
                    pin: String::new(),
                })
                .expect_err("PIN kosong wajib ditolak")
        ),
        FfiUiErrorCode::InvalidPin
    );

    // 3x lagi salah PIN (total 4x) -> InvalidPin.
    for _ in 0..3 {
        let err = mesin
            .dispatch(FfiAction::CloseSession {
                counted_cash: 100_000,
                deposited_cash: 0,
                pin: "999999".to_owned(),
            })
            .expect_err("PIN salah wajib ditolak");
        assert_eq!(kode_err(err), FfiUiErrorCode::InvalidPin);
    }

    // Salah ke-5 -> UserLocked.
    let err_kunci = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 100_000,
            deposited_cash: 0,
            pin: "999999".to_owned(),
        })
        .expect_err("percobaan ke-5 wajib mengunci");
    assert_eq!(kode_err(err_kunci), FfiUiErrorCode::UserLocked);

    // Bahkan PIN benar ditolak selama masa kunci aktif.
    let err_benar_saat_kunci = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 100_000,
            deposited_cash: 0,
            pin: "123456".to_owned(),
        })
        .expect_err("PIN benar tetap ditolak saat terkunci");
    assert_eq!(kode_err(err_benar_saat_kunci), FfiUiErrorCode::UserLocked);

    // Setelah masa kunci lewat (5 menit + 1 ms), PIN benar berhasil menutup shift.
    jam.atur(awal + 5 * 60_000 + 1);
    let st_akhir = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 100_000,
            deposited_cash: 0,
            pin: "123456".to_owned(),
        })
        .expect("tutup shift setelah masa kunci berakhir");
    assert_eq!(st_akhir.screen, FfiScreen::BukaKasir);
    assert!(st_akhir.session.is_none());
}
