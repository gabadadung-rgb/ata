use rusqlite::OptionalExtension;

use super::MesinKasir;
use super::error::{UiError, UiErrorCode, peta_error_sesi, peta_error_sqlite};
use crate::perintah::PANJANG_ID;

impl MesinKasir {
    /// Mengisi data contoh toko, perangkat, dan dua akun uji untuk mode pengembangan saja.
    ///
    /// Bersifat idempoten: bila `device_state` sudah ada, tidak mengubah apa pun.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] jika gagal mengunci state, membuat hash PIN, atau menulis database.
    #[cfg(feature = "dev-seed")]
    pub fn isi_data_contoh_dev(&self) -> Result<(), UiError> {
        let dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        let conn = dalam.db.conn();
        let sudah_ada: Option<i64> = conn
            .query_row("SELECT 1 FROM device_state WHERE one = 1", [], |r| r.get(0))
            .optional()
            .map_err(peta_error_sqlite)?;
        if sudah_ada.is_none() {
            let tenant_id: [u8; PANJANG_ID] = [1u8; PANJANG_ID];
            let store_id: [u8; PANJANG_ID] = [2u8; PANJANG_ID];
            let device_id: [u8; PANJANG_ID] = [3u8; PANJANG_ID];
            let head_hash = crate::perintah::hash_awal(&tenant_id, &device_id);
            conn.execute(
                "INSERT INTO device_state
                 (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                 VALUES (1, ?1, ?2, ?3, 'KASIR-01', 'TOKO-CONTOH', 1, ?4, 0, 0, 0)",
                (&tenant_id[..], &store_id[..], &device_id[..], &head_hash[..]),
            )
            .map_err(peta_error_sqlite)?;

            let id_siti: [u8; PANJANG_ID] = [0x10; PANJANG_ID];
            let hash_siti = crate::sesi::buat_hash_pin("123456").map_err(peta_error_sesi)?;
            conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Siti (Contoh)', 'cashier', ?2, 1)",
                (&id_siti[..], &hash_siti),
            )
            .map_err(peta_error_sqlite)?;

            let id_budi: [u8; PANJANG_ID] = [0x20; PANJANG_ID];
            let hash_budi = crate::sesi::buat_hash_pin("654321").map_err(peta_error_sesi)?;
            conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Budi (Contoh)', 'supervisor', ?2, 1)",
                (&id_budi[..], &hash_budi),
            )
            .map_err(peta_error_sqlite)?;
        }

        // Isi produk contoh bila tabel product masih kosong (mendukung perangkat dari tugas 2.2).
        let ada_produk: Option<i64> = conn
            .query_row("SELECT 1 FROM product LIMIT 1", [], |r| r.get(0))
            .optional()
            .map_err(peta_error_sqlite)?;
        if ada_produk.is_none() {
            const PRODUK_CONTOH: &[(u8, &str, &str, &str, i64)] = &[
                (
                    0x31,
                    "KOP-01",
                    "Kopi Sachet (Contoh)",
                    "8991001000011",
                    2_500,
                ),
                (
                    0x32,
                    "GUL-01",
                    "Gula Pasir 1kg (Contoh)",
                    "8991001000028",
                    17_000,
                ),
                (
                    0x33,
                    "BRS-01",
                    "Beras Premium 1kg (Contoh)",
                    "8991001000035",
                    15_000,
                ),
                (
                    0x34,
                    "MIN-01",
                    "Minyak Goreng 1L (Contoh)",
                    "8991001000042",
                    18_000,
                ),
                (
                    0x35,
                    "MIE-01",
                    "Mi Instan Goreng (Contoh)",
                    "8991001000059",
                    3_500,
                ),
                (
                    0x36,
                    "AIR-01",
                    "Air Mineral 600ml (Contoh)",
                    "8991001000066",
                    4_000,
                ),
                (
                    0x37,
                    "TEH-01",
                    "Teh Celup Kotak (Contoh)",
                    "8991001000073",
                    8_000,
                ),
                (
                    0x38,
                    "SBK-01",
                    "Sabun Mandi (Contoh)",
                    "8991001000080",
                    5_500,
                ),
            ];
            for (tag, sku, nama, kode_barcode, harga) in PRODUK_CONTOH {
                let product_id = [*tag; PANJANG_ID];
                conn.execute(
                    "INSERT INTO product (product_id, sku, name, active)
                     VALUES (?1, ?2, ?3, 1)",
                    (&product_id[..], *sku, *nama),
                )
                .map_err(peta_error_sqlite)?;
                conn.execute(
                    "INSERT INTO barcode (code, product_id) VALUES (?1, ?2)",
                    (*kode_barcode, &product_id[..]),
                )
                .map_err(peta_error_sqlite)?;
                conn.execute(
                    "INSERT INTO price (product_id, valid_from, valid_to, amount)
                     VALUES (?1, 0, NULL, ?2)",
                    (&product_id[..], *harga),
                )
                .map_err(peta_error_sqlite)?;
            }
        }

        Ok(())
    }
}
