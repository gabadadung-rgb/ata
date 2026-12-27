# RFC-0016: Sinkronisasi Saat Aplikasi Tertutup di Android

- **Status:** Usulan (belum disetujui; **jangan dikodekan dan jangan menambah library**)
- **Tanggal:** 2026-12-27
- **Terkait:** `docs/adr/ADR-0030-hapus-tombol-kirim-sekarang.md`, `docs/adr/ADR-0024-sambungan-android-ke-server.md`, `docs/adr/ADR-0028-ekspor-ffi-sinkron-device-registered-dan-jeda-unduh.md`

## Masalah
Setelah tombol **"Kirim sekarang"** dihapus (`ADR-0030`), sinkronisasi otomatis hanya berjalan ketika aplikasi berada di layar depan (`onStart`–`onStop`):
- Segera setelah transaksi (`SetelahTransaksi`).
- Saat aplikasi dibuka (`SaatAplikasiDibuka`).
- Berkala tiap 30 detik (`Berkala`).

Jika kasir berjualan dalam mode offline lalu langsung menutup aplikasi (atau mengunci layar HP), transaksi tetap aman di `ata_toko.db`, tetapi baru akan terkirim ketika aplikasi dibuka kembali.

## Pilihan

### Pilihan A: Tetap sinkron hanya saat aplikasi di depan (MVP sekarang)
- **Cara kerja:** Tidak ada pekerja latar sistem Android.
- **Untung:** Tanpa library baru, hemat baterai, paling sederhana, tidak ada risiko dua proses membuka `ata_toko.db` bersamaan.
- **Rugi:** Bila kasir langsung menutup aplikasi setelah jualan offline, server baru menerima catatan saat aplikasi dibuka kembali keesokan harinya.

### Pilihan B: Android `WorkManager` (library baru `androidx.work:work-runtime-ktx`)
- **Cara kerja:** Saat ada `unsent_count > 0` atau saat `onStop`, jadwalkan satu pekerjaan *one-off* dengan syarat jaringan tersedia (`NetworkType.CONNECTED`).
- **Untung:** Didukung resmi oleh Android, tahan *restart* HP, hemat baterai karena dijalankan saat ada koneksi.
- **Rugi:** Memerlukan **persetujuan library baru**, membuka `ata_toko.db` dari konteks pekerja latar (wajib koordinasi kunci tunggal / single-flight agar tidak bentrok dengan `MainActivity` yang sedang aktif), serta perlu pengujian di berbagai vendor HP yang membatasi latar belakang.

### Pilihan C: `JobScheduler` bawaan Android (tanpa library baru)
- **Cara kerja:** Memakai API bawaan Android (`minSdk 26`).
- **Untung:** Tanpa library baru.
- **Rugi:** Kode koordinasi dan retry lebih rumit dibanding `WorkManager`, tetap harus menjaga koordinasi akses tunggal ke `ata_toko.db` dan `KlienSinkronHttps`.

## Risiko Utama yang Wajib Ditangani Bila Diaktifkan
1. **Akses bersamaan ke SQLCipher (`ata_toko.db`) dan rantai `outbox`:** pekerja latar dan UI tidak boleh mengirim dua batch paralel atau membuka dua instance `MesinKasir` tanpa koordinasi.
2. **Keamanan kunci:** Android Keystore harus dapat membuka kunci saat layar terkunci / perangkat baru menyala (*boot*).
3. **Baterai dan kuota:** tidak boleh melakukan *polling* rapat saat aplikasi tertutup; cukup kirim ulang ketika masih ada antrean belum terkirim (`unsent_count > 0`) dan koneksi tersedia.
4. **Kepatuhan `device_state`:** tetap menghormati status tahan (`held_status`) dan tidak menghapus antrean di luar `durable_seq`.

## Saran
- Untuk fase **MVP (`4.2b.5`)**, pilih **Pilihan A** (tidak ada kode baru dan tidak ada library baru).
- Evaluasi **Pilihan B (`WorkManager`)** pada fase persiapan pilot (`5.5` / setelah uji lapangan `5.6`) jika toko membutuhkan transaksi cepat sampai ke server meskipun aplikasi langsung ditutup sesudah kasir berjualan.

## Keputusan yang Diminta dari Pemilik
- Memilih **Pilihan A**, **Pilihan B** (beserta persetujuan library baru), atau **Pilihan C** untuk fase sesudah `4.2b.5`.
