//! Jembatan UniFFI untuk tambah barang, daftar satuan, dan jual per satuan/nominal (`4C.1 PR-4d`).
//!
//! Seluruh aturan uang, satuan, dan transaksi tetap berada di `ata-core`; modul ini
//! hanya meneruskan masukan dari Android dan mengembalikan kesalahan yang jelas.

use crate::{FfiMesinKasir, FfiUiError, FfiUiErrorCode, FfiViewState, peta_error, peta_view_state};
use ata_core::buat_barang::{InputSimpanBarangBaru, simpan_barang_baru};
use ata_core::hitung_satuan::{SatuanBarang, hitung_beli_per_nominal};
use ata_core::penjualan::{InputTambahBarangSatuan, tambah_barang_satuan};
use ata_core::perintah::{PANJANG_ID, ProductCreateBody, ProductUnitDraft};
use ata_core::uang::Rupiah;
use ata_core::ui::{peta_error_buat_barang, peta_error_penjualan, peta_error_satuan};

/// Masukan satu satuan barang dari layar Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSatuanInput {
    pub unit_id: Vec<u8>,
    pub unit_name: String,
    pub conversion_milli: i64,
    pub barcode: Option<String>,
    pub sell_price_rp: Option<i64>,
    pub is_base: bool,
    pub active: bool,
    pub allow_fraction: bool,
}

/// Masukan pembuatan barang baru beserta satuannya (`PRODUCT_CREATE = 23`).
///
/// Identitas pelaku, jam kejadian, dan tanggal bisnis tidak dikirim UI;
/// seluruhnya diambil oleh `ata-core` dari tiket izin dan jam internal.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBarangBaruInput {
    pub command_id: Vec<u8>,
    pub product_id: Vec<u8>,
    pub sku: String,
    pub name: String,
    pub barcodes: Vec<String>,
    pub ownership_kind: String,
    pub primary_location: String,
    pub backup_location: String,
    pub track_expiry: bool,
    pub expiry_alert_days: Option<i32>,
    pub max_shrink_bps: Option<i32>,
    pub min_stock_milli: i64,
    pub catalog_version: u64,
    pub units: Vec<FfiSatuanInput>,
}

/// Data satu satuan barang untuk ditampilkan di layar Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSatuanView {
    pub unit_id: Vec<u8>,
    pub unit_name: String,
    pub conversion_milli: i64,
    pub isi_teks: String,
    pub isi_dasar_bulat: i64,
    pub isi_dasar_aman: i64,
    pub barcode: Option<String>,
    pub sell_price_rp: Option<i64>,
    pub wholesale_price_rp: Option<i64>,
    pub harga_jual_tampil_rp: i64,
    pub is_base: bool,
    pub active: bool,
    pub allow_fraction: bool,
}

/// Ringkasan barang beserta seluruh satuannya dari SQLite lokal.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBarangDenganSatuanView {
    pub product_id: Vec<u8>,
    pub sku: String,
    pub name: String,
    pub category: String,
    pub avatar_symbol: String,
    pub active: bool,
    pub ownership_kind: String,
    pub is_titipan: bool,
    pub primary_location: String,
    pub backup_location: String,
    pub track_expiry: bool,
    pub expiry_alert_days: i32,
    pub units: Vec<FfiSatuanView>,
}

/// Masukan tambah baris penjualan bersatuan atau beli per nominal (`format v2`).
///
/// Harga, nama satuan, isi konversi, dan `allow_fraction` dibaca dari database oleh `ata-core`.
/// Tepat satu dari `qty_milli` atau `nominal_terkunci_rp` harus diisi (`> 0`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiTambahBarisSatuanInput {
    pub cart_id: Vec<u8>,
    pub expected_revision: i64,
    pub product_id: Vec<u8>,
    pub unit_id: Vec<u8>,
    pub qty_milli: Option<i64>,
    pub nominal_terkunci_rp: Option<i64>,
}

/// Hasil tambah baris penjualan bersatuan/nominal agar layar menampilkan angka yang sama
/// persis dengan yang disimpan `ata-core` di database.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHasilTambahBarisSatuan {
    pub state: FfiViewState,
    pub unit_name: String,
    pub unit_price: i64,
    pub qty_milli: i64,
    pub line_total: i64,
}

/// Hasil hitung pembelian per nominal rupiah dari `ata-core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiHasilHitungNominal {
    pub qty_milli: i64,
    pub subtotal_terkunci_rp: i64,
}

fn ke_id_16(bytes: &[u8], nama: &str) -> Result<[u8; PANJANG_ID], FfiUiError> {
    <[u8; PANJANG_ID]>::try_from(bytes).map_err(|_| {
        FfiUiError::dari(
            FfiUiErrorCode::InvalidInput,
            Some(format!("{nama}_bukan_16_byte")),
        )
    })
}

fn err_db(pesan: impl ToString) -> FfiUiError {
    FfiUiError::dari(FfiUiErrorCode::DbError, Some(pesan.to_string()))
}

/// Menghitung jumlah barang (`qty_milli`) untuk pembelian per nominal rupiah
/// memakai aturan pembulatan resmi `ata-core` (`ADR-0043`).
#[uniffi::export]
pub fn hitung_beli_nominal_ffi(
    nominal_rp: i64,
    harga_per_satuan_rp: i64,
    unit_name: String,
    conversion_milli: i64,
    allow_fraction: bool,
) -> Result<FfiHasilHitungNominal, FfiUiError> {
    let satuan = SatuanBarang {
        unit_name,
        conversion_milli,
        sell_price_rp: Some(Rupiah::dari_i64(harga_per_satuan_rp)),
        is_base: conversion_milli == 1_000,
        allow_fraction,
    };
    let hasil = hitung_beli_per_nominal(
        Rupiah::dari_i64(nominal_rp),
        Rupiah::dari_i64(harga_per_satuan_rp),
        &satuan,
    )
    .map_err(|e| peta_error(peta_error_satuan(e)))?;

    Ok(FfiHasilHitungNominal {
        qty_milli: hasil.qty_milli.nilai(),
        subtotal_terkunci_rp: hasil.subtotal_terkunci_rp.nilai(),
    })
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Menyimpan barang baru, satuan, dan perintah `PRODUCT_CREATE = 23` dalam satu transaksi.
    ///
    /// Wajib menyertakan PIN Pemilik yang sedang login; `ata-core` menerbitkan
    /// `TiketAksi<TambahBarang>` sekali pakai dan mengisi pelaku/waktu/tanggal bisnis sendiri.
    pub fn simpan_barang_baru(
        &self,
        input: FfiBarangBaruInput,
        pin: String,
    ) -> Result<Vec<u8>, FfiUiError> {
        let command_id = ke_id_16(&input.command_id, "command_id")?;
        let _ = ke_id_16(&input.product_id, "product_id")?;

        let req = InputSimpanBarangBaru {
            command_id,
            catalog_version: input.catalog_version,
            body: ProductCreateBody {
                product_id: input.product_id,
                sku: input.sku,
                name: input.name,
                active: true,
                barcodes: input.barcodes,
                ownership_kind: input.ownership_kind,
                primary_location: input.primary_location,
                backup_location: input.backup_location,
                track_expiry: input.track_expiry,
                expiry_alert_days: input.expiry_alert_days,
                max_shrink_bps: input.max_shrink_bps,
                min_stock_milli: input.min_stock_milli,
                units: input
                    .units
                    .into_iter()
                    .map(|u| ProductUnitDraft {
                        unit_id: u.unit_id,
                        unit_name: u.unit_name,
                        conversion_milli: u.conversion_milli,
                        barcode: u.barcode,
                        sell_price_rp: u.sell_price_rp,
                        is_base: u.is_base,
                        active: u.active,
                        allow_fraction: u.allow_fraction,
                    })
                    .collect(),
            },
        };

        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let jam = self.mesin.jam();
        let hasil = self
            .mesin
            .dengan_db(|db| {
                let tiket = ata_core::otorisasi::terbitkan_tiket_tambah_barang(
                    db,
                    pengguna.as_ref(),
                    &pin,
                    jam.as_ref(),
                )
                .map_err(|e| {
                    peta_error(peta_error_buat_barang(
                        ata_core::buat_barang::ErrorBuatBarang::Otorisasi(e),
                    ))
                });
                let tiket = match tiket {
                    Ok(t) => t,
                    Err(e) => return Ok(Err(e)),
                };
                Ok(simpan_barang_baru(db, tiket, jam.as_ref(), &req)
                    .map_err(|e| peta_error(peta_error_buat_barang(e))))
            })
            .map_err(peta_error)??;
        Ok(hasil.product_id.to_vec())
    }

    /// Menyimpan barang baru beserta amplop `harga_beli` *write-only* (tanpa fungsi baca balik).
    ///
    /// Bila `harga_beli_rp` diisi (`Some`), kunci publik enkripsi server terverifikasi wajib
    /// sudah tersedia; jika tidak ada, seluruh transaksi ditolak.
    pub fn simpan_barang_baru_dengan_harga_beli_wo(
        &self,
        input: FfiBarangBaruInput,
        harga_beli_rp: Option<i64>,
        pin: String,
    ) -> Result<Vec<u8>, FfiUiError> {
        let command_id = ke_id_16(&input.command_id, "command_id")?;
        let _ = ke_id_16(&input.product_id, "product_id")?;

        let req = InputSimpanBarangBaru {
            command_id,
            catalog_version: input.catalog_version,
            body: ProductCreateBody {
                product_id: input.product_id,
                sku: input.sku,
                name: input.name,
                active: true,
                barcodes: input.barcodes,
                ownership_kind: input.ownership_kind,
                primary_location: input.primary_location,
                backup_location: input.backup_location,
                track_expiry: input.track_expiry,
                expiry_alert_days: input.expiry_alert_days,
                max_shrink_bps: input.max_shrink_bps,
                min_stock_milli: input.min_stock_milli,
                units: input
                    .units
                    .into_iter()
                    .map(|u| ProductUnitDraft {
                        unit_id: u.unit_id,
                        unit_name: u.unit_name,
                        conversion_milli: u.conversion_milli,
                        barcode: u.barcode,
                        sell_price_rp: u.sell_price_rp,
                        is_base: u.is_base,
                        active: u.active,
                        allow_fraction: u.allow_fraction,
                    })
                    .collect(),
            },
        };

        let pengguna = self.mesin.pengguna_login().map_err(peta_error)?;
        let jam = self.mesin.jam();
        let hasil = self
            .mesin
            .dengan_db(|db| {
                let tiket = match ata_core::otorisasi::terbitkan_tiket_tambah_barang(
                    db,
                    pengguna.as_ref(),
                    &pin,
                    jam.as_ref(),
                ) {
                    Ok(t) => t,
                    Err(e) => {
                        return Ok(Err(peta_error(peta_error_buat_barang(
                            ata_core::buat_barang::ErrorBuatBarang::Otorisasi(e),
                        ))));
                    }
                };
                Ok(ata_core::harga_beli_wo::simpan_barang_dengan_harga_beli_wo(
                    db,
                    tiket,
                    jam.as_ref(),
                    &req,
                    harga_beli_rp,
                )
                .map_err(|e| match e {
                    ata_core::harga_beli_wo::ErrorHargaBeliWo::BuatBarang(b) => {
                        peta_error(peta_error_buat_barang(b))
                    }
                    ata_core::harga_beli_wo::ErrorHargaBeliWo::Otorisasi(o) => {
                        peta_error(peta_error_buat_barang(
                            ata_core::buat_barang::ErrorBuatBarang::Otorisasi(o),
                        ))
                    }
                    ata_core::harga_beli_wo::ErrorHargaBeliWo::NominalTidakValid => {
                        FfiUiError::dari(FfiUiErrorCode::InvalidInput, Some(e.to_string()))
                    }
                    ata_core::harga_beli_wo::ErrorHargaBeliWo::KunciServerBelumAda => {
                        FfiUiError::dari(FfiUiErrorCode::DeviceNotReady, Some(e.to_string()))
                    }
                    ata_core::harga_beli_wo::ErrorHargaBeliWo::EnkripsiGagal(_)
                    | ata_core::harga_beli_wo::ErrorHargaBeliWo::Database(_) => {
                        FfiUiError::dari(FfiUiErrorCode::DbError, Some(e.to_string()))
                    }
                }))
            })
            .map_err(peta_error)??;
        Ok(hasil.product_id.to_vec())
    }

    /// Membaca daftar seluruh barang beserta satuannya dari database lokal.
    pub fn daftar_barang_dengan_satuan(
        &self,
    ) -> Result<Vec<FfiBarangDenganSatuanView>, FfiUiError> {
        crate::pastikan_login_ffi(self, false)?;
        self.mesin
            .dengan_db(|db| {
                let mut stmt = match db.conn().prepare(
                    "SELECT product_id, sku, name, active, ownership_kind,
                            primary_location, backup_location, track_expiry, expiry_alert_days,
                            category, avatar_symbol
                     FROM product
                     ORDER BY name ASC",
                ) {
                    Ok(s) => s,
                    Err(e) => return Ok(Err(err_db(e))),
                };

                let produk_rows = match stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, i64>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, String>(9)?,
                        r.get::<_, String>(10)?,
                    ))
                }) {
                    Ok(it) => it,
                    Err(e) => return Ok(Err(err_db(e))),
                };

                let mut hasil = Vec::new();
                for row in produk_rows {
                    let (
                        pid,
                        sku,
                        name,
                        active,
                        ownership_kind,
                        primary_location,
                        backup_location,
                        track_expiry,
                        expiry_alert_days,
                        category,
                        avatar_symbol,
                    ) = match row {
                        Ok(r) => r,
                        Err(e) => return Ok(Err(err_db(e))),
                    };

                    let mut ustmt = match db.conn().prepare(
                        "SELECT unit_id, unit_name, conversion_milli, barcode, sell_price_rp,
                                is_base, active, allow_fraction, wholesale_price_rp
                         FROM product_unit
                         WHERE product_id = ?1
                         ORDER BY is_base DESC, conversion_milli ASC",
                    ) {
                        Ok(s) => s,
                        Err(e) => return Ok(Err(err_db(e))),
                    };
                    let unit_rows = match ustmt.query_map([pid.as_slice()], |r| {
                        let conversion_milli: i64 = r.get(2)?;
                        let sell_price_rp: Option<i64> = r.get(4)?;
                        let wholesale_price_rp: Option<i64> = r.get(8)?;
                        Ok(FfiSatuanView {
                            unit_id: r.get(0)?,
                            unit_name: r.get(1)?,
                            conversion_milli,
                            isi_teks: ata_core::pratinjau_satuan::format_qty_milli(
                                conversion_milli,
                            ),
                            isi_dasar_bulat: conversion_milli / ata_core::uang::SKALA_MILLI,
                            isi_dasar_aman: ata_core::pin_dan_bawaan::isi_dasar_aman_dari_milli(
                                conversion_milli,
                            ),
                            barcode: r.get(3)?,
                            sell_price_rp,
                            wholesale_price_rp,
                            harga_jual_tampil_rp: ata_core::pin_dan_bawaan::harga_jual_tampil_rp(
                                sell_price_rp,
                            ),
                            is_base: r.get::<_, i64>(5)? != 0,
                            active: r.get::<_, i64>(6)? != 0,
                            allow_fraction: r.get::<_, i64>(7)? != 0,
                        })
                    }) {
                        Ok(it) => it,
                        Err(e) => return Ok(Err(err_db(e))),
                    };
                    let mut units = Vec::new();
                    for u in unit_rows {
                        match u {
                            Ok(v) => units.push(v),
                            Err(e) => return Ok(Err(err_db(e))),
                        }
                    }
                    let is_titipan = ata_core::ui::apakah_barang_titipan(&ownership_kind);
                    hasil.push(FfiBarangDenganSatuanView {
                        product_id: pid,
                        sku,
                        name,
                        category,
                        avatar_symbol,
                        active: active != 0,
                        ownership_kind,
                        is_titipan,
                        primary_location,
                        backup_location,
                        track_expiry: track_expiry != 0,
                        expiry_alert_days: i32::try_from(expiry_alert_days).unwrap_or(30),
                        units,
                    });
                }
                ata_core::ui::urutkan_barang_punya_satuan_dulu(&mut hasil, |b| !b.units.is_empty());
                Ok(Ok(hasil))
            })
            .map_err(peta_error)?
    }

    /// Menambah baris jual bersatuan atau beli per nominal (`format v2`) ke keranjang aktif.
    /// Harga, nama satuan, isi konversi, dan `allow_fraction` dibaca dari database oleh `ata-core`.
    /// Waktu diambil dari jam internal Rust.
    pub fn tambah_baris_jual_satuan(
        &self,
        input: FfiTambahBarisSatuanInput,
    ) -> Result<FfiHasilTambahBarisSatuan, FfiUiError> {
        crate::pastikan_login_ffi(self, false)?;
        let sekarang_ms = self
            .mesin
            .jam()
            .sekarang_ms()
            .map_err(|_| FfiUiError::Kode {
                code: FfiUiErrorCode::DeviceNotReady,
                detail: Some("jam_dinding_gagal".to_owned()),
                sisa_percobaan: None,
                locked_until_ms: None,
            })?;
        let req = InputTambahBarangSatuan {
            cart_id: ke_id_16(&input.cart_id, "cart_id")?,
            expected_revision: input.expected_revision,
            product_id: ke_id_16(&input.product_id, "product_id")?,
            unit_id: ke_id_16(&input.unit_id, "unit_id")?,
            qty_milli: input.qty_milli,
            nominal_terkunci_rp: input.nominal_terkunci_rp,
            sekarang_ms,
        };
        let hasil = self
            .mesin
            .dengan_db(|db| {
                Ok(tambah_barang_satuan(db, &req).map_err(|e| peta_error(peta_error_penjualan(e))))
            })
            .map_err(peta_error)??;
        let state = self
            .mesin
            .state_saat_ini()
            .map(peta_view_state)
            .map_err(peta_error)?;
        Ok(FfiHasilTambahBarisSatuan {
            state,
            unit_name: hasil.unit_name,
            unit_price: hasil.unit_price,
            qty_milli: hasil.qty_milli,
            line_total: hasil.line_total,
        })
    }

    /// Membuka keranjang baru agar baris barang bersatuan/nominal dapat ditambahkan langsung.
    pub fn buat_keranjang_satuan(
        &self,
        cart_id: Vec<u8>,
        sale_id: Vec<u8>,
    ) -> Result<FfiViewState, FfiUiError> {
        crate::pastikan_login_ffi(self, false)?;
        let cart_id_arr = ke_id_16(&cart_id, "cart_id")?;
        let req = ata_core::penjualan::InputBuatKeranjang {
            cart_id: cart_id_arr,
            sale_id: ke_id_16(&sale_id, "sale_id")?,
        };
        self.mesin
            .dengan_db(|db| {
                Ok(ata_core::penjualan::buat_keranjang(db, &req)
                    .map_err(|e| peta_error(peta_error_penjualan(e))))
            })
            .map_err(peta_error)??;
        self.mesin
            .pilih_keranjang_aktif(cart_id_arr)
            .map_err(peta_error)?;
        self.mesin
            .state_saat_ini()
            .map(peta_view_state)
            .map_err(peta_error)
    }
}
