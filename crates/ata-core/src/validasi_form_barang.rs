//! Validasi form tambah barang & satuan (`PR-2.2`).
//!
//! Seluruh aturan memakai ulang fungsi di [`crate::buat_barang`] sehingga jalur
//! form dan jalur simpan (`simpan_barang_baru` -> `validasi_product_create`)
//! memakai satu sumber kebenaran yang sama.

use crate::buat_barang::{
    ErrorBuatBarang, urai_harga_jual_teks, urai_hari_pengingat_teks, urai_isi_utuh_teks,
    validasi_isi_utuh_ke_milli, validasi_product_create,
};
use crate::perintah::{PANJANG_ID, ProductCreateBody, ProductUnitDraft};
use crate::uang::SKALA_MILLI;

/// Satuan tambahan yang sudah lulus validasi form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SatuanFormValid {
    pub nama: String,
    pub isi_dasar: i64,
    pub conversion_milli: i64,
    pub harga_jual_rp: i64,
    pub boleh_pecahan: bool,
}

/// Satuan tambahan yang dikirim ulang dari state form saat tombol simpan ditekan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SatuanTambahanInput {
    pub nama: String,
    pub isi_dasar: i64,
    pub harga_jual_rp: i64,
    pub boleh_pecahan: bool,
}

/// Masukan mentah dari layar `LayarTambahBarang.kt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFormBarang {
    pub nama: String,
    pub kode: String,
    pub rak_utama: String,
    pub rak_cadangan: String,
    pub barang_titipan: bool,
    pub pantau_kedaluwarsa: bool,
    pub teks_pengingat_hari: String,
    pub nama_dasar: String,
    pub teks_harga_dasar: String,
    pub boleh_pecahan_dasar: bool,
    pub satuan_tambahan: Vec<SatuanTambahanInput>,
}

/// Hasil validasi form tambah barang yang siap disimpan oleh aplikasi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormBarangValid {
    pub nama: String,
    pub kode: String,
    pub rak_utama: String,
    pub rak_cadangan: String,
    pub barang_titipan: bool,
    pub pantau_kedaluwarsa: bool,
    pub pengingat_hari: i32,
    pub nama_dasar: String,
    pub harga_dasar_rp: i64,
    pub boleh_pecahan_dasar: bool,
    pub satuan_tambahan: Vec<SatuanFormValid>,
}

/// Memvalidasi satu baris satuan tambahan dari teks mentah layar.
pub fn validasi_satuan_tambahan(
    nama: &str,
    teks_isi: &str,
    teks_harga: &str,
    boleh_pecahan: bool,
) -> Result<SatuanFormValid, ErrorBuatBarang> {
    let nama_trim = nama.trim();
    crate::buat_barang::cek_teks_aman(nama_trim, "Nama satuan", 64, true)?;
    let (isi_dasar, conversion_milli) = urai_isi_utuh_teks(teks_isi)?;
    let harga_jual_rp = urai_harga_jual_teks(teks_harga, "Harga jual")?;
    Ok(SatuanFormValid {
        nama: nama_trim.to_owned(),
        isi_dasar,
        conversion_milli,
        harga_jual_rp,
        boleh_pecahan,
    })
}

/// Memvalidasi seluruh form tambah barang menggunakan aturan yang sama persis
/// dengan jalur simpan (`buat_barang::validasi_product_create`).
pub fn validasi_form_barang(input: &InputFormBarang) -> Result<FormBarangValid, ErrorBuatBarang> {
    let nama = input.nama.trim();
    let kode = input.kode.trim();
    let rak_utama = input.rak_utama.trim();
    let rak_cadangan = input.rak_cadangan.trim();
    let nama_dasar = input.nama_dasar.trim();

    let harga_dasar_rp = urai_harga_jual_teks(&input.teks_harga_dasar, "Harga satuan dasar")?;
    let pengingat_hari = urai_hari_pengingat_teks(&input.teks_pengingat_hari)?;

    let mut units_body = Vec::with_capacity(input.satuan_tambahan.len() + 1);
    units_body.push(ProductUnitDraft {
        unit_id: vec![1u8; PANJANG_ID],
        unit_name: nama_dasar.to_owned(),
        conversion_milli: SKALA_MILLI,
        barcode: None,
        sell_price_rp: Some(harga_dasar_rp),
        is_base: true,
        active: true,
        allow_fraction: input.boleh_pecahan_dasar,
    });

    let mut satuan_valid = Vec::with_capacity(input.satuan_tambahan.len());
    for (idx, s) in input.satuan_tambahan.iter().enumerate() {
        let nama_sat = s.nama.trim();
        let conversion_milli = validasi_isi_utuh_ke_milli(s.isi_dasar)?;
        let id_unit = u8::try_from(idx + 2).unwrap_or(u8::MAX);
        units_body.push(ProductUnitDraft {
            unit_id: vec![id_unit; PANJANG_ID],
            unit_name: nama_sat.to_owned(),
            conversion_milli,
            barcode: None,
            sell_price_rp: Some(s.harga_jual_rp),
            is_base: false,
            active: true,
            allow_fraction: s.boleh_pecahan,
        });
        satuan_valid.push(SatuanFormValid {
            nama: nama_sat.to_owned(),
            isi_dasar: s.isi_dasar,
            conversion_milli,
            harga_jual_rp: s.harga_jual_rp,
            boleh_pecahan: s.boleh_pecahan,
        });
    }

    let ownership_kind = if input.barang_titipan {
        "titipan"
    } else {
        "milik_sendiri"
    };

    let body = ProductCreateBody {
        product_id: vec![1u8; PANJANG_ID],
        sku: kode.to_owned(),
        name: nama.to_owned(),
        active: true,
        barcodes: Vec::new(),
        ownership_kind: ownership_kind.to_owned(),
        primary_location: rak_utama.to_owned(),
        backup_location: rak_cadangan.to_owned(),
        track_expiry: input.pantau_kedaluwarsa,
        expiry_alert_days: Some(pengingat_hari),
        max_shrink_bps: None,
        min_stock_milli: 0,
        units: units_body,
    };

    // Wajib melewati validator jalur simpan yang sama agar tidak ada aturan kembar.
    validasi_product_create(&body)?;

    Ok(FormBarangValid {
        nama: nama.to_owned(),
        kode: kode.to_owned(),
        rak_utama: rak_utama.to_owned(),
        rak_cadangan: rak_cadangan.to_owned(),
        barang_titipan: input.barang_titipan,
        pantau_kedaluwarsa: input.pantau_kedaluwarsa,
        pengingat_hari,
        nama_dasar: nama_dasar.to_owned(),
        harga_dasar_rp,
        boleh_pecahan_dasar: input.boleh_pecahan_dasar,
        satuan_tambahan: satuan_valid,
    })
}
