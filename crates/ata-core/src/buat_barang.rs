//! Validasi perintah `PRODUCT_CREATE = 23` (`4C.1 PR-4a`).
//!
//! Aturan:
//! - Tidak boleh mengandung kolom atau teks rahasia modal (`harga_beli`, `harga_setor`).
//! - Uang memakai `i64` rupiah bulat (`> 0` bila diisi), jumlah/konversi `i64` perseribu.
//! - Paling banyak satu satuan dasar aktif per barang, dan satuan dasar wajib `conversion_milli = 1_000`.
//! - Seluruh error dikembalikan secara eksplisit tanpa `unwrap`/`expect`/`panic!`.

use core::fmt;

use crate::master_barang_lokal::{BATAS_MAKS_BPS, BATAS_MAKS_HARI_KEDALUWARSA};
use crate::perintah::ProductCreateBody;
use crate::uang::SKALA_MILLI;

/// Nilai tervalidasi siap disimpan oleh server atau klien lokal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarangBaruValid<'a> {
    pub ownership_kind: &'a str,
    pub primary_location: &'a str,
    pub backup_location: &'a str,
    pub track_expiry: bool,
    pub expiry_alert_days: i32,
    pub max_shrink_bps: Option<i32>,
    pub min_stock_milli: i64,
}

/// Kesalahan validasi `PRODUCT_CREATE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorBuatBarang {
    PesanTidakValid(String),
    MengandungDataModalTerlarang,
}

impl fmt::Display for ErrorBuatBarang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PesanTidakValid(msg) => write!(f, "{msg}"),
            Self::MengandungDataModalTerlarang => {
                write!(
                    f,
                    "payload barang tidak boleh memuat harga_beli atau harga_setor"
                )
            }
        }
    }
}

impl std::error::Error for ErrorBuatBarang {}

fn cek_teks_aman(
    teks: &str,
    nama: &str,
    maks: usize,
    wajib_isi: bool,
) -> Result<(), ErrorBuatBarang> {
    if wajib_isi && teks.trim().is_empty() {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "{nama} tidak boleh kosong"
        )));
    }
    if teks.chars().count() > maks {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "{nama} melebihi batas {maks} karakter"
        )));
    }
    if teks.chars().any(char::is_control) {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "{nama} mengandung karakter kontrol terlarang"
        )));
    }
    let rendah = teks.to_ascii_lowercase();
    if rendah.contains("harga_beli") || rendah.contains("harga_setor") {
        return Err(ErrorBuatBarang::MengandungDataModalTerlarang);
    }
    Ok(())
}

/// Memvalidasi isi perintah `PRODUCT_CREATE = 23`.
pub fn validasi_product_create(
    body: &ProductCreateBody,
) -> Result<BarangBaruValid<'_>, ErrorBuatBarang> {
    if body.product_id.len() != 16 {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "product_id wajib 16 byte UUID, dapat {} byte",
            body.product_id.len()
        )));
    }
    cek_teks_aman(&body.sku, "sku", 64, true)?;
    cek_teks_aman(&body.name, "name", 200, true)?;

    let ownership_kind = if body.ownership_kind.is_empty() {
        "milik_sendiri"
    } else {
        match body.ownership_kind.as_str() {
            "milik_sendiri" | "titipan" => body.ownership_kind.as_str(),
            lain => {
                return Err(ErrorBuatBarang::PesanTidakValid(format!(
                    "ownership_kind tidak dikenal: {lain}"
                )));
            }
        }
    };
    cek_teks_aman(&body.primary_location, "primary_location", 120, false)?;
    cek_teks_aman(&body.backup_location, "backup_location", 120, false)?;

    let expiry_alert_days = body.expiry_alert_days.unwrap_or(30);
    if !(0..=BATAS_MAKS_HARI_KEDALUWARSA).contains(&expiry_alert_days) {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "expiry_alert_days di luar batas 0..={BATAS_MAKS_HARI_KEDALUWARSA}: {expiry_alert_days}"
        )));
    }
    if let Some(bps) = body.max_shrink_bps
        && !(0..=BATAS_MAKS_BPS).contains(&bps)
    {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "max_shrink_bps di luar batas 0..={BATAS_MAKS_BPS}: {bps}"
        )));
    }
    if body.min_stock_milli < 0 {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "min_stock_milli tidak boleh negatif: {}",
            body.min_stock_milli
        )));
    }

    for bc in &body.barcodes {
        cek_teks_aman(bc, "barcode", 64, true)?;
    }

    let mut jumlah_dasar_aktif = 0usize;
    for unit in &body.units {
        if unit.unit_id.len() != 16 {
            return Err(ErrorBuatBarang::PesanTidakValid(format!(
                "unit_id wajib 16 byte UUID, dapat {} byte",
                unit.unit_id.len()
            )));
        }
        cek_teks_aman(&unit.unit_name, "unit_name", 64, true)?;
        if unit.conversion_milli <= 0 {
            return Err(ErrorBuatBarang::PesanTidakValid(format!(
                "conversion_milli wajib > 0, dapat {}",
                unit.conversion_milli
            )));
        }
        if unit.is_base && unit.conversion_milli != SKALA_MILLI {
            return Err(ErrorBuatBarang::PesanTidakValid(format!(
                "satuan dasar wajib conversion_milli = 1000, dapat {}",
                unit.conversion_milli
            )));
        }
        if unit.is_base && unit.active {
            jumlah_dasar_aktif += 1;
            if jumlah_dasar_aktif > 1 {
                return Err(ErrorBuatBarang::PesanTidakValid(
                    "hanya boleh ada satu satuan dasar aktif per barang".to_owned(),
                ));
            }
        }
        if let Some(ref bc) = unit.barcode {
            cek_teks_aman(bc, "unit.barcode", 64, true)?;
        }
        if let Some(harga) = unit.sell_price_rp
            && harga <= 0
        {
            return Err(ErrorBuatBarang::PesanTidakValid(format!(
                "sell_price_rp wajib > 0, dapat {harga}"
            )));
        }
    }

    if jumlah_dasar_aktif != 1 {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "PRODUCT_CREATE wajib memiliki tepat satu satuan dasar aktif (diterima {jumlah_dasar_aktif})"
        )));
    }

    Ok(BarangBaruValid {
        ownership_kind,
        primary_location: body.primary_location.as_str(),
        backup_location: body.backup_location.as_str(),
        track_expiry: body.track_expiry,
        expiry_alert_days,
        max_shrink_bps: body.max_shrink_bps,
        min_stock_milli: body.min_stock_milli,
    })
}
