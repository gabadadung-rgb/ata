# Peta Aturan & Perlindungan Wajib untuk UI Baru

> **Arsip kode Android/Kotlin lama:** tag git `arsip-android-kotlin-20261231` (commit `24d26a3` pada `main`).
> Dokumen ini mencatat seluruh aturan, perlindungan keamanan, dan perilaku yang **hanya** ada di proyek `android/` (Kotlin, XML, atau unit test Kotlin) sebelum penghapusan agar **wajib diterapkan ulang** pada UI baru.

Aturan uang, stok, tanggal bisnis WIB, UUIDv7, validasi URL/UUID/hex, JSON protokol, QR pendaftaran, dan rencana alur pendaftaran berada di `crates/ata-core` dan diekspor lewat `crates/ata-ffi`.

> **Peringatan audit izin:** Cek login dan peran di `ata-core` **BELUM diaudit**. Secara khusus, `simpan_barang_baru` (`crates/ata-core/src/buat_barang.rs`) **tidak memeriksa** login maupun peran pengguna.

---

## 1. Jaringan HTTPS, TLS, Redirect, Timeout, dan Batas Ukuran
Sumber arsip: `android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt`, `KlienSinkronHttpsTest.kt`, `KlienSinkronHttpsTrustAnchorTest.kt`.

1. **Wajib HTTPS saja (`HttpsURLConnection`)** — tolak koneksi non-HTTPS / HTTP biasa.
2. **Dilarang mengikuti redirect (`instanceFollowRedirects = false`)** — seluruh HTTP `300..399` wajib ditolak sebagai error jaringan / `TidakPasti` (terbukti di `redirect_302_ditolak_dan_tidak_diikuti`).
3. **Cache HTTP dimatikan (`useCaches = false`).**
4. **Timeout wajib (`ADR-0023`):**
   - Sambung (`connectTimeout`): `5_000 ms`.
   - Baca (`readTimeout`): `10_000 ms`.
   - Nilai timeout wajib `> 0`.
5. **Batas ukuran balasan (anti-OOM):**
   - JSON protokol (`trust-anchor`, `status`, `commands`, `enroll`, error `409`): maksimal `65_536 byte` (`64 KiB`).
   - Paket unduh downlink (`GET /v1/sync/downlink`): maksimal `1_048_576 + 1_024 byte` (`1 MiB + 1 KiB`), dicek dari `Content-Length` maupun pembacaan stream berbatas (`bacaDenganBatas`).
   - `limit` downlink wajib `1..=1000`, `cursor` wajib `>= 0`.
   - `epoch` dan `cursor_token` jika ada tidak boleh UUID nol (`0000...`).
6. **Validasi `trust-anchor`:** `GET /v1/devices/trust-anchor` memeriksa `tenant_id` cocok, `verify_key_ed25519_hex` 32 byte valid; HTTP `503` dengan `"TRUST_ANCHOR_NOT_CONFIGURED"` mengembalikan `null` (belum dikonfigurasi).
7. **Kirim perintah (`POST /v1/commands`) & tanya status (`GET /v1/devices/status`):**
   - `429` dan `500..599` dipetakan ke `ServerSementara`.
   - `400/404` pada status mengembalikan `PermintaanDitolak` dengan kode `error` (fallback `HTTP_$code` bila error bukan JSON).
8. **Pendaftaran perangkat (`POST /v1/devices/enroll`) — tanpa retry otomatis:**
   - Fase 1 (`connect()`, termasuk DNS & TLS handshake) dipisahkan dari Fase 2 (menulis body & membaca balasan).
   - `UnknownHostException`, `ConnectException`, dan `SSLException` sebelum body ditulis → `PastiBelumTerkirim` (aman mengulang QR).
   - `SocketTimeoutException` atau `IOException` saat sambung/kirim/baca → `TidakPasti` (kode mungkin sudah terpakai; wajib minta kode baru).
   - Pemetaan HTTP status ketat: `400`, `403`, `404`, `409` (`ENROLLMENT_CODE_ALREADY_USED` vs `DEVICE_CONFLICT`), `410` (`ENROLLMENT_CODE_REVOKED` vs `ENROLLMENT_CODE_EXPIRED`).
9. **Catatan:** *Certificate pinning* belum pernah diimplementasikan di Kotlin lama (hanya validasi TLS bawaan platform Android). Jika dibutuhkan sebelum pilot, putuskan lewat RFC/ADR terpisah.

---

## 2. Penyimpanan Kunci Database, Seed Ed25519, dan Status Pendaftaran
Sumber arsip: `PenyimpanKunciDb.kt`, `StatusPendaftaran.kt`, `AndroidManifest.xml`, `ImplementasiDaftarPerangkat.kt`.

1. **Backup cloud/ADB dimatikan:** `android:allowBackup="false"` di manifest.
2. **Folder tanpa backup:** seluruh file sensitif disimpan di `context.noBackupFilesDir`:
   - Mode contoh offline: `ata.db` + `ata_db_key.bin`.
   - Mode toko terdaftar: `ata_toko.db` + `ata_toko_db_key.bin`. (File `ata.db` lama tidak pernah dihapus atau ditimpa.)
   - Seed privat Ed25519: `ata_device_seed.bin`.
   - Status pendaftaran: `ata_enroll_state.json`.
3. **Pembungkusan kunci dengan hardware/platform keystore:**
   - Kunci utama `AES/GCM/NoPadding` 256-bit (tag 128-bit) di `AndroidKeyStore` (`alias = ata_db_master_key`).
   - Format file terbungkus: `[versi=1 (1 byte)][panjang_iv (1 byte)][iv][ciphertext+tag]`.
   - Tulis atomik: tulis ke `*.tmp` → `flush()` → `fd.sync()` → `renameTo()`. Hapus `.tmp` saat gagal.
4. **Fail-closed bila kunci hilang/rusak:** jika file DB (`ata.db` / `ata_toko.db`) sudah ada tetapi file kunci hilang, korup, atau gagal didekripsi, **wajib gagal** dan **tidak pernah** membuat kunci baru yang menimpa data toko.
5. **Pembersihan memori (`zeroize`):** buffer kunci DB dan seed Ed25519 wajib ditimpa nol (`fill(0)`) di blok `finally` segera setelah dipakai.
6. **Status pendaftaran fail-closed:** jika `ata_enroll_state.json` gagal dibaca (`IOException`), kembalikan penanda `fileRusak = true` agar UI tidak menganggap perangkat aman/belum terdaftar.

---

## 3. Alur Pendaftaran Perangkat Tahan Mati Mendadak (`ADR-0029`)
Sumber arsip: `PengaturDaftarPerangkat.kt`, `PengaturDaftarPerangkatTest.kt`.

Urutan wajib satu kali daftar (tidak boleh dijalankan ganda bersamaan via kunci atomik):
1. Tulis `seed` Ed25519 dan status `"mendaftar"` secara atomik **sebelum** menyentuh jaringan.
2. Buat bukti tanda tangan Ed25519 lewat `ata-ffi`, lalu **nol-kan `seed`** di blok `finally`.
3. Kirim `POST /v1/devices/enroll` **tanpa retry otomatis**.
4. Bila `201` valid: simpan identitas (plus `verify_key_ed25519` bila ada) ke `ata_toko.db`.
5. Ubah status lokal menjadi `"terdaftar"`.
6. Pasang klien HTTPS sinkron ke `MesinKasir`.
7. Bila langkah 5 atau 6 gagal sesudah langkah 4 berhasil, laporkan sebagai `BerhasilDenganPeringatan` (bukan gagal ulang QR).

---

## 4. Siklus Hidup Sinkronisasi (`onStart` / `onStop`)
Sumber arsip: `PengendaliSiklusSinkron.kt`, `PengendaliSiklusSinkronTest.kt`.

1. **`lanjutkanUnduh()` dan `jedaUnduh()` dipanggil langsung di thread pemanggil** (tidak mengantre di belakang executor jaringan) agar tidak tertahan oleh `picuSinkron`.
2. **Urutan saat aplikasi dibuka (`onStart`) atau klien siap di depan:** `lanjutkanUnduh()` terlebih dahulu, baru pemicu satu kali (`SAAT_APLIKASI_DIBUKA`, `lewatiBackoffUnduh = true`), lalu mulai jadwal berkala.
3. **Jadwal berkala memakai `scheduleWithFixedDelay`** (bukan `scheduleAtFixedRate`) agar tidak menumpuk setelah sinkron lama.
4. **Saat masuk latar (`onStop`):** hentikan jadwal berkala dan panggil `jedaUnduh()` langsung.
5. **Isolasi error:** kegagalan pada `onPicuUnduh` tidak boleh menghentikan `onPicuSinkron`, dan error tidak boleh mematikan thread penjadwal.

---

## 5. Pemisahan Data Contoh Build Debug vs Release
Sumber arsip: `android/app/src/debug/java/id/ata/kasir/DataContohDev.kt` dan `android/app/src/release/java/id/ata/kasir/DataContohDev.kt`.

- Build rilis **tidak boleh** memuat data contoh atau login palsu.
- Fitur `dev-seed` di `ata-ffi` hanya boleh aktif pada build pengembangan/pengujian.

---

## 6. Perilaku UI / Perangkat Keras yang Hanya Ada di Kotlin
Sumber arsip: `MainActivity.kt`, `LayarBayar.kt`, `LayarTutupKasir.kt`, `LayarTambahBarang.kt`, `LayarJualSatuan.kt`, `PemindaiKamera.kt`, `PlatformKasir.kt`.

1. **Filter ketikan angka (`Char::isDigit`)** pada kolom nominal uang/berat/jumlah/pengingat hari (murni UX ketikan; validasi aturan tetap di Rust).
2. **Kolom PIN wajib dikosongkan** setelah setiap percobaan login, baik **berhasil** maupun **gagal**.
3. **Pemindai kamera barcode/QR:** izin `CAMERA` opsional (`required="false"`), model ML Kit dibundel agar bekerja **offline** (`ADR-0011`).
4. **Penghapusan `android/` juga menghapus tes JVM/instrumentasi berikut** (sebagian sudah ada padanannya di `crates/ata-core/tests/`):
   - `HitungSatuanAndroidTest.kt`
   - `KlienSinkronHttpsTest.kt`
   - `KlienSinkronHttpsTrustAnchorTest.kt`
   - `LayarTambahBarangValidasiTest.kt`
   - `PengaturBarangSatuanTest.kt`
   - `PengaturDaftarPerangkatTest.kt`
   - `PengaturStateLayarKasirTest.kt`
   - `PengendaliSiklusSinkronTest.kt`
   - `RustFfiHostSmokeTest.kt`
   - `UjiRuntimeFfiTest.kt` (androidTest)
   Saat UI baru dibangun, seluruh skenario di atas (terutama jaringan HTTPS, redirect, timeout, batas ukuran, penyimpanan kunci fail-closed, alur tahan mati mendadak, dan siklus hidup sinkron) wajib dibuatkan tes otomatis baru pada stack UI baru.

---

## 7. Hal Kecil yang Belum Pernah Dites & Catatan Pagar
- **`cek-thin-ui` saat ini dilewati** karena direktori Kotlin (`android/`) sudah dihapus. **Pagar otomatis untuk UI baru wajib ada sebelum kode UI baru mulai ditulis.**
- *Certificate pinning* belum pernah ada.
- Pembandingan perilaku `org.json` bawaan Android asli terhadap `serde_json` (`PR-2.9b`).
- Uji ketahanan mati mendadak di perangkat fisik Android untuk `PenyimpanKunciDb` dan `StatusPendaftaran`.
