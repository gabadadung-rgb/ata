# ADR-0056: Rencana Library Offline untuk Input Suara dan Scan Nota Distributor (Bagian B)

- **Status:** Usulan — **Menunggu Persetujuan Pemilik Proyek** (belum ada kode atau dependency yang ditambahkan)
- **Tanggal:** 2027-01-02
- **Terkait:** Bagian B sesudah PR `#155`, aturan *offline-first* dan *Rust core, thin UI*

## Masalah

Pemilik warung ingin mempercepat input barang dan kulakan dengan:
1. **Input Suara (offline):** mengucapkan mis. *"Indomie soto tiga ribu lima ratus per bungkus"*.
2. **Scan Nota Distributor (offline):** memfoto nota kertas lalu mengekstrak daftar barang, jumlah, dan harga untuk **dikonfirmasi per baris** (tidak pernah langsung mengubah database/stok otomatis).

Seluruh proses **wajib berjalan offline** di HP Android `arm64-v8a` tanpa mengirim audio/foto ke cloud.

## Pilihan Library & Perbandingan

### 1. Input Suara Offline (Speech-to-Text Bahasa Indonesia)

| Pilihan | Perkiraan Ukuran APK (`arm64-v8a`) | Akurasi Bahasa Indonesia | Offline? | Catatan & Risiko |
|---|---|---|---|---|
| **A. `whisper.cpp` (model `tiny` / `base` q5_1)** | +45 MB (`tiny`) s.d. +65 MB (`base`) *(atau unduh model sekali saat Wi-Fi)* | **Baik–Sangat Baik** untuk istilah lokal & angka | Ya, 100% lokal | Perlu binding C++/JNI atau `whisper-rs`, lebih berat di RAM HP kelas bawah. |
| **B. Vosk (`vosk-model-small-id`)** | +38–42 MB (lib + model) | **Cukup–Baik** untuk kosakata barang pendek | Ya, 100% lokal | Lisensi Apache-2.0, lebih ringan & cepat di HP RAM 3–4 GB; kurang akurat di lingkungan warung bising. |
| **C. Android `SpeechRecognizer` (`EXTRA_PREFER_OFFLINE`)** | **+0 MB** | Bergantung paket suara HP | Sebagian (perlu paket Bahasa Indonesia terunduh) | Tidak seragam antar merek HP; beberapa HP Android murah tidak punya model `id-ID` offline. |

**Saran:** **Opsi B (Vosk model kecil `id`)** bila ingin ukuran APK terkendali dan kompatibel HP RAM kecil, atau **Opsi A (`whisper.cpp` model `tiny` diunduh opsional)** bila akurasi kalimat panjang menjadi prioritas utama. Parser teks hasil suara → `(nama, harga, satuan)` **wajib berada di `ata-core` (Rust)**.

### 2. Scan Nota Distributor Offline (OCR)

| Pilihan | Perkiraan Ukuran APK (`arm64-v8a`) | Akurasi Nota Struk / Kertas | Offline? | Catatan & Risiko |
|---|---|---|---|---|
| **A. ML Kit Text Recognition v2 (bundled Latin)** | **+4–6 MB** | **Baik** untuk nota cetak thermal/dot-matrix | Ya, 100% lokal (bundled) | Sudah satu ekosistem dengan ML Kit Barcode (`ADR-0052`), tanpa Play Services, API sederhana. |
| **B. Tesseract (`tessdata_fast` `ind`+`eng`)** | +18–25 MB | **Cukup–Baik** (nota foto miring butuh praproses kuat) | Ya, 100% lokal | Lebih lambat di CPU HP dan integrasi NDK lebih kompleks. |
| **C. PaddleOCR (ONNX Runtime / ncnn)** | +20–30 MB | **Sangat Baik** untuk teks miring/redup | Ya, 100% lokal | Kompleksitas build & ukuran APK jauh lebih besar. |

**Saran:** **Opsi A (ML Kit Text Recognition bundled Latin)** karena paling kecil (+4–6 MB), cepat, sudah terbukti selaras dengan `ADR-0052`, dan sepenuhnya offline. Seluruh penguraian baris teks mentah OCR menjadi usulan barang/jumlah/harga **wajib dilakukan di `ata-core` (Rust)**.

## Aturan Keamanan & UX Wajib (Berlaku untuk Semua Opsi)
- Hasil **Input Suara** maupun **Scan Nota** **tidak pernah langsung disimpan** ke database atau mengubah stok.
- Aplikasi selalu menampilkan **layar konfirmasi per baris** untuk disetujui/diedit/dibatalkan oleh owner (dan tetap diperiksa ulang izin & PIN di `ata-core`).
- Foto nota sementara dan rekaman audio **dihapus otomatis** setelah diproses kecuali pemilik memilih menyimpannya.

## Keputusan yang Diminta dari Pemilik
1. Untuk **Input Suara**: setuju **Vosk kecil (`+40 MB`)** atau **`whisper.cpp` (`+45–65 MB` / unduh opsional)**?
2. Untuk **Scan Nota**: setuju **ML Kit Text Recognition bundled (`+4–6 MB`)**?
