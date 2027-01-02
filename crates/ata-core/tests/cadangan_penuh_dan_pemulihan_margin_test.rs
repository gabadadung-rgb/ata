//! Tes komprehensif perbaikan PR di atas #153:
//! 1. Cadangan penuh `ATABKP02` memuat **seluruh tabel toko** (tabel baru tanpa ikut cadangan = gagal!).
//! 2. Pulihkan ke DB kosong → bandingkan isi tiap tabel + identitas perangkat baru (`next_seq = 1`).
//! 3. Kunci margin punya salinan yang dibuka Kode Pemulihan:
//!    - Lupa PIN → margin tetap terbaca dengan PIN baru.
//!    - Pulih di HP baru (Keystore KEK baru) → margin tetap terbaca.
//! 4. Kasir ditolak membuat cadangan di `ata-core`.
//! 5. Tiket pemulihan ditolak bila DB tidak kosong atau Kode Pemulihan salah.
//! 6. Alur karyawan penuh: dibuat → login → pakai izin → dicabut → ditolak.

use std::collections::BTreeSet;
use std::error::Error;

use ata_core::cadangan_tabel::{TABEL_CADANGAN_RESMI, TABEL_DIKECUALIKAN_CADANGAN};
use ata_core::db::{KunciDb, buka_db_memori};
use ata_core::delegasi_izin::{
    InputAturIzin, InputTambahKaryawan, atur_izin_karyawan, punya_izin_karyawan,
    tambah_karyawan_oleh_owner, tambah_menunggu_diperiksa,
};
use ata_core::kode_pemulihan::{
    buat_cadangan_terenkripsi, pulihkan_cadangan_ke_db_kosong, reset_pin_dengan_kode_pemulihan,
    terbitkan_kode_pemulihan,
};
use ata_core::margin_owner::{
    StatusMarginOwner, baca_harga_beli_dan_margin_owner, pulihkan_kunci_margin_dengan_kode,
    salin_kunci_margin_untuk_pemulihan, siapkan_kunci_margin_owner, simpan_amplop_harga_beli_owner,
};
use ata_core::otorisasi::{
    terbitkan_tiket_cadangan_owner, terbitkan_tiket_pemulihan_db_kosong,
    terbitkan_tiket_pemulihan_terverifikasi, terbitkan_tiket_tambah_barang,
};
use ata_core::sesi::{PenggunaAktif, Peran, buat_hash_pin, verifikasi_pin};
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
type HasilTokoPenuh = Result<
    (
        ata_core::db::Database,
        PenggunaAktif,
        PenggunaAktif,
        [u8; 16],
        [u8; 16],
    ),
    Box<dyn Error>,
>;

fn siapkan_toko_penuh() -> HasilTokoPenuh {
    let db = buka_db_memori(&KunciDb::dari_bytes([0x71; 32]))?;
    let owner_id = [0x01u8; 16];
    let kasir_id = [0x02u8; 16];
    let tenant_id = [0x10u8; 16];
    let store_id = [0x15u8; 16];
    let device_id = [0x20u8; 16];
    let product_id = [0x30u8; 16];
    let unit_id = [0x31u8; 16];
    let genesis = [0u8; 32];

    db.conn().execute(
        "INSERT INTO device_state (one, tenant_id, device_id, store_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
         VALUES (1, ?1, ?2, ?3, 'TOKO1', 'HP1', 42, ?4, 1)",
        (&tenant_id[..], &device_id[..], &store_id[..], &genesis[..]),
    )?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Owner', 'owner', ?2, 1)",
        (&owner_id[..], buat_hash_pin("123456")?),
    )?;
    db.conn().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, 'Kasir Awal', 'cashier', ?2, 1)",
        (&kasir_id[..], buat_hash_pin("654321")?),
    )?;
    db.conn().execute(
        "INSERT INTO product (product_id, sku, name, category, avatar_symbol, active, min_stock_milli)
         VALUES (?1, 'SKU-P1', 'Minyak 1L', 'Sembako', '🛢', 1, 5000)",
        [&product_id[..]],
    )?;
    db.conn().execute(
        "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, sell_price_rp, is_base, active)
         VALUES (?1, ?2, 'Botol', 1000, 22000, 1, 1)",
        (&unit_id[..], &product_id[..]),
    )?;
    db.conn().execute(
        "INSERT INTO stock_local (product_id, qty_milli) VALUES (?1, 12000)",
        [&product_id[..]],
    )?;
    let owner = PenggunaAktif {
        user_id: owner_id,
        name: "Owner".to_owned(),
        role: Peran::Owner,
        hanya_tutup_shift: false,
    };
    let kasir = PenggunaAktif {
        user_id: kasir_id,
        name: "Kasir Awal".to_owned(),
        role: Peran::Cashier,
        hanya_tutup_shift: false,
    };
    Ok((db, owner, kasir, device_id, product_id))
}

#[test]
fn semua_tabel_sqlite_tercakup_dalam_daftar_cadangan_atau_pengecualian() -> Hasil {
    let db = buka_db_memori(&KunciDb::dari_bytes([0x72; 32]))?;
    let mut stmt = db
        .conn()
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let semua_tabel: BTreeSet<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    let tercakup: BTreeSet<String> = TABEL_CADANGAN_RESMI
        .iter()
        .chain(TABEL_DIKECUALIKAN_CADANGAN.iter())
        .map(|s| (*s).to_owned())
        .collect();
    let hilang: Vec<String> = semua_tabel.difference(&tercakup).cloned().collect();
    assert!(
        hilang.is_empty(),
        "Ada tabel baru yang belum masuk cadangan penuh: {hilang:?}"
    );
    Ok(())
}

#[test]
fn cadangan_penuh_terbitkan_tiket_pemulihan_db_kosong_dan_pulihkan_kunci_margin_dengan_kode()
-> Hasil {
    let (mut db, owner, kasir, device_lama, product_id) = siapkan_toko_penuh()?;
    let jam = JamTetap(1_767_225_600_000);
    let kek_hp_lama = [0xA1u8; 32];
    let kek_hp_baru = [0xB2u8; 32];

    // Kasir wajib ditolak membuat cadangan di ata-core.
    assert!(terbitkan_tiket_cadangan_owner(&mut db, Some(&kasir), "654321", &jam).is_err());

    // Terbitkan Kode Pemulihan dan siapkan kunci margin + amplop kedua harga_beli.
    let t_kode = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let kode = terbitkan_kode_pemulihan(&mut db, t_kode, jam.0)?;

    let t_m1 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    siapkan_kunci_margin_owner(&mut db, t_m1, &kek_hp_lama, "123456", jam.0)?;
    let t_m2 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    simpan_amplop_harga_beli_owner(&mut db, t_m2, product_id, [0x44u8; 16], 17_500, jam.0)?;

    // Tambah item review & antrean periksa agar ikut teruji di pemulihan.
    let t_rev = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    tambah_menunggu_diperiksa(
        &mut db,
        t_rev,
        owner.user_id,
        "ubah_harga",
        "Ubah harga Minyak",
        jam.0,
    )?;

    // Buat cadangan penuh ATABKP02 (hanya owner!).
    let t_bkp = terbitkan_tiket_cadangan_owner(&mut db, Some(&owner), "123456", &jam)?;
    let berkas = buat_cadangan_terenkripsi(&mut db, t_bkp, jam.0, None)?;

    // DB tidak kosong -> tiket pemulihan DB kosong wajib ditolak.
    assert!(terbitkan_tiket_pemulihan_db_kosong(&db).is_err());

    // Pulihkan ke DB kosong (simulasi HP baru dengan Keystore KEK baru).
    let mut db_baru = buka_db_memori(&KunciDb::dari_bytes([0x73; 32]))?;
    let t_pulih = terbitkan_tiket_pemulihan_db_kosong(&db_baru)?;
    pulihkan_cadangan_ke_db_kosong(&mut db_baru, t_pulih, &berkas, &kode, jam.0 + 100)?;

    // Bandingkan jumlah baris setiap tabel data penting.
    for tabel in [
        "app_user",
        "product",
        "product_unit",
        "stock_local",
        "harga_beli_amplop_owner",
        "owner_margin_key_state",
        "owner_review_queue",
    ] {
        let c1: i64 =
            db.conn()
                .query_row(&format!("SELECT COUNT(*) FROM \"{tabel}\""), [], |r| {
                    r.get(0)
                })?;
        let c2: i64 =
            db_baru
                .conn()
                .query_row(&format!("SELECT COUNT(*) FROM \"{tabel}\""), [], |r| {
                    r.get(0)
                })?;
        assert_eq!(
            c1, c2,
            "Jumlah baris tabel {tabel} tidak sama setelah pulih"
        );
    }

    // Identitas perangkat di HP baru wajib berubah & next_seq di-reset ke 1.
    let (dev_baru, seq_baru): (Vec<u8>, i64) = db_baru.conn().query_row(
        "SELECT device_id, next_seq FROM device_state WHERE one = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_ne!(dev_baru, device_lama.to_vec());
    assert_eq!(seq_baru, 1);

    // Di HP baru (Keystore KEK baru), buka kunci margin memakai Kode Pemulihan -> margin tetap terbaca!
    let t_mp = terbitkan_tiket_pemulihan_terverifikasi(&mut db_baru, &kode, jam.0 + 200)?;
    pulihkan_kunci_margin_dengan_kode(
        &mut db_baru,
        t_mp,
        &kode,
        &kek_hp_baru,
        "123456",
        jam.0 + 200,
    )?;
    let t_baca = terbitkan_tiket_tambah_barang(&mut db_baru, Some(&owner), "123456", &jam)?;
    let hasil =
        baca_harga_beli_dan_margin_owner(&db_baru, t_baca, &kek_hp_baru, "123456", product_id)?;
    assert_eq!(
        hasil,
        StatusMarginOwner::Tersedia {
            harga_beli_rp: 17_500,
            harga_jual_rp: 22_000,
            margin_rp: 4_500,
        }
    );
    Ok(())
}

#[test]
fn lupa_pin_salin_kunci_margin_untuk_pemulihan_dan_terbitkan_tiket_pemulihan_terverifikasi() -> Hasil
{
    let (mut db, owner, _kasir, _dev, product_id) = siapkan_toko_penuh()?;
    let jam = JamTetap(1_767_225_600_000);
    let kek = [0xC3u8; 32];

    // Buat kunci margin lebih dulu, baru Kode Pemulihan -> lalu salin_kunci_margin_untuk_pemulihan.
    let t_m1 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    siapkan_kunci_margin_owner(&mut db, t_m1, &kek, "123456", jam.0)?;
    let t_m2 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    simpan_amplop_harga_beli_owner(&mut db, t_m2, product_id, [0x45u8; 16], 15_000, jam.0)?;

    let t_k = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let kode = terbitkan_kode_pemulihan(&mut db, t_k, jam.0)?;
    let t_salin = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    salin_kunci_margin_untuk_pemulihan(&mut db, t_salin, &kek, "123456")?;

    // Kode salah wajib ditolak sejak penerbitan tiket pemulihan.
    assert!(
        terbitkan_tiket_pemulihan_terverifikasi(
            &mut db,
            "22222-22222-22222-22222-22222-2222",
            jam.0
        )
        .is_err()
    );

    // Lupa PIN: reset PIN ke 246810 lalu pulihkan kunci margin dengan PIN baru.
    let t_r1 = terbitkan_tiket_pemulihan_terverifikasi(&mut db, &kode, jam.0 + 10)?;
    reset_pin_dengan_kode_pemulihan(&mut db, t_r1, owner.user_id, &kode, "246810", jam.0 + 10)?;
    let t_r2 = terbitkan_tiket_pemulihan_terverifikasi(&mut db, &kode, jam.0 + 20)?;
    pulihkan_kunci_margin_dengan_kode(&mut db, t_r2, &kode, &kek, "246810", jam.0 + 20)?;

    let t_baca = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "246810", &jam)?;
    let hasil = baca_harga_beli_dan_margin_owner(&db, t_baca, &kek, "246810", product_id)?;
    assert_eq!(
        hasil,
        StatusMarginOwner::Tersedia {
            harga_beli_rp: 15_000,
            harga_jual_rp: 22_000,
            margin_rp: 7_000,
        }
    );
    Ok(())
}

#[test]
fn alur_karyawan_penuh_dibuat_login_pakai_izin_dicabut_ditolak() -> Hasil {
    let (mut db, owner, _kasir, _dev, _pid) = siapkan_toko_penuh()?;
    let jam = JamTetap(1_767_225_600_000);

    // 1. Dibuat owner (seluruh izin awalnya mati).
    let t1 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    let budi_id = tambah_karyawan_oleh_owner(
        &mut db,
        t1,
        &InputTambahKaryawan {
            nama: "Budi",
            peran: "cashier",
            pin_karyawan: "112233",
            sekarang_ms: jam.0,
        },
    )?;

    // 2. Login karyawan terverifikasi lewat hash Argon2id di DB.
    let pin_hash: String = db.conn().query_row(
        "SELECT pin_hash FROM app_user WHERE user_id = ?1",
        [&budi_id[..]],
        |r| r.get(0),
    )?;
    assert!(verifikasi_pin("112233", &pin_hash)?);
    assert!(!punya_izin_karyawan(&db, budi_id, "tambah_barang")?);

    // 3. Owner mengaktifkan izin tambah_barang -> karyawan bisa memakai izin.
    let t2 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    atur_izin_karyawan(
        &mut db,
        t2,
        &InputAturIzin {
            owner_user_id: owner.user_id,
            target_user_id: budi_id,
            izin_key: "tambah_barang",
            aktif: true,
            note: "Izinkan Budi tambah barang",
            sekarang_ms: jam.0 + 10,
        },
    )?;
    assert!(punya_izin_karyawan(&db, budi_id, "tambah_barang")?);

    // 4. Owner mencabut izin -> langsung ditolak.
    let t3 = terbitkan_tiket_tambah_barang(&mut db, Some(&owner), "123456", &jam)?;
    atur_izin_karyawan(
        &mut db,
        t3,
        &InputAturIzin {
            owner_user_id: owner.user_id,
            target_user_id: budi_id,
            izin_key: "tambah_barang",
            aktif: false,
            note: "Cabut izin Budi",
            sekarang_ms: jam.0 + 20,
        },
    )?;
    assert!(!punya_izin_karyawan(&db, budi_id, "tambah_barang")?);
    Ok(())
}
