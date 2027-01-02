//! Dukungan `ata-core` untuk keselarasan penuh layar Barang & Tambah Barang (`ata-pos-ultimate-v10.html`):
//! - Perhitungan dan validasi `Expired Awal` (`MM/YYYY`, `+3 Bln`, `+6 Bln`, `+1 Thn`).
//! - Daftar `Paket Sembako` **tanpa harga** (owner memilih dan mengisi harga sendiri).
//! - Template CSV, pratinjau per baris dengan status valid/error, dan impor atomik semua-atau-tidak-sama-sekali
//!   yang mendukung satuan bertingkat dan stok awal.
//! - Ringkasan dan filter layar Barang (`Aktif`, `Tipis`, `Exp`, `Arsip`).

use std::collections::BTreeSet;

use rusqlite::{OptionalExtension, params};

use crate::barang_katalog::{ErrorBarangKatalog, buat_sku_pendek_acak};
use crate::buat_barang::cek_teks_aman;
use crate::db::Database;
use crate::id_uuid::buat_uuid_v7_baru;
use crate::otorisasi::{TambahBarang, TiketAksi};
use crate::perintah::PANJANG_ID;

/// Header template CSV resmi yang mendukung satuan bertingkat, stok awal, expired, dan modal opsional.
pub const HEADER_TEMPLATE_CSV_V10: &str = "sku,nama,kategori,satuan_dasar,harga_eceran,harga_grosir,barcode,stok_awal,satuan_tambahan,isi_konversi,harga_satuan_tambahan,expired_awal,harga_beli";

/// Filter tersegmentasi pada layar Kelola Barang (`Aktif`, `Tipis`, `Exp`, `Arsip`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterBarangV10 {
    Aktif,
    Tipis,
    Exp,
    Arsip,
}

/// Jumlah item untuk tiap segmen filter pada layar Barang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingkasanFilterBarang {
    pub aktif: u32,
    pub tipis: u32,
    pub exp: u32,
    pub arsip: u32,
}

/// Satu item katalog awal `Paket Sembako` (**tanpa harga**).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemPaketSembako {
    pub kode: &'static str,
    pub nama: &'static str,
    pub satuan_dasar: &'static str,
    pub kategori: &'static str,
    pub avatar_simbol: &'static str,
}

/// Hasil pratinjau satu baris CSV sebelum owner menekan Konfirmasi Impor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarisPratinjauCsvV10 {
    pub nomor_baris: u32,
    pub sku: String,
    pub nama: String,
    pub kategori: String,
    pub satuan_dasar: String,
    pub harga_eceran_rp: i64,
    pub harga_grosir_rp: Option<i64>,
    pub barcode: String,
    pub stok_awal_milli: i64,
    pub satuan_tambahan: String,
    pub isi_konversi_milli: i64,
    pub harga_satuan_tambahan_rp: Option<i64>,
    pub expired_awal: String,
    pub ada_harga_beli: bool,
    pub valid: bool,
    pub pesan_status: String,
}

/// Hasil impor atomik CSV v10.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilImporCsvV10 {
    pub jumlah_diimpor: u32,
    pub pesan_peringatan_hapus: String,
}

/// Daftar template `Paket Sembako` **tanpa harga** (bukan data contoh; owner wajib isi harga sendiri).
#[must_use]
pub fn daftar_paket_sembako_tanpa_harga() -> Vec<ItemPaketSembako> {
    vec![
        ItemPaketSembako {
            kode: "beras",
            nama: "Beras",
            satuan_dasar: "Kg",
            kategori: "Sembako",
            avatar_simbol: "🌾",
        },
        ItemPaketSembako {
            kode: "gula",
            nama: "Gula Pasir",
            satuan_dasar: "Kg",
            kategori: "Sembako",
            avatar_simbol: "🧂",
        },
        ItemPaketSembako {
            kode: "minyak",
            nama: "Minyak Goreng",
            satuan_dasar: "Liter",
            kategori: "Sembako",
            avatar_simbol: "🛢",
        },
        ItemPaketSembako {
            kode: "telur",
            nama: "Telur Ayam",
            satuan_dasar: "Kg",
            kategori: "Sembako",
            avatar_simbol: "🥚",
        },
        ItemPaketSembako {
            kode: "tepung",
            nama: "Tepung Terigu",
            satuan_dasar: "Kg",
            kategori: "Sembako",
            avatar_simbol: "📦",
        },
        ItemPaketSembako {
            kode: "mi_instan",
            nama: "Mi Instan",
            satuan_dasar: "Bungkus",
            kategori: "Makanan",
            avatar_simbol: "🍜",
        },
        ItemPaketSembako {
            kode: "kecap",
            nama: "Kecap Manis",
            satuan_dasar: "Botol",
            kategori: "Bumbu",
            avatar_simbol: "🧴",
        },
        ItemPaketSembako {
            kode: "garam",
            nama: "Garam",
            satuan_dasar: "Bungkus",
            kategori: "Bumbu",
            avatar_simbol: "🧂",
        },
        ItemPaketSembako {
            kode: "kopi",
            nama: "Kopi Sachet",
            satuan_dasar: "Sachet",
            kategori: "Minuman",
            avatar_simbol: "☕",
        },
        ItemPaketSembako {
            kode: "teh",
            nama: "Teh Celup",
            satuan_dasar: "Box",
            kategori: "Minuman",
            avatar_simbol: "🍵",
        },
    ]
}

/// Konversi timestamp epoch milidetik ke `(tahun, bulan 1..=12)` UTC memakai algoritma integer.
fn tahun_bulan_dari_ms(epoch_ms: i64) -> (i32, u32) {
    let days = epoch_ms.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let tahun = if m <= 2 { y + 1 } else { y };
    (tahun as i32, m)
}

/// Menghitung `MM/YYYY` untuk `+3 Bln`, `+6 Bln`, atau `+1 Thn` sepenuhnya di Rust.
#[must_use]
pub fn tambah_bulan_expired_awal(sekarang_ms: i64, tambah_bulan: i32) -> String {
    let (tahun, bulan) = tahun_bulan_dari_ms(sekarang_ms);
    let total = tahun * 12 + (bulan as i32 - 1) + tambah_bulan;
    let thn_baru = total.div_euclid(12);
    let bln_baru = total.rem_euclid(12) + 1;
    format!("{bln_baru:02}/{thn_baru:04}")
}

/// Memvalidasi format `Expired Awal` opsional (`""` atau `"MM/YYYY"`).
pub fn validasi_expired_awal(raw: &str) -> Result<String, ErrorBarangKatalog> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(String::new());
    }
    let Some((mm_s, yyyy_s)) = t.split_once('/') else {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Format Expired Awal harus MM/YYYY (contoh: 12/2027).".to_owned(),
        ));
    };
    let mm: u32 = mm_s.parse().map_err(|_| {
        ErrorBarangKatalog::MasukanTidakValid("Bulan Expired Awal tidak valid.".to_owned())
    })?;
    let yyyy: u32 = yyyy_s.parse().map_err(|_| {
        ErrorBarangKatalog::MasukanTidakValid("Tahun Expired Awal tidak valid.".to_owned())
    })?;
    if !(1..=12).contains(&mm) || !(2020..=2100).contains(&yyyy) {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Bulan harus 01-12 dan tahun 2020-2100.".to_owned(),
        ));
    }
    Ok(format!("{mm:02}/{yyyy:04}"))
}

/// Mengembalikan isi file template CSV v10 untuk diunduh melalui pemilih file Android.
#[must_use]
pub fn template_csv_katalog_v10() -> String {
    format!("{HEADER_TEMPLATE_CSV_V10}\n")
}

fn urai_i64_opsional(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.replace(['.', ','], "").parse::<i64>().ok()
}

/// Mengurai dan memvalidasi CSV per baris untuk ditampilkan pada **pratinjau** tanpa mengubah DB.
pub fn pratinjau_csv_katalog_v10(
    db: &Database,
    teks_csv: &str,
) -> Result<Vec<BarisPratinjauCsvV10>, ErrorBarangKatalog> {
    let mut hasil = Vec::new();
    let mut sku_terlihat = BTreeSet::new();
    let mut bc_terlihat = BTreeSet::new();

    for (idx, line) in teks_csv.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if idx == 0 && trimmed.to_ascii_lowercase().starts_with("sku,") {
            continue;
        }
        let kol: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        let nomor_baris = (idx + 1) as u32;
        let sku = kol.first().copied().unwrap_or("").to_owned();
        let nama = kol.get(1).copied().unwrap_or("").to_owned();
        let kategori = kol.get(2).copied().unwrap_or("Umum").to_owned();
        let satuan_dasar = kol.get(3).copied().unwrap_or("Pcs").to_owned();
        let harga_eceran_rp = urai_i64_opsional(kol.get(4).copied().unwrap_or("")).unwrap_or(0);
        let harga_grosir_rp = urai_i64_opsional(kol.get(5).copied().unwrap_or(""));
        let barcode = kol.get(6).copied().unwrap_or("").to_owned();
        let stok_awal = urai_i64_opsional(kol.get(7).copied().unwrap_or("")).unwrap_or(0);
        let satuan_tambahan = kol.get(8).copied().unwrap_or("").to_owned();
        let isi_konv = urai_i64_opsional(kol.get(9).copied().unwrap_or("")).unwrap_or(0);
        let harga_tambahan = urai_i64_opsional(kol.get(10).copied().unwrap_or(""));
        let exp_raw = kol.get(11).copied().unwrap_or("");
        let ada_harga_beli = !kol.get(12).copied().unwrap_or("").is_empty();

        let mut error_pesan = Vec::new();
        if let Err(e) = cek_teks_aman(&nama, "nama barang", 120, true) {
            error_pesan.push(e.to_string());
        }
        if harga_eceran_rp <= 0 {
            error_pesan.push("harga eceran wajib > 0".to_owned());
        }
        if stok_awal < 0 {
            error_pesan.push("stok awal tidak boleh negatif".to_owned());
        }
        if !satuan_tambahan.is_empty() && isi_konv <= 0 {
            error_pesan.push("isi konversi satuan tambahan wajib > 0".to_owned());
        }
        let expired_awal = match validasi_expired_awal(exp_raw) {
            Ok(v) => v,
            Err(e) => {
                error_pesan.push(e.to_string());
                String::new()
            }
        };
        if !sku.is_empty() {
            if !sku_terlihat.insert(sku.to_ascii_lowercase()) {
                error_pesan.push("SKU dobel di file CSV".to_owned());
            }
            let ada: Option<i64> = db
                .conn()
                .query_row(
                    "SELECT 1 FROM product WHERE lower(sku) = lower(?1)",
                    [&sku],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
            if ada.is_some() {
                error_pesan.push("SKU sudah ada di katalog".to_owned());
            }
        }
        if !barcode.is_empty() {
            if !bc_terlihat.insert(barcode.clone()) {
                error_pesan.push("barcode dobel di file CSV".to_owned());
            }
            let ada: Option<i64> = db
                .conn()
                .query_row(
                    "SELECT 1 FROM product_unit WHERE barcode = ?1",
                    [&barcode],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
            if ada.is_some() {
                error_pesan.push("barcode sudah dipakai".to_owned());
            }
        }

        let valid = error_pesan.is_empty();
        let pesan_status = if valid {
            "Siap impor".to_owned()
        } else {
            error_pesan.join("; ")
        };

        hasil.push(BarisPratinjauCsvV10 {
            nomor_baris,
            sku,
            nama,
            kategori,
            satuan_dasar,
            harga_eceran_rp,
            harga_grosir_rp,
            barcode,
            stok_awal_milli: stok_awal.saturating_mul(1000),
            satuan_tambahan,
            isi_konversi_milli: isi_konv.saturating_mul(1000),
            harga_satuan_tambahan_rp: harga_tambahan,
            expired_awal,
            ada_harga_beli,
            valid,
            pesan_status,
        });
    }
    Ok(hasil)
}

/// Mengimpor baris CSV yang dicentang secara **semua-atau-tidak-sama-sekali** (atomik).
/// Jika satu saja baris terpilih tidak valid, seluruh transaksi dibatalkan.
pub fn impor_csv_v10_atomik(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    sekarang_ms: i64,
    teks_csv: &str,
    nomor_baris_dipilih: &[u32],
) -> Result<HasilImporCsvV10, ErrorBarangKatalog> {
    let preview = pratinjau_csv_katalog_v10(db, teks_csv)?;
    let set_pilih: BTreeSet<u32> = nomor_baris_dipilih.iter().copied().collect();
    let terpilih: Vec<BarisPratinjauCsvV10> = preview
        .into_iter()
        .filter(|b| set_pilih.contains(&b.nomor_baris))
        .collect();
    if terpilih.is_empty() {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Pilih minimal satu baris CSV untuk diimpor.".to_owned(),
        ));
    }
    if let Some(rusak) = terpilih.iter().find(|b| !b.valid) {
        return Err(ErrorBarangKatalog::MasukanTidakValid(format!(
            "Baris {} tidak valid: {}. Impor dibatalkan (semua-atau-tidak-sama-sekali).",
            rusak.nomor_baris, rusak.pesan_status
        )));
    }

    let actor_id = tiket.user_id();
    let mut ada_modal = false;
    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;

    for b in &terpilih {
        ada_modal |= b.ada_harga_beli;
        let pid: [u8; PANJANG_ID] = buat_uuid_v7_baru(sekarang_ms)
            .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
        let uid_base: [u8; PANJANG_ID] = buat_uuid_v7_baru(sekarang_ms)
            .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
        let sku_final = if b.sku.is_empty() {
            buat_sku_pendek_acak()?
        } else {
            b.sku.clone()
        };
        tx.execute(
            "INSERT INTO product (product_id, sku, name, category, avatar_symbol, active, expired_awal, local_pending_sync)
             VALUES (?1, ?2, ?3, ?4, '📦', 1, ?5, 1)",
            params![&pid[..], sku_final, b.nama, b.kategori, b.expired_awal],
        )
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;

        let bc_opt = if b.barcode.is_empty() {
            None
        } else {
            Some(b.barcode.as_str())
        };
        tx.execute(
            "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, wholesale_price_rp, is_base, active, allow_fraction, local_pending_sync)
             VALUES (?1, ?2, ?3, 1000, ?4, ?5, ?6, 1, 1, 0, 1)",
            params![&uid_base[..], &pid[..], b.satuan_dasar, bc_opt, b.harga_eceran_rp, b.harga_grosir_rp],
        )
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;

        if !b.satuan_tambahan.is_empty() && b.isi_konversi_milli > 0 {
            let uid_ext: [u8; PANJANG_ID] = buat_uuid_v7_baru(sekarang_ms)
                .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
            let h_ext = b.harga_satuan_tambahan_rp.unwrap_or_else(|| {
                b.harga_eceran_rp
                    .saturating_mul(b.isi_konversi_milli / 1000)
            });
            tx.execute(
                "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, wholesale_price_rp, is_base, active, allow_fraction, local_pending_sync)
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5, NULL, 0, 1, 0, 1)",
                params![&uid_ext[..], &pid[..], b.satuan_tambahan, b.isi_konversi_milli, h_ext],
            )
            .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
        }

        if b.stok_awal_milli > 0 {
            let prev: [u8; 32] = tx
                .query_row(
                    "SELECT row_hash FROM stock_ledger ORDER BY id DESC LIMIT 1",
                    [],
                    |r| r.get::<_, Vec<u8>>(0),
                )
                .optional()
                .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?
                .and_then(|v| v.try_into().ok())
                .unwrap_or([0u8; 32]);
            let mut h = blake3::Hasher::new();
            h.update(b"ata-stock-ledger-v1");
            h.update(&prev);
            h.update(&pid);
            h.update(&b.stok_awal_milli.to_le_bytes());
            h.update(&sekarang_ms.to_le_bytes());
            let row_hash = *h.finalize().as_bytes();
            tx.execute(
                "INSERT INTO stock_ledger (product_id, delta_milli, reason_kind, note, actor_user_id, created_at_ms, prev_hash, row_hash)
                 VALUES (?1, ?2, 'opening', 'Impor CSV', ?3, ?4, ?5, ?6)",
                params![&pid[..], b.stok_awal_milli, &actor_id[..], sekarang_ms, &prev[..], &row_hash[..]],
            )
            .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
        }
    }

    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;

    let pesan = if ada_modal {
        "Segera hapus file CSV impor dari perangkat karena memuat data modal.".to_owned()
    } else {
        "Disarankan menghapus file CSV impor bila sudah tidak diperlukan.".to_owned()
    };
    Ok(HasilImporCsvV10 {
        jumlah_diimpor: terpilih.len() as u32,
        pesan_peringatan_hapus: pesan,
    })
}

/// Menghitung jumlah barang untuk tiap segmen filter (`Aktif`, `Tipis`, `Exp`, `Arsip`).
pub fn ringkasan_filter_barang(db: &Database) -> Result<RingkasanFilterBarang, ErrorBarangKatalog> {
    let aktif: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM product WHERE active = 1", [], |r| {
            r.get(0)
        })
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
    let arsip: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM product WHERE active = 0", [], |r| {
            r.get(0)
        })
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
    let exp: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM product WHERE active = 1 AND expired_awal != ''",
            [],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
    let tipis: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM product p
             WHERE p.active = 1 AND p.min_stock_milli > 0
               AND COALESCE((SELECT SUM(s.delta_milli) FROM stock_ledger s WHERE s.product_id = p.product_id), 0) <= p.min_stock_milli",
            [],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
    Ok(RingkasanFilterBarang {
        aktif: aktif.max(0) as u32,
        tipis: tipis.max(0) as u32,
        exp: exp.max(0) as u32,
        arsip: arsip.max(0) as u32,
    })
}

/// Mengembalikan daftar `product_id` yang cocok dengan filter (`Aktif`, `Tipis`, `Exp`, `Arsip`).
pub fn daftar_id_barang_terfilter(
    db: &Database,
    filter: FilterBarangV10,
) -> Result<Vec<[u8; PANJANG_ID]>, ErrorBarangKatalog> {
    let sql = match filter {
        FilterBarangV10::Aktif => "SELECT product_id FROM product WHERE active = 1 ORDER BY name ASC",
        FilterBarangV10::Arsip => "SELECT product_id FROM product WHERE active = 0 ORDER BY name ASC",
        FilterBarangV10::Exp => {
            "SELECT product_id FROM product WHERE active = 1 AND expired_awal != '' ORDER BY expired_awal ASC, name ASC"
        }
        FilterBarangV10::Tipis => {
            "SELECT p.product_id FROM product p
             WHERE p.active = 1 AND p.min_stock_milli > 0
               AND COALESCE((SELECT SUM(s.delta_milli) FROM stock_ledger s WHERE s.product_id = p.product_id), 0) <= p.min_stock_milli
             ORDER BY p.name ASC"
        }
    };
    let mut stmt = db
        .conn()
        .prepare(sql)
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, Vec<u8>>(0))
        .map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
    let mut out = Vec::new();
    for r in rows {
        let v = r.map_err(|e| ErrorBarangKatalog::Database(e.to_string()))?;
        let id: [u8; PANJANG_ID] = v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang product_id rusak".to_owned()))?;
        out.push(id);
    }
    Ok(out)
}
