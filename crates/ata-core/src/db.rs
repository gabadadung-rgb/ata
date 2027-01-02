//! Database lokal terenkripsi (SQLCipher) dan migrasi berversi.
//!
//! Mengikuti `docs/Rancangan_Ata_teknis.md` bagian 3 dan `ADR-0003`.

use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::Connection;

/// Penjaga inisialisasi awal SQLCipher (`BUG-0058`).
///
/// Pada log CI run `52194549631`, beberapa thread yang memanggil `PRAGMA key`
/// secara serentak pada detik pertama proses sempat memicu error
/// `sqlcipherCodecAttach: sqlcipher not initialized`. Penjaga ini memastikan
/// hanya satu thread pertama yang menjalankan inisialisasi awal `PRAGMA key`
/// dan pembacaan pertama `sqlite_master`; sesudah selesai, thread lain langsung
/// berjalan paralel tanpa tertahan.
static SQLCIPHER_SUDAH_SIAP: Mutex<bool> = Mutex::new(false);

/// Versi skema terbaru yang didukung oleh versi `ata-core` ini.
pub const VERSI_SKEMA_TERBARU: u32 = 22;

/// Daftar migrasi berversi yang wajib berurutan mulai dari versi 1.
const DAFTAR_MIGRASI: &[(u32, &str)] = &[
    (1, include_str!("../migrations/0001_skema_awal.sql")),
    (
        2,
        include_str!("../migrations/0002_batasi_peran_pengguna.sql"),
    ),
    (
        3,
        include_str!("../migrations/0003_kode_toko_dan_diskon_keranjang.sql"),
    ),
    (4, include_str!("../migrations/0004_role_assignment.sql")),
    (
        5,
        include_str!("../migrations/0005_jenis_diskon_keranjang.sql"),
    ),
    (6, include_str!("../migrations/0006_status_sinkron.sql")),
    (7, include_str!("../migrations/0007_initial_sync_done.sql")),
    (
        8,
        include_str!("../migrations/0008_restore_epoch_dan_staging.sql"),
    ),
    (
        9,
        include_str!("../migrations/0009_server_enc_public_key.sql"),
    ),
    (
        10,
        include_str!("../migrations/0010_master_barang_satuan_dan_rak.sql"),
    ),
    (
        11,
        include_str!("../migrations/0011_product_unit_allow_fraction.sql"),
    ),
    (
        12,
        include_str!("../migrations/0012_sale_line_satuan_snapshot.sql"),
    ),
    (
        13,
        include_str!("../migrations/0013_jangkar_jam_keamanan.sql"),
    ),
    (
        14,
        include_str!("../migrations/0014_harga_beli_amplop_write_only.sql"),
    ),
    (
        15,
        include_str!("../migrations/0015_katalog_avatar_kategori_dan_grosir.sql"),
    ),
    (
        16,
        include_str!("../migrations/0016_riwayat_harga_dan_arsip_barang.sql"),
    ),
    (
        17,
        include_str!("../migrations/0017_buku_stok_bertingkat.sql"),
    ),
    (
        18,
        include_str!("../migrations/0018_pemulihan_dan_cadangan.sql"),
    ),
    (
        19,
        include_str!("../migrations/0019_delegasi_izin_dan_antrean_periksa.sql"),
    ),
    (
        20,
        include_str!("../migrations/0020_margin_owner_amplop_kedua.sql"),
    ),
    (
        21,
        include_str!("../migrations/0021_kunci_margin_cadangan_pemulihan.sql"),
    ),
    (
        22,
        include_str!("../migrations/0022_expired_awal_produk.sql"),
    ),
];

/// Kunci enkripsi mentah 32 byte (256-bit) untuk SQLCipher.
///
/// Implementasi `Debug` sengaja menyembunyikan isi kunci agar tidak bocor ke log.
#[derive(Clone, PartialEq, Eq)]
pub struct KunciDb([u8; 32]);

impl KunciDb {
    /// Membentuk kunci database dari 32 byte mentah.
    #[must_use]
    pub const fn dari_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Menghasilkan representasi heksadesimal huruf kecil (64 karakter).
    #[must_use]
    fn ke_hex(&self) -> String {
        let mut hasil = String::with_capacity(64);
        for b in self.0 {
            let _ = fmt::Write::write_fmt(&mut hasil, format_args!("{b:02x}"));
        }
        hasil
    }
}

impl fmt::Debug for KunciDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KunciDb([disembunyikan])")
    }
}

/// Kesalahan yang mungkin terjadi saat membuka atau memigrasi database lokal.
#[derive(Debug)]
pub enum DbError {
    /// Kunci salah, file bukan database SQLCipher yang valid, atau file rusak.
    KunciSalahAtauBukanDb(rusqlite::Error),
    /// Versi skema pada file lebih baru daripada yang dikenal aplikasi.
    VersiLebihBaru {
        /// Versi skema yang tersimpan di `PRAGMA user_version`.
        versi_db: u32,
        /// Versi skema tertinggi yang didukung aplikasi saat ini.
        versi_aplikasi: u32,
    },
    /// Konfigurasi atau urutan migrasi tidak valid.
    MigrasiTidakValid(String),
    /// Kesalahan SQLite/SQLCipher lain.
    Sqlite(rusqlite::Error),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KunciSalahAtauBukanDb(err) => {
                write!(f, "kunci database salah atau file rusak: {err}")
            }
            Self::VersiLebihBaru {
                versi_db,
                versi_aplikasi,
            } => write!(
                f,
                "versi skema database ({versi_db}) lebih baru dari versi aplikasi ({versi_aplikasi})"
            ),
            Self::MigrasiTidakValid(pesan) => write!(f, "migrasi tidak valid: {pesan}"),
            Self::Sqlite(err) => write!(f, "kesalahan database: {err}"),
        }
    }
}

impl std::error::Error for DbError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::KunciSalahAtauBukanDb(err) | Self::Sqlite(err) => Some(err),
            Self::VersiLebihBaru { .. } | Self::MigrasiTidakValid(_) => None,
        }
    }
}

/// Pembungkus koneksi SQLCipher yang sudah terbuka, terkonfigurasi, dan termigrasi.
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Mengembalikan referensi koneksi `rusqlite` untuk operasi database di `ata-core`.
    #[must_use]
    pub const fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Mengembalikan referensi mutable koneksi `rusqlite` untuk transaksi tulis.
    pub const fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// Membaca nilai `PRAGMA user_version` saat ini.
    ///
    /// # Errors
    /// Mengembalikan [`DbError::Sqlite`] jika pembacaan gagal.
    pub fn versi_skema(&self) -> Result<u32, DbError> {
        let versi: u32 = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(DbError::Sqlite)?;
        Ok(versi)
    }
}

/// Membuka (atau membuat) file database SQLCipher, mengatur pragma wajib, dan menjalankan migrasi.
///
/// # Errors
/// Mengembalikan [`DbError`] jika kunci salah, file rusak, versi skema lebih baru,
/// atau migrasi gagal.
pub fn buka_db(jalur: &Path, kunci: &KunciDb) -> Result<Database, DbError> {
    let conn = buka_dan_kunci_koneksi(|| Connection::open(jalur), kunci)?;
    siapkan_dan_migrasi(conn, true)
}

/// Membuka database SQLCipher di memori (untuk pengujian cepat) dan menjalankan migrasi.
///
/// # Errors
/// Mengembalikan [`DbError`] jika pengaturan pragma atau migrasi gagal.
pub fn buka_db_memori(kunci: &KunciDb) -> Result<Database, DbError> {
    let conn = buka_dan_kunci_koneksi(Connection::open_in_memory, kunci)?;
    siapkan_dan_migrasi(conn, false)
}

/// Membuka koneksi SQLCipher dan menyetel `PRAGMA key` + baca pertama `sqlite_master`.
///
/// Pada panggilan pertama di proses ini, seluruh langkah — termasuk `Connection::open` /
/// `Connection::open_in_memory` — diserialisasi oleh `SQLCIPHER_SUDAH_SIAP` agar dua thread
/// tidak beradu saat SQLCipher baru diinisialisasi (`BUG-0058` Opsi C).
fn buka_dan_kunci_koneksi<F>(buka: F, kunci: &KunciDb) -> Result<Connection, DbError>
where
    F: FnOnce() -> Result<Connection, rusqlite::Error>,
{
    let pragma_kunci = format!("PRAGMA key = \"x'{}'\";", kunci.ke_hex());
    let mut sudah_siap = SQLCIPHER_SUDAH_SIAP
        .lock()
        .map_err(|_| DbError::MigrasiTidakValid("kunci inisialisasi SQLCipher rusak".to_owned()))?;
    if !*sudah_siap {
        let conn = buka().map_err(DbError::Sqlite)?;
        conn.execute_batch(&pragma_kunci)
            .map_err(DbError::KunciSalahAtauBukanDb)?;
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(DbError::KunciSalahAtauBukanDb)?;
        *sudah_siap = true;
        Ok(conn)
    } else {
        drop(sudah_siap);
        let conn = buka().map_err(DbError::Sqlite)?;
        conn.execute_batch(&pragma_kunci)
            .map_err(DbError::KunciSalahAtauBukanDb)?;
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(DbError::KunciSalahAtauBukanDb)?;
        Ok(conn)
    }
}

fn siapkan_dan_migrasi(conn: Connection, pakai_wal: bool) -> Result<Database, DbError> {
    // 3. Pengaturan wajib sesuai docs/Rancangan_Ata_teknis.md bagian 3.
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(DbError::Sqlite)?;

    if pakai_wal {
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .map_err(DbError::Sqlite)?;
        if !mode.eq_ignore_ascii_case("wal") {
            let mode_baru: String = conn
                .query_row("PRAGMA journal_mode = WAL;", [], |r| r.get(0))
                .map_err(DbError::Sqlite)?;
            if !mode_baru.eq_ignore_ascii_case("wal") {
                return Err(DbError::MigrasiTidakValid(format!(
                    "journal_mode gagal diatur ke WAL (hasil: {mode_baru})"
                )));
            }
        }
    }

    conn.execute_batch("PRAGMA synchronous = FULL;")
        .map_err(DbError::Sqlite)?;

    // 4. Jalankan migrasi berversi di dalam transaksi.
    jalankan_migrasi(&conn, DAFTAR_MIGRASI)?;

    Ok(Database { conn })
}

fn jalankan_migrasi(conn: &Connection, daftar: &[(u32, &str)]) -> Result<(), DbError> {
    let mut versi_sebelumnya = 0u32;
    for &(versi, _) in daftar {
        if versi != versi_sebelumnya.saturating_add(1) {
            return Err(DbError::MigrasiTidakValid(format!(
                "urutan migrasi harus berurutan mulai dari 1 (ditemukan {versi} setelah {versi_sebelumnya})"
            )));
        }
        versi_sebelumnya = versi;
    }

    let versi_aplikasi = versi_sebelumnya;
    let versi_db: u32 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(DbError::Sqlite)?;

    if versi_db > versi_aplikasi {
        return Err(DbError::VersiLebihBaru {
            versi_db,
            versi_aplikasi,
        });
    }

    for &(versi, sql) in daftar {
        if versi <= versi_db {
            continue;
        }
        conn.execute_batch("BEGIN IMMEDIATE;")
            .map_err(DbError::Sqlite)?;

        let hasil = conn
            .execute_batch(sql)
            .and_then(|()| conn.execute_batch(&format!("PRAGMA user_version = {versi};")))
            .and_then(|()| conn.execute_batch("COMMIT;"));

        if let Err(err) = hasil {
            let _ = conn.execute_batch("ROLLBACK;");
            return Err(DbError::Sqlite(err));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use tempfile::tempdir;

    fn kunci_uji() -> KunciDb {
        KunciDb::dari_bytes([0x42; 32])
    }

    fn kunci_lain() -> KunciDb {
        let mut bytes = [0x42; 32];
        bytes[31] ^= 0x01;
        KunciDb::dari_bytes(bytes)
    }

    #[test]
    fn debug_kunci_tidak_membocorkan_isi() {
        let teks = format!("{:?}", kunci_uji());
        assert!(!teks.contains("4242"));
        assert!(teks.contains("disembunyikan"));
    }

    #[test]
    fn pengaturan_pragma_wajib_aktif() {
        let dir = tempdir().unwrap();
        let jalur = dir.path().join("kasir.db");
        let db = buka_db(&jalur, &kunci_uji()).unwrap();

        let journal_mode: String = db
            .conn()
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        let synchronous: i64 = db
            .conn()
            .pragma_query_value(None, "synchronous", |r| r.get(0))
            .unwrap();
        let foreign_keys: i64 = db
            .conn()
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();

        assert_eq!(journal_mode.to_lowercase(), "wal");
        assert_eq!(synchronous, 2); // FULL = 2
        assert_eq!(foreign_keys, 1);
    }

    #[test]
    fn file_tidak_terbaca_tanpa_kunci_dan_tanpa_teks_polos() {
        let dir = tempdir().unwrap();
        let jalur = dir.path().join("terenkripsi.db");
        let kunci = kunci_uji();

        {
            let db = buka_db(&jalur, &kunci).unwrap();
            db.conn()
                .execute(
                    "INSERT INTO product (product_id, sku, name, active) VALUES (?1, ?2, ?3, 1)",
                    (&[1u8; 16][..], "SKU-001", "Kopi Hitam Sachet"),
                )
                .unwrap();
            // Paksa tulis WAL ke file utama agar isi tabel pasti ada di disk.
            db.conn()
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
                .unwrap();
        }

        // 1. Cek byte mentah file tidak memuat nama tabel maupun data produk.
        let isi_mentah = std::fs::read(&jalur).unwrap();
        assert!(!isi_mentah.is_empty());
        assert!(!isi_mentah.starts_with(b"SQLite format 3\0"));
        assert!(
            !isi_mentah
                .windows(b"device_state".len())
                .any(|w| w == b"device_state")
        );
        assert!(
            !isi_mentah
                .windows(b"Kopi Hitam".len())
                .any(|w| w == b"Kopi Hitam")
        );

        // 2. Membuka tanpa kunci wajib gagal saat membaca schema.
        let tanpa_kunci = Connection::open(&jalur).unwrap();
        let hasil_baca = tanpa_kunci.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        });
        assert!(hasil_baca.is_err());

        // 3. Membuka dengan kunci yang beda 1 bit wajib gagal.
        let hasil_kunci_salah = buka_db(&jalur, &kunci_lain());
        assert!(matches!(
            hasil_kunci_salah,
            Err(DbError::KunciSalahAtauBukanDb(_))
        ));

        // 4. Membuka ulang dengan kunci benar tetap membaca data utuh.
        let db_ulang = buka_db(&jalur, &kunci).unwrap();
        let nama: String = db_ulang
            .conn()
            .query_row(
                "SELECT name FROM product WHERE sku = ?1",
                ["SKU-001"],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(nama, "Kopi Hitam Sachet");
    }

    #[test]
    fn semua_tabel_dan_user_version_terpasang() {
        let db = buka_db_memori(&kunci_uji()).unwrap();
        assert_eq!(db.versi_skema().unwrap(), VERSI_SKEMA_TERBARU);

        let diharapkan = [
            "app_user",
            "barcode",
            "bug_report",
            "cart",
            "cart_line",
            "cash_movement",
            "cash_session",
            "command",
            "device_state",
            "employee_permission_log",
            "employee_permission_state",
            "harga_beli_amplop_owner",
            "harga_beli_amplop_wo",
            "owner_margin_key_state",
            "owner_review_queue",
            "price",
            "print_job",
            "product",
            "product_change_log",
            "product_price_history",
            "product_unit",
            "recovery_audit_log",
            "recovery_key_state",
            "role_assignment",
            "sale",
            "sale_line",
            "server_enc_public_key",
            "server_enc_verify_key",
            "sqlite_sequence",
            "stock_ledger",
            "stock_local",
            "store_setting",
            "sync_staging_barcode",
            "sync_staging_price",
            "sync_staging_product",
            "sync_staging_product_unit",
            "sync_staging_role",
            "sync_staging_server_enc_key",
            "sync_staging_store_setting",
            "sync_staging_user",
        ];

        let mut stmt = db
            .conn()
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap();
        let daftar: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();

        assert_eq!(daftar, diharapkan);
    }

    #[test]
    fn trigger_command_menolak_update() {
        let db = buka_db_memori(&kunci_uji()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO command (device_seq, command_id, header, body, prev_hash, hash)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5)",
                (
                    &[1u8; 16][..],
                    &[2u8; 4][..],
                    &[3u8; 4][..],
                    &[4u8; 32][..],
                    &[5u8; 32][..],
                ),
            )
            .unwrap();

        let hasil = db.conn().execute(
            "UPDATE command SET body = ?1 WHERE device_seq = 1",
            [&[9u8; 4][..]],
        );
        assert!(hasil.is_err());
    }

    #[test]
    fn hanya_satu_sesi_kasir_yang_boleh_terbuka() {
        let db = buka_db_memori(&kunci_uji()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash) VALUES (?1, 'Budi', 'cashier', 'hash')",
                [&[10u8; 16][..]],
            )
            .unwrap();

        db.conn()
            .execute(
                "INSERT INTO cash_session (session_id, business_date, cashier_id, opened_at, opening_cash)
                 VALUES (?1, 20261225, ?2, 1000, 100000)",
                (&[20u8; 16][..], &[10u8; 16][..]),
            )
            .unwrap();

        let sesi_kedua = db.conn().execute(
            "INSERT INTO cash_session (session_id, business_date, cashier_id, opened_at, opening_cash)
             VALUES (?1, 20261225, ?2, 2000, 100000)",
            (&[21u8; 16][..], &[10u8; 16][..]),
        );
        assert!(sesi_kedua.is_err());
    }

    #[test]
    fn constraint_sale_dan_foreign_key_bekerja() {
        let db = buka_db_memori(&kunci_uji()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash) VALUES (?1, 'Sari', 'cashier', 'hash')",
                [&[1u8; 16][..]],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO cash_session (session_id, business_date, cashier_id, opened_at, opening_cash)
                 VALUES (?1, 20261225, ?2, 1000, 50000)",
                (&[2u8; 16][..], &[1u8; 16][..]),
            )
            .unwrap();

        // paid - change_due != total wajib ditolak
        let salah_total = db.conn().execute(
            "INSERT INTO sale (sale_id, session_id, device_seq, receipt_no, total, paid, change_due, created_at)
             VALUES (?1, ?2, 1, 'T1-D1-20261225-1', 10000, 15000, 4000, 1001)",
            (&[3u8; 16][..], &[2u8; 16][..]),
        );
        assert!(salah_total.is_err());

        // session_id yang tidak ada wajib ditolak oleh foreign_keys=ON
        let fk_salah = db.conn().execute(
            "INSERT INTO sale (sale_id, session_id, device_seq, receipt_no, total, paid, change_due, created_at)
             VALUES (?1, ?2, 2, 'T1-D1-20261225-2', 10000, 10000, 0, 1002)",
            (&[4u8; 16][..], &[99u8; 16][..]),
        );
        assert!(fk_salah.is_err());
    }

    #[test]
    fn migrasi_idempoten_dan_tolak_versi_lebih_baru() {
        let dir = tempdir().unwrap();
        let jalur = dir.path().join("versi.db");
        let kunci = kunci_uji();

        {
            let db = buka_db(&jalur, &kunci).unwrap();
            assert_eq!(db.versi_skema().unwrap(), VERSI_SKEMA_TERBARU);
        }

        // Dibuka ulang tetap versi terbaru tanpa error.
        {
            let db = buka_db(&jalur, &kunci).unwrap();
            assert_eq!(db.versi_skema().unwrap(), VERSI_SKEMA_TERBARU);
            db.conn()
                .execute_batch("PRAGMA user_version = 99;")
                .unwrap();
        }

        let hasil = buka_db(&jalur, &kunci);
        assert!(matches!(
            hasil,
            Err(DbError::VersiLebihBaru {
                versi_db: 99,
                versi_aplikasi: VERSI_SKEMA_TERBARU
            })
        ));
    }

    #[test]
    fn trigger_peran_menolak_nilai_tidak_baku() {
        let db = buka_db_memori(&kunci_uji()).unwrap();
        let gagal_insert = db.conn().execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash) VALUES (?1, 'Anon', 'admin', 'hash')",
            [&[1u8; 16][..]],
        );
        assert!(gagal_insert.is_err());

        db.conn()
            .execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash) VALUES (?1, 'Ani', 'cashier', 'hash')",
                [&[2u8; 16][..]],
            )
            .unwrap();

        let gagal_update = db.conn().execute(
            "UPDATE app_user SET role = 'superadmin' WHERE user_id = ?1",
            [&[2u8; 16][..]],
        );
        assert!(gagal_update.is_err());
    }

    #[test]
    fn menolak_file_acak_yang_rusak() {
        let dir = tempdir().unwrap();
        let jalur = dir.path().join("rusak.db");
        std::fs::write(&jalur, b"ini bukan database sqlcipher sama sekali!").unwrap();

        let hasil = buka_db(&jalur, &kunci_uji());
        assert!(matches!(hasil, Err(DbError::KunciSalahAtauBukanDb(_))));
    }

    #[test]
    fn hex_kunci_berpanjang_64_karakter() {
        assert_eq!(kunci_uji().ke_hex().len(), 64);
    }
}
