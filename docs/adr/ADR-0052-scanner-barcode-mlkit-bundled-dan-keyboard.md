# ADR-0052: Pemindai Barcode ML Kit Bundled dan Scanner Eksternal Mode Keyboard

- **Tanggal:** 2027-01-02
- **Status:** Disetujui pemilik proyek
- **Terkait:** `PR 2` (Inventory), `AGENTS.md` (Rust Core, Thin UI)

## Konteks
Kasir dan pemilik toko membutuhkan dua cara memindai barcode secara **offline penuh**:
1. Kamera bawaan HP (Android).
2. Scanner eksternal USB/Bluetooth mode keyboard (HID).

Aturan keras proyek mewajibkan UI Kotlin hanya mengakses perangkat keras dan mengirim **teks mentah** ke `ata-core` (Rust), tanpa validasi aturan bisnis atau parsing di Kotlin.

## Keputusan
1. Menambahkan pustaka **ML Kit Barcode Scanning bundled** (`com.google.mlkit:barcode-scanning:17.3.0`) beserta **CameraX** (`camera-core`, `camera-camera2`, `camera-lifecycle`, `camera-view` versi `1.4.1`) agar model pemindai ikut di dalam APK dan bekerja 100% offline tanpa Google Play Services.
2. Menyediakan satu antarmuka tipis `PemindaiBarcode` di Kotlin (`android/app/src/main/java/id/ata/kasir/scanner/PemindaiBarcode.kt`) yang menyatukan:
   - `PemindaiMlKitBundled` (kamera)
   - `PemindaiKeyboardHid` (scanner eksternal mode keyboard)
3. Keduanya hanya meneruskan string mentah hasil pindai ke `ata-core::barcode_masuk::cari_barang_dari_barcode` lewat UniFFI.
4. Normalisasi, penolakan karakter kontrol, batas panjang (64 karakter), dan pencocokan ke barang/satuan aktif dilakukan seluruhnya di Rust.

## Akibat
- Ukuran APK bertambah karena model ML Kit bundled disertakan di dalam APK (diterima agar benar-benar offline di HP toko).
- Seluruh celah masukan rusak dari scanner (newline, karakter kontrol, barcode sangat panjang, barang arsip) ditolak secara konsisten di `ata-core`.
- Penggantian mesin pemindai di masa depan cukup mengubah satu implementasi `PemindaiBarcode` tanpa menyentuh logika bisnis.
