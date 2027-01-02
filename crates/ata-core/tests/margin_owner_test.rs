//! Tes positif dan penolakan PR 5: margin owner & amplop kedua (`ADR-0055`).

use std::error::Error;

use ata_core::db::{Database, KunciDb, buka_db_memori};
use ata_core::margin_owner::{
    ErrorMarginOwner, PESAN_BELUM_BISA_DIBACA, StatusMarginOwner, baca_harga_beli_dan_margin_owner,
    bungkus_ulang_kunci_margin_ganti_pin, siapkan_kunci_margin_owner,
    simpan_amplop_harga_beli_owner,
};
use ata_core::otorisasi::terbitkan_tiket_tambah_barang;
use ata_core::sesi::{PenggunaAktif, Peran, buat_hash_pin};
use ata_core::ui::SumberJam;

struct JamTetap(i64);

impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.0)
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20270102)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.0)
    }
}

type HasilSiap = Result<(Database, PenggunaAktif, PenggunaAktif, [u8; 16]), Box<dyn Error>>;

fn siapkan_db_dan_produk() -> HasilSiap {
    let db = buka_db_memori(&KunciDb::dari_bytes([0x55; 32]))?;
    let owner_id = [0x01u8; 16];
    let kasir_id = [0x02u8; 16];
    let tenant_id = [0x10u8; 16];
    let device_id = [0x20u8; 16];
    let product_id = [0x30u8; 16];
    let unit_id = [0x31u8; 16];

    let store_id = [0x15u8; 16];
    let genesis = [0u8; 32];
    db.conn().execute(
        "INSERT INTO device_state (one, tenant_id, device_id, store_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
         VALUES (1, ?1, ?2, ?3, 'TOKO1', 'HP1', 1, ?4, 1)",
        (
            &tenant_id[..],
            &device_id[..],
            &store_id[..],
            &genesis[..],
        ),
    )?;

    let hash_owner = buat_hash_pin("123456")?;
    let hash_kasir = buat_hash_pin("654321")?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Owner', 'owner', ?2, 1)",
        (&owner_id[..], hash_owner),
    )?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Kasir', 'cashier', ?2, 1)",
        (&kasir_id[..], hash_kasir),
    )?;

    db.conn().execute(
        "INSERT INTO product (product_id, sku, name, active)
         VALUES (?1, 'SKU-M1', 'Beras 5kg', 1)",
        [&product_id[..]],
    )?;
    db.conn().execute(
        "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, sell_price_rp, is_base, active)
         VALUES (?1, ?2, 'Karung', 1000, 75000, 1, 1)",
        (&unit_id[..], &product_id[..]),
    )?;

    let owner = PenggunaAktif {
        user_id: owner_id,
        name: "Owner".to_owned(),
        role: Peran::Owner,
        hanya_tutup_shift: false,
    };
    let kasir = PenggunaAktif {
        user_id: kasir_id,
        name: "Kasir".to_owned(),
        role: Peran::Cashier,
        hanya_tutup_shift: false,
    };
    Ok((db, owner, kasir, product_id))
}

#[test]
fn siapkan_kunci_margin_owner_dan_simpan_amplop_harga_beli_owner_baca_margin_tepat()
-> Result<(), Box<dyn Error>> {
    let (mut db, owner, _kasir, product_id) = siapkan_db_dan_produk()?;
    let kek = [0xAAu8; 32];
    let jam = JamTetap(1_700_000_000_000);

    let tiket1 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let pk = siapkan_kunci_margin_owner(&mut db, tiket1, &kek, "123456", jam.0)?;
    assert_eq!(pk.len(), 32);

    // Pastikan tidak ada byte harga beli polos di kolom ciphertext.
    let harga_beli = 62_500i64;
    let cmd_id = [0x44u8; 16];
    let tiket2 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    simpan_amplop_harga_beli_owner(&mut db, tiket2, product_id, cmd_id, harga_beli, jam.0 + 10)?;

    let ct: Vec<u8> = db.conn().query_row(
        "SELECT ciphertext_and_tag FROM harga_beli_amplop_owner WHERE product_id = ?1",
        [&product_id[..]],
        |r| r.get(0),
    )?;
    assert!(
        !ct.windows(8).any(|w| w == harga_beli.to_le_bytes()),
        "harga beli polos tidak boleh ada di ciphertext"
    );

    let tiket3 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let hasil = baca_harga_beli_dan_margin_owner(&db, tiket3, &kek, "123456", product_id)?;
    assert_eq!(
        hasil,
        StatusMarginOwner::Tersedia {
            harga_beli_rp: 62_500,
            harga_jual_rp: 75_000,
            margin_rp: 12_500,
        }
    );
    Ok(())
}

#[test]
fn bungkus_ulang_kunci_margin_ganti_pin_atomik_dan_pin_lama_ditolak() -> Result<(), Box<dyn Error>>
{
    let (mut db, owner, _kasir, product_id) = siapkan_db_dan_produk()?;
    let kek = [0xBBu8; 32];
    let jam = JamTetap(1_700_000_000_000);

    let tiket1 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    siapkan_kunci_margin_owner(&mut db, tiket1, &kek, "123456", jam.0)?;
    let tiket2 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    simpan_amplop_harga_beli_owner(&mut db, tiket2, product_id, [0x45u8; 16], 50_000, jam.0)?;

    // PIN lama salah harus ditolak tanpa merusak bungkus lama.
    let tiket3 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let gagal =
        bungkus_ulang_kunci_margin_ganti_pin(&mut db, tiket3, &kek, "999999", "246810", jam.0 + 5);
    assert!(matches!(
        gagal,
        Err(ErrorMarginOwner::PinSalahAtauKunciRusak)
    ));

    // Bungkus ulang dengan PIN lama yang benar harus berhasil.
    let tiket4 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    bungkus_ulang_kunci_margin_ganti_pin(&mut db, tiket4, &kek, "123456", "246810", jam.0 + 10)?;

    // PIN lama sekarang gagal membuka amplop.
    let tiket5 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let err_lama = baca_harga_beli_dan_margin_owner(&db, tiket5, &kek, "123456", product_id);
    assert!(matches!(
        err_lama,
        Err(ErrorMarginOwner::PinSalahAtauKunciRusak)
    ));

    // PIN baru berhasil membuka amplop.
    let tiket6 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let ok = baca_harga_beli_dan_margin_owner(&db, tiket6, &kek, "246810", product_id)?;
    assert_eq!(
        ok,
        StatusMarginOwner::Tersedia {
            harga_beli_rp: 50_000,
            harga_jual_rp: 75_000,
            margin_rp: 25_000,
        }
    );
    Ok(())
}

#[test]
fn penolakan_kek_salah_tamper_kasir_dan_produk_lama_belum_bisa_dibaca() -> Result<(), Box<dyn Error>>
{
    let (mut db, owner, kasir, product_id) = siapkan_db_dan_produk()?;
    let kek = [0xCCu8; 32];
    let kek_salah = [0xCDu8; 32];
    let jam = JamTetap(1_700_000_000_000);

    // Kasir ditolak sejak penerbitan tiket owner.
    let err_kasir = terbitkan_tiket_tambah_barang(&mut db, Some(&kasir), "654321", &jam);
    assert!(err_kasir.is_err());

    let tiket1 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    siapkan_kunci_margin_owner(&mut db, tiket1, &kek, "123456", jam.0)?;

    // Produk lama tanpa amplop kedua mengembalikan "belum bisa dibaca".
    let tiket2 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let lama = baca_harga_beli_dan_margin_owner(&db, tiket2, &kek, "123456", product_id)?;
    assert_eq!(
        lama,
        StatusMarginOwner::BelumBisaDibaca {
            keterangan: PESAN_BELUM_BISA_DIBACA.to_owned(),
        }
    );

    // Simpan amplop lalu uji KEK salah.
    let tiket3 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    simpan_amplop_harga_beli_owner(&mut db, tiket3, product_id, [0x46u8; 16], 40_000, jam.0)?;
    let tiket4 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    assert!(matches!(
        baca_harga_beli_dan_margin_owner(&db, tiket4, &kek_salah, "123456", product_id),
        Err(ErrorMarginOwner::PinSalahAtauKunciRusak)
    ));

    // Rusak 1 byte ciphertext dan pastikan ditolak.
    db.conn().execute(
        "UPDATE harga_beli_amplop_owner
         SET ciphertext_and_tag = zeroblob(length(ciphertext_and_tag))
         WHERE product_id = ?1",
        [&product_id[..]],
    )?;
    let tiket5 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    assert!(matches!(
        baca_harga_beli_dan_margin_owner(&db, tiket5, &kek, "123456", product_id),
        Err(ErrorMarginOwner::AmplopRusak)
    ));
    Ok(())
}
