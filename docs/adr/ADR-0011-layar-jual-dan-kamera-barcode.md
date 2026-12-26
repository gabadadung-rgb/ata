# ADR-0011: Layar Jual, Tahan Keranjang, dan Pemindai Kamera Offline (Android)

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (Pilihan **A2, B2, C1** dari `docs/rfc/RFC-0004-layar-jual-dan-kamera-barcode.md`)

## Konteks
Tugas `2.3` di `docs/ROADMAP.md` meminta layar **Jual** (cari, pindai, keranjang) di Android Jetpack Compose tanpa perhitungan uang di UI.

## Keputusan
1. **Produk contoh pengembangan (`dev-seed`):**
   - `ata_core::ui::MesinKasir::isi_data_contoh_dev()` diperluas agar secara idempoten menambahkan produk contoh, barcode, dan harga aktif bila tabel `product` masih kosong. Tetap berada di balik Cargo feature `dev-seed` (default mati, tidak ikut rilis).
2. **Perluasan kontrak `ata-ffi` (tanpa migrasi DB dan tanpa crate Rust baru):**
   - Menambahkan `FfiAction`: `Scan`, `Search`, `AddItem`, `SetQty`, `RemoveLine`, `HoldCart`, `ResumeCart`, `DropCart`.
   - Menambahkan tipe & field pada `FfiViewState`: `FfiStatusKeranjang`, `FfiCartLineView`, `FfiCartView`, `FfiHeldCartSummary`, `FfiSearchItemView`, `FfiSearchView`, serta field `cart`, `held_carts`, dan `search`.
   - Seluruh validasi panjang ID (16 byte) dan pemetaan error dijalankan tanpa `unwrap`, `expect`, `panic`, atau `unsafe`.
3. **A2 — Pemindai barcode kamera offline (Android):**
   - Menambahkan library resmi berversi terkunci di `android/gradle/libs.versions.toml`:
     - `androidx.camera:camera-core:1.7.0`
     - `androidx.camera:camera-camera2:1.7.0`
     - `androidx.camera:camera-lifecycle:1.7.0`
     - `androidx.camera:camera-view:1.7.0`
     - `com.google.mlkit:barcode-scanning:17.3.0` (model *bundled*, bekerja 100% offline).
   - Menambahkan `<uses-permission android:name="android.permission.CAMERA" />` dan `<uses-feature android:name="android.hardware.camera" android:required="false" />` di `AndroidManifest.xml`.
   - Kolom input barcode manual tetap tersedia untuk scanner USB/Bluetooth atau ketik manual.
4. **B2 — Tahan / Lanjutkan / Batalkan keranjang:**
   - Layar Jual menampilkan daftar `held_carts` dari `ViewState` beserta tombol **Tahan**, **Lanjutkan**, dan **Batalkan**.
5. **C1 — Pemisahan file Compose:**
   - Layar Jual ditempatkan di `LayarJual.kt` dan dialog/pratinjau pemindai kamera di `PemindaiKamera.kt`.
6. **Aturan UI tipis:**
   - Semua subtotal, diskon, pajak, total baris, dan total keranjang dibaca langsung dari `FfiViewState.cart`. UI hanya memformat angka bulat rupiah dan perseribu `qty_milli`.

## Alasan
- Model ML Kit *bundled* memastikan pemindaian kamera berjalan di mode pesawat tanpa menunggu unduhan Play Services.
- `android.hardware.camera` disetel `required="false"` agar perangkat kasir tanpa kamera tetap dapat memasang aplikasi dan memakai scanner eksternal.
- Tidak ada crate Rust baru maupun migrasi skema database baru.

## Akibat
- Ukuran APK Android bertambah karena model barcode *bundled* dan CameraX.
- Verifikasi visual, izin kamera, pemindaian barcode nyata, mode pesawat, dan *force close* di HP fisik dilakukan oleh pemilik proyek pada artifact APK debug.
