//! Tes alur sah dan penolakan untuk `barang_katalog` (`PR 1a`).
//!
//! Memastikan seluruh validasi, pembuatan SKU otomatis, deteksi dobel,
//! pemeriksaan peran Owner + PIN, penolakan `harga_beli` tanpa kunci server,
//! dan pesan sukses berjalan penuh di `ata-core`.

use std::error::Error;
use std::sync::{Arc, Mutex};

use ata_core::barang_katalog::{
    ErrorBarangKatalog, InputBarangSederhana, cocok_kueri_barang, daftar_satuan_bawaan,
    simpan_barang_sederhana_wo,
};
use ata_core::db::{Database, KunciDb};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::otorisasi::{ErrorOtorisasi, terbitkan_tiket_tambah_barang};
use ata_core::sesi::{Peran, buat_hash_pin};
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam, UiError};

type HasilUji = Result<(), Box<dyn Error>>;

struct JamTetap {
    wall_ms: i64,
    boot_ms: i64,
    tanggal_bisnis: u32,
}

impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ErrorJam> {
        Ok(self.wall_ms)
    }
    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        Ok(self.boot_ms)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ErrorJam> {
        Ok(self.tanggal_bisnis)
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

fn buat_mesin_dan_jam() -> Result<(MesinKasir, Arc<JamTetap>), Box<dyn Error>> {
    let jam = Arc::new(JamTetap {
        wall_ms: 1_767_225_600_000,
        boot_ms: 10_000,
        tanggal_bisnis: 20270101,
    });
    let id_gen = Arc::new(IdUrut(Mutex::new(0x50)));
    let kunci = KunciDb::dari_bytes([0x77; 32]);
    let mesin = MesinKasir::buka_memori(&kunci, jam.clone(), id_gen, 1)?;

    let hash_owner = buat_hash_pin(PIN_OWNER)?;
    let hash_kasir = buat_hash_pin(PIN_KASIR)?;

    let hasil_db: Result<(), String> = mesin.dengan_db(|db: &mut Database| -> Result<Result<(), String>, UiError> {
        let conn = db.conn();
        let genesis = [0u8; 32];
        if let Err(e) = conn.execute(
            "INSERT INTO device_state (one, tenant_id, device_id, store_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
             VALUES (1, ?1, ?2, ?3, 'TOKO1', 'HP1', 1, ?4, 1)",
            rusqlite::params![TENANT_ID.as_slice(), DEVICE_ID.as_slice(), STORE_ID.as_slice(), genesis.as_slice()],
        ) {
            return Ok(Err(format!("isi device_state: {e}")));
        }
        if let Err(e) = conn.execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, 'Budi Pemilik', 'owner', ?2, 1)",
            rusqlite::params![OWNER_ID.as_slice(), hash_owner],
        ) {
            return Ok(Err(format!("isi owner: {e}")));
        }
        if let Err(e) = conn.execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, 'Siti Kasir', 'cashier', ?2, 1)",
            rusqlite::params![KASIR_ID.as_slice(), hash_kasir],
        ) {
            return Ok(Err(format!("isi kasir: {e}")));
        }
        Ok(Ok(()))
    })?;
    hasil_db.map_err(std::io::Error::other)?;

    Ok((mesin, jam))
}

#[test]
fn simpan_barang_sederhana_auto_sku_dan_tolak_duplikat() -> HasilUji {
    let (mesin, jam) = buat_mesin_dan_jam()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let pengguna = mesin.pengguna_login()?;
    assert_eq!(pengguna.as_ref().map(|p| p.role), Some(Peran::Owner));

    let input_awal = InputBarangSederhana {
        nama: "Beras Pandan 5kg".to_owned(),
        harga_jual_teks: "75000".to_owned(),
        harga_beli_teks: String::new(),
        satuan: "Karung".to_owned(),
        barcode: "8991234567890".to_owned(),
        sku_opsional: String::new(),
    };

    let hasil_1 = mesin.dengan_db(|db| {
        let tiket =
            match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref()) {
                Ok(t) => t,
                Err(e) => {
                    return Ok(Err(ErrorBarangKatalog::HargaBeliWo(
                        ata_core::harga_beli_wo::ErrorHargaBeliWo::Otorisasi(e),
                    )));
                }
            };
        Ok(simpan_barang_sederhana_wo(
            db,
            tiket,
            jam.as_ref(),
            &input_awal,
        ))
    })??;

    assert!(hasil_1.sku.starts_with("BRG-"));
    assert!(hasil_1.pesan_sukses.contains("Beras Pandan 5kg"));
    assert!(hasil_1.pesan_sukses.contains(&hasil_1.sku));

    // Duplikat nama (case-insensitive) wajib ditolak.
    let dup_nama = InputBarangSederhana {
        nama: "beras pandan 5kg".to_owned(),
        harga_jual_teks: "76000".to_owned(),
        harga_beli_teks: String::new(),
        satuan: "Karung".to_owned(),
        barcode: "8990000000001".to_owned(),
        sku_opsional: "SKU-LAIN".to_owned(),
    };
    let err_nama = mesin.dengan_db(|db| {
        let tiket =
            match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref()) {
                Ok(t) => t,
                Err(e) => {
                    return Ok(Err(ErrorBarangKatalog::HargaBeliWo(
                        ata_core::harga_beli_wo::ErrorHargaBeliWo::Otorisasi(e),
                    )));
                }
            };
        Ok(simpan_barang_sederhana_wo(
            db,
            tiket,
            jam.as_ref(),
            &dup_nama,
        ))
    })?;
    assert!(matches!(err_nama, Err(ErrorBarangKatalog::Duplikat(m)) if m.contains("nama")));

    // Duplikat barcode wajib ditolak.
    let dup_bc = InputBarangSederhana {
        nama: "Gula Pasir 1kg".to_owned(),
        harga_jual_teks: "18000".to_owned(),
        harga_beli_teks: String::new(),
        satuan: "Kg".to_owned(),
        barcode: "8991234567890".to_owned(),
        sku_opsional: "SKU-GULA".to_owned(),
    };
    let err_bc = mesin.dengan_db(|db| {
        let tiket =
            match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref()) {
                Ok(t) => t,
                Err(e) => {
                    return Ok(Err(ErrorBarangKatalog::HargaBeliWo(
                        ata_core::harga_beli_wo::ErrorHargaBeliWo::Otorisasi(e),
                    )));
                }
            };
        Ok(simpan_barang_sederhana_wo(db, tiket, jam.as_ref(), &dup_bc))
    })?;
    assert!(matches!(err_bc, Err(ErrorBarangKatalog::Duplikat(m)) if m.contains("Barcode")));

    // Duplikat SKU wajib ditolak.
    let dup_sku = InputBarangSederhana {
        nama: "Minyak Goreng 1L".to_owned(),
        harga_jual_teks: "19000".to_owned(),
        harga_beli_teks: String::new(),
        satuan: "Liter".to_owned(),
        barcode: String::new(),
        sku_opsional: hasil_1.sku.clone(),
    };
    let err_sku = mesin.dengan_db(|db| {
        let tiket =
            match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref()) {
                Ok(t) => t,
                Err(e) => {
                    return Ok(Err(ErrorBarangKatalog::HargaBeliWo(
                        ata_core::harga_beli_wo::ErrorHargaBeliWo::Otorisasi(e),
                    )));
                }
            };
        Ok(simpan_barang_sederhana_wo(
            db,
            tiket,
            jam.as_ref(),
            &dup_sku,
        ))
    })?;
    assert!(matches!(err_sku, Err(ErrorBarangKatalog::Duplikat(m)) if m.contains("SKU")));

    Ok(())
}

#[test]
fn masukan_rusak_dan_harga_beli_tanpa_kunci_server_ditolak() -> HasilUji {
    let (mesin, jam) = buat_mesin_dan_jam()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let pengguna = mesin.pengguna_login()?;

    let kasus_salah = [
        InputBarangSederhana {
            nama: "   ".to_owned(),
            harga_jual_teks: "5000".to_owned(),
            harga_beli_teks: String::new(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
        },
        InputBarangSederhana {
            nama: "Sabun".to_owned(),
            harga_jual_teks: "0".to_owned(),
            harga_beli_teks: String::new(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
        },
        InputBarangSederhana {
            nama: "Sabun".to_owned(),
            harga_jual_teks: "abc".to_owned(),
            harga_beli_teks: String::new(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
        },
        InputBarangSederhana {
            nama: "Sabun".to_owned(),
            harga_jual_teks: "5000".to_owned(),
            harga_beli_teks: "0".to_owned(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
        },
        InputBarangSederhana {
            nama: "Sabun".to_owned(),
            harga_jual_teks: "5000".to_owned(),
            harga_beli_teks: "-1000".to_owned(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
        },
    ];

    for input in &kasus_salah {
        let hasil = mesin.dengan_db(|db| {
            let tiket =
                match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref())
                {
                    Ok(t) => t,
                    Err(e) => {
                        return Ok(Err(ErrorBarangKatalog::HargaBeliWo(
                            ata_core::harga_beli_wo::ErrorHargaBeliWo::Otorisasi(e),
                        )));
                    }
                };
            Ok(simpan_barang_sederhana_wo(db, tiket, jam.as_ref(), input))
        })?;
        assert!(matches!(
            hasil,
            Err(ErrorBarangKatalog::MasukanTidakValid(_))
        ));
    }

    // Isi harga beli tanpa kunci publik server -> wajib ditolak dan DB tetap kosong.
    let tanpa_kunci = InputBarangSederhana {
        nama: "Garam".to_owned(),
        harga_jual_teks: "3000".to_owned(),
        harga_beli_teks: "2000".to_owned(),
        satuan: "Bungkus".to_owned(),
        barcode: String::new(),
        sku_opsional: String::new(),
    };
    let hasil_kunci = mesin.dengan_db(|db| {
        let tiket =
            match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref()) {
                Ok(t) => t,
                Err(e) => {
                    return Ok(Err(ErrorBarangKatalog::HargaBeliWo(
                        ata_core::harga_beli_wo::ErrorHargaBeliWo::Otorisasi(e),
                    )));
                }
            };
        Ok(simpan_barang_sederhana_wo(
            db,
            tiket,
            jam.as_ref(),
            &tanpa_kunci,
        ))
    })?;
    assert!(matches!(
        hasil_kunci,
        Err(ErrorBarangKatalog::HargaBeliWo(
            ata_core::harga_beli_wo::ErrorHargaBeliWo::KunciServerBelumAda
        ))
    ));

    let jumlah_produk: Result<i64, rusqlite::Error> = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0)))
    })?;
    assert_eq!(jumlah_produk?, 0);

    Ok(())
}

#[test]
fn kasir_ditolak_saat_terbitkan_tiket_tambah_barang() -> HasilUji {
    let (mesin, jam) = buat_mesin_dan_jam()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: KASIR_ID,
        pin: PIN_KASIR.to_owned(),
    })?;
    let pengguna = mesin.pengguna_login()?;

    let hasil = mesin.dengan_db(|db| {
        Ok(terbitkan_tiket_tambah_barang(
            db,
            pengguna.as_ref(),
            PIN_KASIR,
            jam.as_ref(),
        ))
    })?;
    assert!(matches!(hasil, Err(ErrorOtorisasi::PeranDitolak { .. })));

    assert!(daftar_satuan_bawaan().contains(&"Pcs".to_owned()));
    assert!(cocok_kueri_barang(
        "Kopi Sachet",
        "BRG-1",
        &["89977"],
        "kopi"
    ));
    Ok(())
}
