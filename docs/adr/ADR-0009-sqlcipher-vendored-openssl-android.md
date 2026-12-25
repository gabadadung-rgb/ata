# ADR-0009: SQLCipher Memakai `bundled-sqlcipher-vendored-openssl` untuk Target Android

- **Tanggal:** 2026-12-25
- **Status:** Diterima (melengkapi `ADR-0003` khusus target Android)
- **Disetujui oleh:** Pemilik proyek (Pilihan 1)

## Konteks
Pada PR #5 (tugas `2.1`), job CI `Build Android debug (arm64-v8a)` gagal mengompilasi `sqlcipher.c` dengan error:
```text
sqlcipher.c:115621:10: fatal error: 'openssl/crypto.h' file not found
```
`ADR-0003` sebelumnya memilih `bundled-sqlcipher` yang di Ubuntu memakai `libssl-dev` sistem. Android NDK `27.3.13750724` tidak menyertakan header OpenSSL.

## Keputusan
1. Menambahkan dependensi khusus target Android di `crates/ata-core/Cargo.toml`:
   ```toml
   [target.'cfg(target_os = "android")'.dependencies]
   rusqlite = { version = "=0.44.0", default-features = false, features = ["bundled-sqlcipher-vendored-openssl"] }
   ```
2. Target Linux tetap memakai `bundled-sqlcipher` dengan `libssl-dev` sistem agar build lokal/gate Rust tetap cepat.

## Alasan
- Fitur resmi dari `rusqlite` / `libsqlite3-sys`, tanpa skrip build OpenSSL manual di CI.
- Versi OpenSSL terkunci di `Cargo.lock` dan ikut diaudit oleh `cargo-deny`.
- Pembatasan khusus `target_os = "android"` menjaga waktu kompilasi Linux tetap cepat.

## Akibat
- `Cargo.lock` bertambah dengan `openssl-sys` dan `openssl-src` beserta dependensi perantaranya.
- Build pertama Android di CI menjadi lebih lama karena mengompilasi OpenSSL untuk `arm64-v8a` (dibantu cache `Swatinem/rust-cache@v2`).
- `deny.toml` tetap ketat; jika ada pemeriksaan `cargo-deny` yang terdampak, hanya penyesuaian spesifik yang diperlukan yang ditambahkan.
