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
    Otorisasi(crate::otorisasi::ErrorOtorisasi),
    Database(String),
}

impl fmt::Display for ErrorBuatBarang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PesanTidakValid(msg) => write!(f, "{msg}"),
            Self::MengandungDataModalTerlarang => {
                write!(
                    f,
                    "Data barang tidak boleh memuat harga beli atau harga setor."
                )
            }
            Self::Otorisasi(err) => write!(f, "{err}"),
            Self::Database(msg) => write!(f, "kesalahan database: {msg}"),
        }
    }
}

impl std::error::Error for ErrorBuatBarang {}

pub(crate) const HARI_PENGINGAT_BAWAAN: i32 = 30;

pub(crate) fn cek_teks_aman(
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

/// Memvalidasi batas hari pengingat kedaluwarsa (`0..=BATAS_MAKS_HARI_KEDALUWARSA`).
pub(crate) fn validasi_hari_pengingat(hari: i32) -> Result<i32, ErrorBuatBarang> {
    if !(0..=BATAS_MAKS_HARI_KEDALUWARSA).contains(&hari) {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "Pengingat kedaluwarsa harus antara 0 sampai {BATAS_MAKS_HARI_KEDALUWARSA} hari."
        )));
    }
    Ok(hari)
}

/// Mengurai teks hari pengingat dari form: kosong -> `30`, terlalu besar/bukan angka -> ditolak.
pub(crate) fn urai_hari_pengingat_teks(teks: &str) -> Result<i32, ErrorBuatBarang> {
    let bersih = teks.trim();
    if bersih.is_empty() {
        return Ok(HARI_PENGINGAT_BAWAAN);
    }
    let hari = bersih.parse::<i32>().map_err(|_| {
        ErrorBuatBarang::PesanTidakValid(format!(
            "Pengingat kedaluwarsa harus berupa angka bulat antara 0 sampai {BATAS_MAKS_HARI_KEDALUWARSA} hari."
        ))
    })?;
    validasi_hari_pengingat(hari)
}

/// Memvalidasi isi satuan dasar bulat dan mengonversinya ke skala `milli` dengan cek overflow.
pub(crate) fn validasi_isi_utuh_ke_milli(isi_utuh: i64) -> Result<i64, ErrorBuatBarang> {
    if isi_utuh <= 0 {
        return Err(ErrorBuatBarang::PesanTidakValid(
            "Isi satuan dasar harus lebih dari 0.".to_owned(),
        ));
    }
    isi_utuh.checked_mul(SKALA_MILLI).ok_or_else(|| {
        ErrorBuatBarang::PesanTidakValid(
            "Isi satuan dasar terlalu besar (melebihi batas penyimpanan).".to_owned(),
        )
    })
}

/// Mengurai teks isi satuan dasar bulat: kosong, bukan angka, `<= 0`, atau overflow `x 1000` ditolak.
pub(crate) fn urai_isi_utuh_teks(teks: &str) -> Result<(i64, i64), ErrorBuatBarang> {
    let bersih = teks.trim();
    if bersih.is_empty() {
        return Err(ErrorBuatBarang::PesanTidakValid(
            "Isi satuan dasar harus lebih dari 0.".to_owned(),
        ));
    }
    let isi_utuh = bersih.parse::<i64>().map_err(|_| {
        ErrorBuatBarang::PesanTidakValid(
            "Isi satuan dasar harus berupa angka bulat yang valid dan tidak terlalu besar."
                .to_owned(),
        )
    })?;
    let conversion_milli = validasi_isi_utuh_ke_milli(isi_utuh)?;
    Ok((isi_utuh, conversion_milli))
}

/// Memvalidasi harga jual bulat rupiah (`> 0`).
pub(crate) fn validasi_harga_jual_rp(harga: i64, label: &str) -> Result<i64, ErrorBuatBarang> {
    if harga <= 0 {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "{label} wajib lebih dari Rp 0."
        )));
    }
    Ok(harga)
}

/// Mengurai teks harga jual rupiah dari form: kosong, bukan angka, overflow, atau `<= 0` ditolak.
pub(crate) fn urai_harga_jual_teks(teks: &str, label: &str) -> Result<i64, ErrorBuatBarang> {
    let bersih = teks.trim();
    if bersih.is_empty() {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "{label} wajib diisi (lebih dari Rp 0)."
        )));
    }
    let harga = bersih.parse::<i64>().map_err(|_| {
        ErrorBuatBarang::PesanTidakValid(format!(
            "{label} harus berupa angka bulat yang valid dan tidak terlalu besar."
        ))
    })?;
    validasi_harga_jual_rp(harga, label)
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
    cek_teks_aman(&body.sku, "Kode barang", 64, true)?;
    cek_teks_aman(&body.name, "Nama barang", 200, true)?;

    let ownership_kind = if body.ownership_kind.is_empty() {
        "milik_sendiri"
    } else {
        match body.ownership_kind.as_str() {
            "milik_sendiri" | "titipan" => body.ownership_kind.as_str(),
            lain => {
                return Err(ErrorBuatBarang::PesanTidakValid(format!(
                    "Jenis kepemilikan barang tidak dikenal: {lain}"
                )));
            }
        }
    };
    cek_teks_aman(&body.primary_location, "Rak utama", 120, false)?;
    cek_teks_aman(&body.backup_location, "Rak cadangan", 120, false)?;

    let expiry_alert_days =
        validasi_hari_pengingat(body.expiry_alert_days.unwrap_or(HARI_PENGINGAT_BAWAAN))?;
    if let Some(bps) = body.max_shrink_bps
        && !(0..=BATAS_MAKS_BPS).contains(&bps)
    {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "Batas susut harus antara 0 sampai {BATAS_MAKS_BPS} bps: {bps}"
        )));
    }
    if body.min_stock_milli < 0 {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "Stok minimum tidak boleh negatif: {}",
            body.min_stock_milli
        )));
    }

    for bc in &body.barcodes {
        cek_teks_aman(bc, "Barcode", 64, true)?;
    }

    let mut jumlah_dasar_aktif = 0usize;
    for unit in &body.units {
        if unit.unit_id.len() != 16 {
            return Err(ErrorBuatBarang::PesanTidakValid(format!(
                "unit_id wajib 16 byte UUID, dapat {} byte",
                unit.unit_id.len()
            )));
        }
        cek_teks_aman(&unit.unit_name, "Nama satuan", 64, true)?;
        if unit.conversion_milli <= 0 {
            return Err(ErrorBuatBarang::PesanTidakValid(format!(
                "Isi satuan dasar wajib lebih dari 0, dapat {}",
                unit.conversion_milli
            )));
        }
        if unit.is_base && unit.conversion_milli != SKALA_MILLI {
            return Err(ErrorBuatBarang::PesanTidakValid(format!(
                "Satuan dasar wajib berisi 1 (1000 perseribu), dapat {}",
                unit.conversion_milli
            )));
        }
        if unit.is_base && unit.active {
            jumlah_dasar_aktif += 1;
            if jumlah_dasar_aktif > 1 {
                return Err(ErrorBuatBarang::PesanTidakValid(
                    "Hanya boleh ada satu satuan dasar aktif per barang.".to_owned(),
                ));
            }
        }
        if let Some(ref bc) = unit.barcode {
            cek_teks_aman(bc, "Barcode satuan", 64, true)?;
        }
        if let Some(harga) = unit.sell_price_rp {
            validasi_harga_jual_rp(harga, "Harga jual")?;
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

/// Masukan untuk menyimpan barang baru, satuan, dan perintah `PRODUCT_CREATE = 23`
/// dalam satu transaksi SQLite lokal.
///
/// Identitas pelaku, waktu kejadian, dan tanggal bisnis **tidak** diterima dari UI;
/// semuanya diambil di `ata-core` dari `TiketAksi<TambahBarang>` dan `SumberJam`.
#[derive(Debug, Clone, PartialEq)]
pub struct InputSimpanBarangBaru {
    pub command_id: [u8; crate::perintah::PANJANG_ID],
    pub catalog_version: u64,
    pub body: crate::perintah::ProductCreateBody,
}

/// Hasil penyimpanan barang baru lokal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilSimpanBarangBaru {
    pub product_id: [u8; crate::perintah::PANJANG_ID],
    pub device_seq: u64,
}

/// Menyimpan `product`, `product_barcode`, `product_unit`, dan perintah `PRODUCT_CREATE = 23`
/// ke `command` (beserta majukan `device_state.next_seq`) dalam **satu transaksi SQLite**.
///
/// Wajib menerima tiket izin sekali pakai `TiketAksi<TambahBarang>` (khusus `Peran::Owner`
/// untuk PR-K2). Tiket diperiksa ulang di dalam transaksi sebelum penulisan dimulai.
/// Jika salah satu langkah gagal, seluruh perubahan dibatalkan otomatis (rollback).
pub fn simpan_barang_baru(
    db: &mut crate::db::Database,
    tiket: crate::otorisasi::TiketAksi<crate::otorisasi::TambahBarang>,
    jam: &dyn crate::ui::SumberJam,
    input: &InputSimpanBarangBaru,
) -> Result<HasilSimpanBarangBaru, ErrorBuatBarang> {
    let occurred_at_ms = jam.sekarang_ms().map_err(|e| {
        ErrorBuatBarang::Otorisasi(crate::otorisasi::ErrorOtorisasi::Sesi(e.to_string()))
    })?;
    let boot_ms = jam.boot_ms().map_err(|e| {
        ErrorBuatBarang::Otorisasi(crate::otorisasi::ErrorOtorisasi::Sesi(e.to_string()))
    })?;
    let business_date = crate::tanggal::tanggal_bisnis_wib_dari_ms(occurred_at_ms);

    let tx = db
        .conn_mut()
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| ErrorBuatBarang::Database(format!("gagal buka transaksi: {e}")))?;

    let state = crate::sesi::baca_device_state(&tx)
        .map_err(|e| ErrorBuatBarang::Database(format!("gagal baca device_state: {e}")))?;

    let hasil = simpan_barang_baru_dalam_tx(
        &tx,
        &tiket,
        &state,
        occurred_at_ms,
        boot_ms,
        business_date,
        input,
    )?;

    tx.commit()
        .map_err(|e| ErrorBuatBarang::Database(format!("gagal commit barang baru: {e}")))?;

    Ok(hasil)
}

/// Menjalankan penyimpanan barang baru (`PRODUCT_CREATE = 23`) di dalam transaksi SQLite yang
/// sudah dibuka pemanggil agar penulisan amplop `harga_beli` write-only ikut atomik.
pub(crate) fn simpan_barang_baru_dalam_tx(
    tx: &rusqlite::Transaction<'_>,
    tiket: &crate::otorisasi::TiketAksi<crate::otorisasi::TambahBarang>,
    state: &crate::sesi::StatePerangkat,
    occurred_at_ms: i64,
    boot_ms: i64,
    business_date: u32,
    input: &InputSimpanBarangBaru,
) -> Result<HasilSimpanBarangBaru, ErrorBuatBarang> {
    let valid = validasi_product_create(&input.body)?;
    let product_id: [u8; crate::perintah::PANJANG_ID] = input
        .body
        .product_id
        .as_slice()
        .try_into()
        .map_err(|_| ErrorBuatBarang::PesanTidakValid("product_id wajib 16 byte".to_owned()))?;
    let actor_user_id = tiket.user_id();

    crate::otorisasi::verifikasi_tiket_tambah_barang_tx(tx, tiket, state, boot_ms)
        .map_err(ErrorBuatBarang::Otorisasi)?;

    let header = crate::perintah::CommandHeader {
        format_version: crate::perintah::VERSI_FORMAT_V1,
        tenant_id: state.tenant_id.to_vec(),
        store_id: state.store_id.to_vec(),
        device_id: state.device_id.to_vec(),
        device_seq: state.next_seq,
        command_id: input.command_id.to_vec(),
        command_type: crate::perintah::CommandType::ProductCreate as i32,
        occurred_at_ms,
        business_date,
        catalog_version: input.catalog_version,
        actor_user_id: actor_user_id.to_vec(),
    };
    let perintah = crate::perintah::buat_perintah(&header, &input.body, state.head_hash)
        .map_err(|e| ErrorBuatBarang::PesanTidakValid(format!("gagal buat perintah: {e}")))?;

    let sku_ada: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM product WHERE sku = ?1 LIMIT 1",
            [&input.body.sku],
            |r| r.get(0),
        )
        .map_or_else(
            |e| {
                if matches!(e, rusqlite::Error::QueryReturnedNoRows) {
                    Ok(None)
                } else {
                    Err(ErrorBuatBarang::Database(format!("gagal periksa SKU: {e}")))
                }
            },
            |v| Ok(Some(v)),
        )?;
    if sku_ada.is_some() {
        return Err(ErrorBuatBarang::PesanTidakValid(format!(
            "SKU '{}' sudah dipakai barang lain. Gunakan SKU lain.",
            input.body.sku
        )));
    }

    tx.execute(
        "INSERT INTO product
         (product_id, sku, name, active, ownership_kind, primary_location, backup_location,
          track_expiry, expiry_alert_days, max_shrink_bps, min_stock_milli)
         VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        (
            &product_id[..],
            &input.body.sku,
            &input.body.name,
            valid.ownership_kind,
            valid.primary_location,
            valid.backup_location,
            i64::from(valid.track_expiry),
            i64::from(valid.expiry_alert_days),
            valid.max_shrink_bps.map(i64::from),
            valid.min_stock_milli,
        ),
    )
    .map_err(|e| {
        if apakah_constraint_unique(&e) {
            if let rusqlite::Error::SqliteFailure(_, Some(ref msg)) = e
                && msg.contains("product.product_id")
            {
                return ErrorBuatBarang::PesanTidakValid(
                    "ID barang sudah dipakai barang lain. Coba simpan ulang.".to_owned(),
                );
            }
            ErrorBuatBarang::PesanTidakValid(format!(
                "SKU '{}' sudah dipakai barang lain. Gunakan SKU lain.",
                input.body.sku
            ))
        } else {
            ErrorBuatBarang::Database(format!("gagal simpan product: {e}"))
        }
    })?;

    for bc in &input.body.barcodes {
        let bc_ada: Option<i64> = tx
            .query_row("SELECT 1 FROM barcode WHERE code = ?1 LIMIT 1", [bc], |r| {
                r.get(0)
            })
            .map_or_else(
                |e| {
                    if matches!(e, rusqlite::Error::QueryReturnedNoRows) {
                        Ok(None)
                    } else {
                        Err(ErrorBuatBarang::Database(format!(
                            "gagal periksa barcode: {e}"
                        )))
                    }
                },
                |v| Ok(Some(v)),
            )?;
        if bc_ada.is_some() {
            return Err(ErrorBuatBarang::PesanTidakValid(format!(
                "Barcode '{bc}' sudah dipakai barang lain. Gunakan barcode lain."
            )));
        }

        tx.execute(
            "INSERT INTO barcode (code, product_id) VALUES (?1, ?2)",
            (bc, &product_id[..]),
        )
        .map_err(|e| {
            if apakah_constraint_unique(&e) {
                ErrorBuatBarang::PesanTidakValid(format!(
                    "Barcode '{bc}' sudah dipakai barang lain. Gunakan barcode lain."
                ))
            } else {
                ErrorBuatBarang::Database(format!("gagal simpan barcode: {e}"))
            }
        })?;
    }

    for unit in &input.body.units {
        tx.execute(
            "INSERT INTO product_unit
             (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp,
              is_base, active, allow_fraction)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            (
                unit.unit_id.as_slice(),
                &product_id[..],
                &unit.unit_name,
                unit.conversion_milli,
                unit.barcode.as_deref(),
                unit.sell_price_rp,
                i64::from(unit.is_base),
                i64::from(unit.active),
                i64::from(unit.allow_fraction),
            ),
        )
        .map_err(|e| {
            if apakah_constraint_unique(&e) {
                let bc = unit.barcode.as_deref().unwrap_or("");
                if !bc.is_empty() {
                    ErrorBuatBarang::PesanTidakValid(format!(
                        "Barcode satuan '{bc}' sudah dipakai. Gunakan barcode lain."
                    ))
                } else {
                    ErrorBuatBarang::PesanTidakValid(
                        "Data satuan sudah ada di daftar. Periksa kembali isian Anda.".to_owned(),
                    )
                }
            } else {
                ErrorBuatBarang::Database(format!("gagal simpan product_unit: {e}"))
            }
        })?;
    }

    crate::sesi::simpan_perintah_dan_majukan_state(
        tx,
        state.next_seq,
        &input.command_id,
        &perintah,
    )
    .map_err(|e| ErrorBuatBarang::Database(format!("gagal antre perintah: {e}")))?;

    Ok(HasilSimpanBarangBaru {
        product_id,
        device_seq: state.next_seq,
    })
}

fn apakah_constraint_unique(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(e, _) if e.code == rusqlite::ErrorCode::ConstraintViolation
    )
}
