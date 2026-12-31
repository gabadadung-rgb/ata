# ADR-0048: Pembatasan `buat_hash_pin` Wajib Tepat 6 Digit Angka ASCII

- **Tanggal:** 2026-12-31
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Dasar:** `docs/rfc/RFC-0025-standar-pin-6-digit.md` (memilih **Opsi B**)
- **Melengkapi:** `docs/adr/ADR-0004-login-pin-dan-sesi-kasir.md`, `docs/adr/ADR-0025-validasi-bootstrap-toko.md`, dan `ADR-0046` di PR #133 (ADR lama tidak diubah)

## Konteks

`buat_hash_pin` di `crates/ata-core/src/sesi.rs` sebelumnya hanya menolak PIN kosong (`pin.trim().is_empty()`), sehingga masih memungkinkan pembuatan hash PIN dengan panjang sembarang atau karakter non-angka. Pemilik proyek menyetujui **Opsi B** dari `RFC-0025` tanpa masa transisi, sementara `login_pin` tidak diubah.

## Keputusan

1. **`buat_hash_pin` di `ata-core` wajib menerima tepat 6 digit angka ASCII (`0-9`).**
   - Menolak panjang `!= 6` (mis. kosong, 4 digit, 5 digit, 7+ digit) maupun karakter non-digit ASCII (huruf, spasi, tanda negatif, angka Arab-Indic) dengan `ErrorSesi::PinTidakValid`.
   - Memakai konstanta `BATAS_PANJANG_PIN = 6` dari `crate::pin_dan_bawaan`.
2. **Tanpa masa transisi:**
   - Akun uji di suite tes yang memakai PIN selain 6 digit (mis. `"1234"`, `"5678"`) diperbarui ke 6 digit.
3. **`login_pin` tidak diubah:**
   - Tetap memverifikasi hash Argon2id dengan penguncian bertahap 5x salah (`ADR-0004`).

## Alasan

- Menegakkan satu aturan tegas di `ata-core` sesuai prinsip *zero trust* dan pertahanan berlapis, sehingga tidak ada jalur mana pun yang dapat membuat hash PIN di luar standar 6 digit.
- Repo masih pra-rilis sehingga tidak membutuhkan masa transisi untuk akun produksi.

## Akibat

- Seluruh pemanggil `buat_hash_pin` wajib menyediakan tepat 6 digit angka ASCII.
- Perubahan ini melengkapi `ADR-0046` (yang sudah berada di PR #133 dan tidak dibuat ulang di sini).
