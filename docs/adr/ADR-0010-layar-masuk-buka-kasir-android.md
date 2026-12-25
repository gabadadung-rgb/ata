# ADR-0010: Layar Masuk, Buka Kasir, Kontrak `ata-ffi`, dan Kunci DB Android

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (Pilihan A1–E1 dari `docs/rfc/RFC-0003-layar-masuk-buka-kasir-android.md` beserta 5 syarat pengunci)

## Konteks
Tugas `2.2` di `docs/ROADMAP.md` meminta layar **Masuk** dan **Buka kasir** (dengan data contoh khusus pengembangan) di Android Jetpack Compose tanpa perhitungan uang di UI, sekaligus merapikan kontras status bar atas dari tugas `2.1`.

## Keputusan
1. **A1 (Perubahan kontrak `ata_core::ui::ViewState`):**
   - Menambahkan `store_code: String`, `device_code: String`, dan `users: Vec<UserSummary>` (berisi `user_id`, `name`, `role`, `is_locked`, `locked_until_ms` — **tanpa `pin_hash`**) pada `ViewState`.
   - `versi_kontrak` tetap `1` (masih pra-rilis MVP).
2. **B1 (Lokasi DB & kunci 32 byte di Android):**
   - Database SQLCipher disimpan di `context.noBackupFilesDir/ata.db`.
   - Kunci acak 32 byte dibungkus memakai kunci utama AES-256-GCM di `AndroidKeyStore` (`alias = "ata_db_master_key"`), ditulis secara atomik (tulis file sementara + rename) dengan header versi format (`1` byte) + panjang IV (`1` byte) + IV + ciphertext ke `context.noBackupFilesDir/ata_db_key.bin`.
   - **Fail-closed:** bila `ata.db` sudah ada tetapi `ata_db_key.bin` hilang/rusak/gagal didekripsi, aplikasi menampilkan layar error aman dan **tidak** membuat kunci baru.
   - `ByteArray` kunci di Kotlin di-`fill(0)` di blok `finally`; buffer kunci sementara di Rust ditimpa `0` dengan `core::hint::black_box` (tanpa menambah crate `zeroize` dan tanpa `unsafe`).
   - `android:allowBackup="false"` tetap wajib ada di `AndroidManifest.xml`.
3. **C1 (Data contoh hanya mode pengembangan):**
   - `crates/ata-ffi` menambahkan Cargo feature `dev-seed` (default mati) yang mengekspor `isi_data_contoh_dev()`.
   - Android memisahkan `src/debug/java/id/ata/kasir/DataContohDev.kt` (memanggil `isiDataContohDev()` untuk toko `TOKO-CONTOH`, perangkat `KASIR-01`, kasir `Siti (Contoh)` PIN `123456`, supervisor `Budi (Contoh)` PIN `654321`) dan `src/release/java/id/ata/kasir/DataContohDev.kt` (no-op kosong).
4. **D1 (Kontrak `ata-ffi` bertahap & bebas panic):**
   - Membungkus `MesinKasir`, `SumberJam`, `PembuatId`, `Action` (`Login`, `Logout`, `OpenSession`, `Navigate`), `ViewState`, `UiError`, dan `UiErrorCode` lewat UniFFI (`uniffi = "=0.33.0"`).
   - `ata-core` tetap `#![forbid(unsafe_code)]`. Semua lock `Mutex` di `ata-ffi` ditangani tanpa `unwrap`/`expect`/`panic`.
   - `DbError` tidak mengirimkan path file atau pesan SQL mentah ke UI (`detail` dikosongkan untuk `DbError`).
   - Format `detail` deterministik untuk `InvalidPin` (`"sisa_percobaan=<angka>"`) dan `UserLocked` (`"locked_until_ms=<epoch_ms>"`).
5. **E1 (Threading, Lifecycle, Compose, Status Bar, & Tes):**
   - Seluruh operasi berat (`buka`, `isiDataContohDev`, `dispatch`) dijalankan di `Dispatchers.IO`, bukan di main thread.
   - Instance `FfiMesinKasir` disimpan di holder/ViewModel non-Compose agar tahan rotasi layar dan dibersihkan saat selesai.
   - Tombol dinonaktifkan selama proses berjalan untuk mencegah pengiriman ganda.
   - State teks PIN di Compose dikosongkan setiap kali `Login` selesai (sukses maupun gagal).
   - Layar pasca-`BukaKasir` menampilkan ringkasan sesi (kasir aktif, tanggal bisnis, modal awal, jumlah belum terkirim) serta tombol `Logout` agar alur `Masuk -> BukaKasir -> Logout -> Masuk ulang` bisa diuji di APK debug.
   - `enableEdgeToEdge` memakai `SystemBarStyle.light` dengan latar terang Material3 agar ikon status bar gelap tampil kontras.
   - Dependensi test-only `junit:junit:4.13.2` ditambahkan di Android untuk unit test Kotlin UUIDv7 (16 byte, bit versi 7, bit varian RFC 9562, urutan monotonik).
   - `./gate.sh penuh` menguji workspace Rust baik mode default (tanpa `dev-seed`) maupun `ata-ffi` dengan `--features dev-seed`. `./gate.sh android` membangun `libata_ffi.so` (`arm64-v8a`) dengan `--features dev-seed` untuk APK debug PR ini.

## Alasan
- Tidak menambah crate Rust baru maupun migrasi database baru.
- Menjamin kunci database terlindungi oleh Android Keystore sejak layar pertama dan mencegah penimpaan data saat kunci bermasalah.
- Memastikan data contoh tidak bocor ke build rilis dan UI tetap tidak menghitung uang apa pun.

## Akibat
- Pembersihan memori kunci di Rust memakai penimpaan byte `0` + `core::hint::black_box` (bukan crate `zeroize`); bila nanti diperlukan jaminan lebih kuat atau audit kriptografi menyarankan `zeroize`, dapat diusulkan lewat RFC baru.
- Verifikasi visual, Android Keystore nyata, dan mode pesawat di HP fisik tetap dilakukan oleh pemilik proyek pada artifact APK debug.
