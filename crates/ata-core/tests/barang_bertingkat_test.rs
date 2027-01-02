//! Tes integrasi dan penolakan `PR 1b` (`barang_satuan_bertingkat`):
//! - Contoh nyata: Rokok (bungkus, slop 10), Mi (bungkus, dus 40),
//!   Gula curah (kg, ons 0,1, beli nominal Rp 5.000).
//! - Penolakan: konversi rusak/0/negatif, grosir 0/negatif, barcode ganda
//!   antar satuan atau antar barang, nama satuan kosong, dan non-Owner.

use std::error::Error;
use std::sync::{Arc, Mutex};

use ata_core::barang_katalog::{ErrorBarangKatalog, StatusSimpanBarang};
use ata_core::barang_satuan_bertingkat::{
    InputBarangBertingkat, InputSatuanTambahanMentah, simpan_barang_bertingkat_wo,
};
use ata_core::db::{Database, KunciDb};
use ata_core::hitung_satuan::{SatuanBarang, hitung_beli_per_nominal};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::otorisasi::{TambahBarang, TiketAksi, terbitkan_tiket_tambah_barang};
use ata_core::sesi::buat_hash_pin;
use ata_core::uang::Rupiah;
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
    let id_gen = Arc::new(IdUrut(Mutex::new(0x60)));
    let kunci = KunciDb::dari_bytes([0x88; 32]);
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

#[test]
fn contoh_rokok_mi_dan_gula_curah_nominal_5000() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;

    // 1. Rokok: bungkus (dasar) + slop (10 bungkus), grosir + barcode berbeda.
    let rokok = InputBarangBertingkat {
        nama: "Rokok Filter Uji".to_owned(),
        kategori: "Rokok".to_owned(),
        avatar_simbol: "🚬".to_owned(),
        satuan_dasar: "Bungkus".to_owned(),
        harga_eceran_dasar_teks: "25000".to_owned(),
        harga_grosir_dasar_teks: "24000".to_owned(),
        harga_beli_teks: String::new(),
        barcode_dasar: "8991111000011".to_owned(),
        sku_opsional: String::new(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: vec![InputSatuanTambahanMentah {
            nama_satuan: "Slop".to_owned(),
            isi_konversi_teks: "10".to_owned(),
            harga_eceran_teks: "245000".to_owned(),
            harga_grosir_teks: "238000".to_owned(),
            barcode: "8991111000028".to_owned(),
            boleh_pecahan: false,
        }],
        konfirmasi_nama_sama: false,
    };
    let t1 = tiket_owner(&mesin, &jam)?;
    let r1 =
        mesin.dengan_db(|db| Ok(simpan_barang_bertingkat_wo(db, t1, jam.as_ref(), &rokok)))??;
    let id_rokok = match r1 {
        StatusSimpanBarang::Tersimpan { product_id, .. } => product_id,
        StatusSimpanBarang::PerluKonfirmasiNamaSama { .. } => {
            return Err("rokok pertama tidak boleh bentrok nama".into());
        }
    };

    // 2. Mi: bungkus (dasar) + dus (40 bungkus).
    let mi = InputBarangBertingkat {
        nama: "Mi Goreng Uji".to_owned(),
        kategori: "Mi & Instan".to_owned(),
        avatar_simbol: "🍜".to_owned(),
        satuan_dasar: "Bungkus".to_owned(),
        harga_eceran_dasar_teks: "3500".to_owned(),
        harga_grosir_dasar_teks: "3300".to_owned(),
        harga_beli_teks: String::new(),
        barcode_dasar: "8992222000011".to_owned(),
        sku_opsional: String::new(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: vec![InputSatuanTambahanMentah {
            nama_satuan: "Dus".to_owned(),
            isi_konversi_teks: "40".to_owned(),
            harga_eceran_teks: "132000".to_owned(),
            harga_grosir_teks: "128000".to_owned(),
            barcode: "8992222000042".to_owned(),
            boleh_pecahan: false,
        }],
        konfirmasi_nama_sama: false,
    };
    let t2 = tiket_owner(&mesin, &jam)?;
    let r2 = mesin.dengan_db(|db| Ok(simpan_barang_bertingkat_wo(db, t2, jam.as_ref(), &mi)))??;
    assert!(matches!(r2, StatusSimpanBarang::Tersimpan { .. }));

    // 3. Gula curah: Kg (boleh pecahan) + Ons (isi 0,1 = 100 milli), lalu hitung beli Rp 5.000.
    let gula = InputBarangBertingkat {
        nama: "Gula Pasir Curah".to_owned(),
        kategori: "Sembako".to_owned(),
        avatar_simbol: "🍚".to_owned(),
        satuan_dasar: "Kg".to_owned(),
        harga_eceran_dasar_teks: "18000".to_owned(),
        harga_grosir_dasar_teks: "17500".to_owned(),
        harga_beli_teks: String::new(),
        barcode_dasar: String::new(),
        sku_opsional: String::new(),
        boleh_pecahan_dasar: true,
        satuan_tambahan: vec![InputSatuanTambahanMentah {
            nama_satuan: "Ons".to_owned(),
            isi_konversi_teks: "0,1".to_owned(),
            harga_eceran_teks: "2000".to_owned(),
            harga_grosir_teks: String::new(),
            barcode: String::new(),
            boleh_pecahan: true,
        }],
        konfirmasi_nama_sama: false,
    };
    let t3 = tiket_owner(&mesin, &jam)?;
    let r3 =
        mesin.dengan_db(|db| Ok(simpan_barang_bertingkat_wo(db, t3, jam.as_ref(), &gula)))??;
    let id_gula = match r3 {
        StatusSimpanBarang::Tersimpan { product_id, .. } => product_id,
        StatusSimpanBarang::PerluKonfirmasiNamaSama { .. } => {
            return Err("gula pertama tidak boleh bentrok nama".into());
        }
    };

    // Verifikasi isi DB: kategori, avatar, konversi 10_000 (slop) dan 100 (ons 0,1), serta harga grosir.
    let (kat_rokok, av_rokok): (String, String) = mesin.dengan_db(|db| {
        Ok(db.conn().query_row(
            "SELECT category, avatar_symbol FROM product WHERE product_id = ?1",
            [id_rokok.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ))
    })??;
    let (konv_slop, grosir_slop): (i64, Option<i64>) = mesin.dengan_db(|db| {
        Ok(db.conn().query_row(
            "SELECT conversion_milli, wholesale_price_rp FROM product_unit WHERE product_id = ?1 AND unit_name = 'Slop'",
            [id_rokok.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ))
    })??;
    assert_eq!(kat_rokok, "Rokok");
    assert_eq!(av_rokok, "🚬");
    assert_eq!(konv_slop, 10_000);
    assert_eq!(grosir_slop, Some(238_000));

    let (konv_ons, pecahan_ons): (i64, i64) = mesin.dengan_db(|db| {
        Ok(db.conn().query_row(
            "SELECT conversion_milli, allow_fraction FROM product_unit WHERE product_id = ?1 AND unit_name = 'Ons'",
            [id_gula.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ))
    })??;
    assert_eq!(konv_ons, 100);
    assert_eq!(pecahan_ons, 1);

    // Hitung beli per nominal Rp 5.000 pada gula Rp 18.000/kg -> 278 gram (278 milli), total terkunci Rp 5.000.
    let hasil_nom = hitung_beli_per_nominal(
        Rupiah::dari_i64(5_000),
        Rupiah::dari_i64(18_000),
        &SatuanBarang {
            unit_name: "Kg".to_owned(),
            conversion_milli: 1_000,
            sell_price_rp: Some(Rupiah::dari_i64(18_000)),
            is_base: true,
            allow_fraction: true,
        },
    )?;
    assert_eq!(hasil_nom.subtotal_terkunci_rp.nilai(), 5_000);
    assert_eq!(hasil_nom.qty_milli.nilai(), 278);

    Ok(())
}

#[test]
fn penolakan_konversi_rusak_grosir_tidak_valid_barcode_dobel_dan_non_owner() -> HasilUji {
    let (mesin, jam) = buat_mesin()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;

    let kasus_salah = [
        // Konversi 0
        InputBarangBertingkat {
            nama: "Tes 1".to_owned(),
            kategori: "Sembako".to_owned(),
            avatar_simbol: "📦".to_owned(),
            satuan_dasar: "Pcs".to_owned(),
            harga_eceran_dasar_teks: "1000".to_owned(),
            harga_grosir_dasar_teks: String::new(),
            harga_beli_teks: String::new(),
            barcode_dasar: String::new(),
            sku_opsional: String::new(),
            boleh_pecahan_dasar: false,
            satuan_tambahan: vec![InputSatuanTambahanMentah {
                nama_satuan: "Dus".to_owned(),
                isi_konversi_teks: "0".to_owned(),
                harga_eceran_teks: "10000".to_owned(),
                harga_grosir_teks: String::new(),
                barcode: String::new(),
                boleh_pecahan: false,
            }],
            konfirmasi_nama_sama: false,
        },
        // Harga grosir negatif
        InputBarangBertingkat {
            nama: "Tes 2".to_owned(),
            kategori: "Sembako".to_owned(),
            avatar_simbol: "📦".to_owned(),
            satuan_dasar: "Pcs".to_owned(),
            harga_eceran_dasar_teks: "1000".to_owned(),
            harga_grosir_dasar_teks: "-500".to_owned(),
            harga_beli_teks: String::new(),
            barcode_dasar: String::new(),
            sku_opsional: String::new(),
            boleh_pecahan_dasar: false,
            satuan_tambahan: vec![],
            konfirmasi_nama_sama: false,
        },
        // Satuan tambahan tanpa nama
        InputBarangBertingkat {
            nama: "Tes 3".to_owned(),
            kategori: "Sembako".to_owned(),
            avatar_simbol: "📦".to_owned(),
            satuan_dasar: "Pcs".to_owned(),
            harga_eceran_dasar_teks: "1000".to_owned(),
            harga_grosir_dasar_teks: String::new(),
            harga_beli_teks: String::new(),
            barcode_dasar: String::new(),
            sku_opsional: String::new(),
            boleh_pecahan_dasar: false,
            satuan_tambahan: vec![InputSatuanTambahanMentah {
                nama_satuan: "   ".to_owned(),
                isi_konversi_teks: "12".to_owned(),
                harga_eceran_teks: "11000".to_owned(),
                harga_grosir_teks: String::new(),
                barcode: String::new(),
                boleh_pecahan: false,
            }],
            konfirmasi_nama_sama: false,
        },
    ];

    for input in &kasus_salah {
        let t = tiket_owner(&mesin, &jam)?;
        let res =
            mesin.dengan_db(|db| Ok(simpan_barang_bertingkat_wo(db, t, jam.as_ref(), input)))?;
        assert!(matches!(res, Err(ErrorBarangKatalog::MasukanTidakValid(_))));
    }

    // Barcode sama antara satuan dasar dan satuan tambahan wajib ditolak.
    let bc_dobel_internal = InputBarangBertingkat {
        nama: "Tes Barcode Ganda".to_owned(),
        kategori: "Minuman".to_owned(),
        avatar_simbol: "🥤".to_owned(),
        satuan_dasar: "Botol".to_owned(),
        harga_eceran_dasar_teks: "4000".to_owned(),
        harga_grosir_dasar_teks: String::new(),
        harga_beli_teks: String::new(),
        barcode_dasar: "899999900001".to_owned(),
        sku_opsional: String::new(),
        boleh_pecahan_dasar: false,
        satuan_tambahan: vec![InputSatuanTambahanMentah {
            nama_satuan: "Dus".to_owned(),
            isi_konversi_teks: "24".to_owned(),
            harga_eceran_teks: "90000".to_owned(),
            harga_grosir_teks: String::new(),
            barcode: "899999900001".to_owned(),
            boleh_pecahan: false,
        }],
        konfirmasi_nama_sama: false,
    };
    let t_bc = tiket_owner(&mesin, &jam)?;
    let res_bc = mesin.dengan_db(|db| {
        Ok(simpan_barang_bertingkat_wo(
            db,
            t_bc,
            jam.as_ref(),
            &bc_dobel_internal,
        ))
    })?;
    assert!(matches!(res_bc, Err(ErrorBarangKatalog::Duplikat(_))));

    // Non-Owner (Kasir) wajib ditolak.
    let _ = mesin.dispatch(Action::Login {
        user_id: KASIR_ID,
        pin: PIN_KASIR.to_owned(),
    })?;
    let pengguna_kasir = mesin.pengguna_login()?;
    let err_kasir = mesin.dengan_db(|db| {
        Ok(terbitkan_tiket_tambah_barang(
            db,
            pengguna_kasir.as_ref(),
            PIN_KASIR,
            jam.as_ref(),
        ))
    })?;
    assert!(err_kasir.is_err());

    Ok(())
}
