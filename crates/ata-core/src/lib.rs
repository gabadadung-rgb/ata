//! Inti aplikasi Ata (`ata-core`).
//!
//! Semua aturan uang, stok, izin, dan sinkronisasi ditempatkan di crate ini.
//! Kode `unsafe` dilarang keras di sini; sambungan ke bahasa lain (seperti UniFFI)
//! wajib dipisahkan di crate tersendiri.

#![forbid(unsafe_code)]

pub mod barang_katalog;
pub mod barang_satuan_bertingkat;
pub mod barang_ubah_arsip;
pub mod barcode_masuk;
pub mod buat_barang;
pub mod cadangan_tabel;
pub mod csv_katalog;
pub mod db;
pub mod delegasi_izin;
pub mod enkripsi_offline;
mod enkripsi_sesi_dan_rotasi;
pub mod harga_beli_wo;
pub mod hitung_satuan;
pub mod id_uuid;
pub mod jam_sistem;
pub mod json_protokol;
pub mod katalog_v10;
pub mod kode_pemulihan;
pub mod kunci_server_lokal;
pub mod margin_owner;
pub mod master_barang_lokal;
pub mod otorisasi;
pub mod pendaftaran;
pub mod penjualan;
pub mod perintah;
pub mod pin_dan_bawaan;
pub mod pratinjau_satuan;
pub mod qr_dan_status_daftar;
pub mod sesi;
pub mod sesi_kelola_barang;
pub mod sinkron_naik;
pub mod sinkron_turun;
pub mod stok_bertingkat;
pub mod tanggal;
pub mod uang;
pub mod ui;
pub mod url_uuid_hex;
pub mod validasi_form_barang;

/// Mengembalikan versi paket `ata-core` dari metadata kompilasi Cargo.
#[must_use]
pub const fn versi_core() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::versi_core;

    #[test]
    fn versi_core_tidak_kosong() {
        let versi = versi_core();
        assert!(!versi.is_empty());

        // Memastikan unwrap di dalam tes tetap diizinkan oleh clippy.toml.
        let bagian_utama = versi.split('.').next().unwrap();
        assert!(!bagian_utama.is_empty());
    }
}
