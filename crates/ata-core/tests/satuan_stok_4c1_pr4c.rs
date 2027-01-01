//! Tes integrasi `4C.1 PR-4c`:
//! - `hitung_stok_dasar_milli` (i128, ADR-0043, tolak hasil 0).
//! - Validasi all-or-nothing & format v2 + hash untuk field 9-11 pada `SaleLine`.
//! - `simpan_barang_baru` atomik (product + barcode + unit + command PRODUCT_CREATE = 23)
//!   dan tetap tersimpan sesudah tutup-buka database.
//! - Jual `1 karung 25 kg` mengurangi stok tepat `25 kg` (`25_000` milli), menyimpan
//!   snapshot di `sale_line`, dan mengeluarkan perintah `format_version = 2`.

use ata_core::buat_barang::{
    ErrorBuatBarang, HasilSimpanBarangBaru, InputSimpanBarangBaru, simpan_barang_baru,
};
use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::hitung_satuan::hitung_stok_dasar_milli;
use ata_core::otorisasi::terbitkan_tiket_tambah_barang;
use ata_core::penjualan::{
    InputBayarTunai, InputBuatKeranjang, InputTambahBarangSatuan, bayar_tunai, buat_keranjang,
    tambah_barang_satuan,
};
use ata_core::perintah::{
    CommandHeader, CommandType, PaymentMethod, ProductCreateBody, ProductUnitDraft,
    SaleCompleteBody, SaleLine, SalePayment, VERSI_FORMAT_V1, VERSI_FORMAT_V2, buat_perintah,
    hash_awal, verifikasi_perintah,
};
use ata_core::sesi::{InputBukaKasir, PenggunaAktif, Peran, buat_hash_pin, buka_kasir};
use ata_core::tanggal::tanggal_bisnis_wib_dari_ms;
use ata_core::ui::SumberJam;
use prost::Message;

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

fn siapkan_db(path: &std::path::Path) -> Result<Database, String> {
    let kunci = KunciDb::dari_bytes([0x42; 32]);
    let mut db = buka_db(path, &kunci).map_err(|e| format!("buka db: {e}"))?;
    let prev = hash_awal(&id(1), &id(3));
    db.conn_mut()
        .execute(
            "INSERT INTO device_state
             (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash)
             VALUES (1, ?1, ?2, ?3, 'KSR1', 'TOKO', 1, ?4)",
            (&id(1)[..], &id(2)[..], &id(3)[..], &prev[..]),
        )
        .map_err(|e| format!("init device_state: {e}"))?;

    let pin_hash = buat_hash_pin("123456").map_err(|e| format!("buat_hash_pin: {e}"))?;
    db.conn_mut()
        .execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash)
             VALUES (?1, 'Pemilik Uji', 'owner', ?2)",
            (&id(10)[..], &pin_hash),
        )
        .map_err(|e| format!("insert app_user: {e}"))?;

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
    )
    .map_err(|e| format!("buka kasir: {e}"))?;

    Ok(db)
}

#[test]
fn hitung_stok_dasar_milli_i128_adr0043_dan_tolak_nol() {
    assert_eq!(hitung_stok_dasar_milli(1_000, Some(25_000)), Ok(25_000));
    assert_eq!(hitung_stok_dasar_milli(1_500, None), Ok(1_500));
    // Pembulatan half-away-from-zero: 1 * 500 / 1000 = 0.5 -> 1.
    assert_eq!(hitung_stok_dasar_milli(1, Some(500)), Ok(1));
    // Hasil 0 ditolak: 1 * 499 / 1000 = 0.499 -> 0 -> error.
    assert!(hitung_stok_dasar_milli(1, Some(499)).is_err());
    // Nilai negatif / nol ditolak.
    assert!(hitung_stok_dasar_milli(0, Some(1_000)).is_err());
    assert!(hitung_stok_dasar_milli(1_000, Some(0)).is_err());
}

#[test]
fn sale_line_satuan_all_or_nothing_v2_dan_hash() {
    let base_hdr = |ver: u32| CommandHeader {
        format_version: ver,
        tenant_id: id(1).to_vec(),
        store_id: id(2).to_vec(),
        device_id: id(3).to_vec(),
        device_seq: 1,
        command_id: id(4).to_vec(),
        command_type: CommandType::SaleComplete as i32,
        occurred_at_ms: 1_700_000_000_000,
        business_date: 20261230,
        catalog_version: 1,
        actor_user_id: id(5).to_vec(),
    };
    let make_body =
        |uid: Option<Vec<u8>>, uname: Option<String>, conv: Option<i64>| SaleCompleteBody {
            sale_id: id(6).to_vec(),
            session_id: id(7).to_vec(),
            receipt_no: "TOKO-KSR1-20261230-1".to_owned(),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: id(8).to_vec(),
                name: "Gula Pasir".to_owned(),
                qty_milli: 1_000,
                unit_price: 440_000,
                discount: 0,
                tax: 0,
                locked_subtotal_rp: None,
                unit_id: uid,
                unit_name: uname,
                conversion_milli: conv,
            }],
            payments: vec![SalePayment {
                payment_id: id(9).to_vec(),
                method: PaymentMethod::Cash as i32,
                amount: 440_000,
                provider: String::new(),
                provider_ref: String::new(),
            }],
            total: 440_000,
            paid: 440_000,
            change_due: 0,
            cart_discount: 0,
        };
    let prev = hash_awal(&id(1), &id(3));

    // Partial -> ditolak
    assert!(
        buat_perintah(
            &base_hdr(VERSI_FORMAT_V2),
            &make_body(Some(id(30).to_vec()), None, Some(25_000)),
            prev,
        )
        .is_err()
    );
    // Format v1 dengan field 9-11 -> ditolak
    assert!(
        buat_perintah(
            &base_hdr(VERSI_FORMAT_V1),
            &make_body(
                Some(id(30).to_vec()),
                Some("Karung 25kg".to_owned()),
                Some(25_000),
            ),
            prev,
        )
        .is_err()
    );
    // Format v2 lengkap -> diterima dan hash mencakup ketiganya
    let mut cmd = buat_perintah(
        &base_hdr(VERSI_FORMAT_V2),
        &make_body(
            Some(id(30).to_vec()),
            Some("Karung 25kg".to_owned()),
            Some(25_000),
        ),
        prev,
    )
    .expect("v2 valid");
    assert!(verifikasi_perintah(&cmd).is_ok());

    let mut tampered = SaleCompleteBody::decode(cmd.body.as_slice()).expect("decode");
    tampered.lines[0].conversion_milli = Some(50_000);
    cmd.body = tampered.encode_to_vec();
    assert!(verifikasi_perintah(&cmd).is_err());
}

#[test]
fn simpan_barang_tutup_buka_dan_jual_karung_25kg() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("uji_pr4c.db");
    let kunci = KunciDb::dari_bytes([0x42; 32]);

    {
        let mut db = siapkan_db(&db_path).expect("siapkan db");
        let hasil = simpan_ber_tiket(
            &mut db,
            &InputSimpanBarangBaru {
                command_id: id(40),
                catalog_version: 1,
                body: ProductCreateBody {
                    product_id: id(50).to_vec(),
                    sku: "GULA-01".to_owned(),
                    name: "Gula Pasir".to_owned(),
                    active: true,
                    barcodes: vec!["899100001".to_owned()],
                    ownership_kind: "milik_sendiri".to_owned(),
                    primary_location: "Rak A1".to_owned(),
                    backup_location: "Gudang B1".to_owned(),
                    track_expiry: true,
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
        )
        .expect("simpan barang baru");
        assert_eq!(hasil.product_id, id(50));

        // Gagal validasi (harga_setor) -> rollback atomik, tidak tersimpan.
        let gagal = simpan_ber_tiket(
            &mut db,
            &InputSimpanBarangBaru {
                command_id: id(41),
                catalog_version: 1,
                body: ProductCreateBody {
                    product_id: id(60).to_vec(),
                    sku: "BAD-01".to_owned(),
                    name: "harga_setor rahasia".to_owned(),
                    active: true,
                    barcodes: vec![],
                    ownership_kind: String::new(),
                    primary_location: String::new(),
                    backup_location: String::new(),
                    track_expiry: false,
                    expiry_alert_days: None,
                    max_shrink_bps: None,
                    min_stock_milli: 0,
                    units: vec![ProductUnitDraft {
                        unit_id: id(61).to_vec(),
                        unit_name: "Pcs".to_owned(),
                        conversion_milli: 1_000,
                        barcode: None,
                        sell_price_rp: Some(1_000),
                        is_base: true,
                        active: true,
                        allow_fraction: false,
                    }],
                },
            },
        );
        assert!(gagal.is_err());
        let jumlah_bad: i64 = db
            .conn()
            .query_row(
                "SELECT count(*) FROM product WHERE product_id = ?1",
                [&id(60)[..]],
                |r| r.get(0),
            )
            .expect("cek bad");
        assert_eq!(jumlah_bad, 0);

        // Isi stok awal 100 kg (100_000 milli).
        db.conn_mut()
            .execute(
                "INSERT INTO stock_local (product_id, qty_milli) VALUES (?1, 100000)",
                [&id(50)[..]],
            )
            .expect("stok awal");
    }

    // Tutup dan buka lagi DB: barang + satuan tetap ada, lalu jual 1 karung 25 kg.
    let mut db = buka_db(&db_path, &kunci).expect("buka ulang db");
    let jumlah_unit: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM product_unit WHERE product_id = ?1",
            [&id(50)[..]],
            |r| r.get(0),
        )
        .expect("cek unit");
    assert_eq!(jumlah_unit, 2);

    let cart = buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id: id(70),
            sale_id: id(71),
        },
    )
    .expect("buat keranjang");
    let cart = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(70),
            expected_revision: cart.revision,
            product_id: id(50),
            unit_id: id(52),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect("tambah karung")
    .keranjang;
    let bayar = bayar_tunai(
        &mut db,
        &InputBayarTunai {
            cart_id: id(70),
            expected_revision: cart.revision,
            command_id: id(72),
            payment_id: id(73),
            print_job_id: id(74),
            actor_user_id: id(10),
            paid: 450_000,
            occurred_at_ms: 1_700_000_003_000,
            catalog_version: 1,
        },
    )
    .expect("bayar tunai");
    assert_eq!(bayar.total, 440_000);
    assert_eq!(bayar.change_due, 10_000);

    // Stok berkurang tepat 25 kg: 100_000 - 25_000 = 75_000.
    let sisa_stok: i64 = db
        .conn()
        .query_row(
            "SELECT qty_milli FROM stock_local WHERE product_id = ?1",
            [&id(50)[..]],
            |r| r.get(0),
        )
        .expect("cek sisa stok");
    assert_eq!(sisa_stok, 75_000);

    // Perintah SALE_COMPLETE memakai format v2 dan snapshot tersimpan di sale_line.
    let header_bytes: Vec<u8> = db
        .conn()
        .query_row(
            "SELECT header FROM command WHERE command_id = ?1",
            [&id(72)[..]],
            |r| r.get(0),
        )
        .expect("baca header command");
    let hdr = CommandHeader::decode(header_bytes.as_slice()).expect("decode header");
    assert_eq!(hdr.format_version, VERSI_FORMAT_V2);

    let (unit_name, conv): (Option<String>, Option<i64>) = db
        .conn()
        .query_row(
            "SELECT unit_name, conversion_milli FROM sale_line WHERE sale_id = ?1 AND line_no = 1",
            [&id(71)[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("cek snapshot sale_line");
    assert_eq!(unit_name.as_deref(), Some("Karung 25kg"));
    assert_eq!(conv, Some(25_000));
}

#[test]
fn keranjang_satuan_berbeda_dan_dua_nominal_tidak_tergabung_termasuk_ditahan() {
    use ata_core::penjualan::{InputUbahStatusKeranjang, lanjutkan_keranjang, tahan_keranjang};

    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("uji_keranjang_pr4c.db");
    let mut db = siapkan_db(&db_path).expect("siapkan db");

    // Tambah produk gula beserta 2 satuan (Kg dan Karung 25kg).
    let _ = simpan_ber_tiket(
        &mut db,
        &InputSimpanBarangBaru {
            command_id: id(80),
            catalog_version: 1,
            body: ProductCreateBody {
                product_id: id(90).to_vec(),
                sku: "GULA-KER".to_owned(),
                name: "Gula Keranjang".to_owned(),
                active: true,
                barcodes: vec![],
                ownership_kind: "milik_sendiri".to_owned(),
                primary_location: String::new(),
                backup_location: String::new(),
                track_expiry: false,
                expiry_alert_days: Some(30),
                max_shrink_bps: None,
                min_stock_milli: 0,
                units: vec![
                    ProductUnitDraft {
                        unit_id: id(91).to_vec(),
                        unit_name: "Kg".to_owned(),
                        conversion_milli: 1_000,
                        barcode: None,
                        sell_price_rp: Some(18_000),
                        is_base: true,
                        active: true,
                        allow_fraction: true,
                    },
                    ProductUnitDraft {
                        unit_id: id(92).to_vec(),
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
    )
    .expect("simpan gula");

    let cart = buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id: id(93),
            sale_id: id(94),
        },
    )
    .expect("buat keranjang");

    // 1) Baris Kg biasa (non-nominal)
    let cart = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(93),
            expected_revision: cart.revision,
            product_id: id(90),
            unit_id: id(91),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect("tambah 1 kg")
    .keranjang;

    // 2) Baris Karung 25kg (barang sama, satuan beda)
    let cart = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(93),
            expected_revision: cart.revision,
            product_id: id(90),
            unit_id: id(92),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect("tambah 1 karung");

    // 3) Nominal pertama: Rp 5.000 -> 278 gram
    let cart = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(93),
            expected_revision: cart.keranjang.revision,
            product_id: id(90),
            unit_id: id(91),
            qty_milli: None,
            nominal_terkunci_rp: Some(5_000),
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect("tambah nominal 5000")
    .keranjang;

    // 4) Nominal kedua: Rp 5.000 -> 278 gram (tidak boleh tergabung dengan baris 3)
    let cart = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(93),
            expected_revision: cart.revision,
            product_id: id(90),
            unit_id: id(91),
            qty_milli: None,
            nominal_terkunci_rp: Some(5_000),
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect("tambah nominal 5000 kedua")
    .keranjang;

    assert_eq!(cart.lines.len(), 4);
    assert_eq!(
        cart.ringkasan.total.nilai(),
        18_000 + 440_000 + 5_000 + 5_000
    );

    // Tahan lalu lanjutkan keranjang: seluruh 4 baris tetap terpisah dan nilainya utuh.
    let ditahan = tahan_keranjang(
        &mut db,
        &InputUbahStatusKeranjang {
            cart_id: id(93),
            expected_revision: cart.revision,
        },
    )
    .expect("tahan keranjang");
    let lanjut = lanjutkan_keranjang(
        &mut db,
        &InputUbahStatusKeranjang {
            cart_id: id(93),
            expected_revision: ditahan.revision,
        },
    )
    .expect("lanjutkan keranjang");

    assert_eq!(lanjut.lines.len(), 4);
    assert_eq!(lanjut.lines[0].unit_name.as_deref(), Some("Kg"));
    assert_eq!(lanjut.lines[1].unit_name.as_deref(), Some("Karung 25kg"));
    assert_eq!(lanjut.lines[2].locked_subtotal_rp, Some(5_000));
    assert_eq!(lanjut.lines[3].locked_subtotal_rp, Some(5_000));
    assert_eq!(lanjut.ringkasan.total.nilai(), 468_000);
}

#[test]
fn tahan_lanjut_segar_karung_dan_nominal_serta_tolak_satuan_berubah() {
    use ata_core::penjualan::{
        ErrorPenjualan, InputUbahStatusKeranjang, lanjutkan_keranjang_segar, tahan_keranjang,
    };

    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("uji_segar_pr4c.db");
    let mut db = siapkan_db(&db_path).expect("siapkan db");

    let _ = simpan_ber_tiket(
        &mut db,
        &InputSimpanBarangBaru {
            command_id: id(101),
            catalog_version: 1,
            body: ProductCreateBody {
                product_id: id(110).to_vec(),
                sku: "GULA-SGR".to_owned(),
                name: "Gula Segar".to_owned(),
                active: true,
                barcodes: vec![],
                ownership_kind: "milik_sendiri".to_owned(),
                primary_location: String::new(),
                backup_location: String::new(),
                track_expiry: false,
                expiry_alert_days: Some(30),
                max_shrink_bps: None,
                min_stock_milli: 0,
                units: vec![
                    ProductUnitDraft {
                        unit_id: id(111).to_vec(),
                        unit_name: "Kg".to_owned(),
                        conversion_milli: 1_000,
                        barcode: None,
                        sell_price_rp: Some(18_000),
                        is_base: true,
                        active: true,
                        allow_fraction: true,
                    },
                    ProductUnitDraft {
                        unit_id: id(112).to_vec(),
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
    )
    .expect("simpan gula segar");

    let cart = buat_keranjang(
        &mut db,
        &InputBuatKeranjang {
            cart_id: id(113),
            sale_id: id(114),
        },
    )
    .expect("buat keranjang");
    let cart = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(113),
            expected_revision: cart.revision,
            product_id: id(110),
            unit_id: id(112),
            qty_milli: Some(1_000),
            nominal_terkunci_rp: None,
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect("tambah karung")
    .keranjang;
    let cart = tambah_barang_satuan(
        &mut db,
        &InputTambahBarangSatuan {
            cart_id: id(113),
            expected_revision: cart.revision,
            product_id: id(110),
            unit_id: id(111),
            qty_milli: None,
            nominal_terkunci_rp: Some(5_000),
            sekarang_ms: 1_700_000_002_000,
        },
    )
    .expect("tambah nominal 5000")
    .keranjang;

    let ditahan = tahan_keranjang(
        &mut db,
        &InputUbahStatusKeranjang {
            cart_id: id(113),
            expected_revision: cart.revision,
        },
    )
    .expect("tahan keranjang");

    // 1) Nonaktifkan satuan karung -> lanjutkan_keranjang_segar wajib menolak.
    db.conn_mut()
        .execute(
            "UPDATE product_unit SET active = 0 WHERE unit_id = ?1",
            [&id(112)[..]],
        )
        .expect("nonaktifkan karung");
    let err_nonaktif = lanjutkan_keranjang_segar(
        &mut db,
        &InputUbahStatusKeranjang {
            cart_id: id(113),
            expected_revision: ditahan.revision,
        },
        1_700_000_005_000,
    );
    assert!(matches!(
        err_nonaktif,
        Err(ErrorPenjualan::SatuanNonaktif { .. })
    ));

    // 2) Aktifkan lagi tetapi ubah conversion_milli -> wajib menolak IsiSatuanBerubah.
    db.conn_mut()
        .execute(
            "UPDATE product_unit SET active = 1, conversion_milli = 20000 WHERE unit_id = ?1",
            [&id(112)[..]],
        )
        .expect("ubah isi karung");
    let err_isi = lanjutkan_keranjang_segar(
        &mut db,
        &InputUbahStatusKeranjang {
            cart_id: id(113),
            expected_revision: ditahan.revision,
        },
        1_700_000_005_000,
    );
    assert!(matches!(
        err_isi,
        Err(ErrorPenjualan::IsiSatuanBerubah {
            lama_milli: 25_000,
            baru_milli: 20_000,
            ..
        })
    ));

    // 3) Kembalikan conversion_milli ke 25_000, ubah harga karung 440.000 -> 460.000
    //    dan harga kg 18.000 -> 20.000.
    db.conn_mut()
        .execute(
            "UPDATE product_unit SET conversion_milli = 25000, sell_price_rp = 460000 WHERE unit_id = ?1",
            [&id(112)[..]],
        )
        .expect("update harga karung");
    db.conn_mut()
        .execute(
            "UPDATE product_unit SET sell_price_rp = 20000 WHERE unit_id = ?1",
            [&id(111)[..]],
        )
        .expect("update harga kg");

    let hasil = lanjutkan_keranjang_segar(
        &mut db,
        &InputUbahStatusKeranjang {
            cart_id: id(113),
            expected_revision: ditahan.revision,
        },
        1_700_000_005_000,
    )
    .expect("lanjutkan segar berhasil");

    assert_eq!(hasil.perubahan_harga.len(), 2);
    // Baris karung memakai harga baru 460.000 (bukan harga dasar 20.000).
    assert_eq!(hasil.keranjang.lines[0].unit_price, 460_000);
    assert_eq!(hasil.keranjang.lines[0].total_baris, 460_000);
    // Baris nominal tetap Rp 5.000, gram dihitung ulang: 5.000 * 1.000 / 20.000 = 250 gram.
    assert_eq!(hasil.keranjang.lines[1].unit_price, 20_000);
    assert_eq!(hasil.keranjang.lines[1].qty_milli, 250);
    assert_eq!(hasil.keranjang.lines[1].locked_subtotal_rp, Some(5_000));
    assert_eq!(hasil.keranjang.lines[1].total_baris, 5_000);
    assert_eq!(hasil.keranjang.ringkasan.total.nilai(), 465_000);

    // Bayar dan pastikan total cocok.
    let bayar = bayar_tunai(
        &mut db,
        &InputBayarTunai {
            cart_id: id(113),
            expected_revision: hasil.keranjang.revision,
            command_id: id(115),
            payment_id: id(116),
            print_job_id: id(117),
            actor_user_id: id(10),
            paid: 470_000,
            occurred_at_ms: 1_700_000_006_000,
            catalog_version: 1,
        },
    )
    .expect("bayar tunai");
    assert_eq!(bayar.total, 465_000);
    assert_eq!(bayar.change_due, 5_000);
}

#[test]
fn simpan_barang_kedua_kapal_api_tidak_mengubah_gula_pertama() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("uji_dua_barang.db");
    let mut db = siapkan_db(&db_path).expect("siapkan db");

    // Simpan barang pertama: Gula Pasir (Kg + Karung 25kg).
    simpan_ber_tiket(
        &mut db,
        &InputSimpanBarangBaru {
            command_id: id(120),
            catalog_version: 1,
            body: ProductCreateBody {
                product_id: id(121).to_vec(),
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
                        unit_id: id(122).to_vec(),
                        unit_name: "Kg".to_owned(),
                        conversion_milli: 1_000,
                        barcode: None,
                        sell_price_rp: Some(18_000),
                        is_base: true,
                        active: true,
                        allow_fraction: true,
                    },
                    ProductUnitDraft {
                        unit_id: id(123).to_vec(),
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
    )
    .expect("simpan gula pasir");

    // Simpan barang kedua: Kapal Api (Sachet dasar + Renceng isi 10).
    simpan_ber_tiket(
        &mut db,
        &InputSimpanBarangBaru {
            command_id: id(124),
            catalog_version: 1,
            body: ProductCreateBody {
                product_id: id(125).to_vec(),
                sku: "KAPAL-01".to_owned(),
                name: "Kapal Api".to_owned(),
                active: true,
                barcodes: vec![],
                ownership_kind: "milik_sendiri".to_owned(),
                primary_location: "Rak B2".to_owned(),
                backup_location: String::new(),
                track_expiry: false,
                expiry_alert_days: Some(30),
                max_shrink_bps: None,
                min_stock_milli: 0,
                units: vec![
                    ProductUnitDraft {
                        unit_id: id(126).to_vec(),
                        unit_name: "Sachet".to_owned(),
                        conversion_milli: 1_000,
                        barcode: None,
                        sell_price_rp: Some(2_000),
                        is_base: true,
                        active: true,
                        allow_fraction: false,
                    },
                    ProductUnitDraft {
                        unit_id: id(127).to_vec(),
                        unit_name: "Renceng".to_owned(),
                        conversion_milli: 10_000,
                        barcode: None,
                        sell_price_rp: Some(18_000),
                        is_base: false,
                        active: true,
                        allow_fraction: false,
                    },
                ],
            },
        },
    )
    .expect("simpan kapal api");

    // Pastikan Gula Pasir tidak berubah sama sekali (tetap 2 satuan: Kg & Karung 25kg).
    let nama_gula: String = db
        .conn()
        .query_row("SELECT name FROM product WHERE sku = 'GULA-01'", [], |r| {
            r.get(0)
        })
        .expect("gula tetap ada");
    assert_eq!(nama_gula, "Gula Pasir");
    let mut stmt_gula = db
        .conn()
        .prepare(
            "SELECT unit_name FROM product_unit WHERE product_id = ?1 ORDER BY conversion_milli ASC",
        )
        .expect("prepare gula units");
    let satuan_gula: Vec<String> = stmt_gula
        .query_map([&id(121)[..]], |r| r.get(0))
        .expect("query gula units")
        .map(|r| r.expect("row gula"))
        .collect();
    assert_eq!(satuan_gula, vec!["Kg", "Karung 25kg"]);

    // Pastikan Kapal Api tersimpan terpisah dengan 2 satuannya sendiri (Sachet & Renceng).
    let nama_kapal: String = db
        .conn()
        .query_row("SELECT name FROM product WHERE sku = 'KAPAL-01'", [], |r| {
            r.get(0)
        })
        .expect("kapal api tersimpan terpisah");
    assert_eq!(nama_kapal, "Kapal Api");
    let mut stmt_kapal = db
        .conn()
        .prepare(
            "SELECT unit_name FROM product_unit WHERE product_id = ?1 ORDER BY conversion_milli ASC",
        )
        .expect("prepare kapal units");
    let satuan_kapal: Vec<String> = stmt_kapal
        .query_map([&id(125)[..]], |r| r.get(0))
        .expect("query kapal units")
        .map(|r| r.expect("row kapal"))
        .collect();
    assert_eq!(satuan_kapal, vec!["Sachet", "Renceng"]);
}
