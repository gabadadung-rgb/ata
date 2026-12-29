//! Layanan pusat HTTPS `ata-server` untuk menerima perintah kasir.
//!
//! Mengikuti `docs/Rancangan_Ata_revisi.md` bagian 10, 10.1, 10.2,
//! `docs/Rancangan_Ata_teknis.md` bagian 2.1–2.4, `ADR-0014`, dan `ADR-0016`.

pub mod akuntansi;
pub mod bootstrap;
pub mod csv_import;
pub mod downlink;
pub mod enroll;
pub mod handler;
pub mod karantina;
pub mod kunci_enkripsi;
pub mod kunci_file;
pub mod operator_kunci;
pub mod partisi;
pub mod proto_api;
pub mod qr_daftar;
pub mod restore_epoch;
pub mod store;
