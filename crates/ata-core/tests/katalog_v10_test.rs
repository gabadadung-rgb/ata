//! Tes `katalog_v10`: Expired Awal, Paket Sembako tanpa harga, pratinjau & impor CSV atomik,
//! serta filter `Aktif`, `Tipis`, `Exp`, dan `Arsip`.

use std::error::Error;

use ata_core::db::{KunciDb, buka_db_memori};
use ata_core::katalog_v10::{
    FilterBarangV10, daftar_id_barang_terfilter, daftar_paket_sembako_tanpa_harga,
    impor_csv_v10_atomik, pratinjau_csv_katalog_v10, ringkasan_filter_barang,
    tambah_bulan_expired_awal, template_csv_katalog_v10, validasi_expired_awal,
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

type Hasil = Result<(), Box<dyn Error>>;

fn siapkan_db_dan_owner() -> Result<(ata_core::db::Database, PenggunaAktif), Box<dyn Error>> {
    let db = buka_db_memori(&KunciDb::dari_bytes([0x88; 32]))?;
    let owner_id = [0x01u8; 16];
    let tenant_id = [0x10u8; 16];
    let store_id = [0x15u8; 16];
    let device_id = [0x20u8; 16];
    let genesis = [0u8; 32];
    db.conn().execute(
        "INSERT INTO device_state (one, tenant_id, device_id, store_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
         VALUES (1, ?1, ?2, ?3, 'TOKO1', 'HP1', 1, ?4, 1)",
        (&tenant_id[..], &device_id[..], &store_id[..], &genesis[..]),
    )?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Owner', 'owner', ?2, 1)",
        (&owner_id[..], buat_hash_pin("123456")?),
    )?;
    Ok((
        db,
        PenggunaAktif {
            user_id: owner_id,
            name: "Owner".to_owned(),
            role: Peran::Owner,
            hanya_tutup_shift: false,
        },
    ))
}

#[test]
fn expired_awal_dan_paket_sembako_tanpa_harga() -> Hasil {
    // 2027-01-02 UTC
    let jan_2027 = 1_798_848_000_000i64;
    assert_eq!(tambah_bulan_expired_awal(jan_2027, 3), "04/2027");
    assert_eq!(tambah_bulan_expired_awal(jan_2027, 6), "07/2027");
    assert_eq!(tambah_bulan_expired_awal(jan_2027, 12), "01/2028");
    assert_eq!(validasi_expired_awal("")?, "");
    assert_eq!(validasi_expired_awal("12/2027")?, "12/2027");
    assert!(validasi_expired_awal("13/2027").is_err());

    let paket = daftar_paket_sembako_tanpa_harga();
    assert!(!paket.is_empty());
    assert!(
        paket
            .iter()
            .all(|p| !p.nama.is_empty() && !p.satuan_dasar.is_empty())
    );
    assert!(template_csv_katalog_v10().contains("satuan_tambahan"));
    Ok(())
}

#[test]
fn pratinjau_dan_impor_csv_v10_atomik_beserta_filter() -> Hasil {
    let (mut db, owner) = siapkan_db_dan_owner()?;
    let jam = JamTetap(1_798_848_000_000);

    let csv_ada_rusak = concat!(
        "sku,nama,kategori,satuan_dasar,harga_eceran,harga_grosir,barcode,stok_awal,satuan_tambahan,isi_konversi,harga_satuan_tambahan,expired_awal,harga_beli\n",
        "SK1,Mi Instan,Makanan,Bungkus,3500,3300,8990001,20,Dus,40,130000,12/2027,2800\n",
        "SK2,Barang Salah,Umum,Pcs,0,,8990002,5,,,,13/2027,\n",
    );
    let preview = pratinjau_csv_katalog_v10(&db, csv_ada_rusak)?;
    assert_eq!(preview.len(), 2);
    assert!(preview[0].valid);
    assert!(preview[0].ada_harga_beli);
    assert!(!preview[1].valid);

    // Memilih kedua baris (salah satunya tidak valid) -> semua-atau-tidak-sama-sekali (ditolak!).
    let t1 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    assert!(impor_csv_v10_atomik(&mut db, t1, jam.0, csv_ada_rusak, &[2, 3]).is_err());

    // Memilih hanya baris valid -> berhasil beserta satuan tambahan, stok awal, dan expired_awal!
    let t2 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let hasil = impor_csv_v10_atomik(&mut db, t2, jam.0, csv_ada_rusak, &[2])?;
    assert_eq!(hasil.jumlah_diimpor, 1);

    let ringkas = ringkasan_filter_barang(&db)?;
    assert_eq!(ringkas.aktif, 1);
    assert_eq!(ringkas.exp, 1);
    assert_eq!(ringkas.arsip, 0);
    assert_eq!(
        daftar_id_barang_terfilter(&db, FilterBarangV10::Exp)?.len(),
        1
    );
    Ok(())
}
