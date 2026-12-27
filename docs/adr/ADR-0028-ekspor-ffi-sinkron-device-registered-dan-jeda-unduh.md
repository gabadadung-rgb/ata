# ADR-0028: Ekspor FFI Sinkronisasi & Pengamat, `device_registered`, dan Jeda Unduh

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (tugas `4.2b.4`)
- **Terkait:** `docs/ROADMAP.md` tugas `4.2b.4`, `docs/adr/ADR-0023-sinkron-non-blocking-bug-0027.md`, `docs/adr/ADR-0024-sambungan-android-ke-server.md`, `docs/adr/ADR-0027-status-unduh-dan-backoff-otomatis.md`, `docs/BUG.md` (`BUG-0038`, `BUG-0048`, `BUG-0049`, `BUG-0050`), `crates/ata-core/src/ui.rs`, `crates/ata-ffi/src/lib.rs`, `android/app/src/main/java/id/ata/kasir/`

## Konteks
Pada saat mulai mengerjakan tugas `4.2b.4` (Android reaktif, unduh otomatis, dan pemicu berkala), ditemukan bahwa `crates/ata-ffi/src/lib.rs` belum mengekspor:
- `FfiPengirimSinkron`, `pasang_pengirim_sinkron`, dan `picu_sinkron` (terlewat dari `4.2b.2`).
- `FfiPengamatState`, `subscribe`, dan `unsubscribe`.
Selain itu, `BUG-0038` (`initial_sync_done = false` saat `device_state` kosong) dan `BUG-0048` (pekerja unduh belum bisa dijeda saat aplikasi di latar belakang) perlu diputuskan.

## Keputusan
1. **Ekspor FFI sinkronisasi arah naik dan pengamat state (`ata-ffi`):**
   - Mengekspor `FfiPengamatState`, `FfiMesinKasir::subscribe`, dan `FfiMesinKasir::unsubscribe`.
   - Mengekspor `FfiPengirimSinkron`, `FfiPemicuSinkron`, `FfiStatusBalasanPerintah`, `FfiStatusPerangkat`, `FfiPerintahKirim`, `FfiBalasanKirim`, `FfiBalasanStatusServer`, `FfiErrorKirimJaringan`, `FfiStatusHasilSinkron`, `FfiRingkasanSinkron`, `FfiMesinKasir::pasang_pengirim_sinkron`, dan `FfiMesinKasir::picu_sinkron`.
   - Tidak menambah library baru (`Cargo.lock` tidak berubah).
2. **`BUG-0038` — Pilihan A (`device_registered: bool`):**
   - Menambahkan field `device_registered: bool` pada `SyncView` dan `FfiSyncView` (`true` bila baris `device_state` ada, `false` bila belum ada).
   - Field `initial_sync_done: bool` tetap tidak berubah agar kompatibel penuh dengan migrasi `0007` dan tes lama.
3. **`BUG-0048` — Pilihan A (`jeda_unduh` / `lanjutkan_unduh`):**
   - Menambahkan `dijeda: bool` pada `KoordUnduh`, serta metode `jeda_unduh()` dan `lanjutkan_unduh()` pada `MesinKasir` dan `FfiMesinKasir`.
   - Selama `dijeda == true`, pekerja unduh tidak menjalankan percobaan ulang backoff maupun gelombang lanjutan baru. Saat `lanjutkan_unduh()` dipanggil (`MainActivity.onStart()`), pekerja langsung melanjutkan pekerjaan atau jadwal backoff yang tertunda.
4. **Ketahanan callback Kotlin:**
   - Pemanggilan `obs.saat_berubah(...)` di `IntiMesin::kirim_ke_pengamat` dibungkus `std::panic::catch_unwind` sehingga error/exception pada satu pengamat Kotlin tidak menghentikan pengamat lain maupun mematikan thread pekerja.
   - `KasirViewModel` juga melindungi callback `saatBerubah` dan seluruh panggilan `picu_sinkron` selalu dijalankan di luar Main thread (`dispatcherIo`).
5. **Mode data contoh & status layar jujur:**
   - Pengirim/pengunduh tidak dipasang pada mode data contoh; alamat server dan pendaftaran menunggu tugas `4.2b.5`.
   - `LayarStatusSinkron` tidak menampilkan label **"Terhubung"** sebelum pernah ada sinkronisasi yang berhasil (`lastSyncAtMs != null`). Tombol **"Kirim sekarang"** tetap hanya aktif saat `sync.connected == true`.
6. **`BUG-0050` diperbaiki, `BUG-0049` dicatat:**
   - `KlienSinkronHttps.kt` memindahkan `openConnection()` ke dalam blok `try { ... } finally { conn?.disconnect() }`.
   - Timeout baca yang bukan batas total dicatat sebagai `BUG-0049` (risiko Sedang, wajib ditutup sebelum `5.5`).

## Alasan
- Menjaga kompatibilitas penuh dengan database lama dan tes yang sudah ada.
- Mematuhi prinsip non-blocking `ADR-0023` dan hemat baterai/kuota di latar belakang Android.
- Mencegah error pada callback lintas bahasa (UniFFI) meruntuhkan proses aplikasi atau pekerja sinkronisasi.

## Akibat
- Layar `4.2b.5` nantinya tinggal memanggil satu titik pemasangan klien (`pasangKlienSinkron`) setelah pendaftaran perangkat selesai, sementara `onStart`/`onStop`, `subscribe`/`unsubscribe`, dan pemicu berkala 30 detik sudah siap dipakai.
