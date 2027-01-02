//! Katalog barang PR 1a: sumber tunggal di `ata-core` untuk satuan baku,
//! pembuatan SKU pendek acak (`ADR-0051`), deteksi dobel (SKU/barcode tolak,
//! nama sama minta konfirmasi), pencarian lokal, dan penyimpanan barang
//! sederhana beserta amplop `harga_beli` *write-only*.
//!
//! Seluruh validasi, penguraian angka rupiah, pembuatan ID/SKU, pemeriksaan duplikat,
//! nilai bawaan, otorisasi Owner + PIN/sesi (`ADR-0050`), dan pesan sukses/peringatan
//! dilakukan di modul ini sehingga UI Android hanya merender.

use core::fmt;

use crate::buat_barang::{InputSimpanBarangBaru, cek_teks_aman, urai_harga_jual_teks};
use crate::db::Database;
use crate::harga_beli_wo::{ErrorHargaBeliWo, simpan_barang_dengan_harga_beli_wo};
use crate::id_uuid::buat_uuid_v7_baru;
use crate::otorisasi::{TambahBarang, TiketAksi};
use crate::perintah::{PANJANG_ID, ProductCreateBody, ProductUnitDraft};
use crate::uang::{SKALA_MILLI, parse_rupiah_non_negatif};
use crate::ui::SumberJam;

/// Daftar 20 satuan baku ritel/UMKM Indonesia (urut seperti rancangan v7).
pub const SATUAN_BAWAAN: &[&str] = &[
    "Pcs", "Bungkus", "Sachet", "Botol", "Kaleng", "Renteng", "Pack", "Slop", "Lusin", "Dus",
    "Bal", "Karung", "Kg", "Ons", "Gram", "Liter", "Ml", "Butir", "Ikat", "Meter",
];

/// Alfabet aman 31 simbol tanpa huruf membingungkan (`0`, `O`, `1`, `I`, `L`).
const ALFABET_SKU: &[u8; 31] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const PANJANG_KODE_SKU: usize = 6;
const MAKS_COBA_SKU_ACAK: usize = 10;

/// Mengembalikan daftar satuan baku yang dapat dipilih pada form tambah barang.
#[must_use]
pub fn daftar_satuan_bawaan() -> Vec<String> {
    SATUAN_BAWAAN.iter().map(|s| (*s).to_owned()).collect()
}

/// Membuat SKU pendek acak mudah diketik kasir (`BRG-XXXXXX`, `ADR-0051`).
pub fn buat_sku_pendek_acak() -> Result<String, ErrorBarangKatalog> {
    let mut acak = [0u8; PANJANG_KODE_SKU];
    aws_lc_rs::rand::fill(&mut acak)
        .map_err(|_| ErrorBarangKatalog::Database("gagal membuat kode acak SKU".to_owned()))?;
    let mut sku = String::with_capacity(4 + PANJANG_KODE_SKU);
    sku.push_str("BRG-");
    for byte in acak {
        let idx = usize::from(byte) % ALFABET_SKU.len();
        sku.push(char::from(ALFABET_SKU[idx]));
    }
    Ok(sku)
}

/// Masukan mentah dari form tambah barang sederhana (`PR 1a`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBarangSederhana {
    pub nama: String,
    pub harga_jual_teks: String,
    pub harga_beli_teks: String,
    pub satuan: String,
    pub barcode: String,
    pub sku_opsional: String,
    /// Diisi `true` hanya setelah pengguna menyetujui peringatan nama sama dari Rust.
    pub konfirmasi_nama_sama: bool,
}

/// Hasil penyimpanan barang sederhana yang diputuskan sepenuhnya oleh Rust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusSimpanBarang {
    Tersimpan {
        product_id: [u8; PANJANG_ID],
        sku: String,
        pesan_sukses: String,
    },
    PerluKonfirmasiNamaSama {
        pesan_peringatan: String,
    },
}

/// Kesalahan tingkat katalog barang PR 1a.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorBarangKatalog {
    MasukanTidakValid(String),
    Duplikat(String),
    HargaBeliWo(ErrorHargaBeliWo),
    Database(String),
}

impl fmt::Display for ErrorBarangKatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MasukanTidakValid(msg) | Self::Duplikat(msg) => f.write_str(msg),
            Self::HargaBeliWo(err) => write!(f, "{err}"),
            Self::Database(msg) => write!(f, "Kesalahan database: {msg}"),
        }
    }
}

impl std::error::Error for ErrorBarangKatalog {}

/// Memeriksa apakah sebuah barang cocok dengan kueri pencarian nama, SKU, atau barcode.
///
/// Pencarian bersifat *case-insensitive* dan kueri kosong cocok dengan semua barang.
#[must_use]
pub fn cocok_kueri_barang(nama: &str, sku: &str, daftar_barcode: &[&str], kueri: &str) -> bool {
    let q = kueri.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    if nama.to_ascii_lowercase().contains(&q) || sku.to_ascii_lowercase().contains(&q) {
        return true;
    }
    daftar_barcode
        .iter()
        .any(|bc| bc.to_ascii_lowercase().contains(&q))
}

fn sku_sudah_ada(db: &Database, sku: &str) -> Result<bool, ErrorBarangKatalog> {
    db.conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM product WHERE lower(trim(sku)) = lower(trim(?1)))",
            [sku],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek duplikat SKU: {e}")))
}

fn nama_sudah_ada(db: &Database, nama: &str) -> Result<bool, ErrorBarangKatalog> {
    db.conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM product WHERE lower(trim(name)) = lower(trim(?1)))",
            [nama],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek duplikat nama: {e}")))
}

/// Memeriksa duplikat **SKU** dan **barcode** (selalu ditolak keras).
pub fn cek_duplikat_sku_atau_barcode(
    db: &Database,
    sku: &str,
    barcode_opsional: Option<&str>,
) -> Result<(), ErrorBarangKatalog> {
    if sku_sudah_ada(db, sku)? {
        return Err(ErrorBarangKatalog::Duplikat(format!(
            "SKU \"{sku}\" sudah dipakai barang lain."
        )));
    }
    if let Some(bc) = barcode_opsional {
        let bc_ada: bool = db
            .conn()
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM product_unit
                    WHERE barcode IS NOT NULL AND lower(trim(barcode)) = lower(trim(?1))
                )",
                [bc],
                |r| r.get(0),
            )
            .map_err(|e| {
                ErrorBarangKatalog::Database(format!("gagal cek duplikat barcode: {e}"))
            })?;
        if bc_ada {
            return Err(ErrorBarangKatalog::Duplikat(format!(
                "Barcode \"{bc}\" sudah dipakai barang lain."
            )));
        }
    }
    Ok(())
}

/// Memilih SKU manual (dicek dobel) atau membuat SKU pendek acak unik lokal.
fn pilih_sku_unik(db: &Database, sku_manual: &str) -> Result<String, ErrorBarangKatalog> {
    if !sku_manual.is_empty() {
        cek_teks_aman(sku_manual, "SKU", 64, true)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
        return Ok(sku_manual.to_owned());
    }
    for _ in 0..MAKS_COBA_SKU_ACAK {
        let kandidat = buat_sku_pendek_acak()?;
        if !sku_sudah_ada(db, &kandidat)? {
            return Ok(kandidat);
        }
    }
    Err(ErrorBarangKatalog::Database(
        "gagal membuat SKU unik setelah beberapa percobaan".to_owned(),
    ))
}

/// Mengurai input teks harga beli opsional (kosong -> `None`, `<= 0` atau bukan angka -> error).
fn urai_harga_beli_opsional(teks: &str) -> Result<Option<i64>, ErrorBarangKatalog> {
    let bersih = teks.trim();
    if bersih.is_empty() {
        return Ok(None);
    }
    let nilai = parse_rupiah_non_negatif(bersih, "harga beli")
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    if nilai <= 0 {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Harga beli wajib lebih dari Rp 0 bila diisi.".to_owned(),
        ));
    }
    Ok(Some(nilai))
}

/// Menyimpan barang baru sederhana (`PR 1a`) dengan seluruh logika di `ata-core`:
/// - **Barcode & SKU dobel** selalu ditolak keras.
/// - **Nama sama** mengembalikan `PerluKonfirmasiNamaSama` bila `konfirmasi_nama_sama == false`.
/// - Bila SKU kosong, membuat SKU pendek acak unik (`BRG-XXXXXX`, `ADR-0051`).
pub fn simpan_barang_sederhana_wo(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    jam: &dyn SumberJam,
    input: &InputBarangSederhana,
) -> Result<StatusSimpanBarang, ErrorBarangKatalog> {
    let nama = input.nama.trim();
    cek_teks_aman(nama, "Nama barang", 200, true)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let satuan = input.satuan.trim();
    cek_teks_aman(satuan, "Satuan", 64, true)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let harga_jual_rp = urai_harga_jual_teks(&input.harga_jual_teks, "Harga jual")
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let harga_beli_rp = urai_harga_beli_opsional(&input.harga_beli_teks)?;

    let barcode_bersih = input.barcode.trim();
    let barcode_opsional = if barcode_bersih.is_empty() {
        None
    } else {
        cek_teks_aman(barcode_bersih, "Barcode", 64, true)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
        Some(barcode_bersih)
    };

    let sku = pilih_sku_unik(db, input.sku_opsional.trim())?;
    cek_duplikat_sku_atau_barcode(db, &sku, barcode_opsional)?;

    if !input.konfirmasi_nama_sama && nama_sudah_ada(db, nama)? {
        return Ok(StatusSimpanBarang::PerluKonfirmasiNamaSama {
            pesan_peringatan: format!(
                "Barang bernama \"{nama}\" sudah ada di katalog. Tetap simpan sebagai barang baru?"
            ),
        });
    }

    let sekarang_ms = jam
        .sekarang_ms()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca jam sistem: {e}")))?;
    let command_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat command_id: {e}")))?;
    let product_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat product_id: {e}")))?;
    let unit_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat unit_id: {e}")))?;

    let barcodes = barcode_opsional
        .map(|bc| vec![bc.to_owned()])
        .unwrap_or_default();

    let req = InputSimpanBarangBaru {
        command_id,
        catalog_version: 1,
        body: ProductCreateBody {
            product_id: product_id.to_vec(),
            sku: sku.clone(),
            name: nama.to_owned(),
            active: true,
            barcodes,
            ownership_kind: "milik_sendiri".to_owned(),
            primary_location: String::new(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: Some(30),
            max_shrink_bps: None,
            min_stock_milli: 0,
            units: vec![ProductUnitDraft {
                unit_id: unit_id.to_vec(),
                unit_name: satuan.to_owned(),
                conversion_milli: SKALA_MILLI,
                barcode: barcode_opsional.map(ToOwned::to_owned),
                sell_price_rp: Some(harga_jual_rp),
                is_base: true,
                active: true,
                allow_fraction: false,
            }],
        },
    };

    let hasil = simpan_barang_dengan_harga_beli_wo(db, tiket, jam, &req, harga_beli_rp)
        .map_err(ErrorBarangKatalog::HargaBeliWo)?;

    Ok(StatusSimpanBarang::Tersimpan {
        product_id: hasil.product_id,
        sku: sku.clone(),
        pesan_sukses: format!("Barang \"{nama}\" disimpan (SKU {sku})."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daftar_satuan_bawaan_lengkap_dan_unik() {
        let daftar = daftar_satuan_bawaan();
        assert_eq!(daftar.len(), 20);
        assert!(daftar.contains(&"Pcs".to_owned()));
        assert!(daftar.contains(&"Karung".to_owned()));
        assert!(daftar.contains(&"Meter".to_owned()));
        let mut unik = daftar.clone();
        unik.sort();
        unik.dedup();
        assert_eq!(unik.len(), daftar.len());
    }

    #[test]
    fn sku_pendek_acak_berawalan_brg_tanpa_huruf_membingungkan() {
        let sku = buat_sku_pendek_acak().unwrap();
        assert!(sku.starts_with("BRG-"));
        assert_eq!(sku.len(), 4 + PANJANG_KODE_SKU);
        for ch in sku.chars().skip(4) {
            assert!(
                !matches!(ch, '0' | 'O' | '1' | 'I' | 'L'),
                "simbol membingungkan tidak boleh muncul: {ch}"
            );
            assert!(ch.is_ascii_uppercase() || ch.is_ascii_digit());
        }
        let sku2 = buat_sku_pendek_acak().unwrap();
        assert_ne!(sku, sku2);
    }

    #[test]
    fn cocok_kueri_barang_mencakup_nama_sku_barcode() {
        assert!(cocok_kueri_barang(
            "Beras Pandan",
            "BRG-K7M4P9",
            &["899123"],
            ""
        ));
        assert!(cocok_kueri_barang(
            "Beras Pandan",
            "BRG-K7M4P9",
            &["899123"],
            "pandan"
        ));
        assert!(cocok_kueri_barang(
            "Beras Pandan",
            "BRG-K7M4P9",
            &["899123"],
            "k7m4"
        ));
        assert!(cocok_kueri_barang(
            "Beras Pandan",
            "BRG-K7M4P9",
            &["899123"],
            "9123"
        ));
        assert!(!cocok_kueri_barang(
            "Beras Pandan",
            "BRG-K7M4P9",
            &["899123"],
            "gula"
        ));
    }

    #[test]
    fn simpan_barang_sederhana_wo_terdaftar_dan_display_valid() {
        assert_eq!(
            ErrorBarangKatalog::Duplikat("bentrok".to_owned()).to_string(),
            "bentrok"
        );
        type FnSimpan = fn(
            &mut Database,
            TiketAksi<TambahBarang>,
            &dyn SumberJam,
            &InputBarangSederhana,
        ) -> Result<StatusSimpanBarang, ErrorBarangKatalog>;
        let _f: FnSimpan = simpan_barang_sederhana_wo;
    }
}
