//! Tes integrasi PR-2.3:
//! - Memicu seluruh 7 kode `UiErrorCode` baru lewat fungsi Rust asli.
//! - Memastikan SKU/barcode kembar tidak menjadi `DbError` dan memberi pesan jelas.
//! - Memastikan error SQLite asli tetap menjadi `DbError`, bukan `InvalidInput`.
//! - Memastikan `ProdukNonaktif` tetap `UiErrorCode::ProductInactive`.

use ata_core::buat_barang::{
    ErrorBuatBarang, HasilSimpanBarangBaru, InputSimpanBarangBaru, simpan_barang_baru,
};
use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::hitung_satuan::{SatuanBarang, hitung_beli_per_nominal};
use ata_core::otorisasi::terbitkan_tiket_tambah_barang;
use ata_core::penjualan::{
    InputBuatKeranjang, InputTambahBarangSatuan, InputUbahStatusKeranjang, buat_keranjang,
    lanjutkan_keranjang_segar, tahan_keranjang, tambah_barang_satuan,
};
use ata_core::perintah::{ProductCreateBody, ProductUnitDraft, hash_awal};
use ata_core::pratinjau_satuan::konversi_isi_utuh_ke_milli;
use ata_core::sesi::{InputBukaKasir, PenggunaAktif, Peran, buat_hash_pin, buka_kasir};
use ata_core::tanggal::tanggal_bisnis_wib_dari_ms;
use ata_core::uang::Rupiah;
use ata_core::ui::{
    SumberJam, UiErrorCode, peta_error_buat_barang, peta_error_penjualan, peta_error_satuan,
};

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

fn id(n: u8) -> [u8; 16] {
    [n; 16]
}

fn simpan_ber_tiket(
    db: &mut Database,
    input: &InputSimpanBarangBaru,
) -> Result<HasilSimpanBarangBaru, ErrorBuatBarang> {
    let jam = JamUji(1_700_000_001_000);
    let pemilik = PenggunaAktif {
        user_id: id(10),
        name: "Pemilik Uji".to_owned(),
        role: Peran::Owner,
        hanya_tutup_shift: false,
    };
    let tiket = terbitkan_tiket_tambah_barang(db, Some(&pemilik), "123456", &jam)
        .map_err(ErrorBuatBarang::Otorisasi)?;
    simpan_barang_baru(db, tiket, &jam, input)
}

fn siapkan_db(path: &std::path::Path) -> Result<Database, Box<dyn std::error::Error>> {
    let kunci = KunciDb::dari_bytes([0x44; 32]);
    let mut db = buka_db(path, &kunci)?;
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
    Ok(db)
}

fn contoh_barang(
    command_id: u8,
    product_id: u8,
    sku: &str,
    name: &str,
    barcode: &str,
    unit_base_id: u8,
    unit_karung_id: u8,
) -> InputSimpanBarangBaru {
    InputSimpanBarangBaru {
        command_id: id(command_id),
        catalog_version: 1,
        body: ProductCreateBody {
            product_id: id(product_id).to_vec(),
            sku: sku.to_owned(),
            name: name.to_owned(),
            active: true,
            barcodes: vec![barcode.to_owned()],
            ownership_kind: "milik_sendiri".to_owned(),
            primary_location: "Rak A1".to_owned(),
            backup_location: "Gudang B1".to_owned(),
            track_expiry: false,
            expiry_alert_days: None,
            max_shrink_bps: None,
            min_stock_milli: 0,
            units: vec![
                ProductUnitDraft {
                    unit_id: id(unit_base_id).to_vec(),
                    unit_name: "Kg".to_owned(),
                    conversion_milli: 1_000,
                    barcode: None,
                    sell_price_rp: Some(18_000),
                    is_base: true,
                    active: true,
                    allow_fraction: true,
                },
                ProductUnitDraft {
                    unit_id: id(unit_karung_id).to_vec(),
                    unit_name: "Karung".to_owned(),
                    conversion_milli: 25_000,
                    barcode: None,
                    sell_price_rp: Some(430_000),
                    is_base: false,
                    active: true,
                    allow_fraction: false,
                },
            ],
        },
    }
}

#[test]
fn tujuh_kode_error_baru_dan_produk_nonaktif_lewat_fungsi_asli()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut db = siapkan_db(&dir.path().join("pr2_3_core.db"))?;

    simpan_ber_tiket(
        &mut db,
        &contoh_barang(30, 40, "SKU-A", "Gula Pasir", "899111001", 41, 42),
    )?;
    simpan_ber_tiket(
        &mut db,
        &contoh_barang(31, 50, "SKU-B", "Beras Pandan", "899111002", 51, 52),
    )?;

    buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id: id(60),
            sale_id: id(61),
        },
    )?;

    // 1. ForbiddenCostField
    let err_modal = simpan_ber_tiket(
        &mut db,
        &contoh_barang(
            32,
            70,
            "SKU-MODAL",
            "Minyak harga_setor",
            "899111003",
            71,
            72,
        ),
    )
    .expect_err("wajib ditolak");
    assert_eq!(
        peta_error_buat_barang(err_modal).code,
        UiErrorCode::ForbiddenCostField
    );

    // 2. UnitProductMismatch
    let err_mismatch = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: 1,
            product_id: id(40),
            unit_id: id(51), // milik SKU-B
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect_err("unit beda produk wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_mismatch).code,
        UiErrorCode::UnitProductMismatch
    );

    // 3. UnitNominalNotAllowed
    let err_nominal = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: 1,
            product_id: id(40),
            unit_id: id(42), // Karung allow_fraction = false
            qty_milli: None,
            nominal_terkunci_rp: Some(50_000),
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect_err("jual nominal pada satuan utuh wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_nominal).code,
        UiErrorCode::UnitNominalNotAllowed
    );

    let satuan_utuh = SatuanBarang {
        unit_name: "Karung".to_owned(),
        conversion_milli: 25_000,
        sell_price_rp: Some(Rupiah::dari_i64(430_000)),
        is_base: false,
        allow_fraction: false,
    };
    let err_hitung_nominal = hitung_beli_per_nominal(
        Rupiah::dari_i64(50_000),
        Rupiah::dari_i64(430_000),
        &satuan_utuh,
    )
    .expect_err("hitung nominal non-pecahan wajib ditolak");
    assert_eq!(
        peta_error_satuan(err_hitung_nominal).code,
        UiErrorCode::UnitNominalNotAllowed
    );

    // 4. UnitFractionNotAllowed
    let err_pecahan = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: 1,
            product_id: id(40),
            unit_id: id(42), // Karung allow_fraction = false
            qty_milli: Some(1_500),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect_err("jual pecahan pada satuan utuh wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_pecahan).code,
        UiErrorCode::UnitFractionNotAllowed
    );

    // 5. NonPositiveAmount
    let err_qty_nol = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: 1,
            product_id: id(40),
            unit_id: id(41),
            qty_milli: Some(0),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect_err("qty 0 wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_qty_nol).code,
        UiErrorCode::NonPositiveAmount
    );

    let err_nom_nol = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: 1,
            product_id: id(40),
            unit_id: id(41),
            qty_milli: None,
            nominal_terkunci_rp: Some(0),
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect_err("nominal 0 wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_nom_nol).code,
        UiErrorCode::NonPositiveAmount
    );

    let err_isi_nol = konversi_isi_utuh_ke_milli(0).expect_err("isi 0 wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_isi_nol).code,
        UiErrorCode::NonPositiveAmount
    );

    // 6. UnitConversionChanged (lewat keranjang ditahan -> ubah isi satuan -> lanjutkan)
    let _ = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(60),
            expected_revision: 1,
            product_id: id(40),
            unit_id: id(42),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        },
    )?;
    tahan_keranjang(
        &mut db,
        &InputUbahStatusKeranjang {
            cart_id: id(60),
            expected_revision: 2,
        },
    )?;
    db.conn_mut().execute(
        "UPDATE product_unit SET conversion_milli = 20000 WHERE unit_id = ?1",
        [&id(42)[..]],
    )?;
    let err_konversi = lanjutkan_keranjang_segar(
        &mut db,
        &InputUbahStatusKeranjang {
            cart_id: id(60),
            expected_revision: 3,
        },
        1_700_000_003_000,
    )
    .expect_err("perubahan isi satuan wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_konversi).code,
        UiErrorCode::UnitConversionChanged
    );

    // 7. UnitInactive
    db.conn_mut().execute(
        "UPDATE product_unit SET active = 0 WHERE unit_id = ?1",
        [&id(52)[..]],
    )?;
    buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id: id(62),
            sale_id: id(63),
        },
    )?;
    let err_unit_nonaktif = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(62),
            expected_revision: 1,
            product_id: id(50),
            unit_id: id(52),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_003_500,
        },
    )
    .expect_err("satuan nonaktif wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_unit_nonaktif).code,
        UiErrorCode::UnitInactive
    );

    // ProdukNonaktif tetap ProductInactive.
    db.conn_mut().execute(
        "UPDATE product SET active = 0 WHERE product_id = ?1",
        [&id(50)[..]],
    )?;
    let err_produk_nonaktif = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(62),
            expected_revision: 1,
            product_id: id(50),
            unit_id: id(51),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_003_500,
        },
    )
    .expect_err("produk nonaktif wajib ditolak");
    assert_eq!(
        peta_error_penjualan(err_produk_nonaktif).code,
        UiErrorCode::ProductInactive
    );

    Ok(())
}

#[test]
fn sku_dan_barcode_kembar_bukan_db_error_dengan_pesan_jelas()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let mut db = siapkan_db(&dir.path().join("pr2_3_duplikat.db"))?;

    simpan_ber_tiket(
        &mut db,
        &contoh_barang(80, 90, "SKU-KEMBAR", "Garam Meja", "899222001", 91, 92),
    )?;

    let err_sku = peta_error_buat_barang(
        simpan_ber_tiket(
            &mut db,
            &contoh_barang(81, 93, "SKU-KEMBAR", "Garam Halus", "899222002", 94, 95),
        )
        .expect_err("SKU kembar wajib ditolak"),
    );
    assert_eq!(err_sku.code, UiErrorCode::InvalidInput);
    assert!(
        err_sku
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("SKU 'SKU-KEMBAR' sudah dipakai")
    );

    let err_barcode = peta_error_buat_barang(
        simpan_ber_tiket(
            &mut db,
            &contoh_barang(82, 96, "SKU-UNIK", "Garam Kasar", "899222001", 97, 98),
        )
        .expect_err("barcode kembar wajib ditolak"),
    );
    assert_eq!(err_barcode.code, UiErrorCode::InvalidInput);
    assert!(
        err_barcode
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("Barcode '899222001' sudah dipakai")
    );

    Ok(())
}

#[test]
fn error_database_asli_tetap_db_error_bukan_invalid_input() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let mut db = siapkan_db(&dir.path().join("pr2_3_dberr.db"))?;

    buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id: id(100),
            sale_id: id(101),
        },
    )?;

    db.conn_mut().execute("DROP TABLE barcode", [])?;
    let err_simpan = peta_error_buat_barang(
        simpan_ber_tiket(
            &mut db,
            &contoh_barang(102, 110, "SKU-DB", "Teh Celup", "899333001", 111, 112),
        )
        .expect_err("tabel barcode hilang wajib error DB"),
    );
    assert_eq!(err_simpan.code, UiErrorCode::DbError);

    db.conn_mut().execute("DROP TABLE product_unit", [])?;
    db.conn_mut().execute("DROP TABLE product", [])?;
    let err_jual = peta_error_penjualan(
        tambah_barang_satuan(
            &mut db,
            &InputTambahBarangSatuan {
                cart_id: id(100),
                expected_revision: 1,
                product_id: id(110),
                unit_id: id(111),
                qty_milli: Some(1_000),
                nominal_terkunci_rp: None,
                sekarang_ms: 1_700_000_004_000,
            },
        )
        .expect_err("tabel product_unit hilang wajib error DB"),
    );
    assert_eq!(err_jual.code, UiErrorCode::DbError);

    Ok(())
}
