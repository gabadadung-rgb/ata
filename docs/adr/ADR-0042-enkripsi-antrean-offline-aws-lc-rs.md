# ADR-0042: Enkripsi Antrean Offline Cukup Memakai `aws-lc-rs` (Tanpa Pustaka AEAD Baru)

- **Tanggal:** 2026-12-29
- **Status:** Disetujui pemilik (dengan bukti uji bangun Android `aarch64-linux-android` lulus)
- **Disetujui oleh:** Pemilik proyek (2026-12-29)
- **Mengubah sebagian:** peta kriptografi `docs/Rancangan_Ata_revisi.md` bagian 13.1 baris 634 (khusus pilihan AEAD dari `AEGIS-256`/`XChaCha20-Poly1305` ke AEAD yang tersedia di `aws-lc-rs 1.20.0`)
- **Acuan:** `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md`, `docs/adr/ADR-0009-sqlcipher-vendored-openssl-android.md`, `Cargo.lock`

## Konteks

Pada `RFC-0022` bagian 4–5, verifikasi resmi `aws-lc-rs 1.20.0` (yang sudah ada di `Cargo.lock`) menunjukkan:
- **Tersedia:** `ML_KEM_768`, `X25519`, `HKDF_SHA256` (dan `384`/`512`), serta AEAD `AES_256_GCM` dan `CHACHA20_POLY1305` (nonce 96-bit).
- **Tidak tersedia di API publik:** `AEGIS-256` dan `XChaCha20-Poly1305` (yang disebut di `docs/Rancangan_Ata_revisi.md` bagian 13.1 baris 634).

Pemilik menetapkan **Opsi 2**: cukup memakai `aws-lc-rs` tanpa menambah pustaka AEAD baru ke repo, dengan **syarat wajib** lolos uji bangun Android di folder sementara di luar repo.

## Keputusan

1. **Pustaka kriptografi *envelope encryption* antrean offline (`harga_beli` dan `harga_setor`):** memakai **`aws-lc-rs = "=1.20.0"`** (`aws-lc-sys 0.48.0`) saja, **tanpa menambah crate AEAD baru**. Pembersihan rahasia di memori tetap memakai `zeroize = "=1.9.2"` yang sudah ada di repo.
2. **Kombinasi algoritma:**
   - Pertukaran kunci hibrida: `X25519` + `ML_KEM_768` → `HKDF_SHA256` untuk menurunkan kunci simetris **unik sekali pakai per catatan**.
   - AEAD: `AES_256_GCM` atau `CHACHA20_POLY1305` (nonce 96-bit, wajib menyertakan AAD per baris sesuai `RFC-0022` bagian 7; karena kunci simetris diturunkan baru per catatan dan `enc_key_id` + `alg_suite` disimpan di amplop, risiko tabrakan nonce ditekan — wajib ditinjau ulang saat tinjauan keamanan `4P.2`).
3. **Catatan jujur:** perubahan ini **menyimpang** dari `docs/Rancangan_Ata_revisi.md` bagian 13.1 baris 634 yang menyebut `AEGIS-256`/`XChaCha20-Poly1305`.

## Bukti Uji Bangun Android (Folder Sementara Luar Repo)

- **Lokasi uji:** `/tmp/uji-aws-lc-rs-android` (di luar repo utama; dihapus setelah pengujian selesai).
- **Konfigurasi uji:**
  - Dependensi: `aws-lc-rs = { version = "=1.20.0", default-features = false, features = ["aws-lc-sys"] }` (`aws-lc-sys v0.48.0`).
  - API yang dikompilasi dan diekspor lewat `uji_kripto_ok`: `kem::ML_KEM_768`, `agreement::X25519`, `hkdf::HKDF_SHA256`, `aead::AES_256_GCM`, dan `aead::CHACHA20_POLY1305`.
  - Toolchain: `rustc 1.100.0`, `cargo 1.100.0`, target `aarch64-linux-android` (`arm64-v8a`, `android-24`), Android NDK `28.2.13676358` (r28c), `/usr/bin/cmake`.
  - Perintah: `cargo build --manifest-path /tmp/uji-aws-lc-rs-android/Cargo.toml --release --target aarch64-linux-android`.
- **Hasil:**
  - **LULUS** (exit code `0`) dalam **`21.00s`** (waktu nyata `21.028s`).
  - Ukuran `libuji_aws_lc_rs_android.so`: **`2.4M`** (sebelum strip) / **`2.1M`** (sesudah `llvm-strip`).
  - Simbol ekspor terverifikasi lewat `llvm-nm -D`: `00000000000c38e8 T uji_kripto_ok`.
  - Dependensi dinamis (`llvm-readelf -d`): hanya `libdl.so` dan `libc.so`.

### Uji bangun gabungan `aws-lc-rs` + SQLCipher di `ata-ffi` (salinan repo sementara)
- **Lokasi uji:** `/tmp/uji-ata-ffi-aws-lc` (salinan repo sementara di luar repo utama; sudah dihapus setelah uji selesai).
- **Konfigurasi uji:** `aws-lc-rs = { version = "=1.20.0", default-features = false, features = ["aws-lc-sys"] }` (`aws-lc-sys v0.48.0`) digabung di `crates/ata-ffi` bersama `rusqlite = "=0.44.0"` (`bundled-sqlcipher-vendored-openssl`, `openssl-src 400.1.0+4.1.0`, `sqlcipher-src 421.0.0`). Fungsi `#[uniffi::export] pub fn uji_gabung_aws_lc_rs_sqlcipher() -> i32` memanggil `ML_KEM_768`, `X25519`, `HKDF_SHA256`, `AES_256_GCM`, dan `CHACHA20_POLY1305`.
- **Toolchain:** `rustc 1.100.0`, `cargo 1.100.0`, `libprotoc 3.21.12`, target `aarch64-linux-android` (`arm64-v8a`, `android-24`), Android NDK `28.2.13676358` (r28c).
- **Perintah:** `cargo build --manifest-path /tmp/uji-ata-ffi-aws-lc/Cargo.toml -p ata-ffi --lib --release --target aarch64-linux-android`.
- **Hasil:** **LULUS tanpa bentrok simbol** (exit code `0`; tahap link akhir `2.97s`).
  - Ukuran `libata_ffi.so`: **`11M`** (sebelum strip) / **`8.6M`** (sesudah `llvm-strip`).
  - Simbol ekspor UniFFI terverifikasi (`llvm-nm -D`): `uniffi_ata_ffi_checksum_func_uji_gabung_aws_lc_rs_sqlcipher` dan `uniffi_ata_ffi_fn_func_uji_gabung_aws_lc_rs_sqlcipher`.
  - Dependensi dinamis (`llvm-readelf -d`): `libdl.so`, `liblog.so`, `libm.so`, `libc.so`.

## Alasan

- Tidak menambah dependensi kriptografi baru ke `Cargo.lock` sehingga beban perawatan dan audit `cargo-deny` lebih kecil.
- `aws-lc-rs 1.20.0` sudah ada di `Cargo.lock` dan terbukti membangun serta menaut bersih untuk `aarch64-linux-android` (API 24) dengan NDK r28c, baik sendiri maupun digabung dengan OpenSSL vendored SQLCipher di `ata-ffi`.

## Akibat dan Hal yang Belum Diuji

- **Belum diuji** (wajib diperiksa pada `4P.2` / `5.6`):
  1. Menjalankan fungsi enkripsi/dekripsi di **HP atau emulator Android asli** (baru diuji bangun & link).
  2. Target 32-bit `armv7-linux-androideabi` (jika kelak dibutuhkan).
  3. Pengukuran waktu enkripsi per catatan pada HP termurah terhadap target simpan `< 20 ms` (`Rancangan_Ata_revisi.md` bagian 3).
  4. Tinjauan keamanan ahli kriptografi atas penggunaan `AES_256_GCM` / `CHACHA20_POLY1305` (nonce 96-bit) dengan kunci turunan sekali pakai per catatan.
- `RFC-0019` s.d. `RFC-0022` telah **Disetujui** pemilik pada 2026-12-29 sesudah uji bangun gabungan ini lulus.
