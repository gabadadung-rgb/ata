# ADR-0008: Sambungan Android (Kotlin, Jetpack Compose) ke `ata-core` lewat UniFFI

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (Pilihan A1–G1 dari `docs/rfc/RFC-0002-sambungan-android-uniffi.md`)

## Konteks
Tugas `2.1` di `docs/ROADMAP.md` meminta pembuatan proyek Android (Kotlin, Jetpack Compose) yang memanggil `ata-core` lewat UniFFI dan menampilkan versinya. Seluruh build dan pengujian dilakukan di cloud/GitHub Actions karena laptop pemilik sedang rusak, sementara pengecekan tampilan di emulator atau HP fisik akan dilakukan pemilik setelah APK debug tersedia.

## Keputusan
1. **A1 (Crate sambungan terpisah):** Menambahkan crate `crates/ata-ffi/` (`crate-type = ["lib", "cdylib"]`) ke workspace Rust. `ata-core` tetap memakai `#![forbid(unsafe_code)]` dan tidak bergantung pada `uniffi`.
2. **B1 (Definisi UniFFI):** Memakai proc-macro `#[uniffi::export]` dari `uniffi = "=0.33.0"` tanpa file `.udl` terpisah.
3. **C1 (ABI Android di CI):** Setiap PR hanya membangun `arm64-v8a` untuk menghemat waktu dan menit GitHub Actions. Arsitektur `x86_64` (emulator PC) disiapkan untuk build malam/rilis atau saat dibutuhkan.
4. **D1 (Lisensi `MPL-2.0` di `deny.toml`):** Tetap menjaga `[licenses].allow` ketat tanpa menambah `MPL-2.0` secara global; menggunakan `[[licenses.exceptions]]` khusus untuk crate `uniffi` yang berlisensi `MPL-2.0`.
5. **E1 (Package name Android):** `id.ata.kasir`.
6. **F1 (SDK Android):** `minSdk = 26` (Android 8.0), `targetSdk = 36`, dan `compileSdk = 36`.
7. **G1 (Pemisahan CI):** Menjaga `./gate.sh cepat` dan `./gate.sh penuh` tetap fokus pada workspace Rust (otomatis ikut memeriksa `crates/ata-ffi`), menambah mode `./gate.sh android`, serta menambah job terpisah `android-debug` di `.github/workflows/ci.yml` yang mengunggah artifact `app-debug.apk`.
8. **File hasil generate tidak di-commit:** Library native `jniLibs/` dan binding Kotlin `uniffi/` dimasukkan ke `.gitignore` dan dibangkitkan saat build.

## Alasan
- Memisahkan `ata-ffi` menjaga jaminan keamanan memori di `ata-core` dan membuat pengembangan/tes `ata-core` tetap cepat.
- Proc-macro UniFFI mengurangi risiko perbedaan antara kontrak dan implementasi Rust.
- Membangun `arm64-v8a` saja di job terpisah menghemat menit CI tanpa memperlambat gate Rust.
- Pengecualian lisensi khusus mengikuti preseden `ADR-0003` agar kebijakan `cargo-deny` tetap ketat.

## Akibat
- `Cargo.lock` bertambah dengan `uniffi =0.33.0` dan dependensi perantaranya.
- Jika aturan `multiple-versions = "deny"` di `deny.toml` melaporkan duplikasi dependensi perantara dari `uniffi`, hanya versi spesifik yang benar-benar terbukti muncul dari `cargo deny check` yang boleh ditambahkan ke `skip`.
- Keberhasilan kompilasi silang `ata-core` + `sqlcipher-src` (`libtomcrypt`) dengan Android NDK dibuktikan oleh job `android-debug` di GitHub Actions.
- Tugas `2.1` di `docs/ROADMAP.md` baru boleh dicentang `[x]` setelah pemilik memasang artifact `app-debug.apk` di HP Android atau emulator dan memastikan versi `ata-core` tampil di layar.
