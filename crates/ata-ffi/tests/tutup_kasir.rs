#![cfg(feature = "dev-seed")]

use std::sync::{Arc, Mutex};

use ata_ffi::{FfiAction, FfiMesinKasir, FfiPembuatId, FfiScreen, FfiSumberJam, FfiUiErrorCode};

struct JamTes {
    ms: i64,
    tanggal: u32,
}

impl FfiSumberJam for JamTes {
    fn sekarang_ms(&self) -> i64 {
        self.ms
    }

    fn tanggal_bisnis(&self) -> u32 {
        self.tanggal
    }
}

struct IdTes(Mutex<u128>);

impl FfiPembuatId for IdTes {
    fn id_baru(&self) -> Vec<u8> {
        let Ok(mut g) = self.0.lock() else {
            return vec![0u8; 16];
        };
        let val = *g;
        *g = g.saturating_add(1);
        val.to_be_bytes().to_vec()
    }
}

fn siapkan_mesin(path: &std::path::Path) -> Result<Arc<FfiMesinKasir>, String> {
    let jam = Arc::new(JamTes {
        ms: 1_700_000_000_000,
        tanggal: 20_261_226,
    });
    let id_gen = Arc::new(IdTes(Mutex::new(9_000)));
    let mesin = FfiMesinKasir::buka(
        path.to_string_lossy().into_owned(),
        vec![7u8; 32],
        jam,
        id_gen,
        1,
    )
    .map_err(|e| e.to_string())?;
    mesin.isi_data_contoh_dev().map_err(|e| e.to_string())?;
    Ok(mesin)
}

fn login_siti(mesin: &FfiMesinKasir) -> Result<(), String> {
    let awal = mesin.state_saat_ini().map_err(|e| e.to_string())?;
    let siti = awal
        .users
        .iter()
        .find(|u| u.name.starts_with("Siti"))
        .ok_or_else(|| "akun Siti tidak ditemukan".to_owned())?;
    let _ = mesin
        .dispatch(FfiAction::Login {
            user_id: siti.user_id.clone(),
            pin: "123456".to_owned(),
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn tutup_kasir_normal_kurang_lebih_dan_validasi() {
    let dir = tempfile::tempdir().unwrap();
    let mesin = siapkan_mesin(&dir.path().join("ata_tutup.db")).unwrap();

    // Tanpa login, tutup kasir wajib ditolak.
    let err_belum_login = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 0,
            deposited_cash: 0,
            pin: "123456".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_belum_login.code(), FfiUiErrorCode::Unauthorized);

    login_siti(&mesin).unwrap();

    // Tanpa sesi terbuka, navigasi ke TutupKasir dan CloseSession wajib ditolak.
    let err_nav_tanpa_sesi = mesin
        .dispatch(FfiAction::Navigate {
            screen: FfiScreen::TutupKasir,
        })
        .unwrap_err();
    assert_eq!(err_nav_tanpa_sesi.code(), FfiUiErrorCode::NoOpenSession);
    let err_tutup_tanpa_sesi = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 0,
            deposited_cash: 0,
            pin: "123456".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_tutup_tanpa_sesi.code(), FfiUiErrorCode::NoOpenSession);

    // Buka sesi modal awal Rp 100.000, lalu jual Minyak Goreng Rp 18.000 -> expected_cash = 118.000.
    let _ = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 100_000,
        })
        .unwrap();
    let st_jual = mesin
        .dispatch(FfiAction::Scan {
            barcode: "8991001000042".to_owned(),
        })
        .unwrap();
    let cart = st_jual.cart.unwrap();
    let _ = mesin
        .dispatch(FfiAction::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 20_000,
        })
        .unwrap();

    // Masuk ke layar TutupKasir, pastikan expected_cash dari ata-core benar.
    let st_tutup = mesin
        .dispatch(FfiAction::Navigate {
            screen: FfiScreen::TutupKasir,
        })
        .unwrap();
    assert_eq!(st_tutup.screen, FfiScreen::TutupKasir);
    let sesi = st_tutup.session.unwrap();
    assert_eq!(sesi.opening_cash, 100_000);
    assert_eq!(sesi.expected_cash, 118_000);

    // Kasus salah: uang dihitung negatif.
    let err_neg_hitung = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: -1,
            deposited_cash: 0,
            pin: "123456".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_neg_hitung.code(), FfiUiErrorCode::InvalidInput);

    // Kasus salah: uang disetor negatif.
    let err_neg_setor = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 118_000,
            deposited_cash: -500,
            pin: "123456".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_neg_setor.code(), FfiUiErrorCode::InvalidInput);

    // Kasus salah: uang disetor melebihi uang dihitung.
    let err_lebih_setor = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 110_000,
            deposited_cash: 115_000,
            pin: "123456".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_lebih_setor.code(), FfiUiErrorCode::InvalidInput);

    // Sesi 1 ditutup kurang Rp 3.000 (dihitung 115.000, disetor 100.000).
    let st_setelah = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 115_000,
            deposited_cash: 100_000,
            pin: "123456".to_owned(),
        })
        .unwrap();
    assert_eq!(st_setelah.screen, FfiScreen::BukaKasir);
    assert!(st_setelah.session.is_none());
    assert!(st_setelah.cart.is_none());
    let hasil1 = st_setelah.last_close.unwrap();
    assert_eq!(hasil1.session_id, sesi.session_id);
    assert_eq!(hasil1.expected_cash, 118_000);
    assert_eq!(hasil1.counted_cash, 115_000);
    assert_eq!(hasil1.difference, -3_000);
    assert_eq!(
        hasil1.difference_status,
        ata_ffi::FfiStatusSelisihKas::Kurang
    );
    assert_eq!(hasil1.difference_label, "Kurang");
    assert_eq!(hasil1.difference_text, "-Rp 3.000");
    assert_eq!(hasil1.deposited_cash, 100_000);

    // Sesi 2 dibuka lagi, lalu ditutup pas (difference = 0).
    let st_sesi2 = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 50_000,
        })
        .unwrap();
    assert!(st_sesi2.last_close.is_none());
    let st_tutup2 = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 50_000,
            deposited_cash: 50_000,
            pin: "123456".to_owned(),
        })
        .unwrap();
    let hasil2 = st_tutup2.last_close.unwrap();
    assert_eq!(hasil2.expected_cash, 50_000);
    assert_eq!(hasil2.counted_cash, 50_000);
    assert_eq!(hasil2.difference, 0);
    assert_eq!(hasil2.difference_status, ata_ffi::FfiStatusSelisihKas::Pas);
    assert_eq!(hasil2.difference_label, "Pas");
    assert_eq!(hasil2.difference_text, "Rp 0");
    assert_eq!(hasil2.deposited_cash, 50_000);

    // Sesi 3 dibuka lagi, lalu ditutup lebih Rp 2.000.
    let _ = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 25_000,
        })
        .unwrap();
    let st_tutup3 = mesin
        .dispatch(FfiAction::CloseSession {
            counted_cash: 27_000,
            deposited_cash: 20_000,
            pin: "123456".to_owned(),
        })
        .unwrap();
    let hasil3 = st_tutup3.last_close.unwrap();
    assert_eq!(hasil3.expected_cash, 25_000);
    assert_eq!(hasil3.counted_cash, 27_000);
    assert_eq!(hasil3.difference, 2_000);
    assert_eq!(
        hasil3.difference_status,
        ata_ffi::FfiStatusSelisihKas::Lebih
    );
    assert_eq!(hasil3.difference_label, "Lebih");
    assert_eq!(hasil3.difference_text, "+Rp 2.000");
    assert_eq!(hasil3.deposited_cash, 20_000);
    assert!(st_tutup3.cashier.as_ref().unwrap().boleh_kembali_ke_jual);

    // DismissLastClose di layar BukaKasir hanya membersihkan last_close, tanpa mengubah kas/sesi.
    let st_dismiss = mesin.dispatch(FfiAction::DismissLastClose).unwrap();
    assert_eq!(st_dismiss.screen, FfiScreen::BukaKasir);
    assert!(st_dismiss.last_close.is_none());
    assert!(st_dismiss.session.is_none());

    // DismissLastClose di layar lain (mis. StatusSinkron) diabaikan tanpa mengubah state.
    let st_status = mesin
        .dispatch(FfiAction::Navigate {
            screen: FfiScreen::StatusSinkron,
        })
        .unwrap();
    let st_dismiss_lain = mesin.dispatch(FfiAction::DismissLastClose).unwrap();
    assert_eq!(st_dismiss_lain.screen, FfiScreen::StatusSinkron);
    assert_eq!(st_dismiss_lain.last_close, st_status.last_close);
    assert_eq!(st_dismiss_lain.session, st_status.session);
}
