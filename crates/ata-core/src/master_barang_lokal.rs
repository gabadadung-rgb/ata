//! Penerapan perubahan master barang baru (`4C.1 PR-2`): kolom tambahan `product`,
//! satuan barang (`product_unit`), dan pengaturan toko (`store_setting`) baik untuk
//! unduh bertahap maupun unduh ulang penuh (staging -> tukar atomik).
//!
//! Aturan:
//! - Tidak pernah ada kolom `harga_beli` atau `harga_setor` pada database lokal kasir.
//! - Uang memakai `i64` rupiah bulat, jumlah/konversi memakai `i64` perseribu (`milli`).
//! - Perubahan `store_setting` untuk toko lain diabaikan dengan aman.

use rusqlite::{Transaction, params};

use crate::sinkron_turun::ErrorUnduh;
use crate::sinkron_turun::proto::{
    ChangeOperation, ProductChange, ProductUnitChange, StoreSettingChange,
};

/// Batas maksimum hari pengingat kedaluwarsa (10 tahun).
pub const BATAS_MAKS_HARI_KEDALUWARSA: i32 = 3650;

/// Batas maksimum nilai basis poin (100%).
pub const BATAS_MAKS_BPS: i32 = 10_000;

/// Pilihan tabel sasaran untuk penerapan `product_unit` dan `store_setting`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabelMasterBarang {
    Aktif,
    Staging,
}

impl TabelMasterBarang {
    fn nama_product_unit(self) -> &'static str {
        match self {
            Self::Aktif => "product_unit",
            Self::Staging => "sync_staging_product_unit",
        }
    }

    fn nama_store_setting(self) -> &'static str {
        match self {
            Self::Aktif => "store_setting",
            Self::Staging => "sync_staging_store_setting",
        }
    }
}

/// Kolom tambahan `product` yang sudah tervalidasi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KolomProdukBaru<'a> {
    pub ownership_kind: &'a str,
    pub primary_location: &'a str,
    pub backup_location: &'a str,
    pub track_expiry: i64,
    pub expiry_alert_days: i64,
    pub max_shrink_bps: Option<i64>,
    pub min_stock_milli: i64,
}

fn cek_uuid_16(data: &[u8], nama: &str) -> Result<(), ErrorUnduh> {
    if data.len() != 16 {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "{nama} harus 16 byte UUID, dapat {} byte",
            data.len()
        )));
    }
    Ok(())
}

fn cek_teks_aman(
    teks: &str,
    nama: &str,
    maks_karakter: usize,
    wajib_isi: bool,
) -> Result<(), ErrorUnduh> {
    if wajib_isi && teks.trim().is_empty() {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "{nama} tidak boleh kosong"
        )));
    }
    if teks.chars().count() > maks_karakter {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "{nama} melebihi batas {maks_karakter} karakter"
        )));
    }
    if teks.chars().any(char::is_control) {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "{nama} mengandung karakter kontrol terlarang"
        )));
    }
    Ok(())
}

/// Memvalidasi kolom baru `ProductChange` (tag 5..=11) dengan default aman bagi pesan lama.
pub fn validasi_kolom_produk_baru(p: &ProductChange) -> Result<KolomProdukBaru<'_>, ErrorUnduh> {
    let ownership_kind = if p.ownership_kind.is_empty() {
        "milik_sendiri"
    } else {
        match p.ownership_kind.as_str() {
            "milik_sendiri" | "titipan" => p.ownership_kind.as_str(),
            lain => {
                return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                    "ownership_kind tidak dikenal: {lain}"
                )));
            }
        }
    };
    cek_teks_aman(&p.primary_location, "primary_location", 120, false)?;
    cek_teks_aman(&p.backup_location, "backup_location", 120, false)?;
    if !(0..=BATAS_MAKS_HARI_KEDALUWARSA).contains(&p.expiry_alert_days) {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "expiry_alert_days di luar batas 0..={BATAS_MAKS_HARI_KEDALUWARSA}: {}",
            p.expiry_alert_days
        )));
    }
    let max_shrink_bps = match p.max_shrink_bps {
        None => None,
        Some(v) if (0..=BATAS_MAKS_BPS).contains(&v) => Some(i64::from(v)),
        Some(v) => {
            return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                "max_shrink_bps di luar batas 0..={BATAS_MAKS_BPS}: {v}"
            )));
        }
    };
    if p.min_stock_milli < 0 {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "min_stock_milli tidak boleh negatif: {}",
            p.min_stock_milli
        )));
    }

    Ok(KolomProdukBaru {
        ownership_kind,
        primary_location: p.primary_location.as_str(),
        backup_location: p.backup_location.as_str(),
        track_expiry: i64::from(p.track_expiry),
        expiry_alert_days: i64::from(p.expiry_alert_days),
        max_shrink_bps,
        min_stock_milli: p.min_stock_milli,
    })
}

/// Menerapkan satu perubahan `ProductUnitChange` ke tabel aktif atau staging.
pub fn terapkan_product_unit_tx(
    tx: &Transaction<'_>,
    op: ChangeOperation,
    u: &ProductUnitChange,
    tabel: TabelMasterBarang,
) -> Result<(), ErrorUnduh> {
    cek_uuid_16(&u.unit_id, "unit_id")?;
    let nama_tabel = tabel.nama_product_unit();
    match op {
        ChangeOperation::ChangeOpUpsert => {
            cek_uuid_16(&u.product_id, "product_unit.product_id")?;
            cek_teks_aman(&u.unit_name, "unit_name", 64, true)?;
            if u.conversion_milli <= 0 {
                return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                    "conversion_milli harus > 0, dapat {}",
                    u.conversion_milli
                )));
            }
            if u.is_base && u.conversion_milli != 1000 {
                return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                    "satuan dasar wajib conversion_milli = 1000, dapat {}",
                    u.conversion_milli
                )));
            }
            if let Some(ref bc) = u.barcode {
                cek_teks_aman(bc, "product_unit.barcode", 64, true)?;
            }
            if let Some(harga) = u.sell_price_rp
                && harga < 0
            {
                return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                    "sell_price_rp tidak boleh negatif: {harga}"
                )));
            }
            let sql = format!(
                "INSERT INTO {nama_tabel} \
                 (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, is_base, active, allow_fraction) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                 ON CONFLICT(unit_id) DO UPDATE SET \
                   product_id = excluded.product_id, \
                   unit_name = excluded.unit_name, \
                   conversion_milli = excluded.conversion_milli, \
                   barcode = excluded.barcode, \
                   sell_price_rp = excluded.sell_price_rp, \
                   is_base = excluded.is_base, \
                   active = excluded.active, \
                   allow_fraction = excluded.allow_fraction"
            );
            tx.execute(
                &sql,
                params![
                    u.unit_id,
                    u.product_id,
                    u.unit_name,
                    u.conversion_milli,
                    u.barcode,
                    u.sell_price_rp,
                    i64::from(u.is_base),
                    i64::from(u.active),
                    i64::from(u.allow_fraction),
                ],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal upsert {nama_tabel}: {e}")))?;
        }
        ChangeOperation::ChangeOpDelete => {
            // Tombstone satuan hanya menonaktifkan baris agar riwayat tetap utuh.
            let sql = format!("UPDATE {nama_tabel} SET active = 0 WHERE unit_id = ?1");
            tx.execute(&sql, params![u.unit_id]).map_err(|e| {
                ErrorUnduh::Database(format!("gagal menonaktifkan {nama_tabel}: {e}"))
            })?;
        }
        ChangeOperation::ChangeOpUnspecified => {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "operasi product_unit unspecified".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Menerapkan satu perubahan `StoreSettingChange` ke tabel aktif atau staging.
/// Perubahan untuk `store_id` yang berbeda dari `store_lokal` diabaikan dengan aman.
pub fn terapkan_store_setting_tx(
    tx: &Transaction<'_>,
    op: ChangeOperation,
    s: &StoreSettingChange,
    store_lokal: &[u8],
    tabel: TabelMasterBarang,
) -> Result<(), ErrorUnduh> {
    cek_uuid_16(&s.store_id, "store_setting.store_id")?;
    if s.store_id.as_slice() != store_lokal {
        return Ok(());
    }
    let nama_tabel = tabel.nama_store_setting();
    match op {
        ChangeOperation::ChangeOpUpsert => {
            if !(0..=BATAS_MAKS_BPS).contains(&s.default_max_shrink_bps) {
                return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                    "default_max_shrink_bps di luar batas 0..={BATAS_MAKS_BPS}: {}",
                    s.default_max_shrink_bps
                )));
            }
            if !matches!(
                s.receipt_print_mode.as_str(),
                "otomatis" | "tanya" | "diminta"
            ) {
                return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                    "receipt_print_mode tidak dikenal: {}",
                    s.receipt_print_mode
                )));
            }
            let sql = format!(
                "INSERT INTO {nama_tabel} (one, default_max_shrink_bps, receipt_print_mode) \
                 VALUES (1, ?1, ?2) \
                 ON CONFLICT(one) DO UPDATE SET \
                   default_max_shrink_bps = excluded.default_max_shrink_bps, \
                   receipt_print_mode = excluded.receipt_print_mode"
            );
            tx.execute(
                &sql,
                params![i64::from(s.default_max_shrink_bps), s.receipt_print_mode],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal upsert {nama_tabel}: {e}")))?;
        }
        ChangeOperation::ChangeOpDelete => {
            let sql = format!(
                "INSERT INTO {nama_tabel} (one, default_max_shrink_bps, receipt_print_mode) \
                 VALUES (1, 100, 'tanya') \
                 ON CONFLICT(one) DO UPDATE SET \
                   default_max_shrink_bps = 100, \
                   receipt_print_mode = 'tanya'"
            );
            tx.execute(&sql, [])
                .map_err(|e| ErrorUnduh::Database(format!("gagal reset {nama_tabel}: {e}")))?;
        }
        ChangeOperation::ChangeOpUnspecified => {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "operasi store_setting unspecified".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Menukar hasil staging `product_unit` dan `store_setting` ke tabel aktif secara atomik.
/// Dipanggil SETELAH tabel induk `product` disalin dari `sync_staging_product`.
pub fn tukar_staging_master_barang_ke_aktif_tx(tx: &Transaction<'_>) -> Result<(), ErrorUnduh> {
    tx.execute(
        "INSERT INTO product_unit \
         (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, is_base, active, allow_fraction) \
         SELECT unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, is_base, active, allow_fraction \
         FROM sync_staging_product_unit \
         WHERE 1=1 \
         ON CONFLICT(unit_id) DO UPDATE SET \
           product_id = excluded.product_id, \
           unit_name = excluded.unit_name, \
           conversion_milli = excluded.conversion_milli, \
           barcode = excluded.barcode, \
           sell_price_rp = excluded.sell_price_rp, \
           is_base = excluded.is_base, \
           active = excluded.active, \
           allow_fraction = excluded.allow_fraction",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal upsert product_unit dari staging: {e}")))?;

    tx.execute(
        "UPDATE product_unit SET active = 0 \
         WHERE unit_id NOT IN (SELECT unit_id FROM sync_staging_product_unit) \
           AND local_pending_sync = 0",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menonaktifkan product_unit lama: {e}")))?;

    tx.execute(
        "INSERT INTO store_setting (one, default_max_shrink_bps, receipt_print_mode) \
         SELECT one, default_max_shrink_bps, receipt_print_mode \
         FROM sync_staging_store_setting \
         WHERE one = 1 \
         ON CONFLICT(one) DO UPDATE SET \
           default_max_shrink_bps = excluded.default_max_shrink_bps, \
           receipt_print_mode = excluded.receipt_print_mode",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menyalin store_setting dari staging: {e}")))?;
    Ok(())
}
