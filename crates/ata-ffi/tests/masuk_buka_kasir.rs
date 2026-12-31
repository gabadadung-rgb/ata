use std::sync::{Arc, Mutex};

#[cfg(feature = "dev-seed")]
use ata_ffi::FfiScreen;
use ata_ffi::{FfiAction, FfiMesinKasir, FfiPembuatId, FfiSumberJam, FfiUiError, FfiUiErrorCode};

struct JamTes {
    ms: Mutex<i64>,
    tanggal: u32,
}

impl FfiSumberJam for JamTes {
    fn sekarang_ms(&self) -> i64 {
        self.ms.lock().map_or(0, |g| *g)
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

fn buat_mesin_kosong(
    path: &std::path::Path,
    kunci: Vec<u8>,
) -> Result<(Arc<FfiMesinKasir>, Arc<JamTes>), FfiUiError> {
    let jam = Arc::new(JamTes {
        ms: Mutex::new(1_700_000_000_000),
        tanggal: 20_261_225,
    });
    let id_gen = Arc::new(IdTes(Mutex::new(1_000)));
    let mesin = FfiMesinKasir::buka(
        path.to_string_lossy().into_owned(),
        kunci,
        jam.clone(),
        id_gen,
        1,
    )?;
    Ok((mesin, jam))
}

#[test]
fn masukan_kunci_rusak_dan_id_rusak_ditolak_tanpa_panic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ata.db");
    let jam = Arc::new(JamTes {
        ms: Mutex::new(1_700_000_000_000),
        tanggal: 20_261_225,
    });
    let id_gen = Arc::new(IdTes(Mutex::new(1)));

    let Err(err_kunci) = FfiMesinKasir::buka(
        path.to_string_lossy().into_owned(),
        vec![1u8; 31],
        jam,
        id_gen,
        1,
    ) else {
        panic!("kunci 31 byte seharusnya ditolak");
    };
    assert_eq!(err_kunci.code(), FfiUiErrorCode::InvalidInput);

    let (mesin, _) = buat_mesin_kosong(&path, vec![9u8; 32]).unwrap();
    let err_id = mesin
        .dispatch(FfiAction::Login {
            user_id: vec![1u8; 15],
            pin: "123456".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_id.code(), FfiUiErrorCode::InvalidInput);
}

#[test]
fn dberror_tidak_membocorkan_path_atau_sql_mentah() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rahasia_toko.db");
    let path_str = path.to_string_lossy().into_owned();

    let (mesin, _) = buat_mesin_kosong(&path, vec![5u8; 32]).unwrap();
    let _ = mesin.state_saat_ini().unwrap();
    drop(mesin);

    let jam = Arc::new(JamTes {
        ms: Mutex::new(1_700_000_000_000),
        tanggal: 20_261_225,
    });
    let id_gen = Arc::new(IdTes(Mutex::new(2)));
    let Err(err) = FfiMesinKasir::buka(path_str, vec![6u8; 32], jam, id_gen, 1) else {
        panic!("kunci salah seharusnya ditolak");
    };
    assert_eq!(err.code(), FfiUiErrorCode::DbError);
    assert_eq!(err.detail(), None);
    let tampil = format!("{err:?}");
    assert!(!tampil.contains("rahasia_toko.db"));
}

#[cfg(feature = "dev-seed")]
#[test]
fn alur_masuk_kunci_buka_kasir_logout_dan_buka_ulang_db() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ata.db");
    let kunci = vec![3u8; 32];

    let (mesin, jam) = buat_mesin_kosong(&path, kunci.clone()).unwrap();
    // Data contoh idempoten: dipanggil dua kali tetap 2 pengguna.
    mesin.isi_data_contoh_dev().unwrap();
    mesin.isi_data_contoh_dev().unwrap();

    let awal = mesin.state_saat_ini().unwrap();
    assert_eq!(awal.screen, FfiScreen::Masuk);
    assert_eq!(awal.store_code, "TOKO-CONTOH");
    assert_eq!(awal.device_code, "KASIR-01");
    assert_eq!(awal.users.len(), 2);

    let siti = awal
        .users
        .iter()
        .find(|u| u.name.starts_with("Siti"))
        .unwrap();

    // Salah PIN 4 kali -> InvalidPin dengan detail sisa_percobaan deterministik.
    for i in 1..=4 {
        let err = mesin
            .dispatch(FfiAction::Login {
                user_id: siti.user_id.clone(),
                pin: "000000".to_owned(),
            })
            .unwrap_err();
        assert_eq!(err.code(), FfiUiErrorCode::InvalidPin);
        assert_eq!(err.sisa_percobaan(), Some(5 - i));
        let expected = format!("sisa_percobaan={}", 5 - i);
        assert_eq!(err.detail(), Some(expected.as_str()));
    }

    // Salah ke-5 -> UserLocked dengan locked_until_ms deterministik.
    let expected_unlock = 1_700_000_000_000 + 5 * 60_000;
    let err_kunci = mesin
        .dispatch(FfiAction::Login {
            user_id: siti.user_id.clone(),
            pin: "000000".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_kunci.code(), FfiUiErrorCode::UserLocked);
    assert_eq!(err_kunci.locked_until_ms(), Some(expected_unlock));
    let expected_lock = format!("locked_until_ms={expected_unlock}");
    assert_eq!(err_kunci.detail(), Some(expected_lock.as_str()));

    // Saat masih terkunci, PIN benar tetap ditolak.
    let err_saat_kunci = mesin
        .dispatch(FfiAction::Login {
            user_id: siti.user_id.clone(),
            pin: "123456".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_saat_kunci.code(), FfiUiErrorCode::UserLocked);
    assert_eq!(err_saat_kunci.locked_until_ms(), Some(expected_unlock));

    // Lewati masa kunci, login berhasil -> BukaKasir.
    *jam.ms.lock().unwrap() = expected_unlock;
    let st_buka = mesin
        .dispatch(FfiAction::Login {
            user_id: siti.user_id.clone(),
            pin: "123456".to_owned(),
        })
        .unwrap();
    assert_eq!(st_buka.screen, FfiScreen::BukaKasir);
    assert!(st_buka.session.is_none());

    // Modal negatif ditolak.
    let err_neg = mesin
        .dispatch(FfiAction::OpenSession { opening_cash: -1 })
        .unwrap_err();
    assert_eq!(err_neg.code(), FfiUiErrorCode::InvalidInput);

    // Modal valid (0 atau positif) membuka sesi.
    let st_sesi = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 250_000,
        })
        .unwrap();
    assert_eq!(st_sesi.screen, FfiScreen::Jual);
    assert_eq!(st_sesi.sync.unsent_count, 1);
    let sesi = st_sesi.session.unwrap();
    assert_eq!(sesi.opening_cash, 250_000);
    assert_eq!(sesi.business_date, 20_261_225);

    // Buka sesi kedua ditolak.
    let err_ganda = mesin
        .dispatch(FfiAction::OpenSession {
            opening_cash: 100_000,
        })
        .unwrap_err();
    assert_eq!(err_ganda.code(), FfiUiErrorCode::SessionAlreadyOpen);

    // Logout lalu login ulang -> langsung kembali ke layar Jual dengan sesi terbuka.
    let st_out = mesin.dispatch(FfiAction::Logout).unwrap();
    assert_eq!(st_out.screen, FfiScreen::Masuk);
    assert!(st_out.cashier.is_none());

    let st_ulang = mesin
        .dispatch(FfiAction::Login {
            user_id: siti.user_id.clone(),
            pin: "123456".to_owned(),
        })
        .unwrap();
    assert_eq!(st_ulang.screen, FfiScreen::Jual);
    assert_eq!(st_ulang.session.unwrap().opening_cash, 250_000);

    // Tutup dan buka ulang file DB dengan kunci yang sama -> data tetap bertahan.
    drop(mesin);
    let (mesin2, _) = buat_mesin_kosong(&path, kunci).unwrap();
    let st_pulih = mesin2
        .dispatch(FfiAction::Login {
            user_id: siti.user_id.clone(),
            pin: "123456".to_owned(),
        })
        .unwrap();
    assert_eq!(st_pulih.screen, FfiScreen::Jual);
    assert_eq!(st_pulih.sync.unsent_count, 1);
    assert_eq!(st_pulih.session.unwrap().opening_cash, 250_000);
}
