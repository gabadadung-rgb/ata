# RFC-0003: Layar Masuk dan Buka Kasir Android (`2.2`)

- **Tanggal:** 2026-12-25
- **Status:** Disetujui (lihat `docs/adr/ADR-0010-layar-masuk-buka-kasir-android.md`)

## Masalah
Tugas `2.2` di `docs/ROADMAP.md` meminta layar **Masuk** dan **Buka kasir** (dengan data contoh khusus mode pengembangan) di Android Jetpack Compose tanpa menghitung apa pun di UI. Saat memeriksa kode yang ada:
1. `ata_core::ui::ViewState` belum memuat `store_code`, `device_code`, maupun daftar ringkas pengguna aktif (tanpa `pin_hash`) untuk layar **Masuk**.
2. `crates/ata-ffi` baru mengekspor `versi_core()` dan belum membungkus `MesinKasir`, `Action`, `ViewState`, `UiError`, `SumberJam`, dan `PembuatId`.
3. Android belum memiliki penyimpanan kunci 32 byte SQLCipher, pembuat UUIDv7, pengisian data contoh khusus debug, serta masih mengalami kontras status bar atas yang buruk pada tugas `2.1`.

## Pilihan dan Keputusan
1. **A1 (Ekspansi `ViewState`):** Menambah `store_code`, `device_code`, dan `users: Vec<UserSummary>` (tanpa `pin_hash`, menyertakan `is_locked` dan `locked_until_ms`) pada `ata_core::ui::ViewState`.
2. **B1 (Kunci DB di Android):** Memakai Android Keystore bawaan OS (`AES-256-GCM`) tanpa library baru untuk membungkus kunci acak 32 byte SQLCipher di `context.noBackupFilesDir/ata_db_key.bin` (dengan penulisan atomik, prefix versi format, dan perilaku fail-closed).
3. **C1 (Data contoh dev):** Memakai Cargo feature `dev-seed` (default mati) di `crates/ata-ffi` dan pemisahan source set `src/debug/` vs `src/release/` di Android sehingga data contoh tidak pernah ikut build rilis.
4. **D1 (Kontrak `ata-ffi` bertahap):** Membungkus `Login`, `Logout`, `OpenSession`, dan `Navigate` terlebih dahulu untuk tugas `2.2`.
5. **E1 (CI & PR):** Mengaktifkan `--features dev-seed` hanya di `./gate.sh android` untuk APK debug PR ini. `./gate.sh penuh` tetap menguji Rust dalam mode default (tanpa `dev-seed`) maupun `--features dev-seed`.

## Untung dan Rugi
- Tidak ada penambahan crate Rust baru dan tidak ada perubahan skema/migrasi database SQLite.
- Pemisahan `ata-ffi` menjaga `#![forbid(unsafe_code)]` di `ata-core`.
- Pengujian unit Kotlin untuk UUIDv7 memerlukan dependensi test-only `junit:junit:4.13.2` (tidak masuk ke APK rilis maupun debug).
- Untuk menghapus sisa kunci dari memori Rust tanpa crate baru (`zeroize`) dan tanpa `unsafe`, dipakai penimpaan byte `0` diikuti `core::hint::black_box`.

## Saran
Laksanakan seluruh pilihan A1–E1 beserta 5 syarat pengunci dari pemilik proyek, lalu catat keputusan final di `ADR-0010`.
