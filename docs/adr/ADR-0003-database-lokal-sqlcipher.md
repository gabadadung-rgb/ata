# ADR-0003: Database Lokal SQLCipher dan Migrasi Berversi

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek

## Konteks
Tugas `1.3` di `docs/ROADMAP.md` meminta penerapan skema teknis bagian 3 (`docs/Rancangan_Ata_teknis.md`) memakai SQLCipher dan migrasi berversi, dengan bukti bahwa file database tidak terbaca tanpa kunci.

Pemilik proyek telah menyetujui:
1. **Pemaketan SQLCipher (A1):** `rusqlite = { version = "=0.44.0", default-features = false, features = ["bundled-sqlcipher"] }` memakai `libssl-dev` sistem (`3.0.13-0ubuntu3.16` di lingkungan cloud Ubuntu 24.04).
2. **Migrasi berversi (B1):** modul migrasi buatan sendiri di `ata-core` memakai `PRAGMA user_version` dan file SQL statis (`include_str!`) tanpa library migrasi tambahan.
3. **Format kunci enkripsi (C1):** kunci mentah 32 byte (256-bit) yang dikirim ke SQLCipher sebagai `PRAGMA key = "x'<64 hex digit>'"`.
4. **Dependensi:** `rusqlite = "=0.44.0"` (lisensi MIT) di `[dependencies]` dan `tempfile = "=3.27.0"` di `[dev-dependencies]`.

## Keputusan
1. Menambahkan `rusqlite` dengan `default-features = false` dan fitur `bundled-sqlcipher` di `crates/ata-core/Cargo.toml` agar tidak menarik fitur bawaan `ffi-sqlite-wasm-rs`.
2. Menyimpan skema awal sesuai `docs/Rancangan_Ata_teknis.md` bagian 3 di `crates/ata-core/migrations/0001_skema_awal.sql` (seluruh tabel `STRICT`, indeks `product_name`, indeks unik `one_open_session`, dan trigger `command_no_update`).
3. Membungkus kunci 32 byte dalam tipe `KunciDb` yang menyembunyikan isi kunci pada `Debug` agar kunci tidak bocor ke log.
4. Saat membuka database di `ata-core::db`:
   - Menerapkan `PRAGMA key = "x'...'";` terlebih dahulu.
   - Mengaktifkan `PRAGMA foreign_keys = ON;`, `PRAGMA journal_mode = WAL;` (khusus file), dan `PRAGMA synchronous = FULL;`.
   - Memverifikasi kunci valid dengan membaca `sqlite_master`.
   - Menjalankan migrasi berurutan di dalam transaksi `BEGIN IMMEDIATE ... COMMIT` dan menaikkan `PRAGMA user_version`.
   - Menolak pembukaan jika `user_version` file lebih baru daripada versi skema yang dikenal aplikasi.
5. `CBOR` tidak digunakan; format perintah tetap memakai Protobuf sesuai ADR-0002.

## Alasan
- `bundled-sqlcipher` mengunci versi SQLCipher lewat `Cargo.lock` tanpa perlu memasang `libsqlcipher-dev` terpisah di mesin pengembang maupun CI.
- Migrasi `PRAGMA user_version` buatan sendiri cukup kecil (~70 baris), mudah diaudit, dan tidak menambah dependensi eksternal baru.
- Kunci mentah 32 byte sesuai rancangan bagian 13.1 (kunci disimpan/dibungkus oleh Keystore/Keychain/TPM) dan menghindari KDF lambat saat membuka ulang database setelah mati mendadak (target `< 2 detik`).

## Akibat
- Lingkungan build Linux/CI membutuhkan `libssl-dev` (sudah terpasang di VM cloud dan runner `ubuntu-latest` GitHub Actions).
- Waktu kompilasi pertama lebih lama karena kode C SQLCipher ikut disusun oleh Cargo.
- `ata-core::db` bebas dari `unsafe`, `unwrap()`, `expect()`, `panic!`, `todo!()`, dan `unimplemented!()`.
- `deny.toml` tetap ketat dan hanya menambahkan pengecualian `[[licenses.exceptions]]` khusus untuk `sqlcipher-src` (`blessing` dari SQLite dan `WTFPL` dari `libtomcrypt`).
