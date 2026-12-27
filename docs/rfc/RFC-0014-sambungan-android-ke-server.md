# RFC-0014: Sambungan Android ke Server (Tugas `4.2b`)

- **Tanggal:** 2026-12-27
- **Status:** Usulan (belum ada ADR dan belum ada kode; menunggu persetujuan pemilik)
- **Arah awal pemilik:** `1A` (library Ed25519 diputuskan di RFC ini), `2A` (tombol "Kirim sekarang" hanya aktif bila `sync.connected == true`), `3A` (tulis RFC-0014 dulu sebelum ADR dan kode)
- **Terkait:** `docs/ROADMAP.md` tugas `4.2b`, `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/adr/ADR-0020-unduh-data-kasir.md`, `docs/adr/ADR-0022-kirim-antrean-dan-status-sinkron.md`, `docs/adr/ADR-0023-sinkron-non-blocking-bug-0027.md`, `docs/BUG.md` (`BUG-0002`, `BUG-0011`, `BUG-0026`, `BUG-0028`)

## Masalah
Tugas `4.2` dan `BUG-0027` sudah selesai di sisi `ata-core`, `ata-server`, dan layar jujur `LayarStatusSinkron.kt`, tetapi HP Android belum bisa mendaftar dan mengirim/mengunduh ke server sungguhan. Ada 8 pertanyaan desain yang wajib diputuskan sebelum menulis kode.

---

## Jawaban 8 Pertanyaan Desain

### 1. Unduh data setelah daftar (pengguna, barang, harga)
- Jalur server **`GET /v1/sync/downlink`** dan penerap lokal **`terapkan_paket_unduh`** (`ata-core::sinkron_turun`) sudah tersedia dari tugas `4.1` (`ADR-0020`).
- Setelah `POST /v1/devices/enroll` berhasil dan identitas perangkat tersimpan (`sync_cursor = 0`), HP **wajib** menjalankan unduh awal secara berulang:
  1. Minta `GET /v1/sync/downlink?tenant_id=...&store_id=...&cursor=<sync_cursor>&limit=200`.
  2. Terapkan setiap paket secara atomik via `terapkan_paket_unduh`.
  3. Ulangi sampai tidak ada perubahan tersisa (`has_more == false`).
- Jika koneksi putus di tengah unduh awal, `sync_cursor` terakhir sudah tersimpan aman di SQLite; percobaan ulang tinggal melanjutkan dari cursor tersebut.
- Hasilnya: pengguna (beserta `pin_hash` Argon2id), barang, barcode, harga, dan peran langsung tersedia di HP sehingga kasir bisa login dan berjualan offline.

### 2. Dari mana HP mendapat `store_code`?
- **Temuan nyata di kode:** `BalasanDaftarPerangkat` di `crates/ata-server/src/enroll.rs:130-135` saat ini hanya mengembalikan `device_id`, `store_id`, `device_code`, dan `status` — **belum** memuat `store_code`.
- **Usulan:** tambahkan field `store_code: String` (diambil dari tabel `store.store_code` dalam transaksi `tukar_kode_daftar` yang sama) ke `BalasanDaftarPerangkat`. Penambahan field JSON bersifat *backward-compatible*.

### 3. Cara pemilik membuat kode daftar
- **Temuan nyata di kode:** fungsi `StorePg::buat_kode_daftar` sudah ada (`crates/ata-server/src/store.rs:646`), tetapi `crates/ata-server/src/bin/` baru berisi `ata-import-csv.rs`. Belum ada CLI maupun endpoint HTTP pembuat kode daftar (`ADR-0017` melarang endpoint HTTP pencetak kode tanpa autentikasi pemilik).
- **Usulan:** buat CLI internal baru **`ata-buat-kode-daftar`** di `crates/ata-server/src/bin/` (serupa `ata-import-csv.rs`):
  - Menerima `tenant_id`, `store_id`, `device_code`, dan masa berlaku opsional (bawaan 15 menit).
  - Memanggil `StorePg::buat_kode_daftar` memakai `ATA_DATABASE_URL` (peran `ata_app`).
  - Mencetak kode daftar sekali pakai ke stdout untuk diketik/dipindai di HP (kode mentah tidak pernah disimpan di database).

### 4. Nasib data contoh dan antrean lama di HP debug
- **Temuan nyata di kode:** `isi_data_contoh_dev()` (`crates/ata-core/src/ui.rs:1204-1227`) menulis `device_state` contoh (`TOKO-CONTOH` / `KASIR-01`) beserta data transaksi contoh ke database SQLCipher lokal.
- **Aturan keamanan:** antrean transaksi (`command`) **tidak pernah** dihapus atau ditimpa diam-diam.
- **Usulan:**
  - Pisahkan file database berdasarkan mode:
    - Mode contoh/pengembangan (`dev-seed`): `ata_kasir_dev.db`.
    - Mode terdaftar/toko: `ata_kasir.db`.
  - Jika sebuah database sudah memiliki `device_state` (atau sudah ada baris `command`), pendaftaran perangkat baru **wajib menolak menimpa** database tersebut.

### 5. Fungsi `ata-core` untuk menyimpan identitas perangkat
- **Temuan nyata di kode:** `ata-core` belum memiliki fungsi produksi untuk menulis `device_state` saat perangkat baru didaftarkan (baru ada `isi_data_contoh_dev` khusus `#[cfg(feature = "dev-seed")]`).
- **Usulan:** tambahkan fungsi `simpan_identitas_perangkat` di `ata-core` (dan diekspor lewat `ata-ffi`):
  - Menerima `tenant_id`, `store_id`, `device_id` (masing-masing 16 byte), `store_code`, dan `device_code`.
  - Memvalidasi panjang ID dan teks tidak kosong.
  - Menolak jika `device_state` (`one = 1`) sudah ada.
  - Menulis `device_state` dengan `next_seq = 1`, `head_hash = hash_awal(&tenant_id, &device_id)`, `sent_seq = 0`, `durable_seq = 0`, `sync_cursor = 0`.
  - Alamat `server_url` disimpan terpisah di konfigurasi aplikasi Android (tidak perlu migrasi SQLite baru untuk URL server).

### 6. Thread jaringan dan `subscribe` di Android
- **Temuan nyata di kode:** `KasirViewModel.kt` belum memanggil `mesin.subscribe(...)` sehingga UI saat ini hanya diperbarui dari nilai balik `dispatch(...)`.
- **Usulan:**
  - `KasirViewModel` mendaftarkan callback `PengamatState` lewat `mesin.subscribe(...)` saat inisialisasi dan melepasnya lewat `mesin.unsubscribe(id)` di `onCleared()`.
  - Pembaruan dari `saat_berubah(state)` diteruskan aman ke `MutableStateFlow` sehingga layar **Status sinkron** otomatis terbarui saat pekerja latar `ata-sync-worker` selesai mengirim.
  - Seluruh operasi jaringan (`KlienSinkronHttps`) berjalan **di luar Main thread** (di thread `ata-sync-worker` atau `Dispatchers.IO`).
  - Timeout tegas di `KlienSinkronHttps.kt` (`ADR-0023`): `connectTimeout = 5_000 ms`, `readTimeout = 10_000 ms`.
  - Pemicu otomatis:
    - `SaatAplikasiDibuka`: saat `MainActivity.onStart()`.
    - `Berkala`: coroutine setiap **30 detik** selama aplikasi terlihat (`onStart` s.d. `onStop`), dibatalkan rapi saat `onStop()`.
    - `SetelahTransaksi`: sudah otomatis berjalan non-blocking di `ata-core` (`ADR-0023`).

### 7. Perbandingan library Ed25519 (`aws-lc-rs` vs Rust murni) dan dampak `Cargo.lock`
Latar belakang: `android/app/build.gradle.kts` menetapkan `minSdk = 26`, sementara `java.security` Ed25519 bawaan Android baru tersedia di **Android 13 (API 33+)**. Karena itu, pembuatan & penandatanganan Ed25519 diusulkan berada di **`ata-ffi`**, lalu **seed kunci privat 32 byte** dibungkus memakai **Android Keystore (AES-256-GCM)** seperti `PenyimpanKunciDb.kt`.

| Pilihan | Status `Cargo.lock` | Build Android (`cargo-ndk`) | Ukuran & Risiko |
|---|---|---|---|
| **A. Rust murni** (`ed25519-dalek`) | Menambah crate baru (perlu persetujuan + audit `cargo-deny`, versi dikunci `=`) | 100% Rust murni, tanpa C/CMake/NDK tambahan; cepat dan stabil di `aarch64-linux-android` | Ukuran kecil, audit mudah |
| **B. `aws-lc-rs = "=1.20.0"`** | Sudah ada di `Cargo.lock` (dipakai `ata-server` lewat `rustls`) | Menarik `aws-lc-sys` (C/assembly + CMake) ke build silang Android `arm64-v8a` | Risiko gagal build di CI Android, waktu kompilasi lama, ukuran APK lebih besar |

**Saran:** gunakan **Pilihan A (Rust murni `ed25519-dalek`)** di `ata-ffi` agar build Android tetap ringan dan stabil (dengan persetujuan eksplisit crate baru dan audit `cargo-deny`). Bila pemilik lebih memilih 0 crate baru di `Cargo.lock`, kita bisa menguji kompilasi silang `aws-lc-rs` di CI Android terlebih dulu.

### 8. Pemecahan `4.2b` menjadi tugas-tugas kecil (usulan untuk `docs/ROADMAP.md`)
- **`4.2b.1` Server:** tambah `store_code` pada `BalasanDaftarPerangkat` + buat CLI internal `ata-buat-kode-daftar` (beserta tes PG 19).
- **`4.2b.2` Core & FFI:** tambah `simpan_identitas_perangkat` di `ata-core` (tolak timpa `device_state` yang ada), helper Ed25519 di `ata-ffi` (sesuai pilihan #7), dan ekspos callback `PengirimSinkron`, `pasang_pengirim_sinkron`, `picu_sinkron`, `tunggu_sinkron_selesai`, serta `terapkan_paket_unduh` ke UniFFI.
- **`4.2b.3` Android jaringan dasar:** tambah izin `INTERNET` + `KlienSinkronHttps.kt` (`HttpsURLConnection`, timeout 5 dtk / 10 dtk, 0 library baru) + unit test Kotlin (timeout, 503, JSON rusak).
- **`4.2b.4` Android reaktif & berkala:** sambungkan `subscribe`/`unsubscribe` di `KasirViewModel`, pemicu `SaatAplikasiDibuka` (`onStart`), pemicu `Berkala` tiap 30 dtk (`onStart`–`onStop`), dan aktifkan tombol **"Kirim sekarang"** di `LayarStatusSinkron.kt` hanya saat `sync.connected == true`.
- **`4.2b.5` Android pendaftaran & unduh awal:** pisahkan DB dev (`ata_kasir_dev.db`) dan DB terdaftar (`ata_kasir.db`), form pendaftaran HP (URL server, `tenant_id`, kode daftar), simpan seed Ed25519 terbungkus Android Keystore, lalu unduh katalog awal lewat `GET /v1/sync/downlink`.

## Catatan Keamanan & Yang Belum Diuji
- `BUG-0002`, `BUG-0011`, dan `BUG-0026` (autentikasi mTLS/tanda tangan Ed25519 per request di server) tetap **wajib** ditutup sebelum server dibuka ke internet (`5.5`).
- `BUG-0028` (error database pekerja sinkron latar didiamkan) tetap tercatat terbuka sesuai arahan pemilik.
- Selama server uji ber-HTTPS belum tersedia (`5.5`), pengujian `4.2b` dilakukan lewat CI GitHub + unit test Kotlin.

## Keputusan yang Perlu Disetujui
1. **Pilihan library Ed25519 di `ata-ffi`:**
   - **(A - Disarankan):** Rust murni (`ed25519-dalek`, versi dikunci dan diaudit `cargo-deny`).
   - **(B):** `aws-lc-rs = "=1.20.0"` (0 crate baru di `Cargo.lock`, uji dulu build silang `cargo-ndk` di CI Android).
2. **Pemecahan tugas `4.2b.1` s.d. `4.2b.5`** di `docs/ROADMAP.md` beserta pemisahan file DB `ata_kasir_dev.db` / `ata_kasir.db`.
