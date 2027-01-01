use std::sync::{Arc, Mutex};

use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::perintah::hash_awal;
use ata_core::sesi::{Peran, buat_hash_pin};
use ata_core::ui::{Action, MesinKasir, PembuatId, Screen, SumberJam, UiErrorCode};

struct JamTes {
    ms: Mutex<i64>,
    boot_ms: Mutex<i64>,
    tanggal: u32,
}

impl SumberJam for JamTes {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.ms.lock().map_or(0, |g| *g))
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(self.tanggal)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.boot_ms.lock().map_or(0, |g| *g))
    }
}

struct IdTes(Mutex<u128>);

impl PembuatId for IdTes {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        let mut g = self
            .0
            .lock()
            .map_err(|_| ata_core::id_uuid::ErrorUuid::KunciRusak)?;
        let val = *g;
        *g = g.saturating_add(1);
        Ok(val.to_be_bytes())
    }
}

fn siapkan_db_toko(
    path: &std::path::Path,
    kunci: &KunciDb,
) -> Result<([u8; 16], [u8; 16]), Box<dyn std::error::Error>> {
    let db: Database = buka_db(path, kunci)?;
    let tenant_id = [1u8; 16];
    let store_id = [2u8; 16];
    let device_id = [3u8; 16];
    let head_hash = hash_awal(&tenant_id, &device_id);
    db.conn().execute(
        "INSERT INTO device_state
         (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
         VALUES (1, ?1, ?2, ?3, 'KASIR-01', 'TOKO-CONTOH', 1, ?4, 0, 0, 0)",
        (&tenant_id[..], &store_id[..], &device_id[..], &head_hash[..]),
    )?;

    let id_siti = [10u8; 16];
    let id_budi = [11u8; 16];
    let id_nonaktif = [12u8; 16];
    let hash_pin = buat_hash_pin("123456")?;

    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Siti', 'cashier', ?2, 1)",
        (&id_siti[..], &hash_pin),
    )?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Budi', 'supervisor', ?2, 1)",
        (&id_budi[..], &hash_pin),
    )?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Nonaktif', 'cashier', ?2, 0)",
        (&id_nonaktif[..], &hash_pin),
    )?;

    Ok((id_siti, id_budi))
}

#[test]
fn viewstate_memuat_toko_perangkat_dan_daftar_pengguna_aktif_termasuk_status_kunci() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ata.db");
    let kunci = KunciDb::dari_bytes([7u8; 32]);
    let (id_siti, _id_budi) = siapkan_db_toko(&path, &kunci).unwrap();

    let jam = Arc::new(JamTes {
        ms: Mutex::new(1_700_000_000_000),
        boot_ms: Mutex::new(50_000),
        tanggal: 20_261_225,
    });
    let id_gen = Arc::new(IdTes(Mutex::new(100)));
    let mesin = MesinKasir::buka(&path, &kunci, jam.clone(), id_gen, 1).unwrap();

    let awal = mesin.state_saat_ini().unwrap();
    assert_eq!(awal.screen, Screen::Masuk);
    assert_eq!(awal.store_code, "TOKO-CONTOH");
    assert_eq!(awal.device_code, "KASIR-01");
    assert_eq!(awal.users.len(), 2);
    assert_eq!(awal.users[0].name, "Budi");
    assert_eq!(awal.users[0].role, Peran::Supervisor);
    assert!(!awal.users[0].is_locked);
    assert_eq!(awal.users[0].locked_until_ms, None);
    assert_eq!(awal.users[1].name, "Siti");
    assert_eq!(awal.users[1].role, Peran::Cashier);
    assert_eq!(awal.users[1].user_id, id_siti);

    // Salah PIN 5 kali mengunci akun Siti.
    for _ in 0..4 {
        let err = mesin
            .dispatch(Action::Login {
                user_id: id_siti,
                pin: "000000".to_owned(),
            })
            .unwrap_err();
        assert_eq!(err.code, UiErrorCode::InvalidPin);
    }
    let err_lock = mesin
        .dispatch(Action::Login {
            user_id: id_siti,
            pin: "000000".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err_lock.code, UiErrorCode::UserLocked);

    let setelah_kunci = mesin.state_saat_ini().unwrap();
    let siti = setelah_kunci
        .users
        .iter()
        .find(|u| u.user_id == id_siti)
        .unwrap();
    assert!(siti.is_locked);
    assert_eq!(siti.locked_until_ms, Some(1_700_000_000_000 + 5 * 60_000));

    // Memajukan jam dinding saja TIDAK membuka kunci, dan waktu buka kunci di layar
    // selalu dihitung ulang dari sekarang_ms + sisa boot (bukan waktu masa lalu).
    let wall_maju = 1_700_000_000_000 + 10 * 60_000;
    *jam.ms.lock().unwrap() = wall_maju;
    let setelah_wall_maju = mesin.state_saat_ini().unwrap();
    let siti_wall_maju = setelah_wall_maju
        .users
        .iter()
        .find(|u| u.user_id == id_siti)
        .unwrap();
    assert!(siti_wall_maju.is_locked);
    assert_eq!(siti_wall_maju.locked_until_ms, Some(wall_maju + 5 * 60_000));

    // Setelah masa kunci boot_ms lewat, status terkunci di ViewState menjadi false.
    *jam.boot_ms.lock().unwrap() = 50_000 + 5 * 60_000;
    let setelah_lewat = mesin.state_saat_ini().unwrap();
    let siti_lewat = setelah_lewat
        .users
        .iter()
        .find(|u| u.user_id == id_siti)
        .unwrap();
    assert!(!siti_lewat.is_locked);
}
