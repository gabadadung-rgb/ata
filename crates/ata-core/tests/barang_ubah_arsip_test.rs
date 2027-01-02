//! Tes integrasi dan penolakan `PR 1c` (`barang_ubah_arsip`):
//! - Ubah barang (nama, SKU, kategori, avatar, barcode, harga).
//! - Ubah harga cepat + riwayat *append-only* berantai hash (`blake3`).
//! - Trigger SQLite menolak `UPDATE`/`DELETE` pada riwayat harga dan log perubahan.
//! - Arsipkan dan pulihkan barang tanpa `DELETE`.
//! - Penolakan: duplikat SKU/barcode barang lain, harga nol/negatif, nama kosong,
//!   dan kasir ditolak mendapatkan tiket.
//! - Unduh ulang penuh (`sinkron_turun::terapkan_paket_staging`) tidak menghapus
//!   atau menonaktifkan data yang hanya ada di HP (`local_pending_sync = 1`).

use std::error::Error;
use std::sync::{Arc, Mutex};

use ata_core::barang_katalog::{ErrorBarangKatalog, StatusSimpanBarang};
use ata_core::barang_satuan_bertingkat::{InputBarangBertingkat, simpan_barang_bertingkat_wo};
use ata_core::barang_ubah_arsip::{
    InputUbahBarang, InputUbahHargaCepat, atur_arsip_barang, daftar_riwayat_harga,
    panjang_pin_resmi, ubah_barang, ubah_harga_cepat, verifikasi_rantai_log_perubahan,
    verifikasi_rantai_riwayat_harga,
};
use ata_core::db::{Database, KunciDb};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::otorisasi::{TambahBarang, TiketAksi, terbitkan_tiket_tambah_barang};
use ata_core::sesi::buat_hash_pin;
use ata_core::sinkron_turun::proto::{
    ChangeOperation, DownlinkChange, DownlinkPacket, ProductChange, downlink_change::Entity,
};
use ata_core::sinkron_turun::{
    SumberPaket, bungkus_paket_online, mulai_atau_ulang_unduh_ulang, terapkan_paket_staging,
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
    let id_gen = Arc::new(IdUrut(Mutex::new(0x70)));
    let kunci = KunciDb::dari_bytes([0x99; 32]);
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

fn tambah_barang_awal(
    mesin: &MesinKasir,
    jam: &Arc<JamTetap>,
    nama: &str,
    sku: &str,
    barcode: &str,
    harga: &str,
) -> Result<[u8; 16], Box<dyn Error>> {
    let tiket = tiket_owner(mesin, jam)?;
    let input = InputBarangBertingkat {
        nama: nama.to_owned(),
        kategori: "Sembako".to_owned(),
        avatar_simbol: "📦".to_owned(),
        satuan_dasar: "Pcs".to_owned(),
        boleh_pecahan_dasar: false,
        harga_eceran_dasar_teks: harga.to_owned(),
        harga_grosir_dasar_teks: "10000".to_owned(),
        harga_beli_teks: String::new(),
        barcode_dasar: barcode.to_owned(),
        sku_opsional: sku.to_owned(),
        satuan_tambahan: Vec::new(),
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
fn panjang_pin_resmi_enam() {
    assert_eq!(panjang_pin_resmi(), 6);
}

#[test]
fn uji_ubah_barang_nama_kosong_ditolak() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let pid = tambah_barang_awal(&mesin, &jam, "Kopi Uji", "KP-01", "8995551", "4000")?;
    let t = tiket_owner(&mesin, &jam)?;
    let err = mesin.dengan_db(|db| {
        Ok(ubah_barang(
            db,
            t,
            OWNER_ID,
            1_767_225_610_000,
            &InputUbahBarang {
                product_id: pid,
                nama: "   ".to_owned(),
                sku: "KP-01".to_owned(),
                category: "Minuman".to_owned(),
                avatar_symbol: "☕".to_owned(),
                barcode_dasar: "8995551".to_owned(),
                harga_jual_teks: "4000".to_owned(),
                harga_grosir_teks: String::new(),
                alasan: String::new(),
            },
        ))
    })?;
    assert!(matches!(err, Err(ErrorBarangKatalog::MasukanTidakValid(_))));
    Ok(())
}

#[test]
fn uji_atur_arsip_barang_tidak_ada_ditolak() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let t = tiket_owner(&mesin, &jam)?;
    let err = mesin.dengan_db(|db| {
        Ok(atur_arsip_barang(
            db,
            t,
            OWNER_ID,
            1_767_225_611_000,
            [0xFE; 16],
            true,
            "Tidak ada",
        ))
    })?;
    assert!(matches!(err, Err(ErrorBarangKatalog::MasukanTidakValid(_))));
    Ok(())
}

#[test]
fn ubah_harga_cepat_arsip_pulihkan_dan_rantai_hash_append_only() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let pid = tambah_barang_awal(&mesin, &jam, "Minyak Goreng", "MG-001", "8990001", "16000")?;

    let t1 = tiket_owner(&mesin, &jam)?;
    let msg_ubah = mesin.dengan_db(|db| {
        Ok(ubah_barang(
            db,
            t1,
            OWNER_ID,
            1_767_225_601_000,
            &InputUbahBarang {
                product_id: pid,
                nama: "Minyak Goreng 1L".to_owned(),
                sku: "MG-001".to_owned(),
                category: "Dapur".to_owned(),
                avatar_symbol: "🛢️".to_owned(),
                barcode_dasar: "8990001".to_owned(),
                harga_jual_teks: "17000".to_owned(),
                harga_grosir_teks: "16500".to_owned(),
                alasan: "Revisi nama".to_owned(),
            },
        ))
    })??;
    assert!(msg_ubah.contains("Minyak Goreng 1L"));

    let t2 = tiket_owner(&mesin, &jam)?;
    let _ = mesin.dengan_db(|db| {
        Ok(ubah_harga_cepat(
            db,
            t2,
            OWNER_ID,
            1_767_225_602_000,
            &InputUbahHargaCepat {
                product_id: pid,
                unit_id: None,
                harga_jual_baru_teks: "18500".to_owned(),
                harga_grosir_baru_teks: "17500".to_owned(),
                alasan: "Harga naik".to_owned(),
            },
        ))
    })??;

    let t3 = tiket_owner(&mesin, &jam)?;
    let _ = mesin.dengan_db(|db| {
        Ok(atur_arsip_barang(
            db,
            t3,
            OWNER_ID,
            1_767_225_603_000,
            pid,
            true,
            "Sementara kosong",
        ))
    })??;
    let aktif_setelah_arsip: i64 = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .query_row(
                "SELECT active FROM product WHERE product_id = ?1",
                [pid.as_slice()],
                |r| r.get(0),
            )
            .unwrap_or(-1))
    })?;
    assert_eq!(aktif_setelah_arsip, 0);

    let t4 = tiket_owner(&mesin, &jam)?;
    let _ = mesin.dengan_db(|db| {
        Ok(atur_arsip_barang(
            db,
            t4,
            OWNER_ID,
            1_767_225_604_000,
            pid,
            false,
            "Stok datang lagi",
        ))
    })??;

    let riwayat = mesin.dengan_db(|db| Ok(daftar_riwayat_harga(db, pid)))??;
    assert_eq!(riwayat.len(), 2);
    assert_eq!(riwayat[0].old_price_rp, 17000);
    assert_eq!(riwayat[0].new_price_rp, 18500);
    assert_eq!(riwayat[1].old_price_rp, 16000);
    assert_eq!(riwayat[1].new_price_rp, 17000);

    mesin.dengan_db(|db| Ok(verifikasi_rantai_riwayat_harga(db)))??;
    mesin.dengan_db(|db| Ok(verifikasi_rantai_log_perubahan(db)))??;

    let gagal_update: bool = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .execute("UPDATE product_price_history SET new_price_rp = 1", [])
            .is_err())
    })?;
    let gagal_delete: bool = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .execute("DELETE FROM product_price_history", [])
            .is_err())
    })?;
    assert!(gagal_update, "UPDATE riwayat harga wajib ditolak trigger");
    assert!(gagal_delete, "DELETE riwayat harga wajib ditolak trigger");
    Ok(())
}

#[test]
fn penolakan_duplikat_harga_dan_kasir() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let p1 = tambah_barang_awal(&mesin, &jam, "Sabun A", "SB-A", "8991111", "5000")?;
    let _p2 = tambah_barang_awal(&mesin, &jam, "Sabun B", "SB-B", "8992222", "6000")?;

    let t1 = tiket_owner(&mesin, &jam)?;
    let err_sku = mesin.dengan_db(|db| {
        Ok(ubah_barang(
            db,
            t1,
            OWNER_ID,
            1_767_225_605_000,
            &InputUbahBarang {
                product_id: p1,
                nama: "Sabun A".to_owned(),
                sku: "SB-B".to_owned(),
                category: "Sabun".to_owned(),
                avatar_symbol: "🧼".to_owned(),
                barcode_dasar: "8991111".to_owned(),
                harga_jual_teks: "5000".to_owned(),
                harga_grosir_teks: String::new(),
                alasan: String::new(),
            },
        ))
    })?;
    assert!(matches!(err_sku, Err(ErrorBarangKatalog::Duplikat(_))));

    let t2 = tiket_owner(&mesin, &jam)?;
    let err_harga = mesin.dengan_db(|db| {
        Ok(ubah_harga_cepat(
            db,
            t2,
            OWNER_ID,
            1_767_225_606_000,
            &InputUbahHargaCepat {
                product_id: p1,
                unit_id: None,
                harga_jual_baru_teks: "0".to_owned(),
                harga_grosir_baru_teks: String::new(),
                alasan: String::new(),
            },
        ))
    })?;
    assert!(matches!(
        err_harga,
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

#[test]
fn unduh_ulang_penuh_tidak_mengosongkan_data_lokal() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let pid_lokal = tambah_barang_awal(&mesin, &jam, "Barang Lokal", "LKL-01", "8999999", "12000")?;
    let t_harga = tiket_owner(&mesin, &jam)?;
    let _ = mesin.dengan_db(|db| {
        Ok(ubah_harga_cepat(
            db,
            t_harga,
            OWNER_ID,
            1_767_225_607_000,
            &InputUbahHargaCepat {
                product_id: pid_lokal,
                unit_id: None,
                harga_jual_baru_teks: "13000".to_owned(),
                harga_grosir_baru_teks: "12500".to_owned(),
                alasan: "Penyesuaian lokal".to_owned(),
            },
        ))
    })??;

    let epoch_baru = [0x44u8; 16];
    let pid_server = [0xEEu8; 16];
    let paket = DownlinkPacket {
        tenant_id: TENANT_ID.to_vec(),
        store_id: STORE_ID.to_vec(),
        restore_epoch: epoch_baru.to_vec(),
        from_cursor: 0,
        next_cursor: 10,
        generated_at_ms: 1_767_225_608_000,
        last_change_token: vec![0x99; 16],
        has_more: false,
        changes: vec![DownlinkChange {
            change_seq: 1,
            operation: ChangeOperation::ChangeOpUpsert as i32,
            entity: Some(Entity::Product(ProductChange {
                product_id: pid_server.to_vec(),
                sku: "SRV-01".to_owned(),
                name: "Barang Server".to_owned(),
                active: true,
                ..Default::default()
            })),
        }],
    };
    let amplop = bungkus_paket_online(&paket)?;

    let res_sync = mesin.dengan_db(|db| {
        let mut out = Ok(());
        if let Err(e) = mulai_atau_ulang_unduh_ulang(db.conn_mut(), epoch_baru) {
            out = Err(e);
        } else if let Err(e) = terapkan_paket_staging(
            db.conn_mut(),
            &amplop,
            SumberPaket::Online,
            None,
            1_767_225_608_000,
        ) {
            out = Err(e);
        }
        Ok(out)
    })?;
    res_sync?;

    let (aktif, kategori, avatar): (i64, String, String) = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .query_row(
                "SELECT active, category, avatar_symbol FROM product WHERE product_id = ?1",
                [pid_lokal.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap_or((-1, String::new(), String::new())))
    })?;
    assert_eq!(aktif, 1, "barang lokal belum sinkron wajib tetap aktif");
    assert_eq!(kategori, "Sembako");
    assert_eq!(avatar, "📦");

    let riwayat = mesin.dengan_db(|db| Ok(daftar_riwayat_harga(db, pid_lokal)))??;
    assert_eq!(riwayat.len(), 1, "riwayat harga lokal wajib tetap utuh");
    assert_eq!(riwayat[0].new_price_rp, 13000);
    Ok(())
}
