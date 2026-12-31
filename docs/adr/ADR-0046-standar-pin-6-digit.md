# ADR-0046: Standar Panjang PIN Tepat 6 Digit Angka

- **Tanggal:** 2026-12-31
- **Status:** Diterima (aturan PIN 6 digit **belum diterapkan di `main`**)
- **Disetujui oleh:** Pemilik proyek
- **Melengkapi / menggantikan sebagian:**
  - `docs/adr/ADR-0025-validasi-bootstrap-toko.md` (batas panjang PIN bootstrap `6..=12` akan dipersempit menjadi tepat `6` digit; ADR lama tidak diubah).
  - `crates/ata-core/src/pin_dan_bawaan.rs` (batas panjang ketikan PIN `BATAS_PANJANG_PIN` akan diubah dari `12` menjadi `6`).
- **Terkait:** `docs/adr/ADR-0004-login-pin-dan-sesi-kasir.md` (hash Argon2id dan penguncian bertahap tidak berubah).

## Konteks

Sebelumnya terdapat perbedaan batas panjang PIN:
- `ata-core` (`BATAS_PANJANG_PIN`) mengizinkan input ketikan sampai `12` digit angka.
- `ata-server` (`bootstrap.rs`) mewajibkan `6` sampai `12` digit angka.
- Referensi desain layar Masuk memakai PIN tepat `6` digit angka dengan verifikasi otomatis begitu digit ke-6 ditekan.

Pemilik proyek meminta agar PIN disederhanakan dan diseragamkan menjadi **6 digit angka** supaya lebih mudah diingat dan tidak menyusahkan pengguna (kasir maupun pemilik toko).

## Keputusan

1. **Batas panjang input PIN di `ata-core` (`BATAS_PANJANG_PIN`) menjadi `6` digit ASCII (`0-9`).**
   - `validasi_input_pin_sedang_diketik` (dan ekspor `validasi_input_pin_ffi`) hanya mengizinkan panjang `<= 6` digit ASCII.
2. **Batas panjang PIN baru di `ata-server` (`bootstrap_toko`) menjadi tepat `6` digit ASCII (`MIN_PANJANG_PIN = 6`, `MAKS_PANJANG_PIN = 6`).**
   - PIN dengan panjang `5` atau `7+` digit ditolak dengan pesan yang jelas (`"pin harus tepat 6 digit angka"`).
3. **Verifikasi `login_pin` tidak diubah.**
   - `login_pin` di `ata-core` tetap memverifikasi hash Argon2id apa pun panjang PIN lama yang tersimpan agar akun lama (jika ada) tidak langsung terkunci dan untuk menjaga konsistensi perlindungan brute-force (`BATAS_PERCOBAAN_SALAH = 5` dengan penguncian bertahap sesuai `ADR-0004`).

## Alasan

- Pengalaman pengguna jauh lebih sederhana: kasir cukup mengetik 6 angka tanpa perlu bingung berapa digit yang diminta atau menekan tombol tambahan pada desain *auto-submit*.
- Menyamakan aturan validasi antara sisi HP (`ata-core` / `ata-ffi`), sisi server (`ata-server`), dan rancangan UI.
- Tetap aman terhadap tebak-tebakan karena penguncian bertahap (5x salah → kunci 5 menit, 15 menit, 30 menit, 60 menit) dan hash Argon2id tetap aktif.

## Akibat

- **Status penerapan:** Aturan PIN 6 digit ini **belum diterapkan di `main`**. Perubahan kode pada `ata-core`, `ata-ffi`, dan `ata-server` masih disimpan terpisah dan akan masuk lewat PR kode tersendiri.
- Setelah diterapkan, akun baru yang dibuat lewat `ata-bootstrap-toko` wajib memakai PIN tepat 6 digit angka.
- UI Android (ketika dibuat/diperbarui) cukup menyiapkan 6 titik PIN dan tidak boleh menerima lebih dari 6 digit.
- Karena 6 digit memiliki ruang kombinasi lebih kecil dibanding 12 digit, perlindungan batas percobaan salah (`ADR-0004`) dan *rate limiting* di server (terutama untuk API publik di masa depan) menjadi semakin penting.
