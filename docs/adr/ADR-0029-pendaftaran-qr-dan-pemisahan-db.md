# ADR-0029: Pendaftaran QR, Pemisahan Database, dan Unduhan Awal (`4.2b.5`)

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (dengan 1 tambahan tentang kegagalan koneksi selain timeout)
- **Terkait:** `docs/rfc/RFC-0015-pendaftaran-qr-dan-pemisahan-db.md`, `docs/rfc/RFC-0014-sambungan-android-ke-server.md`, `docs/ROADMAP.md` tugas `4.2b.5`, `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/adr/ADR-0024-sambungan-android-ke-server.md`, `docs/adr/ADR-0026-kode-daftar-dan-device-code.md`, `docs/adr/ADR-0027-status-unduh-dan-backoff-otomatis.md`, `docs/adr/ADR-0028-ekspor-ffi-sinkron-device-registered-dan-jeda-unduh.md`, `docs/BUG.md` (`BUG-0039`, `BUG-0042`, `BUG-0045`)

## Konteks
Setelah PR `#32` (`4.2b.3`) dan PR `#33` (`4.2b.4`) lolos CI dan di-merge ke `main`, tugas `4.2b.5` membutuhkan mekanisme pendaftaran perangkat Android tanpa mengetik `tenant_id` maupun kode daftar secara manual, pemisahan database contoh vs database terdaftar, layar **"Menyiapkan data toko..."** dengan progres, serta penutupan prasyarat `BUG-0039`, `BUG-0042`, dan `BUG-0045`.

## Keputusan
Mengesahkan `RFC-0015` dengan ketentuan berikut:

1. **Format isi QR & cadangan tempel teks (`1A`):**
   - Menggunakan JSON ringkas satu baris berversi (`{"v":1,"url":"https://...","tenant_id":"...","code":"..."}`), isi QR dan teks cadangan sama persis (satu parser & satu validator di Android).
   - Mekanisme pindai 1 QR / tempel 1 teks ini **menggantikan "form pendaftaran"** pada `RFC-0014`.
2. **Alamat server wajib HTTPS (`2A`):**
   - Wajib `https://` di CLI `ata-buat-kode-daftar` (saat `--server-url` diisi) maupun di Android tanpa pengecualian.
3. **Konfirmasi nama server sebelum `enroll`:**
   - Setelah QR dipindai atau teks ditempel, aplikasi wajib menampilkan alamat/nama server dan meminta konfirmasi pengguna sebelum mengirim `POST /v1/devices/enroll` (mencegah QR palsu).
4. **QR di CLI & library baru (`4A`):**
   - Menambahkan `qrcode = { version = "=0.15.0", default-features = false }` khusus di `crates/ata-server/Cargo.toml` (lisensi `MIT OR Apache-2.0`, sesuai `deny.toml` tanpa pengecualian baru).
   - Flag `--server-url` pada `ata-buat-kode-daftar` bersifat opsional; bila tidak diisi, CLI mencetak peringatan bahwa QR tidak dibuat.
5. **Prasyarat `BUG-0039`, `BUG-0042` (`5B`), dan `BUG-0045`:**
   - `BUG-0039`: `hash_kode_daftar` dan `pesan_bukti_kunci` dipindahkan ke `ata-core` dengan `tenant_id: &[u8; 16]` (**tanpa dependensi `uuid` baru di `ata-core`**), dipakai ulang oleh `ata-server`, dan diekspor lewat `buat_bukti_daftar_ed25519` di `ata-ffi`.
   - `BUG-0042`: pisahkan `UiErrorCode::InvalidInput`, varian baru `UiErrorCode::AlreadyRegistered` (`5B`), dan `UiErrorCode::DbError` tanpa membocorkan teks SQL/path mentah.
   - `BUG-0045`: pakai langsung `zeroize = "=1.9.2"` yang sudah ada di `Cargo.lock` pada `ata-ffi` (`Zeroizing`), serta `seed.fill(0)` di `finally` sisi Kotlin.
6. **Pemisahan DB, pemulihan `"mendaftar"`, & guard latar:**
   - `ata.db` + `ata_db_key.bin` lama dibiarkan utuh untuk mode contoh (debug saja); mode terdaftar memakai `ata_toko.db` + `ata_toko_db_key.bin` + `ata_device_seed.bin` (terbungkus Android Keystore, tulis atomik, *fail-closed*).
   - Bila aplikasi mati sesudah `status_daftar = "mendaftar"` dan `ata_toko.db` belum berisi `device_state`, minta kode daftar baru; bila `device_state` sudah ada, perlakukan sebagai terdaftar dan lanjut ke unduhan awal.
   - Pastikan unduhan tidak dilanjutkan bila aplikasi sudah di latar saat klien baru dipasang (`jedaUnduh()` bila `!aplikasiAktif`).
7. **Pembedaan `409` dan kegagalan `enroll` saat aplikasi tetap hidup:**
   - `409 ENROLLMENT_CODE_ALREADY_USED` dan `409 DEVICE_CONFLICT` dipisahkan tipenya dan pesannya.
   - Timeout, `5xx`, dan balasan rusak tetap berstatus `"mendaftar"` dan tidak boleh mencoba ulang QR lama.
8. **Tambahan pemilik — kegagalan koneksi selain timeout:**
   - **Pasti permintaan belum terkirim** (gagal DNS / `UnknownHostException`, koneksi ditolak / `ConnectException`, atau gagal TLS saat *handshake* / `SSLException` pada *handshake*): `status_daftar` kembali ke **`"belum"`**, dan **QR yang sama boleh dicoba lagi**.
   - **Tidak pasti apakah permintaan sudah terkirim** (koneksi putus di tengah atau `IOException` lain): `status_daftar` tetap **`"mendaftar"`**, dan pengguna diminta **kode daftar baru**.
   - **Kedua cabang ini wajib memiliki unit test JVM pada PR-3 (`4.2b.5c`).**
9. **Progres layar "Menyiapkan data toko..." (PR-1 / `4.2b.5a`):**
   - Menambahkan `downlink_pages_done: u64` dan `downlink_changes_done: u64` pada `SyncView` dan `FfiSyncView` di memori `DalamMesin` (tanpa migrasi DB baru untuk MVP; posisi sebenarnya tetap tersimpan di `device_state.sync_cursor` dan `initial_sync_done`).
   - Layar tanpa tombol unduh manual, otomatis coba lagi sampai `initial_sync_done == true`.
10. **Pemecahan 4 PR kecil & disiplin kerja:**
    - `4.2b.5a` (PR-1): Core & FFI prasyarat (`BUG-0039`, `BUG-0042`, `BUG-0045` sisi Rust, progres unduhan `SyncView`/`FfiSyncView` + tes).
    - `4.2b.5b` (PR-2): Server CLI QR (`ata-buat-kode-daftar` + `qrcode = "=0.15.0"` + `--server-url` opsional).
    - `4.2b.5c` (PR-3): Android logika & penyimpanan (parser QR/teks, `POST /v1/devices/enroll`, pemetaan `409` + kegagalan koneksi pasti vs tidak pasti, pemisahan DB, seed Keystore + `fill(0)`, pemulihan `"mendaftar"`, guard latar + unit test JVM).
    - `4.2b.5d` (PR-4): Android layar UI & pemindai QR (pilihan awal debug, pindai QR/tempel teks, konfirmasi nama server, pemulihan `"mendaftar"`, layar **"Menyiapkan data toko..."**).
    - Tiap PR wajib menulis tes dulu dan menunjukkan tes gagal sebelum kode produksi; sebelum `4.2b.5` selesai wajib dilakukan tes dan penilaian adversarial 6 area.

## Alasan
- Menjaga pengalaman pendaftaran kasir sederhana dan aman dari QR palsu tanpa mengetik UUID/kode panjang.
- Mematuhi prinsip kode sekali pakai (`ADR-0017`): hanya kegagalan yang **pasti** belum mengonsumsi kode di server yang boleh mengizinkan QR sama dicoba ulang.
- Tidak menambah dependensi yang tidak perlu (`uuid` di `ata-core`, `zeroize` sudah ada di `Cargo.lock`, `qrcode` berlisensi `MIT OR Apache-2.0`).

## Akibat
- Prasyarat `BUG-0039`, `BUG-0042`, dan `BUG-0045` ditutup bersama `4.2b.5a`–`4.2b.5c`.
- Uji pemindaian QR fisik, Android Keystore asli, dan pendaftaran *end-to-end* ke server HTTPS baru dapat dilakukan setelah perangkat fisik dan server HTTPS tersedia (`5.5`).
