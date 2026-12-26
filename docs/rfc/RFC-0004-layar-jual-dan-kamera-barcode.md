# RFC-0004: Layar Jual, Tahan Keranjang, dan Pemindai Barcode Kamera (Android)

- **Tanggal:** 2026-12-25
- **Status:** Disetujui (menjadi `ADR-0011`)
- **Terkait:** `docs/ROADMAP.md` tugas `2.3`, `docs/Rancangan_Ata_revisi.md` bagian 4.2 & 16, `docs/Rancangan_Ata_teknis.md` bagian 4

## Masalah
Tugas `2.3` di `docs/ROADMAP.md` meminta layar **Jual** (cari, pindai, keranjang) di Android Jetpack Compose tanpa perhitungan uang di UI. Ada tiga keputusan desain yang perlu dicatat sebelum menulis kode:
1. Cara memindai barcode (teks/scanner USB-Bluetooth saja vs ditambah kamera ponsel).
2. Apakah aksi `HoldCart`, `ResumeCart`, dan `DropCart` ikut diekspor dan ditampilkan di layar Jual pada tugas `2.3`.
3. Struktur file layar Compose (`MainActivity.kt` vs dipisah ke `LayarJual.kt`).

## Pilihan
1. **Pemindai barcode:**
   - **A1:** Hanya kolom teks manual / scanner USB-Bluetooth (tanpa library baru).
   - **A2:** Tambah pemindai kamera Android memakai **CameraX** (`androidx.camera:camera-{core,camera2,lifecycle,view}:1.7.0`) dan **ML Kit Barcode Scanning bundled** (`com.google.mlkit:barcode-scanning:17.3.0`) agar tetap bekerja offline tanpa Google Play Services. Memerlukan `<uses-permission android:name="android.permission.CAMERA" />`.
2. **Keranjang ditahan:**
   - **B1:** Keranjang aktif saja dulu.
   - **B2:** Sertakan `HoldCart`, `ResumeCart`, dan `DropCart` sekaligus di layar Jual.
3. **Pemisahan file UI:**
   - **C1:** Pisahkan layar Jual ke `LayarJual.kt` (dan komponen kamera ke `PemindaiKamera.kt`).

## Untung rugi
- **A2** memudahkan pemilik toko mencoba langsung di HP tanpa alat scanner fisik dan tetap bekerja offline berkat model ML Kit *bundled*, tetapi menambah ukuran APK (~2,4 MB untuk model ML Kit + dependensi CameraX) serta menambah izin kamera Android.
- **B2** membuat alur kasir di layar Jual lebih lengkap sesuai `ata-core`, namun menambah permukaan kontrak `ata-ffi` dan komponen UI.
- **C1** menjaga `MainActivity.kt` tetap pendek dan mudah dirawat.

## Saran
A1, B1, C1 untuk perubahan paling kecil. Pemilik proyek memilih **A2, B2, C1**.
