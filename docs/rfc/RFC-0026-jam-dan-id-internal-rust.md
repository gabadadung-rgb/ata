# RFC-0026: Jam dan Pembuat ID di Dalam `ata-core` (Zero Trust)

- **Tanggal:** 2027-01-01
- **Status:** Usulan — menunggu persetujuan pemilik (Tahap A)
- **Basis kode:** `main` (`ed1d727`, setelah PR #137)
- **Terkait:** Temuan audit (a) pasca PR #135, `crates/ata-ffi/src/lib.rs`, `crates/ata-ffi/src/tampilan_thin_ui.rs`, `crates/ata-core/src/sesi.rs`, `crates/ata-core/src/otorisasi.rs`, `crates/ata-core/src/enkripsi_sesi_dan_rotasi.rs`, `crates/ata-core/src/id_uuid.rs`, `crates/ata-core/src/tanggal.rs`, `crates/ata-core/migrations/0001_skema_awal.sql`
- **Tindak lanjut setelah disetujui (Tahap B):** `ADR-0049`, perubahan kode, dan tes negatif untuk tiap skenario.

---

## 1. Masalah

Pada basis kode saat ini, lapisan UI/platform (yang dianggap **tidak aman / zero trust**) masih memasok **jam** dan **pembuat ID** ke dalam `ata-core`:

1. `FfiMesinKasir::buka` (`crates/ata-ffi/src/lib.rs:533-539`) menerima `jam: Arc<dyn FfiSumberJam>` dan `id_gen: Arc<dyn FfiPembuatId>` dari pemanggil luar.
2. `FfiSumberJam` (`crates/ata-ffi/src/lib.rs:42-47`) dan `FfiPembuatId` (`crates/ata-ffi/src/lib.rs:51-54`) adalah `trait` bertanda `#[uniffi::export(with_foreign)]`. Artinya, kode Kotlin atau pihak yang memodifikasi APK dapat mengganti sumber waktu dan ID sesuka hati.
3. Fungsi bebas `buat_uuid_v7_baru_ffi(sekarang_ms: i64)` (`crates/ata-ffi/src/tampilan_thin_ui.rs:89-98`) dan `tanggal_bisnis_wib_ffi(epoch_ms: i64)` (`crates/ata-ffi/src/tampilan_thin_ui.rs:151-153`) masih menerima waktu langsung dari pemanggil.
4. Di dalam `ata-core`, beberapa aturan keamanan penting masih memakai **jam dinding** (`epoch_ms`) yang sama dengan jam yang mudah diubah pengguna HP.

---

## 2. Menghapus `FfiSumberJam` dan `FfiPembuatId` dari Jalur Produksi & Debug Aplikasi

### 2.1 Kondisi sekarang
- `crates/ata-ffi/Cargo.toml` sudah memiliki pola feature uji `uji-runtime = []` (`crates/ata-ffi/src/uji_runtime.rs:1-4`) yang tidak aktif pada build default/rilis.
- `crates/ata-ffi/src/lib.rs:533-565` hanya punya satu konstruktor `FfiMesinKasir::buka` yang wajib menerima `jam` dan `id_gen` dari luar.

### 2.2 Risiko penyatuan feature di Cargo (*feature unification*)
Jika `ata-ffi` menaruh konstruktor suntik jam di balik feature Cargo biasa (misalnya `uji-jam`), ada risiko **feature unification** di workspace:
- Bila satu crate lain atau perintah build tidak sengaja menyalakan feature tersebut (misalnya `cargo build --workspace --all-features` atau ketergantungan dev yang tidak terisolasi), konstruktor suntik jam ikut terkompilasi ke pustaka `libata_ffi.so`!
- Selain itu, **build debug aplikasi Android** tidak boleh memakai jalur suntik jam/ID juga, agar perilaku keamanan di debug dan rilis tetap sama.

### 2.3 Pilihan arsitektur

| Pilihan | Cara kerja | Untung | Rugi |
| --- | --- | --- | --- |
| **Opsi A — `#[cfg(test)]` + konstruktor Rust internal non-FFI** | `FfiMesinKasir::buka` tidak lagi menerima `jam` dan `id_gen` (selalu pakai jam & UUIDv7 produksi Rust). Tes unit/integrasi Rust tetap menyuntikkan `SumberJam`/`PembuatId` lewat `MesinKasir::buka` (API internal `ata-core`, bukan `#[uniffi::export]`). Tidak ada feature baru di `ata-ffi`. | Paling aman: **0 risiko** *feature unification* bocor ke `.so`, berlaku otomatis untuk debug maupun rilis Android. Tidak menambah ekspor UniFFI baru. | Tes instrumentasi Android (`androidTest`) tidak bisa menggeser jam secara paksa lewat FFI. |
| **Opsi B — Feature `uji-runtime` di `ata-ffi` membuka konstruktor `buka_untuk_uji`** | Produksi & debug memakai `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Konstruktor suntik jam hanya dikompilasi bila `--features uji-runtime` aktif. | `androidTest` bisa menyimulasikan lompatan waktu di dalam proses Android. | Ada risiko salah konfigurasi build/CI bila `uji-runtime` ikut terpakai. Perlu penjaga CI tambahan (`nm`/`objdump` atau cek ekspor UniFFI). |
| **Opsi C — Hapus `SumberJam` & `PembuatId` dari `ata-core` juga** | Semua fungsi di `ata-core` langsung memanggil jam OS. | Tidak ada abstraksi sama sekali. | Tes deterministik di `ata-core` menjadi sangat sulit, lambat, dan rawan tidak stabil (*flaky*). |

### 2.4 Saran untuk Bagian 1
**Saran: Opsi A** (utama) — hapus `FfiSumberJam`, `FfiPembuatId`, `AdaptorJam`, dan `AdaptorId` sepenuhnya dari `crates/ata-ffi/src/lib.rs`, termasuk untuk build debug aplikasi.
- Tes Rust (`ata-core` dan tes integrasi Rust) tetap dapat menyuntikkan jam/ID tiruan melalui `MesinKasir::buka` (tidak diekspor ke UniFFI).
- **Cara membuktikan jalur suntik jam tidak ikut di rilis:**
  1. Tes statis / penjaga CI (`scripts/cek-pintu-keamanan.sh` dan `scripts/izin-pintu-keamanan.txt`) memastikan tidak ada ekspor UniFFI bernama `FfiSumberJam`, `FfiPembuatId`, maupun parameter `jam`/`id_gen` di `FfiMesinKasir::buka`.
  2. Build rilis `ata-ffi` dilakukan tanpa `--all-features` dan tanpa `--features uji-runtime`; daftar simbol/binding UniFFI hasil generate diperiksa tidak mengandung konstruktor uji.
  3. Untuk `androidTest` (bila kelak butuh menguji kunci 5 menit tanpa menunggu lama), gunakan salah satu: (a) verifikasi logika waktu di tes Rust, dan (b) di emulator hanya uji alur nyata (login benar, PIN salah, terkunci 5x, buka kunci oleh atasan, DB key hilang).

### 2.5 Daftar tes yang terdampak Opsi A dan tujuan pemindahannya
Tidak ada pengecekan yang boleh hilang. Berikut seluruh berkas di repositori yang saat ini memakai `FfiSumberJam`, `FfiPembuatId`, atau `FfiMesinKasir::buka` (basis `ed1d727`):

| Berkas | Apakah memajukan/mengubah jam secara dinamis? | Tindakan pada Tahap B (tidak ada cek yang hilang) |
| --- | --- | --- |
| `crates/ata-ffi/tests/masuk_buka_kasir.rs` (baris 12, 24, 44, 64, 100, 171) | **Ya** (`*jam.ms.lock() = expected_unlock` pada baris 171 untuk menguji kunci 5 menit berakhir) | Pengecekan alur login/buka kasir/kunci DB salah tetap di `masuk_buka_kasir.rs` lewat `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Pengecekan deterministik **masa kunci berakhir tepat di `expected_unlock`** dipindah ke tes `ata-core` yang memanggil `MesinKasir::buka` dengan jam tiruan internal (di samping tes di `sesi.rs`). |
| `crates/ata-ffi/tests/langkah_b_izin_dan_pin.rs` (baris 28, 38, 91, 296) | **Ya** (`jam.atur(awal + 5 * 60_000 + 1)` pada baris 296 untuk menguji kunci PIN setelah 5x salah saat tutup kasir) | Seluruh tes penolakan 5 metode tanpa login, PIN 6 digit, dan wajib PIN tutup kasir tetap di `langkah_b_izin_dan_pin.rs` lewat `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Pengecekan **lompatan waktu 5 menit + 1 ms** dipindah ke tes `ata-core` lewat `MesinKasir::buka` dengan jam tiruan internal. |
| `crates/ata-ffi/src/lib.rs` (unit test baris 1773, 1783, 1846) | Tidak (hanya jam & ID dummy) | Hapus `JamFfi`/`IdFfi` di blok `#[cfg(test)]`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |
| `crates/ata-ffi/tests/jual_keranjang.rs` (baris 15, 27, 44) | Tidak (jam tetap `self.ms`) | Hapus `JamTes`/`IdTes`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |
| `crates/ata-ffi/tests/bayar_struk.rs` (baris 14, 26, 43) | Tidak (jam tetap `self.ms`) | Hapus `JamTes`/`IdTes`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |
| `crates/ata-ffi/tests/tutup_kasir.rs` (baris 12, 24, 41) | Tidak (jam tetap `self.ms`) | Hapus `JamTes`/`IdTes`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |
| `crates/ata-ffi/tests/pr1_42b5a_ffi.rs` (baris 15, 27, 95) | Tidak (konstanta) | Hapus `JamFfi`/`IdFfi`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |
| `crates/ata-ffi/tests/pr2_3_kode_error_satuan.rs` (baris 18, 28, 102, 297, 347) | Tidak (konstanta) | Hapus `JamUji`/`IdUji`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |
| `crates/ata-ffi/tests/pr2_42b5b_ffi_progres.rs` (baris 24, 36, 121) | Tidak (konstanta) | Hapus `JamFfi`/`IdFfi`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |
| `crates/ata-ffi/tests/pr2_6c_barang_mode_navigasi.rs` (baris 80, 90, 101) | Tidak (konstanta) | Hapus `JamUji`/`IdUji`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |
| `crates/ata-ffi/tests/pr4d_barang_satuan_ffi.rs` (baris 19, 29, 58, 198) | Tidak (konstanta) | Hapus `JamUji`/`IdUji`; panggil `FfiMesinKasir::buka` tanpa `jam`/`id_gen`. Semua asersi tetap utuh. |

---

## 3. Ekspor FFI Lain yang Masih Menerima Waktu dari Pemanggil

Hasil pencarian seluruh `crates/ata-ffi/src/`:

| Ekspor FFI | Lokasi | Status | Usulan |
| --- | --- | --- | --- |
| `FfiMesinKasir::buka(..., jam, id_gen, ...)` | `crates/ata-ffi/src/lib.rs:533-539` | Menerima trait jam & ID dari luar | **Hapus parameter `jam` dan `id_gen`**, buat otomatis di dalam Rust. |
| `buat_uuid_v7_baru_ffi(sekarang_ms: i64)` | `crates/ata-ffi/src/tampilan_thin_ui.rs:89-98` | Menerima `sekarang_ms` dari UI | **Ubah menjadi `buat_uuid_v7_baru_ffi()`** (tanpa parameter); ambil waktu dari jam produksi di Rust (`ata-core`). |
| `tanggal_bisnis_wib_ffi(epoch_ms: i64)` | `crates/ata-ffi/src/tampilan_thin_ui.rs:151-153` | Menerima `epoch_ms` dari UI (fungsi hitung murni) | Evaluasi: bila hanya untuk menampilkan **tanggal bisnis hari ini**, ubah menjadi `tanggal_bisnis_wib_sekarang_ffi()` tanpa parameter. Bila UI perlu memformat timestamp riwayat yang sudah datang dari Rust (mis. `opened_at`), sebaiknya **Rust sudah mengirim `business_date: u32` di `ViewState`**, lalu hapus ekspor ini agar UI tidak pernah mengirim `epoch_ms`. |
| `tunggu_unduh_selesai(batas_ms: u64)` | `crates/ata-ffi/src/lib.rs:1401` | Durasi tunggu relatif (bukan jam dinding) | **Tetap boleh**, namun batasi nilai maksimum di Rust (fail-safe) agar tidak memblokir tanpa batas. |
| `tunggu_sinkron_selesai(batas_ms: u64)` | `crates/ata-ffi/src/lib.rs:1437` | Durasi tunggu relatif (bukan jam dinding) | **Tetap boleh**, dengan batas atas di Rust. |

Catatan tambahan: `pratinjau_jual_satuan` dan `tambah_baris_jual_satuan` sudah diperbaiki pada PR #135 agar mengambil `self.mesin.jam().sekarang_ms()` (bukan dari UI). Setelah `FfiMesinKasir::buka` memakai jam internal Rust, keduanya otomatis memakai jam Rust yang tidak bisa dipalsukan lewat trait FFI.

---

## 4. Analisis Jam HP Diubah Pengguna untuk Tiap Pemakaian Waktu

Di Android/Linux ada beberapa jenis jam:
- **Jam dinding (`SystemTime::now()` / `CLOCK_REALTIME`):** dipakai untuk tanggal & jam kalender (`occurred_at_ms`, `business_date`). **Mudah dimajukan atau dimundurkan pengguna.**
- **`std::time::Instant` (`CLOCK_MONOTONIC` di Linux/Android):** tidak ikut melompat saat jam dinding diubah, **tetapi berhenti berhitung saat HP tidur (*deep sleep*)**. Akibatnya, batas diam atau TTL tiket bisa molor jauh bila layar mati lama.
- **`CLOCK_BOOTTIME` (Linux/Android, setara `SystemClock.elapsedRealtime()`):** tidak ikut melompat saat jam dinding diubah **dan tetap berjalan saat HP tidur**. Reset hanya ketika HP di-restart.

### 4.1 Perilaku yang diusulkan per skenario dan pemakaian waktu

| Pemakaian waktu | Lokasi di kode | Saat jam dimajukan | Saat jam dimundurkan | Aplikasi ditutup lalu dibuka | HP di-restart | HP tidur (`CLOCK_BOOTTIME`) |
| --- | --- | --- | --- | --- | --- | --- |
| **Kunci PIN** (`locked_until`, 5/15/30/60 menit) | `crates/ata-core/src/sesi.rs:69-81`, `:360-391` | **Masalah saat ini:** kunci langsung lewat. **Solusi:** simpan durasi sisa berbasis `CLOCK_BOOTTIME` di DB bersama `boot_id` / `locked_until_wall_ms`. Selama dalam sesi boot yang sama, jam dinding yang dimajukan **tidak** membuka kunci. | **Masalah saat ini:** kunci bisa membeku bertahun-tahun bila sebelumnya jam sempat loncat ke tahun 2099 lalu dikembalikan. **Solusi:** bila terdeteksi `sekarang_ms` mundur dari `waktu_tertinggi_ms` (anomali jam), tandai *clock_anomaly* dan batasi durasi kunci maksimal sesuai tingkat salah (tetap `<= 60` menit dari waktu boot/sekarang untuk `locked_until` yang loncat tidak wajar) atau tunggu pemulihan atasan (lihat Bagian 5). | Dengan `boot_id` + `CLOCK_BOOTTIME` di DB, menutup/membuka aplikasi **tidak** mereset sisa waktu kunci. | `CLOCK_BOOTTIME` reset ke `0` dan `boot_id` berubah. Fallback ke `locked_until_wall_ms` (dengan pengaman agar bila `locked_until` > `sekarang_ms + durasi_kunci_maks` karena jam pernah mundur/maju ekstrem, tidak mengunci toko selamanya). | **Tetap berjalan.** Kunci 5 menit tetap 5 menit walaupun layar mati/HP tidur. |
| **Batas diam / idle lock** (`SesiPemilik`) | `crates/ata-core/src/enkripsi_sesi_dan_rotasi.rs:222-290` | **Kebal** karena wajib memakai jam monotonik (`CLOCK_BOOTTIME`). | **Kebal** (fail-closed: bila mundur, langsung mengunci & `zeroize` token). | Token sesi pemilik hanya hidup di memori; aplikasi ditutup = otomatis terkunci. | Otomatis terkunci. | **Wajib `CLOCK_BOOTTIME`**, bukan `Instant`. Jika pakai `Instant`, sesi pemilik bisa tetap terbuka berjam-jam setelah HP tidur! |
| **TTL tiket izin** (`TiketAksi<TambahBarang>`, 60 detik) | `crates/ata-core/src/otorisasi.rs:23`, `:247-258` | **Masalah saat ini:** memakai `jam.sekarang_ms()` (jam dinding), sehingga memajukan/memundurkan jam memengaruhi TTL. **Solusi:** gunakan `CLOCK_BOOTTIME` untuk `diterbitkan_pada_boot_ms` dan `berlaku_sampai_boot_ms` di dalam `TiketAksi`. | **Kebal** setelah pindah ke `CLOCK_BOOTTIME` (tetap fail-closed bila `< diterbitkan`). | Tiket hanya hidup di memori (tidak disimpan di DB); tutup aplikasi = tiket hilang. | Otomatis hangus. | **Wajib `CLOCK_BOOTTIME`**, agar tiket 60 detik benar-benar hangus setelah 60 detik waktu nyata meski HP sempat tidur. |
| **Tanggal bisnis** (`business_date`, `YYYYMMDD` WIB) | `crates/ata-core/src/tanggal.rs:20-51`, `crates/ata-core/src/ui/aksi.rs:118` | `cash_session.business_date` mengikuti jam dinding WIB saat `BukaKasir`. Risiko: nomor struk & laporan harian salah tanggal. Saat online, server membandingkan dengan waktu terima server dan memberi peringatan/flag audit (bukan membuang transaksi). | Sama: jika jam mundur di bawah tanggal `cash_session` terakhir atau `waktu_tertinggi_ms`, `ata-core` memberi **peringatan jam salah** pada `ViewState` dan mencatat flag audit saat kirim ke server. | Tanggal bisnis sesi tetap dibaca dari `cash_session` yang sedang terbuka (bukan dihitung ulang per transaksi). | Sama seperti di atas. | Tidak bergantung pada tidur HP; tetap dihitung dari jam dinding WIB saat sesi dibuka. |
| **`occurred_at_ms`** (stempel waktu transaksi/perintah) | `crates/ata-core/src/ui/aksi.rs:119,309,345,371`, `crates/ata-core/src/id_uuid.rs:60-100` | Tetap memakai jam dinding UTC saat kejadian (`occurred_at_ms` boleh ditandai sebagai klaim perangkat). Server menyimpan `received_at` sendiri untuk audit. **UUIDv7** tetap monotonik di dalam `PembuatUuidV7` (`hitung_ms_dan_urut`). | Sama: jika `occurred_at_ms < waktu_tertinggi_ms`, `ata-core` mencatat flag anomali (atau menahan `ms_terakhir` untuk UUIDv7). **Jangan** memblokir transaksi penjualan hanya karena jam mundur! | `PembuatUuidV7` saat ini menyimpan `ms_terakhir` di memori. Bila perlu monotonik lintas restart, simpan `last_wall_ms` di `device_state`. | Tanpa `last_wall_ms` di DB, UUIDv7 bisa mulai dari jam dinding yang lebih kecil pasca-restart bila jam HP diubah. | `occurred_at_ms` memakai jam dinding UTC; hanya selisih relatif (durasi) yang butuh `CLOCK_BOOTTIME`. |

---

## 5. Kasir Offline dengan Jam Salah — Jangan Sampai Toko Terkunci Total

Skenario nyata yang sering terjadi di UMKM:
- Baterai habis / HP mati total, lalu jam HP otomatis kembali ke `2020-01-01` atau `1970-01-01` saat dinyalakan offline.
- Pengguna sebelumnya tidak sengaja memajukan jam ke tahun depan (mis. `2028`), gagal PIN 5 kali sehingga `locked_until` tercatat di `2028`, lalu jam dikembalikan ke `2027`. **Tanpa pengaman, akun terkunci 1 tahun.**

### 5.1 Aturan pemulihan offline
1. **Batas atas wajar pada `locked_until` — TIDAK boleh jadi jalan pintas membuka kunci lebih cepat:**
   - **Bahaya yang harus dihindari:** jika setiap kali jam diubah kita langsung memotong `locked_until` menjadi `sekarang_ms + durasi_kunci_ms` lalu membandingkan jam dinding lagi, penyerang bisa memajukan/memundurkan jam untuk memperpendek masa kunci.
   - **Aturan anti-jalan-pintas:**
     - **Selama dalam sesi boot yang sama** (`CLOCK_BOOTTIME` valid dan tidak reset): **hanya `CLOCK_BOOTTIME`** yang memutuskan kapan kunci selesai (`boot_now < locked_until_boot_ms`). Mengubah jam dinding (maju maupun mundur) **tidak pernah** memperpendek atau membuka kunci.
     - **Saat sesi boot berubah / `boot_id` tidak terbaca** dan terdeteksi `locked_until - sekarang_ms > durasi_kunci_ms(failed_tries)` (misalnya jam dinding pernah loncat ke tahun 2028 lalu kembali ke 2027):
       - Jangan mengunci toko bertahun-tahun.
       - Tetapkan target dinding baru sebesar `min(locked_until_wall_ms, sekarang_ms + durasi_kunci_ms(failed_tries))` **sekaligus** pasang jangkar **`locked_until_boot_ms` baru penuh sebesar `durasi_kunci_ms(failed_tries)`** (5/15/30/60 menit) sejak anomali terdeteksi, lalu **simpan ke database**.
       - Akibatnya, memanipulasi jam berulang-ulang justru **menahan/mengulang** masa tunggu penuh sesuai tingkat salah — **mustahil** membuka kunci lebih cepat daripada menunggu masa hukuman penuh.
       - Catat *flag anomali jam* untuk diaudit server saat online.
2. **Buka kunci offline oleh atasan tetap menjadi jalan utama:**
   - `buka_kunci_pengguna` (`crates/ata-core/src/sesi.rs:422-461`) sudah mengizinkan `Supervisor`, `Manager`, atau `Owner` aktif membuka kunci akun **orang lain** (tidak boleh membuka kunci diri sendiri) dengan memverifikasi PIN atasan.
   - Tindakan ini mereset `failed_tries = 0`, `locked_until = NULL`, `locked_until_boot_ms = NULL`, dan `locked_boot_id = NULL`.
3. **Toko dengan satu `Owner` saja (jika `Owner` itu sendiri terkunci):**
   - Karena `buka_kunci_pengguna` menolak buka kunci diri sendiri (`ErrorSesi::TidakBolehBukaKunciSendiri`), **tidak boleh ada PIN rahasia / pintu belakang** untuk membuka kunci `Owner` tunggal secara offline (melanggar zero trust).
   - Jalan pemulihan jujur untuk toko dengan satu `Owner`:
     - **Salah PIN berulang:** tunggu masa kunci selesai (**5 → 15 → 30 → 60 menit**). Kunci otomatis terbuka kembali setelah waktu tunggu habis; bukan kunci permanen.
     - **Jika HP punya jam rusak parah saat offline:** aturan batas atas anti-jalan-pintas (butir 1) memastikan `Owner` maksimal menunggu satu siklus penuh (paling lama **60 menit**), bukan terkunci bertahun-tahun.
     - **Pencegahan operasional yang disarankan:** toko dianjurkan memiliki minimal satu akun cadangan berwenang (`Manager`/`Supervisor` atau perangkat kedua pemilik yang terdaftar).
     - **Jika `Owner` benar-benar lupa PIN:** pemulihan hanya boleh melalui **reset PIN lewat server/admin resmi** (di luar cakupan RFC ini; status saat ini **TUNDA**).
4. **Penjualan offline tetap berjalan:**
   - Jam yang mundur atau loncat **tidak pernah** boleh menghentikan kasir yang sudah login dari melayani pembayaran. Anomali jam hanya memunculkan **peringatan non-blokir** di `ViewState` dan penanda audit di perintah/server (selaras dengan prinsip: *transaksi selalu tercatat, audit dilakukan server*).
5. **Koreksi otomatis saat online:**
   - Saat sinkronisasi berhasil, server dapat mengembalikan waktu resmi server (`server_time_ms`). `ata-core` mengkalibrasi selisih (`offset = server_time_ms - local_boottime_ms`) **di dalam Rust** untuk mendeteksi penyimpangan jam HP yang besar dan memberi tahu pemilik.

---

## 6. Pilihan Desain Sumber Jam Internal Rust (`ata-core`)

| Pilihan | Deskripsi | Untung | Rugi |
| --- | --- | --- | --- |
| **Opsi 1 — `JamSistem` murni Rust (std `SystemTime` + `CLOCK_BOOTTIME` di Linux/Android)** | Implementasi `SumberJam` produksi langsung di `ata-core`: jam dinding dari `SystemTime::now()`, jam monotonik durasi dari `CLOCK_BOOTTIME` (via `rustix` `1.1.7` yang sudah ada di `Cargo.lock` sebagai dependensi tidak langsung, tanpa menulis `unsafe` sendiri). | Tanpa ketergantungan ke Kotlin; tidak ada `FfiSumberJam` sama sekali. Tahan tidur HP (`CLOCK_BOOTTIME`). | Perlu persetujuan pemilik mempromosikan `rustix` `1.1.7` menjadi dependensi langsung `ata-core`. Di platform dev non-Linux/non-Android fallback ke `std::time::Instant`. |
| **Opsi 2 — `JamSistem` pakai `std::time::SystemTime` + `std::time::Instant` dulu (tanpa dependency baru)** | Tanpa library baru dan tanpa `unsafe`. | Cepat diimplementasikan, 0 dependency baru. | **`Instant` berhenti saat HP tidur** di Android — batas diam sesi pemilik dan TTL tiket bisa molor jauh. Tidak memenuhi kebutuhan keamanan HP tidur. |
| **Opsi 3 — Tetap pakai `CLOCK_BOOTTIME` dari Android lewat callback FFI** | Android mengirim `SystemClock.elapsedRealtime()`. | Tidak perlu syscall OS di Rust. | **Melanggar prinsip zero trust**: UI/Android masih bisa memalsukan jam monotonik. |

### Catatan `Cargo.lock` dan aturan "tanpa `unsafe` buatan sendiri"
Hasil cek `Cargo.lock` saat ini menunjukkan:
- `rustix` `1.1.7` sudah ada (tidak langsung).
- `libc` `0.2.192` sudah ada (tidak langsung).

Sesuai `kontrak-kerja.md`, keduanya **belum** ditambahkan ke `Cargo.toml` mana pun sampai pemilik menyetujui nama dan versinya.

### Saran untuk Bagian 6
**Saran: Opsi 1** (jam produksi 100% di dalam Rust memakai `SystemTime::now()` untuk jam dinding + `CLOCK_BOOTTIME` via `rustix` `1.1.7` untuk durasi keamanan seperti kunci PIN, batas diam, dan TTL tiket).

---

## 7. Perubahan Skema Database dan Ketersediaan `boot_id` di Android

### 7.1 Apakah `boot_id` bisa dibaca aplikasi Android?
- Di **Linux desktop/server**, `/proc/sys/kernel/random/boot_id` umumnya dapat dibaca proses biasa.
- Di **Android modern (SELinux `untrusted_app`, terutama API 29+)**, akses langsung ke `/proc/sys/kernel/random/boot_id` **diblokir/ditolak SELinux** pada banyak perangkat dan versi Android — tidak boleh dianggap selalu tersedia di produksi.
- Android menyediakan `Settings.Global.BOOT_COUNT` (API 24+), tetapi membacanya membutuhkan panggilan framework Android lewat Kotlin/JNI (artinya bergantung pada lapisan UI yang tidak dipercaya / *zero trust*).

### 7.2 Apa yang terjadi jika `boot_id` tidak bisa dibaca? (Fallback *fail-closed*)
Aplikasi **tidak boleh error/crash** dan **tidak boleh mematikan kunci PIN**:
1. `locked_boot_id` disimpan sebagai `NULL` bila `boot_id` tidak terbaca.
2. Saat aplikasi dibuka ulang dan `locked_boot_id` bernilai `NULL`:
   - Jika `boot_now_ms < locked_until_boot_ms - durasi_kunci_ms(failed_tries)` atau `boot_now_ms < last_lock_set_boot_ms` (artinya `CLOCK_BOOTTIME` pasti sudah reset karena HP benar-benar restart): anggap sesi boot baru, lalu gunakan aturan **fallback dinding + jangkar boot baru anti-jalan-pintas** (Bagian 5.1 butir 1).
   - Jika `boot_now_ms >= last_lock_set_boot_ms` dan `boot_now_ms < locked_until_boot_ms`: **tetap kunci** (*fail-closed*). Kasus tepi langka: bila HP di-restart lalu didiamkan cukup lama sehingga `CLOCK_BOOTTIME` baru kebetulan menyusul angka lama, pengguna hanya menunggu sedikit lebih lama (tetap dibatasi paling lama `durasi_kunci_ms(failed_tries)` = 5–60 menit), **tidak pernah** lebih cepat.
3. Selama aplikasi tetap terbuka, setiap `SesiPemilik` dan `TiketAksi` memakai `CLOCK_BOOTTIME` langsung di memori sehingga tidak terpengaruh sama sekali oleh ketiadaan `boot_id`.

### 7.3 Migrasi baru (tanpa mengubah migrasi lama)
Migrasi lama (`0001_skema_awal.sql` s.d. `0012_sale_line_satuan_snapshot.sql`) **tidak diubah**.
Jika disetujui, perubahan dilakukan lewat **migrasi baru** `crates/ata-core/migrations/0013_jangkar_jam_keamanan.sql`:

1. Pada `app_user` (nullable agar data lama aman):
   - `locked_until_boot_ms INTEGER` — target akhir kunci dalam `CLOCK_BOOTTIME` (ms).
   - `last_lock_set_boot_ms INTEGER` — nilai `CLOCK_BOOTTIME` saat kunci dipasang/di-clamp (untuk deteksi reset boot konservatif saat `boot_id` tidak tersedia).
   - `locked_boot_id TEXT` — identitas boot jika tersedia di OS (opsional, boleh `NULL` di Android).
2. Pada `device_state`:
   - `last_seen_wall_ms INTEGER NOT NULL DEFAULT 0` — waktu dinding UTC tertinggi yang pernah diamati `ata-core` (untuk mendeteksi jam mundur dan menjaga UUIDv7 tetap monotonik lintas restart).

Catatan: tidak ada perubahan wajib pada skema PostgreSQL server pada Tahap B ini, karena server memang sudah/dapat mencatat `received_at` saat menerima perintah.

---

## 8. Batas Jujur (Apa yang TETAP Tidak Bisa Dicegah Tanpa Server)

Walau jam dan ID sudah sepenuhnya dipindahkan ke dalam Rust dan memakai `CLOCK_BOOTTIME`:

1. **Perangkat di-root / proses aplikasi dimodifikasi (*binary patching*):** penyerang yang menguasai OS Android dapat memalsukan nilai kembalian syscall `clock_gettime(CLOCK_BOOTTIME)` atau `CLOCK_REALTIME`, atau mengedit berkas SQLCipher bila kunci diekstrak dari memori.
2. **Offline penuh tanpa pernah menyentuh server:** perangkat yang sengaja tidak pernah online dapat mengganti jam dinding sebelum membuka shift baru sehingga `business_date` dan `occurred_at_ms` tidak cocok dengan waktu nyata dunia. Perangkat tidak punya bukti waktu eksternal (*trusted time source*) saat offline.
3. **HP di-restart berulang untuk mengacaukan `CLOCK_BOOTTIME`:** `CLOCK_BOOTTIME` selalu mulai lagi dari `0` setelah restart. Itulah sebabnya kita tetap menyimpan `locked_until_wall_ms` sebagai lapisan cadangan dengan aturan anti-jalan-pintas, meskipun jam dinding saat HP mati tetap berada di luar kendali aplikasi offline.
4. **Reset/tamper waktu di server-less mode:** audit definitif urutan waktu lintas perangkat dan deteksi manipulasi jam hanya bisa dibuktikan di **server** (berdasarkan `received_at`, `device_seq`, dan rantai hash `head_hash`).
5. **Pengembalian salinan database lama (*DB rollback / snapshot restore*):** jika pihak yang punya akses penuh ke berkas perangkat menyimpan salinan lama `ata_toko.db` lalu menimpakannya kembali setelah 4–5 kali salah PIN, hitungan `failed_tries` dan `locked_until` akan **ikut kembali ke keadaan lama** sehingga batas percobaan PIN bisa diulang. Tanpa penghitung monotonic di perangkat keras aman (*tamper-resistant hardware*) atau konfirmasi online ke server, aplikasi lokal tidak dapat mencegah *rollback* berkas DB.

---

## 9. Ringkasan Pertanyaan untuk Keputusan Pemilik

Sebelum masuk ke **Tahap B** (`ADR-0049`, kode, dan tes negatif), mohon keputusan pemilik atas 4 hal berikut:

1. **Jalur tes jam di FFI (Bagian 2):** setuju **Opsi A** (hapus `FfiSumberJam` & `FfiPembuatId` dari produksi dan debug aplikasi tanpa feature baru di `ata-ffi`; pindahkan 2 tes lompatan waktu ke `ata-core` sesuai tabel 2.5)?
2. **`tanggal_bisnis_wib_ffi(epoch_ms)` (Bagian 3):** apakah diubah menjadi `tanggal_bisnis_wib_sekarang_ffi()` tanpa parameter, atau dihapus sekalian bila semua `business_date` sudah dikirim dari `ViewState`?
3. **Library untuk `CLOCK_BOOTTIME` (Bagian 6):** setuju **Opsi 1** (mempromosikan `rustix` `1.1.7` yang sudah ada di `Cargo.lock` menjadi dependensi langsung `ata-core`, tanpa `unsafe` buatan sendiri)?
4. **Migrasi `0013_jangkar_jam_keamanan.sql` (Bagian 7):** setuju menambah kolom `locked_until_boot_ms`, `last_lock_set_boot_ms`, `locked_boot_id` di `app_user` dan `last_seen_wall_ms` di `device_state`?
