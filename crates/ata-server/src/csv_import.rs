//! Parser, validator, dan tipe data impor CSV produk serta stok awal.
//!
//! Mengikuti `docs/Rancangan_Ata_revisi.md` bagian 4.4,
//! `docs/Rancangan_Ata_akuntansi.md` bagian 4 dan 7, serta `ADR-0019`.
//!
//! Catatan keamanan:
//! - Ditulis dengan Rust murni tanpa crate pihak ketiga baru.
//! - Tanpa bilangan pecahan mengambang (float), tanpa `unwrap`/`expect`/`panic`, tanpa `unsafe`.
//! - Memakai batas ukuran file, jumlah baris, panjang baris, dan jumlah error.
//! - Menolak karakter kontrol dan potensi CSV formula injection.

use core::fmt;
use std::collections::HashSet;
use uuid::Uuid;

/// Header CSV baku yang wajib berada di baris 1.
pub const HEADER_CSV_BAKU: &str = "sku,name,barcode,price_rp,opening_qty,opening_unit_cost";

/// Jumlah kolom baku pada setiap baris CSV.
pub const JUMLAH_KOLOM_BAKU: usize = 6;

/// Batas ukuran file CSV maksimal (16 MiB).
pub const MAKS_UKURAN_FILE_BYTE: usize = 16 * 1024 * 1024;

/// Batas jumlah baris data maksimal (tidak termasuk header).
pub const MAKS_BARIS_DATA: usize = 50_000;

/// Batas panjang satu baris mentah maksimal (byte).
pub const MAKS_PANJANG_BARIS_BYTE: usize = 4_096;

/// Batas panjang kolom teks.
pub const MAKS_PANJANG_SKU_CHAR: usize = 64;
pub const MAKS_PANJANG_NAME_CHAR: usize = 200;
pub const MAKS_PANJANG_BARCODE_CHAR: usize = 64;

/// Batas jumlah error baris yang dikumpulkan agar memori laporan tetap terkendali.
pub const MAKS_LAPORAN_ERROR: usize = 500;

/// Batas nilai bilangan bulat skala `10^3` untuk `numeric(18,3)` (18 digit total).
pub const MAKS_QTY_MILLI: i64 = 999_999_999_999_999_999;

/// Batas nilai bilangan bulat skala `10^4` untuk `numeric(18,4)` (18 digit total).
pub const MAKS_COST_E4: i64 = 999_999_999_999_999_999;

/// Satu baris produk valid hasil parsing CSV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarisProdukCsv {
    /// Nomor baris fisik pada file CSV (header = 1, data pertama = 2).
    pub line_no: usize,
    pub sku: String,
    pub name: String,
    pub barcode: Option<String>,
    /// Harga jual satuan dalam bilangan bulat rupiah (`>= 0`).
    pub price_rp: i64,
    /// Stok awal dalam perseribu unit (`>= 0`, disimpan ke `numeric(18,3)`).
    pub opening_qty_milli: i64,
    /// Harga beli satuan stok awal dalam persepuluh ribu rupiah (`>= 0`, disimpan ke `numeric(18,4)`).
    /// `None` berarti "modal belum diisi" sesuai `Rancangan_Ata_akuntansi.md` bagian 4.
    /// Nilai ini INTERNAL akuntansi dan TIDAK PERNAH dikirim ke HP kasir.
    pub opening_unit_cost_e4: Option<i64>,
}

/// Laporan kesalahan pada satu baris CSV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorBarisCsv {
    /// Nomor baris fisik pada file CSV (header = 1, data pertama = 2).
    pub line_no: usize,
    pub pesan: String,
}

impl fmt::Display for ErrorBarisCsv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "baris {}: {}", self.line_no, self.pesan)
    }
}

/// Ringkasan hasil impor CSV yang berhasil di-commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilImporCsv {
    pub total_baris: usize,
    pub produk_baru: usize,
    pub produk_tetap: usize,
    pub barcode_ditambahkan: usize,
    pub harga_ditulis: usize,
    pub stok_awal_dicatat: usize,
    pub stok_awal_dilewati_idempoten: usize,
}

/// Data katalog yang aman dikirim ke perangkat kasir.
/// Secara struktural TIDAK memiliki field harga beli (`unit_cost` / `avg_cost`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemKatalogKasir {
    pub product_id: Uuid,
    pub sku: String,
    pub name: String,
    pub barcodes: Vec<String>,
    pub price_rp: Option<i64>,
}

/// Kesalahan validasi tingkat file atau kumpulan baris CSV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorParseCsv {
    /// File melewati batas ukuran/baris atau encoding/header salah.
    FileTidakValid(String),
    /// Satu atau lebih baris data rusak; seluruh impor ditolak (atomik penuh).
    BarisRusak {
        errors: Vec<ErrorBarisCsv>,
        terpotong: bool,
    },
}

impl fmt::Display for ErrorParseCsv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FileTidakValid(pesan) => write!(f, "file CSV tidak valid: {pesan}"),
            Self::BarisRusak { errors, terpotong } => {
                let mut ringkas = String::from("ditemukan baris CSV rusak:");
                for err in errors {
                    ringkas.push('\n');
                    ringkas.push_str("- ");
                    ringkas.push_str(&err.to_string());
                }
                if *terpotong {
                    ringkas.push_str("\n- ... (laporan error dipotong pada batas maksimal)");
                }
                write!(f, "{ringkas}")
            }
        }
    }
}

impl std::error::Error for ErrorParseCsv {}

/// Membuat ID sumber deterministik untuk pencatatan stok awal per `(tenant, store, product)`.
#[must_use]
pub fn id_sumber_stok_awal(tenant_id: Uuid, store_id: Uuid, product_id: Uuid) -> Uuid {
    let mut material = [0u8; 48];
    material[..16].copy_from_slice(tenant_id.as_bytes());
    material[16..32].copy_from_slice(store_id.as_bytes());
    material[32..48].copy_from_slice(product_id.as_bytes());
    let derived = blake3::derive_key("ata.import.opening.v1", &material);
    let mut id_bytes = [0u8; 16];
    id_bytes.copy_from_slice(&derived[..16]);
    Uuid::from_bytes(id_bytes)
}

/// Memformat `cost_e4` (persepuluh ribu rupiah) menjadi teks desimal 4 angka untuk `numeric(18,4)`.
#[must_use]
pub fn format_cost_e4(nilai: i64) -> String {
    let neg = nilai < 0;
    let abs = nilai.unsigned_abs();
    let bulat = abs / 10_000;
    let pecah = abs % 10_000;
    if neg {
        format!("-{bulat}.{pecah:04}")
    } else {
        format!("{bulat}.{pecah:04}")
    }
}

/// Mem-parse dan memvalidasi seluruh isi CSV produk + stok awal secara atomik.
pub fn parse_csv_produk(bytes: &[u8]) -> Result<Vec<BarisProdukCsv>, ErrorParseCsv> {
    if bytes.is_empty() {
        return Err(ErrorParseCsv::FileTidakValid("file CSV kosong".to_owned()));
    }
    if bytes.len() > MAKS_UKURAN_FILE_BYTE {
        return Err(ErrorParseCsv::FileTidakValid(format!(
            "ukuran file {} byte melebihi batas {} byte",
            bytes.len(),
            MAKS_UKURAN_FILE_BYTE
        )));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(ErrorParseCsv::FileTidakValid(
            "BOM UTF-8 tidak diizinkan; simpan file sebagai UTF-8 tanpa BOM".to_owned(),
        ));
    }

    let teks = std::str::from_utf8(bytes)
        .map_err(|_| ErrorParseCsv::FileTidakValid("encoding file bukan UTF-8 valid".to_owned()))?;

    let mut lines_iter = teks.split('\n').enumerate().peekable();
    let Some((_, header_raw)) = lines_iter.next() else {
        return Err(ErrorParseCsv::FileTidakValid(
            "baris header tidak ditemukan".to_owned(),
        ));
    };
    let header_bersih = strip_trailing_cr(header_raw);
    if header_bersih.len() > MAKS_PANJANG_BARIS_BYTE {
        return Err(ErrorParseCsv::FileTidakValid(format!(
            "baris 1 (header) terlalu panjang (>{MAKS_PANJANG_BARIS_BYTE} byte)"
        )));
    }
    if header_bersih != HEADER_CSV_BAKU {
        return Err(ErrorParseCsv::FileTidakValid(format!(
            "header baris 1 tidak sesuai; diharapkan '{HEADER_CSV_BAKU}'"
        )));
    }

    let mut hasil = Vec::new();
    let mut errors = Vec::new();
    let mut error_terpotong = false;
    let mut sku_terlihat = HashSet::new();
    let mut barcode_terlihat = HashSet::new();
    let mut jumlah_baris_data = 0usize;

    while let Some((idx_nol, raw_line)) = lines_iter.next() {
        let line_no = idx_nol + 1;
        let line = strip_trailing_cr(raw_line);

        // Baris terakhir kosong akibat newline penutup file (POSIX) diabaikan.
        if line.is_empty() && lines_iter.peek().is_none() {
            break;
        }

        jumlah_baris_data = jumlah_baris_data.saturating_add(1);
        if jumlah_baris_data > MAKS_BARIS_DATA {
            return Err(ErrorParseCsv::FileTidakValid(format!(
                "jumlah baris data melebihi batas maksimal {MAKS_BARIS_DATA}"
            )));
        }

        if line.len() > MAKS_PANJANG_BARIS_BYTE {
            catat_error(
                &mut errors,
                &mut error_terpotong,
                line_no,
                format!("panjang baris melebihi batas {MAKS_PANJANG_BARIS_BYTE} byte"),
            );
            continue;
        }

        if line.is_empty() {
            catat_error(
                &mut errors,
                &mut error_terpotong,
                line_no,
                "baris kosong di tengah file tidak diizinkan".to_owned(),
            );
            continue;
        }

        let fields = match pecah_baris_rfc4180(line) {
            Ok(f) => f,
            Err(pesan) => {
                catat_error(&mut errors, &mut error_terpotong, line_no, pesan);
                continue;
            }
        };

        if fields.len() != JUMLAH_KOLOM_BAKU {
            catat_error(
                &mut errors,
                &mut error_terpotong,
                line_no,
                format!(
                    "jumlah kolom {} tidak sesuai (wajib {JUMLAH_KOLOM_BAKU})",
                    fields.len()
                ),
            );
            continue;
        }

        let mut baris_valid = true;

        let sku = match validasi_teks_wajib(&fields[0], "sku", MAKS_PANJANG_SKU_CHAR) {
            Ok(v) => v,
            Err(p) => {
                catat_error(&mut errors, &mut error_terpotong, line_no, p);
                baris_valid = false;
                String::new()
            }
        };

        let name = match validasi_teks_wajib(&fields[1], "name", MAKS_PANJANG_NAME_CHAR) {
            Ok(v) => v,
            Err(p) => {
                catat_error(&mut errors, &mut error_terpotong, line_no, p);
                baris_valid = false;
                String::new()
            }
        };

        let barcode = match validasi_teks_opsional(&fields[2], "barcode", MAKS_PANJANG_BARCODE_CHAR)
        {
            Ok(v) => v,
            Err(p) => {
                catat_error(&mut errors, &mut error_terpotong, line_no, p);
                baris_valid = false;
                None
            }
        };

        let price_rp = match parse_bilangan_bulat_non_negatif(&fields[3], "price_rp") {
            Ok(v) => v,
            Err(p) => {
                catat_error(&mut errors, &mut error_terpotong, line_no, p);
                baris_valid = false;
                0
            }
        };

        let opening_qty_milli =
            match parse_desimal_tetap_opsional(&fields[4], "opening_qty", 3, MAKS_QTY_MILLI) {
                Ok(v) => v.unwrap_or(0),
                Err(p) => {
                    catat_error(&mut errors, &mut error_terpotong, line_no, p);
                    baris_valid = false;
                    0
                }
            };

        let opening_unit_cost_e4 =
            match parse_desimal_tetap_opsional(&fields[5], "opening_unit_cost", 4, MAKS_COST_E4) {
                Ok(v) => v,
                Err(p) => {
                    catat_error(&mut errors, &mut error_terpotong, line_no, p);
                    baris_valid = false;
                    None
                }
            };

        if !sku.is_empty() && !sku_terlihat.insert(sku.clone()) {
            catat_error(
                &mut errors,
                &mut error_terpotong,
                line_no,
                format!("duplikat sku '{sku}' di dalam file CSV"),
            );
            baris_valid = false;
        }

        if let Some(ref bc) = barcode
            && !barcode_terlihat.insert(bc.clone())
        {
            catat_error(
                &mut errors,
                &mut error_terpotong,
                line_no,
                format!("duplikat barcode '{bc}' di dalam file CSV"),
            );
            baris_valid = false;
        }

        if baris_valid {
            hasil.push(BarisProdukCsv {
                line_no,
                sku,
                name,
                barcode,
                price_rp,
                opening_qty_milli,
                opening_unit_cost_e4,
            });
        }
    }

    if !errors.is_empty() {
        return Err(ErrorParseCsv::BarisRusak {
            errors,
            terpotong: error_terpotong,
        });
    }

    if hasil.is_empty() {
        return Err(ErrorParseCsv::FileTidakValid(
            "file CSV hanya berisi header tanpa baris data".to_owned(),
        ));
    }

    Ok(hasil)
}

fn catat_error(
    errors: &mut Vec<ErrorBarisCsv>,
    terpotong: &mut bool,
    line_no: usize,
    pesan: String,
) {
    if errors.len() < MAKS_LAPORAN_ERROR {
        errors.push(ErrorBarisCsv { line_no, pesan });
    } else {
        *terpotong = true;
    }
}

fn strip_trailing_cr(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

/// Memecah satu baris CSV mengikuti aturan RFC 4180 secara ketat.
fn pecah_baris_rfc4180(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::with_capacity(JUMLAH_KOLOM_BAKU);
    let mut chars = line.chars().peekable();

    loop {
        if fields.len() > JUMLAH_KOLOM_BAKU {
            return Err(format!(
                "jumlah kolom melebihi batas maksimal {JUMLAH_KOLOM_BAKU}"
            ));
        }

        let mut field = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            let mut tertutup = false;
            while let Some(c) = chars.next() {
                if c == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        tertutup = true;
                        break;
                    }
                } else {
                    field.push(c);
                }
            }
            if !tertutup {
                return Err("tanda kutip ganda tidak ditutup".to_owned());
            }
            match chars.peek() {
                Some(',') => {
                    chars.next();
                    fields.push(field);
                }
                None => {
                    fields.push(field);
                    break;
                }
                Some(_) => {
                    return Err("karakter liar setelah tanda kutip penutup".to_owned());
                }
            }
        } else {
            let mut ada_koma = false;
            for c in chars.by_ref() {
                if c == ',' {
                    ada_koma = true;
                    break;
                }
                if c == '"' {
                    return Err("tanda kutip ganda tidak diizinkan di kolom tanpa kutip".to_owned());
                }
                field.push(c);
            }
            fields.push(field);
            if !ada_koma {
                break;
            }
        }
    }

    Ok(fields)
}

fn cek_aman_teks(nilai: &str, nama_kolom: &str, maks_char: usize) -> Result<String, String> {
    if nilai.chars().any(char::is_control) {
        return Err(format!(
            "kolom '{nama_kolom}' mengandung karakter kontrol yang tidak diizinkan"
        ));
    }

    let trimmed = nilai.trim();
    if trimmed.is_empty() {
        return Err(format!("kolom '{nama_kolom}' tidak boleh kosong"));
    }

    if trimmed.chars().count() > maks_char {
        return Err(format!(
            "kolom '{nama_kolom}' melebihi batas {maks_char} karakter"
        ));
    }

    if let Some(first) = trimmed.chars().next()
        && matches!(first, '=' | '+' | '-' | '@' | '\t' | '\r')
    {
        return Err(format!(
            "kolom '{nama_kolom}' tidak boleh diawali karakter '{first}' (pencegahan CSV injection)"
        ));
    }

    Ok(trimmed.to_owned())
}

fn validasi_teks_wajib(nilai: &str, nama_kolom: &str, maks_char: usize) -> Result<String, String> {
    cek_aman_teks(nilai, nama_kolom, maks_char)
}

fn validasi_teks_opsional(
    nilai: &str,
    nama_kolom: &str,
    maks_char: usize,
) -> Result<Option<String>, String> {
    if nilai.is_empty() {
        return Ok(None);
    }
    if nilai.chars().any(char::is_control) {
        return Err(format!(
            "kolom '{nama_kolom}' mengandung karakter kontrol yang tidak diizinkan"
        ));
    }
    if nilai.trim().is_empty() {
        return Err(format!(
            "kolom '{nama_kolom}' tidak boleh hanya berisi spasi"
        ));
    }
    cek_aman_teks(nilai, nama_kolom, maks_char).map(Some)
}

fn parse_bilangan_bulat_non_negatif(raw: &str, nama_kolom: &str) -> Result<i64, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(format!("kolom '{nama_kolom}' wajib diisi"));
    }
    if s.starts_with('-') {
        return Err(format!("kolom '{nama_kolom}' tidak boleh negatif"));
    }
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "kolom '{nama_kolom}' harus berupa bilangan bulat tanpa desimal/pemisah"
        ));
    }
    s.parse::<i64>()
        .map_err(|_| format!("kolom '{nama_kolom}' melebihi batas angka i64"))
}

/// Mem-parse angka desimal tetap non-negatif menjadi bilangan bulat berskala `10^skala`
/// tanpa menggunakan bilangan pecahan mengambang (float).
fn parse_desimal_tetap_opsional(
    raw: &str,
    nama_kolom: &str,
    skala: u32,
    batas_maks: i64,
) -> Result<Option<i64>, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(None);
    }
    if s.starts_with('-') {
        return Err(format!("kolom '{nama_kolom}' tidak boleh negatif"));
    }

    let (bagian_bulat, bagian_pecah) = match s.split_once('.') {
        Some((b, p)) => (b, p),
        None => (s, ""),
    };

    if bagian_bulat.is_empty() || !bagian_bulat.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("kolom '{nama_kolom}' bukan angka yang valid"));
    }
    if s.contains('.')
        && (bagian_pecah.is_empty() || !bagian_pecah.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(format!("kolom '{nama_kolom}' memiliki pecahan tidak valid"));
    }
    if bagian_pecah.len() > skala as usize {
        return Err(format!(
            "kolom '{nama_kolom}' maksimal {skala} angka di belakang titik"
        ));
    }

    let faktor = 10i64
        .checked_pow(skala)
        .ok_or_else(|| format!("skala '{nama_kolom}' tidak valid"))?;

    let bulat = bagian_bulat
        .parse::<i64>()
        .map_err(|_| format!("kolom '{nama_kolom}' melebihi batas angka"))?;
    let mut nilai = bulat
        .checked_mul(faktor)
        .ok_or_else(|| format!("kolom '{nama_kolom}' melebihi batas angka"))?;

    if !bagian_pecah.is_empty() {
        let mut pecah_val = bagian_pecah
            .parse::<i64>()
            .map_err(|_| format!("kolom '{nama_kolom}' memiliki pecahan terlalu besar"))?;
        let sisa_digit = skala.saturating_sub(bagian_pecah.len() as u32);
        let pengali = 10i64
            .checked_pow(sisa_digit)
            .ok_or_else(|| format!("skala pecahan '{nama_kolom}' tidak valid"))?;
        pecah_val = pecah_val
            .checked_mul(pengali)
            .ok_or_else(|| format!("pecahan '{nama_kolom}' melebihi batas angka"))?;
        nilai = nilai
            .checked_add(pecah_val)
            .ok_or_else(|| format!("kolom '{nama_kolom}' melebihi batas angka"))?;
    }

    if nilai > batas_maks {
        return Err(format!(
            "kolom '{nama_kolom}' melebihi batas penyimpanan database"
        ));
    }

    Ok(Some(nilai))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_csv_valid_dengan_kutip_dan_crlf() {
        let csv = concat!(
            "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\r\n",
            "SKU-001,\"Gula Pasir, 1kg\",8991234567890,15000,10.5,12500.2500\r\n",
            "SKU-002,\"Kopi \"\"Hitam\"\"\",,5000,2,\r\n",
            "SKU-003,Air Mineral,8990000000001,4000,,\r\n",
        );

        let rows = parse_csv_produk(csv.as_bytes()).expect("CSV valid harus lolos");
        assert_eq!(rows.len(), 3);

        assert_eq!(rows[0].line_no, 2);
        assert_eq!(rows[0].sku, "SKU-001");
        assert_eq!(rows[0].name, "Gula Pasir, 1kg");
        assert_eq!(rows[0].barcode.as_deref(), Some("8991234567890"));
        assert_eq!(rows[0].price_rp, 15_000);
        assert_eq!(rows[0].opening_qty_milli, 10_500);
        assert_eq!(rows[0].opening_unit_cost_e4, Some(125_002_500));

        assert_eq!(rows[1].line_no, 3);
        assert_eq!(rows[1].name, "Kopi \"Hitam\"");
        assert_eq!(rows[1].barcode, None);
        assert_eq!(rows[1].opening_qty_milli, 2_000);
        assert_eq!(rows[1].opening_unit_cost_e4, None);

        assert_eq!(rows[2].line_no, 4);
        assert_eq!(rows[2].opening_qty_milli, 0);
        assert_eq!(rows[2].opening_unit_cost_e4, None);
    }

    #[test]
    fn tolak_bom_dan_header_salah() {
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(HEADER_CSV_BAKU.as_bytes());
        assert!(matches!(
            parse_csv_produk(&with_bom),
            Err(ErrorParseCsv::FileTidakValid(_))
        ));

        let salah_header = b"sku,nama,barcode,price_rp,opening_qty,opening_unit_cost\n";
        assert!(matches!(
            parse_csv_produk(salah_header),
            Err(ErrorParseCsv::FileTidakValid(_))
        ));

        assert!(matches!(
            parse_csv_produk(b""),
            Err(ErrorParseCsv::FileTidakValid(_))
        ));
    }

    #[test]
    fn tolak_baris_rusak_dengan_nomor_baris_tepat() {
        let csv = concat!(
            "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\n",
            "SKU-OK,Barang Bagus,111,1000,1,500\n",
            "SKU-NEG,Harga Negatif,222,-100,1,500\n",
            "SKU-DEC,Harga Desimal,333,1000.5,1,500\n",
            "SKU-INJ,=SUM(A1:A2),444,1000,1,500\n",
            "SKU-QTY,Qty Kebanyakan Desimal,555,1000,1.2345,500\n",
            "SKU-COST,Cost Kebanyakan Desimal,666,1000,1,10.12345\n",
            "SKU-QUOTE,\"Belum ditutup,777,1000,1,500\n",
            "SKU-OK,Duplikat SKU,888,2000,1,500\n",
            "SKU-BC,Duplikat Barcode,111,2000,1,500\n",
            "SKU-CTL,Ada\0Null,999,2000,1,500\n",
        );

        let err = parse_csv_produk(csv.as_bytes()).expect_err("CSV rusak wajib ditolak");
        let ErrorParseCsv::BarisRusak { errors, terpotong } = err else {
            panic!("diharapkan BarisRusak");
        };
        assert!(!terpotong);

        let line_nos: Vec<usize> = errors.iter().map(|e| e.line_no).collect();
        for wajib in [3usize, 4, 5, 6, 7, 8, 9, 10, 11] {
            assert!(
                line_nos.contains(&wajib),
                "baris {wajib} harus dilaporkan, didapat: {errors:?}"
            );
        }
        assert!(!line_nos.contains(&2), "baris 2 valid tidak boleh ditolak");
    }

    #[test]
    fn tolak_baris_dan_file_terlalu_besar() {
        let panjang = "A".repeat(MAKS_PANJANG_BARIS_BYTE + 10);
        let csv = format!("{HEADER_CSV_BAKU}\n{panjang},Nama,,1000,0,\n");
        let err = parse_csv_produk(csv.as_bytes()).expect_err("baris terlalu panjang harus gagal");
        match err {
            ErrorParseCsv::BarisRusak { errors, .. } => {
                assert_eq!(errors[0].line_no, 2);
            }
            _ => panic!("diharapkan BarisRusak pada baris 2"),
        }

        let mut terlalu_banyak_baris = format!("{HEADER_CSV_BAKU}\n");
        for i in 0..=MAKS_BARIS_DATA {
            terlalu_banyak_baris.push_str(&format!("S{i},B,,100,0,\n"));
        }
        assert!(matches!(
            parse_csv_produk(terlalu_banyak_baris.as_bytes()),
            Err(ErrorParseCsv::FileTidakValid(_))
        ));

        let terlalu_besar = vec![b'a'; MAKS_UKURAN_FILE_BYTE + 1];
        assert!(matches!(
            parse_csv_produk(&terlalu_besar),
            Err(ErrorParseCsv::FileTidakValid(_))
        ));
    }

    #[test]
    fn format_cost_dan_id_sumber_deterministik() {
        assert_eq!(format_cost_e4(0), "0.0000");
        assert_eq!(format_cost_e4(125_002_500), "12500.2500");
        assert_eq!(format_cost_e4(5), "0.0005");

        let t = Uuid::nil();
        let s = Uuid::from_u128(1);
        let p = Uuid::from_u128(2);
        let a = id_sumber_stok_awal(t, s, p);
        let b = id_sumber_stok_awal(t, s, p);
        assert_eq!(a, b);
        assert_ne!(a, id_sumber_stok_awal(t, s, Uuid::from_u128(3)));
    }
}
