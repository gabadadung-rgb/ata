//! Lapisan sambungan UniFFI antara `ata-core` dan aplikasi platform (Android/iOS).
//!
//! Crate ini sengaja dipisahkan dari `ata-core` agar `ata-core` tetap bebas `unsafe`
//! dan tidak bergantung pada pustaka lintas bahasa.

uniffi::setup_scaffolding!();

/// Mengembalikan versi `ata-core` untuk ditampilkan pada aplikasi platform.
#[uniffi::export]
#[must_use]
pub fn versi_core() -> String {
    ata_core::versi_core().to_owned()
}
