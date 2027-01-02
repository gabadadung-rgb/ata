//! Katalog barang PR 1a: sumber tunggal di `ata-core` untuk satuan baku,
//! pembuatan SKU otomatis, deteksi dobel, pencarian lokal, dan penyimpanan
//! barang sederhana beserta amplop `harga_beli` *write-only*.
//!
//! Seluruh validasi, penguraian angka rupiah, pembuatan ID/SKU, pemeriksaan duplikat,
//! nilai bawaan, otorisasi Owner + PIN, dan pesan sukses dilakukan di modul ini
//! sehingga UI Android hanya menampilkan state dan mengirim masukan mentah.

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

/// Mengembalikan daftar satuan baku yang dapat dipilih pada form tambah barang.
#[must_use]
pub fn daftar_satuan_bawaan() -> Vec<String> {
    SATUAN_BAWAAN.iter().map(|s| (*s).to_owned()).collect()
}

/// Membuat SKU otomatis unik berbasis UUIDv7 internal (`BRG-<HEX>`).
pub fn buat_sku_otomatis_dari_id(product_id: &[u8; PANJANG_ID]) -> String {
    let mut teks = String::with_capacity(4 + PANJANG_ID * 2);
    teks.push_str("BRG-");
    for byte in product_id {
        use core::fmt::Write as _;
        let _ = write!(&mut teks, "{byte:02X}");
    }
    teks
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
}

/// Hasil penyimpanan barang sederhana beserta pesan sukses resmi dari Rust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilBarangSederhana {
    pub product_id: [u8; PANJANG_ID],
    pub sku: String,
    pub pesan_sukses: String,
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
            Self::MasukanTidakValid(msg) => f.write_str(msg),
            Self::Duplikat(msg) => f.write_str(msg),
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

/// Memeriksa duplikat SKU, barcode, atau nama barang (case-insensitive) pada DB lokal.
///
/// Mengembalikan `Err(ErrorBarangKatalog::Duplikat(...))` bila ada benturan.
pub fn cek_duplikat_barang(
    db: &Database,
    nama: &str,
    sku: &str,
    barcode_opsional: Option<&str>,
) -> Result<(), ErrorBarangKatalog> {
    let sku_ada: bool = db
        .conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM product WHERE lower(trim(sku)) = lower(trim(?1)))",
            [sku],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek duplikat SKU: {e}")))?;
    if sku_ada {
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

    let nama_ada: bool = db
        .conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM product WHERE lower(trim(name)) = lower(trim(?1)))",
            [nama],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek duplikat nama: {e}")))?;
    if nama_ada {
        return Err(ErrorBarangKatalog::Duplikat(format!(
            "Barang dengan nama \"{nama}\" sudah ada di katalog."
        )));
    }

    Ok(())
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
/// 1. Validasi & urai harga jual (wajib `> 0`) dan harga beli opsional (write-only).
/// 2. Validasi nama barang, satuan, barcode, dan SKU (otomatis bila kosong).
/// 3. Deteksi duplikat SKU, barcode, dan nama di SQLite lokal.
/// 4. Simpan `PRODUCT_CREATE = 23` + opsional amplop `harga_beli` *write-only* atomik
///    dengan `TiketAksi<TambahBarang>` yang sudah diverifikasi Owner + PIN.
pub fn simpan_barang_sederhana_wo(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    jam: &dyn SumberJam,
    input: &InputBarangSederhana,
) -> Result<HasilBarangSederhana, ErrorBarangKatalog> {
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

    let sekarang_ms = jam
        .sekarang_ms()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca jam sistem: {e}")))?;
    let command_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat command_id: {e}")))?;
    let product_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat product_id: {e}")))?;
    let unit_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat unit_id: {e}")))?;

    let sku_manual = input.sku_opsional.trim();
    let sku = if sku_manual.is_empty() {
        buat_sku_otomatis_dari_id(&product_id)
    } else {
        cek_teks_aman(sku_manual, "SKU", 64, true)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
        sku_manual.to_owned()
    };

    cek_duplikat_barang(db, nama, &sku, barcode_opsional)?;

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

    Ok(HasilBarangSederhana {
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
        assert!(daftar.contains(&"Bungkus".to_owned()));
        assert!(daftar.contains(&"Karung".to_owned()));
        assert!(daftar.contains(&"Meter".to_owned()));
        let mut unik = daftar.clone();
        unik.sort();
        unik.dedup();
        assert_eq!(unik.len(), daftar.len());
    }

    #[test]
    fn sku_otomatis_berawalan_brg_dan_panjang_tetap() {
        let id = [0xABu8; PANJANG_ID];
        let sku = buat_sku_otomatis_dari_id(&id);
        assert!(sku.starts_with("BRG-"));
        assert_eq!(sku.len(), 4 + PANJANG_ID * 2);
        assert!(sku.ends_with("AB"));
    }

    #[test]
    fn cocok_kueri_barang_mencakup_nama_sku_barcode() {
        assert!(cocok_kueri_barang(
            "Beras Pandan",
            "BRG-01",
            &["899123"],
            ""
        ));
        assert!(cocok_kueri_barang(
            "Beras Pandan",
            "BRG-01",
            &["899123"],
            "pandan"
        ));
        assert!(cocok_kueri_barang(
            "Beras Pandan",
            "BRG-01",
            &["899123"],
            "brg-01"
        ));
        assert!(cocok_kueri_barang(
            "Beras Pandan",
            "BRG-01",
            &["899123"],
            "9123"
        ));
        assert!(!cocok_kueri_barang(
            "Beras Pandan",
            "BRG-01",
            &["899123"],
            "gula"
        ));
    }

    #[test]
    fn simpan_barang_sederhana_wo_terdaftar_dan_display_valid() {
        let msg = ErrorBarangKatalog::Duplikat("bentrok".to_owned()).to_string();
        assert_eq!(msg, "bentrok");
        type FnSimpan = fn(
            &mut Database,
            TiketAksi<TambahBarang>,
            &dyn SumberJam,
            &InputBarangSederhana,
        ) -> Result<HasilBarangSederhana, ErrorBarangKatalog>;
        let _f: FnSimpan = simpan_barang_sederhana_wo;
    }
}
