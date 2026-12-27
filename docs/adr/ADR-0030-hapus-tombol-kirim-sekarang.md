# ADR-0030: Hapus Tombol "Kirim sekarang" pada Aplikasi Android

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Menggantikan sebagian:** Keputusan `2A` (tombol "Kirim sekarang") pada `docs/rfc/RFC-0014-sambungan-android-ke-server.md` dan poin 6 `docs/adr/ADR-0024-sambungan-android-ke-server.md` serta catatan tombol di `docs/adr/ADR-0028-ekspor-ffi-sinkron-device-registered-dan-jeda-unduh.md` (**ADR lama tidak diubah**).
- **Terkait:** `docs/rfc/RFC-0016-sinkron-saat-aplikasi-tertutup.md`, `android/app/src/main/java/id/ata/kasir/LayarStatusSinkron.kt`, `android/app/src/main/java/id/ata/kasir/PengendaliSiklusSinkron.kt`

## Konteks
Sebelumnya (`RFC-0014` / `ADR-0024`), layar Status sinkron menyediakan tombol **"Kirim sekarang"** yang aktif saat `sync.connected == true`. Dalam penggunaan toko nyata, kasir dan pemilik tidak seharusnya perlu memikirkan atau menekan tombol sinkronisasi secara manual.

## Keputusan
1. **Hapus tombol "Kirim sekarang"** dari `LayarStatusSinkron.kt` beserta fungsi khusus pemanggilnya di sisi Android (`onKirimSekarang`, `KasirViewModel.kirimSekarang()`, dan `PengendaliSiklusSinkron.kirimSekarang()`).
2. **Sinkronisasi berjalan otomatis** melalui pemicu yang sudah ada:
   - Segera setelah transaksi pembayaran selesai disimpan lokal (`PemicuSinkron::SetelahTransaksi` di `ata-core/src/ui.rs`).
   - Saat aplikasi dibuka kembali (`onStart` -> `SAAT_APLIKASI_DIBUKA`).
   - Berkala tiap 30 detik selama aplikasi di depan (`scheduleWithFixedDelay` -> `BERKALA`), dan tetap mencoba lagi setelah jaringan putus.
3. **Status sinkron tetap ditampilkan jujur** di layar Status sinkron: jumlah belum terkirim, jumlah belum masuk cadangan, urutan terakhir terkirim, urutan terakhir dicadangkan, waktu sinkron terakhir, status unduhan data toko, dan pesan gangguan/tahanan bila ada.
4. **Sinkronisasi saat aplikasi tertutup** tidak dikerjakan pada keputusan ini; diusulkan terpisah melalui `RFC-0016`.
5. `PemicuSinkron::Manual` di `ata-core` / `ata-ffi` tetap dipertahankan sementara untuk kebutuhan internal dan pengujian Rust yang sudah ada.

## Alasan
- Pengalaman kasir lebih sederhana: transaksi tersimpan lokal dan terkirim otomatis tanpa harus menekan tombol.
- Mengurangi salah paham pengguna yang mengira tombol harus ditekan setiap selesai jualan.

## Akibat
- Layar Status sinkron kini bersifat informatif (baca saja).
- Jika dibutuhkan pengiriman saat aplikasi tidak sedang dibuka di layar depan, keputusannya akan diambil lewat `RFC-0016`.
