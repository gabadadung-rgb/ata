//! Jembatan UniFFI tipis untuk PR 2: penerimaan barcode mentah dari ML Kit / scanner HID.

use crate::barang_katalog::peta_error_katalog_publik;
use crate::{FfiMesinKasir, FfiUiError, peta_error};
use ata_core::barcode_masuk::cari_barang_dari_barcode;

/// Hasil pencarian satu barang/satuan aktif dari pindai barcode.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHasilPindaiBarcode {
    pub product_id: Vec<u8>,
    pub unit_id: Vec<u8>,
    pub sku: String,
    pub product_name: String,
    pub unit_name: String,
    pub sell_price_rp: i64,
    pub barcode: String,
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Mencari barang/satuan aktif berdasarkan string barcode mentah dari kamera atau scanner HID.
    pub fn cari_barang_dari_barcode_ffi(
        &self,
        teks_mentah: String,
    ) -> Result<Option<FfiHasilPindaiBarcode>, FfiUiError> {
        let hasil = self
            .mesin
            .dengan_db(|db| {
                Ok(cari_barang_dari_barcode(db, &teks_mentah).map_err(peta_error_katalog_publik))
            })
            .map_err(peta_error)??;
        Ok(hasil.map(|h| FfiHasilPindaiBarcode {
            product_id: h.product_id.to_vec(),
            unit_id: h.unit_id.to_vec(),
            sku: h.sku,
            product_name: h.product_name,
            unit_name: h.unit_name,
            sell_price_rp: h.sell_price_rp,
            barcode: h.barcode,
        }))
    }
}
