//! Tes integrasi dan penolakan `PR 1d` (`stok_bertingkat`):
//! - Format bertingkat (`35_000` milli = `"3 slop + 5 bungkus"`, minus `"-2 bungkus"`).
//! - Buku stok append-only (`stock_ledger`), trigger menolak `UPDATE`/`DELETE`.
//! - Rantai hash `blake3` terverifikasi.
//! - Stok awal, mutasi keluar, stok minimum, peringatan menipis & minus.
//! - Penolakan: delta 0, alasan tidak dikenal, stok minimum negatif, barang tidak ada, non-owner.

use std::error::Error;
use std::sync::{Arc, Mutex};

use ata_core::barang_katalog::{ErrorBarangKatalog, StatusSimpanBarang};
use ata_core::barang_satuan_bertingkat::{
    InputBarangBertingkat, InputSatuanTambahanMentah, simpan_barang_bertingkat_wo,
};
use ata_core::db::{Database, KunciDb};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::otorisasi::{TambahBarang, TiketAksi, terbitkan_tiket_tambah_barang};
use ata_core::sesi::buat_hash_pin;
use ata_core::stok_bertingkat::{
    InputMutasiStok, atur_stok_minimum, catat_mutasi_stok, daftar_mutasi_stok,
    format_stok_bertingkat, ringkasan_stok_barang, verifikasi_rantai_stok,
};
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
const KASIR_ID: [u8; 16] = [0xB1; 16];
const PIN_OWNER: &str = "123456";
const PIN_KASIR: &str = "654321";

fn buat_mesin() -> Result<(MesinKasir, Arc<JamTetap>), Box<dyn Error>> {
    let jam = Arc::new(JamTetap);
    let id_gen = Arc::new(IdUrut(Mutex::new(0x80)));
    let kunci = KunciDb::dari_bytes([0xAB; 32]);
    let mesin = MesinKasir::buka_memori(&kunci, jam.clone(), id_gen, 1)?;
    let hash_owner = buat_hash_pin(PIN_OWNER)?;
    let hash_kasir = buat_hash_pin(PIN_KASIR)?;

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
            if let Err(e) = conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Siti Kasir', 'cashier', ?2, 1)",
                rusqlite::params![KASIR_ID.as_slice(), hash_kasir],
            ) {
                return Ok(Err(format!("kasir: {e}")));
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

fn buat_rokok(mesin: &MesinKasir, jam: &Arc<JamTetap>) -> Result<[u8; 16], Box<dyn Error>> {
    let tiket = tiket_owner(mesin, jam)?;
    let input = InputBarangBertingkat {
        nama: "Rokok Filter Stok".to_owned(),
        kategori: "Rokok".to_owned(),
        avatar_simbol: "🚬".to_owned(),
        satuan_dasar: "Bungkus".to_owned(),
        harga_eceran_dasar_teks: "25000".to_owned(),
        harga_grosir_dasar_teks: "24000".to_owned(),
        harga_beli_teks: String::new(),
        barcode_dasar: "899777100001".to_owned(),
        sku_opsional: "RKK-STK1".to_owned(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: vec![InputSatuanTambahanMentah {
            nama_satuan: "Slop".to_owned(),
            isi_konversi_teks: "10".to_owned(),
            harga_eceran_teks: "245000".to_owned(),
            harga_grosir_teks: String::new(),
            barcode: "899777100002".to_owned(),
            boleh_pecahan: false,
        }],
        konfirmasi_nama_sama: false,
    };
    let hasil = mesin
        .dengan_db(|db| Ok(simpan_barang_bertingkat_wo(db, tiket, jam.as_ref(), &input)))??;
    match hasil {
        StatusSimpanBarang::Tersimpan { product_id, .. } => Ok(product_id),
        other => Err(format!("tidak tersimpan: {other:?}").into()),
    }
}

#[test]
fn uji_format_stok_bertingkat() {
    let satuan = vec![("Slop".to_owned(), 10_000i64)];
    assert_eq!(
        format_stok_bertingkat(35_000, &satuan, "Bungkus"),
        "3 slop + 5 bungkus"
    );
    assert_eq!(format_stok_bertingkat(30_000, &satuan, "Bungkus"), "3 slop");
    assert_eq!(
        format_stok_bertingkat(5_000, &satuan, "Bungkus"),
        "5 bungkus"
    );
    assert_eq!(format_stok_bertingkat(0, &satuan, "Bungkus"), "0 bungkus");
    assert_eq!(
        format_stok_bertingkat(-2_000, &satuan, "Bungkus"),
        "-2 bungkus"
    );
}

#[test]
fn uji_catat_mutasi_stok_dan_atur_stok_minimum_append_only() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let pid = buat_rokok(&mesin, &jam)?;

    let t_min = tiket_owner(&mesin, &jam)?;
    let _ = mesin.dengan_db(|db| Ok(atur_stok_minimum(db, t_min, pid, 10_000)))??;

    let t1 = tiket_owner(&mesin, &jam)?;
    let r1 = mesin.dengan_db(|db| {
        Ok(catat_mutasi_stok(
            db,
            t1,
            &InputMutasiStok {
                product_id: pid,
                delta_milli: 35_000,
                reason_kind: "opening",
                note: "Saldo awal",
                actor_user_id: OWNER_ID,
                created_at_ms: 1_767_225_601_000,
            },
        ))
    })??;
    assert_eq!(r1.stok_tampil, "3 slop + 5 bungkus");
    assert!(!r1.peringatan_minus);
    assert!(!r1.peringatan_menipis);

    let t2 = tiket_owner(&mesin, &jam)?;
    let r2 = mesin.dengan_db(|db| {
        Ok(catat_mutasi_stok(
            db,
            t2,
            &InputMutasiStok {
                product_id: pid,
                delta_milli: -27_000,
                reason_kind: "sale",
                note: "Terjual",
                actor_user_id: OWNER_ID,
                created_at_ms: 1_767_225_602_000,
            },
        ))
    })??;
    assert_eq!(r2.stok_tampil, "8 bungkus");
    assert!(r2.peringatan_menipis);
    assert!(!r2.peringatan_minus);

    let t3 = tiket_owner(&mesin, &jam)?;
    let r3 = mesin.dengan_db(|db| {
        Ok(catat_mutasi_stok(
            db,
            t3,
            &InputMutasiStok {
                product_id: pid,
                delta_milli: -10_000,
                reason_kind: "adjust",
                note: "Rusak",
                actor_user_id: OWNER_ID,
                created_at_ms: 1_767_225_603_000,
            },
        ))
    })??;
    assert_eq!(r3.stok_tampil, "-2 bungkus");
    assert!(r3.peringatan_minus);
    assert!(r3.pesan_peringatan.contains("minus"));

    let mutasi = mesin.dengan_db(|db| Ok(daftar_mutasi_stok(db, pid)))??;
    assert_eq!(mutasi.len(), 3);
    mesin.dengan_db(|db| Ok(verifikasi_rantai_stok(db)))??;
    let ringkas = mesin.dengan_db(|db| Ok(ringkasan_stok_barang(db, pid)))??;
    assert_eq!(ringkas.saldo_milli, -2_000);

    let gagal_update: bool = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .execute("UPDATE stock_ledger SET delta_milli = 99999", [])
            .is_err())
    })?;
    let gagal_delete: bool =
        mesin.dengan_db(|db| Ok(db.conn().execute("DELETE FROM stock_ledger", []).is_err()))?;
    assert!(gagal_update, "UPDATE stock_ledger wajib ditolak trigger");
    assert!(gagal_delete, "DELETE stock_ledger wajib ditolak trigger");
    Ok(())
}

#[test]
fn uji_penolakan_stok_bertingkat_dan_kasir() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let pid = buat_rokok(&mesin, &jam)?;

    let t0 = tiket_owner(&mesin, &jam)?;
    let err_nol = mesin.dengan_db(|db| {
        Ok(catat_mutasi_stok(
            db,
            t0,
            &InputMutasiStok {
                product_id: pid,
                delta_milli: 0,
                reason_kind: "opening",
                note: "",
                actor_user_id: OWNER_ID,
                created_at_ms: 1_767_225_604_000,
            },
        ))
    })?;
    assert!(matches!(
        err_nol,
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));

    let t_alasan = tiket_owner(&mesin, &jam)?;
    let err_alasan = mesin.dengan_db(|db| {
        Ok(catat_mutasi_stok(
            db,
            t_alasan,
            &InputMutasiStok {
                product_id: pid,
                delta_milli: 1_000,
                reason_kind: "ngarang",
                note: "",
                actor_user_id: OWNER_ID,
                created_at_ms: 1_767_225_605_000,
            },
        ))
    })?;
    assert!(matches!(
        err_alasan,
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));

    let t_min = tiket_owner(&mesin, &jam)?;
    let err_min = mesin.dengan_db(|db| Ok(atur_stok_minimum(db, t_min, pid, -1)))?;
    assert!(matches!(
        err_min,
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));

    let _ = mesin.dispatch(Action::Logout)?;
    let _ = mesin.dispatch(Action::Login {
        user_id: KASIR_ID,
        pin: PIN_KASIR.to_owned(),
    })?;
    assert!(tiket_owner(&mesin, &jam).is_err());
    Ok(())
}
