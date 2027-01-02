//! Tes integrasi dan penolakan `PR 2` (`barcode_masuk`).

use std::error::Error;
use std::sync::{Arc, Mutex};

use ata_core::barang_katalog::{ErrorBarangKatalog, StatusSimpanBarang};
use ata_core::barang_satuan_bertingkat::{
    InputBarangBertingkat, InputSatuanTambahanMentah, simpan_barang_bertingkat_wo,
};
use ata_core::barang_ubah_arsip::atur_arsip_barang;
use ata_core::barcode_masuk::{cari_barang_dari_barcode, normalisasi_barcode_mentah};
use ata_core::db::{Database, KunciDb};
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
    let id_gen = Arc::new(IdUrut(Mutex::new(0x90)));
    let kunci = KunciDb::dari_bytes([0xCD; 32]);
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
fn uji_normalisasi_barcode_mentah_menolak_rusak() {
    assert_eq!(
        normalisasi_barcode_mentah("  8991234  "),
        Ok("8991234".to_owned())
    );
    assert!(matches!(
        normalisasi_barcode_mentah("   "),
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));
    assert!(matches!(
        normalisasi_barcode_mentah("899\x00123"),
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));
    assert!(matches!(
        normalisasi_barcode_mentah("899\n123"),
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));
    let panjang = "9".repeat(65);
    assert!(matches!(
        normalisasi_barcode_mentah(&panjang),
        Err(ErrorBarangKatalog::MasukanTidakValid(_))
    ));
}

#[test]
fn uji_cari_barcode_satuan_dan_lewatkan_arsip() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let tiket = tiket_owner(&mesin, &jam)?;
    let input = InputBarangBertingkat {
        nama: "Mi Goreng Pindai".to_owned(),
        kategori: "Mi & Instan".to_owned(),
        avatar_simbol: "🍜".to_owned(),
        satuan_dasar: "Bungkus".to_owned(),
        harga_eceran_dasar_teks: "3500".to_owned(),
        harga_grosir_dasar_teks: String::new(),
        harga_beli_teks: String::new(),
        barcode_dasar: "8998880001".to_owned(),
        sku_opsional: "MI-SCAN1".to_owned(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: vec![InputSatuanTambahanMentah {
            nama_satuan: "Dus".to_owned(),
            isi_konversi_teks: "40".to_owned(),
            harga_eceran_teks: "130000".to_owned(),
            harga_grosir_teks: String::new(),
            barcode: "8998880040".to_owned(),
            boleh_pecahan: false,
        }],
        konfirmasi_nama_sama: false,
    };
    let pid = match mesin
        .dengan_db(|db| Ok(simpan_barang_bertingkat_wo(db, tiket, jam.as_ref(), &input)))??
    {
        StatusSimpanBarang::Tersimpan { product_id, .. } => product_id,
        other => return Err(format!("tidak tersimpan: {other:?}").into()),
    };

    let dus = mesin
        .dengan_db(|db| Ok(cari_barang_dari_barcode(db, " 8998880040 ")))??
        .ok_or("barcode dus harus ditemukan")?;
    assert_eq!(dus.unit_name, "Dus");
    assert_eq!(dus.sell_price_rp, 130000);

    let via_sku = mesin
        .dengan_db(|db| Ok(cari_barang_dari_barcode(db, "mi-scan1")))??
        .ok_or("sku harus ditemukan")?;
    assert_eq!(via_sku.unit_name, "Bungkus");

    let tidak_ada = mesin.dengan_db(|db| Ok(cari_barang_dari_barcode(db, "0000000")))??;
    assert!(tidak_ada.is_none());

    let t_arsip = tiket_owner(&mesin, &jam)?;
    let _ = mesin.dengan_db(|db| {
        Ok(atur_arsip_barang(
            db,
            t_arsip,
            OWNER_ID,
            1_767_225_601_000,
            pid,
            true,
            "Diarsipkan",
        ))
    })??;
    let arsip = mesin.dengan_db(|db| Ok(cari_barang_dari_barcode(db, "8998880040")))??;
    assert!(
        arsip.is_none(),
        "barang arsip tidak boleh muncul saat pindai"
    );
    Ok(())
}
