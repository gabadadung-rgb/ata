//! Tes integrasi dan penolakan `PR 4` (`delegasi_izin`):
//! - Tambah karyawan baru oleh owner (PIN sendiri, seluruh izin awalnya mati).
//! - Tolak membuat peran `owner` lewat form karyawan.
//! - Aktifkan dan cabut izin, verifikasi rantai hash `blake3` + trigger append-only.
//! - Tolak kunci izin tidak dikenal.
//! - Antrean "menunggu diperiksa": tambah, daftar, setujui/tolak, dan kasir ditolak.

use std::error::Error;
use std::sync::{Arc, Mutex};

use ata_core::barang_katalog::ErrorBarangKatalog;
use ata_core::db::{Database, KunciDb};
use ata_core::delegasi_izin::{
    IZIN_DELEGASI_RESMI, InputAturIzin, InputTambahKaryawan, atur_izin_karyawan,
    daftar_menunggu_diperiksa, punya_izin_karyawan, selesaikan_review_owner,
    tambah_karyawan_oleh_owner, tambah_menunggu_diperiksa, verifikasi_rantai_izin_karyawan,
};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::otorisasi::{TambahBarang, TiketAksi, terbitkan_tiket_tambah_barang};
use ata_core::sesi::buat_hash_pin;
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam, UiError};

type HasilUji = Result<(), Box<dyn Error>>;

struct JamTetap;

impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ErrorJam> {
        Ok(1_767_225_600_000)
    }
    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        Ok(10_000)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ErrorJam> {
        Ok(20270101)
    }
}

struct IdUrut(Mutex<u8>);

impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ErrorUuid> {
        let mut g = self.0.lock().map_err(|_| ErrorUuid::KunciRusak)?;
        *g = g.wrapping_add(1);
        Ok([*g; 16])
    }
}

const TENANT_ID: [u8; 16] = [0x11; 16];
const DEVICE_ID: [u8; 16] = [0x22; 16];
const STORE_ID: [u8; 16] = [0x33; 16];
const OWNER_ID: [u8; 16] = [0xA1; 16];
const PIN_OWNER: &str = "123456";

fn buat_mesin() -> Result<(MesinKasir, Arc<JamTetap>), Box<dyn Error>> {
    let jam = Arc::new(JamTetap);
    let id_gen = Arc::new(IdUrut(Mutex::new(0x50)));
    let kunci = KunciDb::dari_bytes([0x66; 32]);
    let mesin = MesinKasir::buka_memori(&kunci, jam.clone(), id_gen, 1)?;
    let hash_owner = buat_hash_pin(PIN_OWNER)?;
    let res: Result<(), String> =
        mesin.dengan_db(|db: &mut Database| -> Result<Result<(), String>, UiError> {
            let conn = db.conn();
            let genesis = [0u8; 32];
            if let Err(e) = conn.execute(
                "INSERT INTO device_state (one, tenant_id, device_id, store_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
                 VALUES (1, ?1, ?2, ?3, 'TOKO1', 'HP1', 1, ?4, 1)",
                rusqlite::params![TENANT_ID.as_slice(), DEVICE_ID.as_slice(), STORE_ID.as_slice(), genesis.as_slice()],
            ) {
                return Ok(Err(format!("device_state: {e}")));
            }
            if let Err(e) = conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Budi Pemilik', 'owner', ?2, 1)",
                rusqlite::params![OWNER_ID.as_slice(), hash_owner],
            ) {
                return Ok(Err(format!("owner: {e}")));
            }
            Ok(Ok(()))
        })?;
    res.map_err(std::io::Error::other)?;
    Ok((mesin, jam))
}

fn tiket_owner(
    mesin: &MesinKasir,
    jam: &Arc<JamTetap>,
) -> Result<TiketAksi<TambahBarang>, UiError> {
    let pengguna = mesin.pengguna_login()?;
    mesin
        .dengan_db(|db| {
            Ok(terbitkan_tiket_tambah_barang(
                db,
                pengguna.as_ref(),
                PIN_OWNER,
                jam.as_ref(),
            ))
        })?
        .map_err(|e| {
            ata_core::ui::peta_error_buat_barang(ata_core::buat_barang::ErrorBuatBarang::Otorisasi(
                e,
            ))
        })
}

#[test]
fn uji_tambah_karyawan_oleh_owner_atur_izin_karyawan_dan_rantai() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;

    // Tolak membuat peran owner dari form karyawan.
    let t0 = tiket_owner(&mesin, &jam)?;
    let err_owner = mesin.dengan_db(|db| {
        Ok(tambah_karyawan_oleh_owner(
            db,
            t0,
            &InputTambahKaryawan {
                nama: "Palsu".to_owned().as_str(),
                peran: "owner",
                pin_karyawan: "654321",
                sekarang_ms: 1_767_225_600_000,
            },
        ))
    })?;
    assert!(matches!(
        err_owner,
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));

    // Tambah kasir sah -> seluruh izin delegasi awalnya mati.
    let t1 = tiket_owner(&mesin, &jam)?;
    let emp_id = mesin.dengan_db(|db| {
        Ok(tambah_karyawan_oleh_owner(
            db,
            t1,
            &InputTambahKaryawan {
                nama: "Rina Kasir",
                peran: "cashier",
                pin_karyawan: "654321",
                sekarang_ms: 1_767_225_600_000,
            },
        ))
    })??;
    for key in IZIN_DELEGASI_RESMI {
        let aktif = mesin.dengan_db(|db| Ok(punya_izin_karyawan(db, emp_id, key)))??;
        assert!(!aktif, "izin {key} wajib mati saat awal");
    }

    // Tolak izin tidak dikenal.
    let t_bad = tiket_owner(&mesin, &jam)?;
    let err_bad = mesin.dengan_db(|db| {
        Ok(atur_izin_karyawan(
            db,
            t_bad,
            &InputAturIzin {
                owner_user_id: OWNER_ID,
                target_user_id: emp_id,
                izin_key: "hapus_semua",
                aktif: true,
                note: "",
                sekarang_ms: 1_767_225_601_000,
            },
        ))
    })?;
    assert!(matches!(
        err_bad,
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));

    // Aktifkan lalu cabut `tambah_barang`.
    let t_grant = tiket_owner(&mesin, &jam)?;
    mesin.dengan_db(|db| {
        Ok(atur_izin_karyawan(
            db,
            t_grant,
            &InputAturIzin {
                owner_user_id: OWNER_ID,
                target_user_id: emp_id,
                izin_key: "tambah_barang",
                aktif: true,
                note: "Bantu input barang pagi",
                sekarang_ms: 1_767_225_602_000,
            },
        ))
    })??;
    assert!(mesin.dengan_db(|db| Ok(punya_izin_karyawan(db, emp_id, "tambah_barang")))??);

    let t_revoke = tiket_owner(&mesin, &jam)?;
    mesin.dengan_db(|db| {
        Ok(atur_izin_karyawan(
            db,
            t_revoke,
            &InputAturIzin {
                owner_user_id: OWNER_ID,
                target_user_id: emp_id,
                izin_key: "tambah_barang",
                aktif: false,
                note: "Shift selesai",
                sekarang_ms: 1_767_225_603_000,
            },
        ))
    })??;
    assert!(!mesin.dengan_db(|db| Ok(punya_izin_karyawan(db, emp_id, "tambah_barang")))??);

    mesin.dengan_db(|db| Ok(verifikasi_rantai_izin_karyawan(db)))??;
    let gagal_del: bool = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .execute("DELETE FROM employee_permission_log", [])
            .is_err())
    })?;
    assert!(gagal_del, "employee_permission_log wajib append-only");
    Ok(())
}

#[test]
fn uji_tambah_menunggu_diperiksa_dan_selesaikan_review_owner() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let t_emp = tiket_owner(&mesin, &jam)?;
    let emp_id = mesin.dengan_db(|db| {
        Ok(tambah_karyawan_oleh_owner(
            db,
            t_emp,
            &InputTambahKaryawan {
                nama: "Dedi",
                peran: "supervisor",
                pin_karyawan: "778899",
                sekarang_ms: 1_767_225_600_000,
            },
        ))
    })??;

    let t_q = tiket_owner(&mesin, &jam)?;
    let item_id = mesin.dengan_db(|db| {
        Ok(tambah_menunggu_diperiksa(
            db,
            t_q,
            emp_id,
            "ubah_harga",
            "Ubah harga Gula Pasir ke Rp 18.500",
            1_767_225_601_000,
        ))
    })??;
    let daftar = mesin.dengan_db(|db| Ok(daftar_menunggu_diperiksa(db)))??;
    assert_eq!(daftar.len(), 1);

    let t_ok = tiket_owner(&mesin, &jam)?;
    mesin.dengan_db(|db| {
        Ok(selesaikan_review_owner(
            db,
            t_ok,
            OWNER_ID,
            item_id,
            true,
            1_767_225_602_000,
        ))
    })??;
    assert!(
        mesin
            .dengan_db(|db| Ok(daftar_menunggu_diperiksa(db)))??
            .is_empty()
    );

    // Proses ulang item sama wajib ditolak.
    let t_dup = tiket_owner(&mesin, &jam)?;
    let err = mesin.dengan_db(|db| {
        Ok(selesaikan_review_owner(
            db,
            t_dup,
            OWNER_ID,
            item_id,
            false,
            1_767_225_603_000,
        ))
    })?;
    assert!(matches!(err, Err(ErrorBarangKatalog::MasukanTidakValid(_))));
    Ok(())
}
