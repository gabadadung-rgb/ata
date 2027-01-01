//! Tes `ata-core` untuk `pratinjau_satuan` (`PR-2.1` revisi):
//! - Pratinjau sama persis dengan yang tersimpan di SQLite (`UTUH`, `BERAT`, `NOMINAL`).
//! - Isian kosong, spasi, `0`, negatif, dan nominal terlalu kecil ditolak dengan pesan jelas.
//! - Barang non-pecahan (`allow_fraction = false`) menolak `BERAT` dan `NOMINAL`.
//! - Tombol `+` / `−` (`ubah_qty_baris_stepper_db`) menambah, mengurangi, dan menghapus baris.

use ata_core::buat_barang::{InputSimpanBarangBaru, simpan_barang_baru};
use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::otorisasi::terbitkan_tiket_tambah_barang;
use ata_core::penjualan::{
    InputBuatKeranjang, InputTambahBarangSatuan, buat_keranjang, tambah_barang_satuan,
};
use ata_core::perintah::{ProductCreateBody, ProductUnitDraft, hash_awal};
use ata_core::pratinjau_satuan::{
    ModeJualSatuan, format_qty_milli, pratinjau_jual_satuan_db, ubah_qty_baris_stepper_db,
};
use ata_core::sesi::{InputBukaKasir, PenggunaAktif, Peran, buat_hash_pin, buka_kasir};
use ata_core::tanggal::tanggal_bisnis_wib_dari_ms;
use ata_core::ui::SumberJam;

struct JamUji(i64);

impl SumberJam for JamUji {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.0)
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(tanggal_bisnis_wib_dari_ms(self.0))
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

fn id(b: u8) -> [u8; 16] {
    [b; 16]
}

fn siapkan_db_dengan_barang() -> Result<(tempfile::TempDir, Database), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("uji_pratinjau.db");
    let kunci = KunciDb::dari_bytes([0x55; 32]);
    let mut db = buka_db(&path, &kunci)?;
    let prev = hash_awal(&id(1), &id(3));
    db.conn_mut().execute(
        "INSERT INTO device_state
         (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash)
         VALUES (1, ?1, ?2, ?3, 'KSR1', 'TOKO', 1, ?4)",
        (&id(1)[..], &id(2)[..], &id(3)[..], &prev[..]),
    )?;
    let pin_hash = buat_hash_pin("123456")?;
    db.conn_mut().execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash)
         VALUES (?1, 'Pemilik Uji', 'owner', ?2)",
        (&id(10)[..], &pin_hash),
    )?;
    buka_kasir(
        &mut db,
        &InputBukaKasir {
            session_id: id(20),
            command_id: id(21),
            actor_user_id: id(10),
            opening_cash: 100_000,
            occurred_at_ms: 1_700_000_000_000,
            business_date: 20261230,
            catalog_version: 1,
        },
    )?;

    let jam = JamUji(1_700_000_000_000);
    let pemilik = PenggunaAktif {
        user_id: id(10),
        name: "Pemilik Uji".to_owned(),
        role: Peran::Owner,
        hanya_tutup_shift: false,
    };
    let tiket = terbitkan_tiket_tambah_barang(&mut db, Some(&pemilik), "123456", &jam)?;
    simpan_barang_baru(
        &mut db,
        tiket,
        &jam,
        &InputSimpanBarangBaru {
            command_id: id(40),
            catalog_version: 1,
            body: ProductCreateBody {
                product_id: id(50).to_vec(),
                sku: "GULA-01".to_owned(),
                name: "Gula Pasir".to_owned(),
                active: true,
                barcodes: vec![],
                ownership_kind: "milik_sendiri".to_owned(),
                primary_location: "Rak A1".to_owned(),
                backup_location: String::new(),
                track_expiry: false,
                expiry_alert_days: Some(30),
                max_shrink_bps: None,
                min_stock_milli: 0,
                units: vec![
                    ProductUnitDraft {
                        unit_id: id(51).to_vec(),
                        unit_name: "Kg".to_owned(),
                        conversion_milli: 1_000,
                        barcode: None,
                        sell_price_rp: Some(18_000),
                        is_base: true,
                        active: true,
                        allow_fraction: true,
                    },
                    ProductUnitDraft {
                        unit_id: id(52).to_vec(),
                        unit_name: "Karung 25kg".to_owned(),
                        conversion_milli: 25_000,
                        barcode: None,
                        sell_price_rp: Some(440_000),
                        is_base: false,
                        active: true,
                        allow_fraction: false,
                    },
                ],
            },
        },
    )?;

    Ok((dir, db))
}

#[test]
fn pratinjau_sama_persis_dengan_yang_tersimpan_dan_stepper_db()
-> Result<(), Box<dyn std::error::Error>> {
    let (_dir, mut db) = siapkan_db_dengan_barang()?;
    let cart = buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id: id(60),
            sale_id: id(61),
        },
    )?;

    // 1) NOMINAL: Rp 5.000 pada Rp 18.000/kg -> 278 gram, total terkunci Rp 5.000.
    let p_nom = pratinjau_jual_satuan_db(
        &db,
        &id(50),
        &id(51),
        ModeJualSatuan::Nominal,
        "5000",
        1_700_000_001_000,
    )?;
    assert!(p_nom.pesan_gagal.is_none());
    assert_eq!(p_nom.teks_jumlah, "278 gram");
    assert_eq!(p_nom.total_rp, 5_000);

    let s_nom = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: cart.revision,
            product_id: id(50),
            unit_id: id(51),
            qty_milli: p_nom.qty_milli,
            nominal_terkunci_rp: p_nom.nominal_terkunci_rp,
            sekarang_ms: 1_700_000_001_000,
        },
    )?;
    assert_eq!(s_nom.line_total, p_nom.total_rp);
    assert_eq!(s_nom.qty_milli, 278);

    // 2) BERAT: 1.500 gram pada Rp 18.000/kg -> Rp 27.000.
    let p_berat = pratinjau_jual_satuan_db(
        &db,
        &id(50),
        &id(51),
        ModeJualSatuan::Berat,
        "1500",
        1_700_000_002_000,
    )?;
    assert!(p_berat.pesan_gagal.is_none());
    assert_eq!(p_berat.total_rp, 27_000);
    let s_berat = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: s_nom.keranjang.revision,
            product_id: id(50),
            unit_id: id(51),
            qty_milli: p_berat.qty_milli,
            nominal_terkunci_rp: p_berat.nominal_terkunci_rp,
            sekarang_ms: 1_700_000_002_000,
        },
    )?;
    assert_eq!(s_berat.line_total, p_berat.total_rp);
    assert_eq!(s_berat.qty_milli, 1_500);

    // 3) UTUH: 2 Karung 25kg @ Rp 440.000 -> Rp 880.000 (= 50 satuan dasar).
    let p_utuh = pratinjau_jual_satuan_db(
        &db,
        &id(50),
        &id(52),
        ModeJualSatuan::Utuh,
        "2",
        1_700_000_003_000,
    )?;
    assert!(p_utuh.pesan_gagal.is_none());
    assert_eq!(p_utuh.teks_jumlah, "2 Karung 25kg (= 50 satuan dasar)");
    assert_eq!(p_utuh.total_rp, 880_000);
    let s_utuh = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: s_berat.keranjang.revision,
            product_id: id(50),
            unit_id: id(52),
            qty_milli: p_utuh.qty_milli,
            nominal_terkunci_rp: p_utuh.nominal_terkunci_rp,
            sekarang_ms: 1_700_000_003_000,
        },
    )?;
    assert_eq!(s_utuh.line_total, p_utuh.total_rp);
    assert_eq!(s_utuh.qty_milli, 2_000);

    // 4) Stepper +/-: tambah 1 karung -> 3, kurang -> 2, kurang baris nominal (278 milli <= 1000) -> hapus.
    let st_plus = ubah_qty_baris_stepper_db(&mut db, &id(60), 3, s_utuh.keranjang.revision, true)?;
    assert_eq!(st_plus.lines[2].qty_milli, 3_000);
    let st_minus = ubah_qty_baris_stepper_db(&mut db, &id(60), 3, st_plus.revision, false)?;
    assert_eq!(st_minus.lines[2].qty_milli, 2_000);
    let st_hapus = ubah_qty_baris_stepper_db(&mut db, &id(60), 1, st_minus.revision, false)?;
    assert_eq!(st_hapus.lines.len(), 2);

    assert_eq!(format_qty_milli(25_000), "25");
    Ok(())
}

#[test]
fn pratinjau_menolak_kosong_nol_negatif_nominal_kecil_dan_non_pecahan()
-> Result<(), Box<dyn std::error::Error>> {
    let (_dir, db) = siapkan_db_dengan_barang()?;

    for buruk in ["", "   ", "0", "-500", "abc"] {
        let p = pratinjau_jual_satuan_db(
            &db,
            &id(50),
            &id(51),
            ModeJualSatuan::Nominal,
            buruk,
            1_700_000_001_000,
        )?;
        assert!(p.pesan_gagal.is_some(), "harus menolak masukan '{buruk}'");
        assert!(p.qty_milli.is_none());
        assert!(p.nominal_terkunci_rp.is_none());
    }

    let kecil = pratinjau_jual_satuan_db(
        &db,
        &id(50),
        &id(51),
        ModeJualSatuan::Nominal,
        "1",
        1_700_000_001_000,
    )?;
    assert_eq!(
        kecil.pesan_gagal.as_deref(),
        Some("Nominal terlalu kecil (kurang dari 1 gram).")
    );

    let non_pecahan_berat = pratinjau_jual_satuan_db(
        &db,
        &id(50),
        &id(52),
        ModeJualSatuan::Berat,
        "500",
        1_700_000_001_000,
    )?;
    assert!(non_pecahan_berat.pesan_gagal.is_some());
    let non_pecahan_nom = pratinjau_jual_satuan_db(
        &db,
        &id(50),
        &id(52),
        ModeJualSatuan::Nominal,
        "5000",
        1_700_000_001_000,
    )?;
    assert!(non_pecahan_nom.pesan_gagal.is_some());
    Ok(())
}
