//! Tes integrasi dan penolakan `PR 3` (`csv_katalog` & `kode_pemulihan`, `ADR-0053`):
//! - Ekspor CSV tanpa `harga_beli`, aman dari formula injection.
//! - Impor CSV atomik semua-atau-tidak-sama-sekali; `harga_beli` opsional tidak polos;
//!   mengembalikan pengingat hapus file impor.
//! - Kode Pemulihan 128-bit + checksum, tidak tersimpan polos di DB.
//! - Buat cadangan tanpa mengetik kode/PIN; file diubah / kode salah ditolak.
//! - Pulih ke DB kosong berhasil (termasuk slot kunci margin owner), DB tidak kosong ditolak.
//! - Reset PIN dibatasi 5 percobaan, audit log append-only, pesan kode lama untuk cadangan lama.
//! - Pengingat cadangan > 7 hari.

use std::error::Error;
use std::sync::{Arc, Mutex};

use ata_core::barang_katalog::ErrorBarangKatalog;
use ata_core::csv_katalog::{
    PERINGATAN_HAPUS_FILE_IMPOR, ekspor_csv_tanpa_harga_beli, impor_csv_katalog,
};
use ata_core::db::{Database, KunciDb};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::kode_pemulihan::{
    BATAS_PENGINGAT_CADANGAN_MS, PESAN_SETELAH_PAKAI_KODE, buat_cadangan_terenkripsi,
    buka_cadangan_terenkripsi, pengingat_cadangan, pulihkan_cadangan_ke_db_kosong,
    reset_pin_dengan_kode_pemulihan, terbitkan_kode_pemulihan, urai_dan_cek_kode_pemulihan,
};
use ata_core::otorisasi::{TambahBarang, TiketAksi, terbitkan_tiket_tambah_barang};
use ata_core::sesi::{buat_hash_pin, verifikasi_pin};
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

fn buat_mesin(dengan_user: bool) -> Result<(MesinKasir, Arc<JamTetap>), Box<dyn Error>> {
    let jam = Arc::new(JamTetap);
    let id_gen = Arc::new(IdUrut(Mutex::new(0x40)));
    let kunci = KunciDb::dari_bytes([0x55; 32]);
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
            if dengan_user
                && let Err(e) = conn.execute(
                    "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                     VALUES (?1, 'Budi Pemilik', 'owner', ?2, 1)",
                    rusqlite::params![OWNER_ID.as_slice(), hash_owner],
                )
            {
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
fn uji_terbitkan_tiket_cadangan_owner_db_kosong_dan_terverifikasi() -> HasilUji {
    let (mesin_kosong, _jam_k) = buat_mesin(false)?;
    let _t_kosong = mesin_kosong
        .dengan_db(|db| Ok(ata_core::otorisasi::terbitkan_tiket_pemulihan_db_kosong(db)))??;
    let (mesin, jam) = buat_mesin(true)?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let pengguna = mesin.pengguna_login()?;
    let _t_owner = mesin.dengan_db(|db| {
        Ok(ata_core::otorisasi::terbitkan_tiket_cadangan_owner(
            db,
            pengguna.as_ref(),
            PIN_OWNER,
            jam.as_ref(),
        ))
    })??;
    let err_non_kosong =
        mesin.dengan_db(|db| Ok(ata_core::otorisasi::terbitkan_tiket_pemulihan_db_kosong(db)))?;
    assert!(err_non_kosong.is_err());
    Ok(())
}

#[test]
fn uji_impor_csv_katalog_atomik_dan_ekspor_tanpa_harga_beli() -> HasilUji {
    let (mesin, jam) = buat_mesin(true)?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;

    // Baris 2 valid, baris 3 harga 0 -> seluruh impor wajib batal (0 barang masuk).
    let csv_rusak =
        "sku,nama,satuan,harga_eceran\nSKU1,=Teh Botol,Botol,5000\nSKU2,Kopi,Sachet,0\n";
    let t1 = tiket_owner(&mesin, &jam)?;
    let err = mesin.dengan_db(|db| Ok(impor_csv_katalog(db, t1, 1_767_225_601_000, csv_rusak)))?;
    assert!(matches!(err, Err(ErrorBarangKatalog::MasukanTidakValid(_))));
    let jml_gagal: i64 = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0))
            .unwrap_or(-1))
    })?;
    assert_eq!(jml_gagal, 0, "impor CSV wajib semua-atau-tidak-sama-sekali");

    // Impor valid tanpa harga_beli (dengan karakter formula =SUM untuk uji escape ekspor).
    let csv_ok = "sku,nama,kategori,avatar,satuan,harga_eceran,harga_grosir,barcode\nCSV-1,=Teh Manis,Minuman,🍵,Botol,5000,4500,8991001\n";
    let t2 = tiket_owner(&mesin, &jam)?;
    let hasil =
        mesin.dengan_db(|db| Ok(impor_csv_katalog(db, t2, 1_767_225_602_000, csv_ok)))??;
    assert_eq!(hasil.jumlah_diimpor, 1);
    assert_eq!(hasil.pesan_peringatan_hapus, PERINGATAN_HAPUS_FILE_IMPOR);

    let ekspor = mesin.dengan_db(|db| Ok(ekspor_csv_tanpa_harga_beli(db)))??;
    assert!(!ekspor.contains("harga_beli"));
    assert!(
        ekspor.contains("'=Teh Manis"),
        "injeksi rumus CSV wajib dinetralkan"
    );
    Ok(())
}

#[test]
fn uji_terbitkan_kode_pemulihan_buat_cadangan_terenkripsi_dan_pulihkan_cadangan_ke_db_kosong()
-> HasilUji {
    let (mesin, jam) = buat_mesin(true)?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let t_csv = tiket_owner(&mesin, &jam)?;
    let _ = mesin.dengan_db(|db| {
        Ok(impor_csv_katalog(
            db,
            t_csv,
            1_767_225_600_000,
            "sku,nama,satuan,harga_eceran\nBKP-1,Gula Pasir,Kg,18000\n",
        ))
    })??;

    // Belum punya kode pemulihan -> pengingat aktif.
    let ingat0 = mesin.dengan_db(|db| Ok(pengingat_cadangan(db, 1_767_225_600_000)))??;
    assert!(ingat0.is_some());

    let t_kode = tiket_owner(&mesin, &jam)?;
    let kode =
        mesin.dengan_db(|db| Ok(terbitkan_kode_pemulihan(db, t_kode, 1_767_225_601_000)))??;
    assert!(urai_dan_cek_kode_pemulihan(&kode).is_ok());

    // Salah 1 karakter -> checksum gagal.
    let mut kode_rusak = kode.clone();
    kode_rusak.pop();
    kode_rusak.push(if kode.ends_with('2') { '3' } else { '2' });
    assert!(urai_dan_cek_kode_pemulihan(&kode_rusak).is_err());

    // Pastikan kode polos tidak tersimpan di DB.
    let hash_db: String = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .query_row(
                "SELECT recovery_code_hash FROM recovery_key_state WHERE one = 1",
                [],
                |r| r.get(0),
            )
            .unwrap_or_default())
    })?;
    assert!(hash_db.starts_with("$argon2id$"));
    assert!(!hash_db.contains(&kode.replace('-', "")));

    // Buat cadangan penuh ATABKP02 (hanya Owner dengan PIN terverifikasi!).
    let slot_margin = vec![1u8, 2, 3, 4, 5];
    let pengguna = mesin.pengguna_login()?;
    let t_bkp = mesin.dengan_db(|db| {
        Ok(ata_core::otorisasi::terbitkan_tiket_cadangan_owner(
            db,
            pengguna.as_ref(),
            PIN_OWNER,
            jam.as_ref(),
        ))
    })??;
    let berkas = mesin.dengan_db(|db| {
        Ok(buat_cadangan_terenkripsi(
            db,
            t_bkp,
            1_767_225_602_000,
            Some(slot_margin.clone()),
        ))
    })??;

    // Pengingat tidak muncul tepat sesudah cadangan, muncul lagi setelah 7 hari.
    assert!(
        mesin
            .dengan_db(|db| Ok(pengingat_cadangan(db, 1_767_225_603_000)))??
            .is_none()
    );
    assert!(
        mesin
            .dengan_db(|db| {
                Ok(pengingat_cadangan(
                    db,
                    1_767_225_602_000 + BATAS_PENGINGAT_CADANGAN_MS,
                ))
            })??
            .is_some()
    );

    // Ubah 1 byte -> AEAD wajib menolak.
    let mut berkas_rusak = berkas.clone();
    if let Some(last) = berkas_rusak.last_mut() {
        *last ^= 0xFF;
    }
    assert!(buka_cadangan_terenkripsi(&berkas_rusak, &kode).is_err());

    // Kode salah -> wajib menolak.
    assert!(buka_cadangan_terenkripsi(&berkas, &kode_rusak).is_err());

    // Pulihkan ke DB tidak kosong -> ditolak sejak penerbitan tiket DB kosong.
    let err_non_kosong =
        mesin.dengan_db(|db| Ok(ata_core::otorisasi::terbitkan_tiket_pemulihan_db_kosong(db)))?;
    assert!(err_non_kosong.is_err());

    // Pulihkan ke DB kosong (simulasi HP baru) -> berhasil utuh termasuk slot margin.
    let (mesin_baru, _) = buat_mesin(false)?;
    let t_res2 = mesin_baru
        .dengan_db(|db| Ok(ata_core::otorisasi::terbitkan_tiket_pemulihan_db_kosong(db)))??;
    let (muatan, pesan) = mesin_baru.dengan_db(|db| {
        Ok(pulihkan_cadangan_ke_db_kosong(
            db,
            t_res2,
            &berkas,
            &kode,
            1_767_225_605_000,
        ))
    })??;
    assert_eq!(muatan.products.len(), 1);
    assert_eq!(muatan.products[0].name, "Gula Pasir");
    assert_eq!(muatan.wrapped_owner_margin_key, Some(slot_margin));
    assert_eq!(pesan, PESAN_SETELAH_PAKAI_KODE);
    Ok(())
}

#[test]
fn uji_reset_pin_dengan_kode_pemulihan_batas_percobaan_dan_audit() -> HasilUji {
    let (mesin, jam) = buat_mesin(true)?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let t_kode = tiket_owner(&mesin, &jam)?;
    let kode =
        mesin.dengan_db(|db| Ok(terbitkan_kode_pemulihan(db, t_kode, 1_767_225_600_000)))??;

    let kode_salah = "22222-22222-22222-22222-22222-2222";
    for i in 0..5 {
        let r = mesin.dengan_db(|db| {
            Ok(
                ata_core::otorisasi::terbitkan_tiket_pemulihan_terverifikasi(
                    db,
                    kode_salah,
                    1_767_225_600_000 + i,
                ),
            )
        })?;
        assert!(r.is_err());
    }

    // Percobaan ke-6 langsung ditolak karena terkunci walau memakai kode benar.
    let err_lock = mesin.dengan_db(|db| {
        Ok(
            ata_core::otorisasi::terbitkan_tiket_pemulihan_terverifikasi(
                db,
                &kode,
                1_767_225_600_010,
            ),
        )
    })?;
    assert!(matches!(
        err_lock,
        Err(ata_core::otorisasi::ErrorOtorisasi::AkunTerkunci { .. })
    ));

    // Setelah masa kunci lewat, kode benar berhasil menerbitkan tiket & mengganti PIN.
    let t_ok = mesin.dengan_db(|db| {
        Ok(
            ata_core::otorisasi::terbitkan_tiket_pemulihan_terverifikasi(
                db,
                &kode,
                1_767_225_600_000 + 20 * 60 * 1000,
            ),
        )
    })??;
    let msg = mesin.dengan_db(|db| {
        Ok(reset_pin_dengan_kode_pemulihan(
            db,
            t_ok,
            OWNER_ID,
            &kode,
            "654321",
            1_767_225_600_000 + 20 * 60 * 1000,
        ))
    })??;
    assert_eq!(msg, PESAN_SETELAH_PAKAI_KODE);

    let hash_baru: String = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .query_row(
                "SELECT pin_hash FROM app_user WHERE user_id = ?1",
                [OWNER_ID.as_slice()],
                |r| r.get(0),
            )
            .unwrap_or_default())
    })?;
    assert!(verifikasi_pin("654321", &hash_baru)?);
    assert!(!verifikasi_pin(PIN_OWNER, &hash_baru)?);

    // Trigger audit log menolak DELETE/UPDATE.
    let gagal_del: bool = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .execute("DELETE FROM recovery_audit_log", [])
            .is_err())
    })?;
    assert!(gagal_del, "recovery_audit_log wajib append-only");
    Ok(())
}
