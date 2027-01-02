//! PR 2: Normalisasi dan pencarian barcode mentah dari kamera (ML Kit bundled)
//! maupun scanner eksternal mode keyboard (HID).
//!
//! Kotlin hanya mengirim string mentah; seluruh pemeriksaan karakter kontrol,
//! batas panjang, dan pencocokan ke barang/satuan aktif dilakukan di sini.

use rusqlite::{OptionalExtension, params};

use crate::barang_katalog::ErrorBarangKatalog;
use crate::db::Database;
use crate::perintah::PANJANG_ID;

const MAKS_PANJANG_BARCODE: usize = 64;

/// Hasil pencarian satu barang/satuan aktif berdasarkan barcode atau SKU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilPindaiBarcode {
    pub product_id: [u8; PANJANG_ID],
    pub unit_id: [u8; PANJANG_ID],
    pub sku: String,
    pub product_name: String,
    pub unit_name: String,
    pub sell_price_rp: i64,
    pub barcode: String,
}

/// Membersihkan spasi tepi dan menolak teks kosong, terlalu panjang, atau berkarakter kontrol.
pub fn normalisasi_barcode_mentah(teks_mentah: &str) -> Result<String, ErrorBarangKatalog> {
    let bersih = teks_mentah.trim();
    if bersih.is_empty() {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Barcode hasil pindai kosong.".to_owned(),
        ));
    }
    if bersih.chars().count() > MAKS_PANJANG_BARCODE {
        return Err(ErrorBarangKatalog::MasukanTidakValid(format!(
            "Barcode melebihi batas {MAKS_PANJANG_BARCODE} karakter."
        )));
    }
    if bersih.chars().any(char::is_control) {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Barcode mengandung karakter kontrol tidak valid.".to_owned(),
        ));
    }
    Ok(bersih.to_owned())
}

fn ke_id16(bytes: Vec<u8>, label: &str) -> Result<[u8; PANJANG_ID], ErrorBarangKatalog> {
    bytes
        .try_into()
        .map_err(|_| ErrorBarangKatalog::Database(format!("panjang {label} tidak valid")))
}

/// Mencari barang dan satuan aktif dari teks mentah hasil pindai barcode (atau SKU).
///
/// Barang atau satuan yang sudah diarsipkan (`active = 0`) tidak dikembalikan.
pub fn cari_barang_dari_barcode(
    db: &Database,
    teks_mentah: &str,
) -> Result<Option<HasilPindaiBarcode>, ErrorBarangKatalog> {
    let kode = normalisasi_barcode_mentah(teks_mentah)?;

    type BarisBarcode = (Vec<u8>, Vec<u8>, String, String, String, i64, String);
    let baris: Option<BarisBarcode> = db
        .conn()
        .query_row(
            "SELECT p.product_id, u.unit_id, p.sku, p.name, u.unit_name,
                    COALESCE(u.sell_price_rp, 0), COALESCE(u.barcode, p.sku)
             FROM product_unit u
             JOIN product p ON p.product_id = u.product_id
             WHERE p.active = 1
               AND u.active = 1
               AND (
                   (u.barcode IS NOT NULL AND lower(trim(u.barcode)) = lower(?1))
                   OR (u.is_base = 1 AND lower(trim(p.sku)) = lower(?1))
               )
             ORDER BY CASE WHEN u.barcode IS NOT NULL AND lower(trim(u.barcode)) = lower(?1) THEN 0 ELSE 1 END
             LIMIT 1",
            params![kode],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cari barcode: {e}")))?;

    match baris {
        None => Ok(None),
        Some((pid, uid, sku, name, unit_name, price, bc)) => Ok(Some(HasilPindaiBarcode {
            product_id: ke_id16(pid, "product_id")?,
            unit_id: ke_id16(uid, "unit_id")?,
            sku,
            product_name: name,
            unit_name,
            sell_price_rp: price,
            barcode: bc,
        })),
    }
}
