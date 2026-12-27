# ADR-0024: Sambungan Android ke Server (`4.2b.0`–`4.2b.5`)

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (dengan 1 syarat pada migrasi `0007`)
- **Terkait:** `docs/rfc/RFC-0014-sambungan-android-ke-server.md`, `docs/ROADMAP.md` tugas `4.2b.0`–`4.2b.5`, `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/adr/ADR-0020-unduh-data-kasir.md`, `docs/adr/ADR-0022-kirim-antrean-dan-status-sinkron.md`, `docs/adr/ADR-0023-sinkron-non-blocking-bug-0027.md`, `docs/BUG.md` (`BUG-0002`, `BUG-0003`, `BUG-0011`, `BUG-0026`, `BUG-0028`)

## Konteks
Tugas `4.2` dan `BUG-0027` telah menyelesaikan inti sinkron naik non-blocking (`ata-core`), endpoint `GET /v1/devices/status`, serta layar jujur `LayarStatusSinkron.kt`. Agar HP Android dapat mendaftar, mengirim antrean, dan mengunduh data toko dari server sungguhan secara aman, diperlukan keputusan arsitektur untuk bootstrap server, pendaftaran HP, pemulihan saat mati mendadak, unduhan otomatis non-blocking, dan library Ed25519.

## Keputusan
Mengesahkan `RFC-0014` dengan ketentuan berikut:

1. **Unduh data sepenuhnya otomatis, tanpa tombol, non-blocking:**
   - Jalan sesudah daftar (`sync_cursor = 0`, `initial_sync_done = 0`) sampai `has_more == false`, saat aplikasi dibuka (`onStart()`), dan berkala tiap **30 detik** selama aplikasi terbuka (`onStart`–`onStop`).
   - Tidak ada tombol "Unduh" atau "Coba lagi" di layar kasir maupun layar "Menyiapkan data toko...".
   - Mengikuti pola `ADR-0023` (`BUG-0027`): baca `sync_cursor` (kunci DB singkat) → lepas kunci → HTTP `GET /v1/sync/downlink` (`connectTimeout = 5_000 ms`, `readTimeout = 10_000 ms`) → terapkan atomik via `terapkan_paket_unduh` (kunci DB singkat), dijaga *single-flight*.
   - Gagal unduh tidak memajukan `sync_cursor`, dicoba lagi otomatis dengan *exponential backoff*, dan terlihat jujur di layar **Status sinkron**.
2. **Syarat pemilik — migrasi lokal `0007_initial_sync_done.sql` memakai `DEFAULT 1`:**
   - Migrasi `0007` menambahkan `initial_sync_done INTEGER NOT NULL DEFAULT 1` pada `device_state` sehingga database lama yang sudah memiliki `device_state` tetap dapat login dan berjualan sesudah migrasi (tidak merusak tes lama).
   - `simpan_identitas_perangkat` wajib menulis `initial_sync_done = 0` secara eksplisit.
   - `ata-core` menahan `Login`, `OpenSession`, `AddItem`, dan `PayCash` dengan `UiErrorCode::DeviceNotReady` selama `initial_sync_done == 0`, dan baru menyetel `1` secara atomik bersama `terapkan_paket_unduh` ketika `has_more == false`.
   - Wajib menambah tes baru yang membuktikan database lama yang sudah punya `device_state` tetap bisa login dan berjualan sesudah migrasi `0007`; tes lama tidak boleh diubah.
3. **Bootstrap data induk & kode daftar lewat CLI internal (`4.2b.0` & `4.2b.1`):**
   - `ata-bootstrap-toko` (`4.2b.0`): membuat `tenant`, `store`, `app_user` (PIN Argon2id via `ata_core::sesi::buat_hash_pin`), dan `role_assignment` dalam transaksi `ata_app` + `set_config('app.tenant_id', ...)`, serta mencatat `app_user` dan `role_assignment` ke `sync_change_log` via `StorePg::catat_perubahan_sync_tx`.
   - `ata-buat-kode-daftar` (`4.2b.1`) + penambahan `store_code` pada `BalasanDaftarPerangkat`.
4. **Pemisahan DB & pemulihan pendaftaran (`4.2b.5`):**
   - `ata.db` lama tetap utuh untuk mode contoh offline; `ata_toko.db` dipakai untuk mode perangkat terdaftar.
   - Build debug menawarkan pilihan awal ("Daftarkan perangkat ke toko" vs "Coba mode contoh (offline)").
   - Pemulihan mati mendadak: sebelum HTTP → ulang kode sama; sesudah server konsumsi kode sebelum lokal tersimpan → penanda `"mendaftar"` meminta kode daftar baru; sesudah `device_state` tersimpan sebelum `initial_sync_done == 1` → lanjut unduh dari `sync_cursor`.
5. **Library Ed25519 (`1A`):**
   - Crate Rust murni `ed25519-dalek` di `ata-ffi` (versi dikunci `=` dan diaudit `cargo-deny` di `4.2b.2`) dengan seed 32 byte dibungkus Android Keystore AES-256-GCM.
6. **Tombol "Kirim sekarang" (`2A`):**
   - Hanya aktif bila `sync.connected == true`.
7. **Pemecahan tugas:**
   - Tugas `4.2b` dipecah menjadi `4.2b.0`, `4.2b.1`, `4.2b.2`, `4.2b.3`, `4.2b.4`, dan `4.2b.5` di `docs/ROADMAP.md`.

## Alasan
- Menjaga kompatibilitas penuh dengan database lama dan seluruh tes yang sudah ada (`DEFAULT 1`).
- Memastikan kasir tidak pernah terblokir oleh internet (baik saat kirim maupun unduh).
- Menghindari ketergantungan C/CMake `aws-lc-sys` pada kompilasi silang Android `arm64-v8a` (`minSdk = 26`).

## Akibat
- Perubahan harga saat keranjang `open` tidak mengubah harga baris yang sudah ada; scan ulang membuat baris terpisah dengan harga baru; `ResumeCart` dari keranjang `held` memperbarui harga dan melaporkan perubahan.
- `BUG-0002`, `BUG-0011`, dan `BUG-0026` tetap wajib ditutup sebelum server dibuka ke internet (`5.5`).
- `BUG-0028` tetap dicatat terbuka sesuai arahan pemilik.
