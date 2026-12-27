# RFC-0014: Sambungan Android ke Server (Tugas `4.2b`)

- **Tanggal:** 2026-12-27
- **Status:** Disetujui dengan 1 syarat (dituangkan ke `docs/adr/ADR-0024-sambungan-android-ke-server.md`)
- **Arah yang disetujui pemilik:** `1A` (library Ed25519 Rust murni `ed25519-dalek` di `ata-ffi`, diaudit `cargo-deny`), `2A` (tombol "Kirim sekarang" hanya aktif bila `sync.connected == true`), `3A` (tulis RFC dulu sebelum ADR dan kode), **unduh data otomatis tanpa tombol**, serta **syarat migrasi `0007` `DEFAULT 1`** (`simpan_identitas_perangkat` menulis `initial_sync_done = 0` secara eksplisit + tes database lama tetap bisa login & berjualan sesudah migrasi)
- **Terkait:** `docs/ROADMAP.md` tugas `4.2b`, `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/adr/ADR-0020-unduh-data-kasir.md`, `docs/adr/ADR-0022-kirim-antrean-dan-status-sinkron.md`, `docs/adr/ADR-0023-sinkron-non-blocking-bug-0027.md`, `docs/adr/ADR-0024-sambungan-android-ke-server.md`, `docs/BUG.md` (`BUG-0002`, `BUG-0003`, `BUG-0011`, `BUG-0026`, `BUG-0028`)

## Masalah
Tugas `4.2` dan `BUG-0027` sudah selesai di sisi `ata-core`, `ata-server`, dan layar jujur `LayarStatusSinkron.kt`, tetapi HP Android belum bisa mendaftar dan mengirim/mengunduh ke server sungguhan. RFC ini merinci seluruh alur bootstrap server, pendaftaran HP, pemulihan saat mati mendadak, unduhan data otomatis non-blocking, perilaku harga saat keranjang terisi, serta pemecahan tugas kecil `4.2b.0`–`4.2b.5`.

---

## Rincian Desain

### 1. Unduh data otomatis, tanpa tombol, dan tidak memblokir kasir
- Jalur server **`GET /v1/sync/downlink`** dan penerap lokal **`terapkan_paket_unduh`** (`ata-core::sinkron_turun`) sudah tersedia dari tugas `4.1` (`ADR-0020`).
- **Tanpa tombol unduh:** tidak ada tombol "Unduh" atau "Coba lagi" di layar kasir maupun layar "Menyiapkan data toko...". Unduhan berjalan sepenuhnya otomatis:
  1. Segera sesudah pendaftaran (`POST /v1/devices/enroll`) berhasil (`sync_cursor = 0`, `initial_sync_done = 0`), mengunduh berulang sampai **`has_more == false`**.
  2. Saat aplikasi dibuka / kembali ke depan (`MainActivity.onStart()`).
  3. Secara berkala setiap **30 detik** selama aplikasi aktif (`onStart` s.d. `onStop`), berdampingan dengan `PemicuSinkron::Berkala` untuk sinkron naik.
- **Latar belakang & tidak memblokir Scan/Bayar (pola `ADR-0023` / `BUG-0027`):**
  - Unduhan dijalankan di thread pekerja latar, **tidak pernah** di thread UI dan **tidak pernah** memegang kunci database atau kunci `IntiMesin` saat menunggu jawaban jaringan:
    1. Kunci DB singkat: baca `tenant_id`, `store_id`, dan `sync_cursor` terakhir.
    2. Lepas kunci, lalu panggil HTTP `GET /v1/sync/downlink?tenant_id=...&store_id=...&cursor=<sync_cursor>&limit=200` (timeout `connectTimeout = 5_000 ms`, `readTimeout = 10_000 ms`).
    3. Kunci DB singkat: terapkan paket secara atomik via `terapkan_paket_unduh` dan majukan `sync_cursor` (serta `initial_sync_done = 1` jika `has_more == false`).
  - Dijaga *single-flight* (hanya satu unduhan aktif pada satu waktu; sinyal baru dicatat agar tidak hilang saat unduhan sebelumnya sedang berjalan).
  - Akibatnya, `Scan`, `AddItem`, `PayCash`, dan aksi kasir lain tetap langsung selesai tanpa menunggu internet.
- **Gagal unduh → coba lagi otomatis & terlihat di Status sinkron:**
  - Bila jaringan putus, timeout, server mengembalikan error (5xx), atau isi JSON rusak: `sync_cursor` **tidak** dimajukan dan data lokal lama tetap utuh.
  - Pekerja latar menjadwalkan percobaan ulang otomatis dengan jeda bertambah (*exponential backoff*, misalnya mulai beberapa detik hingga batas atas yang wajar) selama aplikasi terbuka, dan langsung mencoba lagi ketika aplikasi kembali dibuka (`onStart()`).
  - Keadaan unduhan (sedang mengunduh, berhasil + waktu terakhir, atau gagal + pesan ramah awam + info akan dicoba lagi otomatis) dicatat pada state `ata-core` dan ditampilkan jujur di layar **Status sinkron** lewat `subscribe`.

#### Apa yang terjadi jika harga berubah saat keranjang sedang terisi?
Perilaku ini mengikuti kode yang sudah ada di `crates/ata-core/src/penjualan.rs`:
1. **Baris yang sudah masuk keranjang `open` tetap pakai harga lama.** Saat barang ditambah (`penjualan.rs:355-409`), `unit_price` dikunci/disalin ke `cart_line`. Jadi unduhan harga baru di latar belakang **tidak** membuat total belanja pembeli berubah diam-diam saat hendak membayar.
2. **Jika kasir men-scan barang yang sama lagi setelah harga baru turun:** kueri penggabungan baris (`penjualan.rs:363-366`) mencocokkan `product_id` **dan** `unit_price`, sehingga scan berikutnya akan membuat **baris terpisah dengan harga baru** (bukan digabung ke baris harga lama).
3. **Jika keranjang ditahan (`held`) lalu dilanjutkan (`ResumeCart`):** `penjualan.rs:773-796` memperbarui `unit_price` ke harga aktif terbaru, menghitung ulang diskon baris, menyelaraskan diskon keranjang, dan mengembalikan daftar `perubahan_harga` agar layar dapat memberi tahu kasir.
- Catatan: jika nanti pemilik menginginkan perilaku khusus saat kasir men-scan barang yang sama dengan harga beda pada keranjang `open` (misalnya tampilkan peringatan beda harga), itu bisa diusulkan sebagai tugas terpisah tanpa mengubah sifat non-blocking `4.2b`.

### 2. Tahan penjualan sampai unduhan awal lengkap (`has_more == false`)
- Tambah migrasi lokal baru **`crates/ata-core/migrations/0007_initial_sync_done.sql`** (migrasi `0001`–`0006` tidak diubah):
  ```sql
  ALTER TABLE device_state ADD COLUMN initial_sync_done INTEGER NOT NULL DEFAULT 1;
  ```
- **Syarat pemilik:** memakai `DEFAULT 1` agar database lama yang sudah punya `device_state` tetap bisa login dan berjualan sesudah migrasi (tidak merusak tes lama). Wajib ada tes baru untuk membuktikan hal tersebut; tes lama tidak boleh diubah.
- `simpan_identitas_perangkat` menulis **`initial_sync_done = 0`** secara eksplisit.
- `isi_data_contoh_dev` menyetel `initial_sync_done = 1` agar mode contoh offline tetap langsung dapat dipakai.
- Saat unduhan awal menerima halaman terakhir dengan **`has_more == false`** (dalam transaksi SQLite yang sama dengan `terapkan_paket_unduh`), `ata-core` menyetel `initial_sync_done = 1`.
- Selama `initial_sync_done == 0`, `ata-core` menolak `Login`, `OpenSession`, `AddItem`, dan `PayCash` dengan `UiErrorCode::DeviceNotReady`, dan UI menampilkan layar **"Menyiapkan data toko..."** (dengan progres halaman/jumlah perubahan serta pemberitahuan bahwa aplikasi akan mencoba lagi otomatis bila jaringan putus — tanpa tombol unduh manual).

### 3. Dari mana HP mendapat `store_code`?
- **Temuan nyata di kode:** `BalasanDaftarPerangkat` di `crates/ata-server/src/enroll.rs:130-135` saat ini hanya mengembalikan `device_id`, `store_id`, `device_code`, dan `status` — **belum** memuat `store_code`.
- **Usulan:** tambahkan field `store_code: String` (dibaca dari `store.store_code` dalam transaksi `tukar_kode_daftar` yang sama) ke `BalasanDaftarPerangkat`. Penambahan field JSON bersifat *backward-compatible*.

### 4. Cara pemilik membuat data awal toko & kode daftar di server
- **Temuan nyata di kode:** `crates/ata-server/src/bin/` baru berisi `ata-import-csv.rs`. Belum ada CLI untuk membuat `tenant`, `store`, `app_user`, `role_assignment`, maupun kode daftar perangkat (`StorePg::buat_kode_daftar` sudah ada di `store.rs:646`).
- **Usulan dua CLI internal (tanpa membuka endpoint HTTP admin tanpa login):**
  1. **`ata-bootstrap-toko` (`4.2b.0`):**
     - Membuat `tenant` (`name`, `shard_id`), `store` (`store_code`, `timezone`), `app_user` (`name`, PIN di-hash **Argon2id** memakai ulang `ata_core::sesi::buat_hash_pin`), dan `role_assignment` (`owner`/`manager`/`supervisor`/`cashier`, opsional `store_id`).
     - Wajib mencatat perubahan `app_user` dan `role_assignment` ke `sync_change_log` (lewat `catat_perubahan_sync_tx`, `ADR-0020`) agar HP kasir langsung menerima pengguna dan perannya saat unduhan awal.
     - Berjalan dengan peran DB `ata_app` + `set_config('app.tenant_id', $1, true)` (*fail-closed*).
  2. **`ata-buat-kode-daftar` (`4.2b.1`):**
     - Menerima `tenant_id`, `store_id`, `device_code`, dan masa berlaku opsional (bawaan 15 menit).
     - Memanggil `StorePg::buat_kode_daftar` dan mencetak kode daftar sekali pakai ke stdout (kode mentah tidak pernah disimpan di database).

### 5. Nasib `ata.db` yang sudah ada & cara APK debug dari CI mendaftar tanpa data contoh
- **Temuan nyata di kode:**
  - `PenyimpanKunciDb.kt:187` saat ini selalu memakai nama file **`ata.db`**.
  - `gate.sh:149` membangun APK debug dengan `--features dev-seed`, dan `android/app/src/debug/java/id/ata/kasir/DataContohDev.kt:12` memanggil `mesin.isiDataContohDev()` secara langsung saat aplikasi dibuka.
- **Aturan keamanan:** file **`ata.db` lama** beserta seluruh isinya (termasuk antrean `command`) **tidak pernah** dihapus atau ditimpa diam-diam.
- **Usulan pemisahan:**
  - File **`ata.db`** tetap dipakai khusus **mode contoh offline** (semua data lama dari uji HP sebelumnya tetap utuh).
  - File **`ata_toko.db`** dipakai khusus **mode perangkat terdaftar** (terhubung ke server).
  - Di build **debug** (`src/debug`): `DataContohDev.kt` **tidak lagi** memaksa `isiDataContohDev()` saat startup. Jika `ata_toko.db` belum memiliki `device_state`, tampilkan pilihan awal:
    1. **"Daftarkan perangkat ke toko"** → memakai `ata_toko.db` tanpa data contoh.
    2. **"Coba mode contoh (offline)"** *(khusus debug)* → membuka `ata.db` lama dan memanggil `isiDataContohDev()`.
  - Di build **release** (tanpa `dev-seed`): langsung membuka layar pendaftaran jika `ata_toko.db` belum terdaftar.

### 6. Pemulihan kalau aplikasi mati di tengah pendaftaran
1. **Mati sebelum `POST /v1/devices/enroll` terkirim ke server:**
   - Kode daftar belum terpakai. Saat dibuka lagi, pengguna cukup mengulang pendaftaran dengan kode yang sama (selama belum kedaluwarsa).
2. **Mati setelah server mengonsumsi kode daftar, sebelum HP selesai menyimpan identitas & kunci:**
   - Seed kunci privat Ed25519 (32 byte) dibungkus Android Keystore dan penanda sementara `"mendaftar"` disimpan lokal **sebelum** request HTTP dikirim.
   - Jika aplikasi mati sebelum menerima balasan, saat dibuka lagi HP mendeteksi status `"mendaftar"` yang belum tuntas, memberi tahu pengguna secara jelas, dan meminta **kode daftar baru** dari admin (kode lama bersifat sekali pakai sesuai `ADR-0017`, sehingga tidak pernah dipakai ulang). Perangkat yatim di server dicabut nantinya lewat alat admin (`BUG-0003` / `5.1`).
3. **Mati setelah identitas tersimpan di `ata_toko.db`, sebelum unduhan awal selesai (`initial_sync_done == 0`):**
   - Perangkat **sudah terdaftar** dan kunci sudah tersimpan aman.
   - Saat dibuka lagi, aplikasi **tidak** meminta kode daftar baru; ia langsung membuka layar **"Menyiapkan data toko..."** dan melanjutkan unduhan dari `sync_cursor` terakhir sampai `has_more == false`, lalu menyetel `initial_sync_done = 1`.

### 7. Fungsi `ata-core` untuk menyimpan identitas perangkat
- Tambahkan fungsi `simpan_identitas_perangkat` di `ata-core` (dan diekspor lewat `ata-ffi`):
  - Menerima `tenant_id`, `store_id`, `device_id` (masing-masing 16 byte), `store_code`, dan `device_code`.
  - Memvalidasi panjang ID dan teks tidak kosong.
  - **Menolak** jika `device_state` (`one = 1`) sudah ada (tidak pernah menimpa `command` / rantai hash).
  - Menulis `device_state` dengan `next_seq = 1`, `head_hash = hash_awal(&tenant_id, &device_id)`, `sent_seq = 0`, `durable_seq = 0`, `sync_cursor = 0`, `initial_sync_done = 0`.
- `server_url` disimpan terpisah di konfigurasi aplikasi Android (tidak ikut mengubah rantai hash).

### 8. Thread jaringan dan `subscribe` di Android
- **Temuan nyata di kode:** `KasirViewModel.kt` belum memanggil `mesin.subscribe(...)`.
- **Usulan:**
  - `KasirViewModel` mendaftarkan callback `PengamatState` lewat `mesin.subscribe(...)` saat inisialisasi dan melepasnya lewat `mesin.unsubscribe(id)` di `onCleared()`.
  - `saat_berubah(state)` memperbarui `MutableStateFlow` secara thread-safe sehingga layar **Status sinkron** otomatis ikut berubah saat `ata-sync-worker` selesai.
  - Semua operasi jaringan (`KlienSinkronHttps`) berjalan **di luar Main thread** (`ata-sync-worker` atau `Dispatchers.IO`).
  - Timeout tegas di `KlienSinkronHttps.kt` (`ADR-0023`): `connectTimeout = 5_000 ms`, `readTimeout = 10_000 ms`.
  - Pemicu otomatis: `SaatAplikasiDibuka` (`onStart`), `Berkala` tiap **30 detik** (`onStart`–`onStop`, baik kirim antrean maupun unduh perubahan), dan `SetelahTransaksi` (sudah non-blocking di `ata-core`, `ADR-0023`).

### 9. Library Ed25519 (Keputusan disetujui: `1A`)
- `minSdk = 26`, sementara `java.security` Ed25519 bawaan Android baru ada mulai **Android 13 (API 33+)**.
- **Dipilih (`1A`):** crate Rust murni **`ed25519-dalek`** di `ata-ffi` (versi dikunci `=` dan wajib lolos audit `cargo-deny` saat implementasi `4.2b.2`), dengan **seed kunci privat 32 byte** dibungkus **Android Keystore (AES-256-GCM)** seperti `PenyimpanKunciDb.kt`.
- Menghindari ketergantungan `aws-lc-sys` (C/CMake) pada build silang Android `arm64-v8a`.

---

## Pemecahan Tugas `4.2b` (Usulan untuk `docs/ROADMAP.md`)
- **`4.2b.0` Server bootstrap data induk:** CLI internal `ata-bootstrap-toko` untuk membuat `tenant`, `store`, `app_user` (PIN Argon2id memakai ulang `ata_core::sesi::buat_hash_pin`), dan `role_assignment` beserta catatan `sync_change_log` (+ tes PG 19).
- **`4.2b.1` Server pendaftaran:** tambah `store_code` pada `BalasanDaftarPerangkat` + CLI internal `ata-buat-kode-daftar` (+ tes PG 19).
- **`4.2b.2` Core & FFI:** migrasi lokal `0007_initial_sync_done.sql`, `simpan_identitas_perangkat`, penahanan penjualan saat `initial_sync_done == 0`, pekerja unduh latar non-blocking (baca cursor → HTTP tanpa kunci DB → terapkan atomik, single-flight, retry otomatis *backoff*, status unduh diekspos ke state UI), crate `ed25519-dalek` (dikunci & diaudit `cargo-deny`) di `ata-ffi`, serta ekspos `PengirimSinkron`, `pasang_pengirim_sinkron`, `picu_sinkron`, `tunggu_sinkron_selesai`, dan `terapkan_paket_unduh` ke UniFFI.
- **`4.2b.3` Android jaringan dasar:** izin `INTERNET` + `KlienSinkronHttps.kt` (`HttpsURLConnection`, timeout 5 dtk / 10 dtk, 0 library Android baru) + unit test Kotlin (timeout, 503, JSON rusak).
- **`4.2b.4` Android reaktif, unduh otomatis, & berkala:** sambungkan `subscribe`/`unsubscribe` di `KasirViewModel`, pemicu `SaatAplikasiDibuka` (`onStart`), pemicu `Berkala` tiap 30 dtk (`onStart`–`onStop`, naik + turun tanpa tombol unduh), tampilkan status/error unduh di `LayarStatusSinkron.kt`, dan tombol **"Kirim sekarang"** hanya aktif saat `sync.connected == true`.
- **`4.2b.5` Android pendaftaran, pemisahan DB, & unduhan awal:** biarkan `ata.db` lama utuh untuk mode contoh, pakai `ata_toko.db` untuk mode terdaftar, layar pilihan awal di APK debug, form pendaftaran HP, simpan seed Ed25519 terbungkus Android Keystore + status pemulihan `"mendaftar"`, serta layar **"Menyiapkan data toko..."** (otomatis coba lagi tanpa tombol) sampai `has_more == false`.

## Catatan Keamanan & Yang Belum Diuji
- `BUG-0002`, `BUG-0011`, dan `BUG-0026` (autentikasi mTLS/tanda tangan Ed25519 per request di server) tetap **wajib** ditutup sebelum server dibuka ke internet (`5.5`).
- `BUG-0028` (error database pekerja sinkron latar didiamkan) tetap tercatat terbuka sesuai arahan pemilik.
- Selama server uji ber-HTTPS belum tersedia (`5.5`), pengujian `4.2b` dilakukan lewat CI GitHub + unit test Kotlin.
