# Peta Layar Aplikasi Android (Kotlin Compose) — ATA

> **Status:** Langkah **A** (dokumen pemetaan saja; belum mengubah kode Rust maupun membuka `scripts/ui-target.conf`).
> **Basis `main`:** `6fd732e` (`Merge pull request #132 from gabadadung-rgb/pr-g1-jaga-otorisasi`).
> **Acuan wajib:** `AGENTS.md`, `docs/PETA-ATURAN.md`, `docs/RANCANGAN-GERBANG-TIKET.md`, `docs/adr/ADR-0045-penghalang-ketat-thin-ui.md`, serta draf PR #133 (`ADR-0046` & `ADR-0047`).

---

## 1. Lokasi Contoh HTML (Hanya Referensi Tampilan)

- **Lokasi HTML:** diberikan langsung oleh pemilik proyek sebagai **teks tempelan di percakapan** (`<!DOCTYPE html> ... <title>ata — Login & Buka Kasir</title>`), **bukan** file di dalam repositori.
- **Aturan keras:**
  - HTML **tidak pernah** di-commit ke repositori.
  - UI Android dibangun dengan **Kotlin Jetpack Compose** (tanpa `WebView`).
  - Logika JavaScript di dalam HTML (verifikasi PIN `123456`, array `accounts`, format rupiah, validasi email, dan toggle online/offline manual) **tidak disalin**; seluruh logika berada di `ata-core` (Rust) melalui `ata-ffi` (UniFFI).
- **Layar yang dicakup contoh HTML:**
  - `Masuk` (dropdown akun tanpa label peran, titik PIN 6 digit, keypad angka, pill *Mode Latihan*, indikator titik koneksi kanan atas).
  - `Daftar akun` (nama toko, nama lengkap, email, PIN 6 digit) → **TUNDA** (belum ada endpoint & migrasi email; lihat `ADR-0047` di PR #133).
  - `Buka Kasir` (sapaan kasir, modal awal, tombol cepat Rp 0 / 100.000 / 200.000 / 500.000, tombol Buka Shift, tombol Keluar).
- **Layar yang belum punya contoh HTML:** `Jual`, `Bayar`, `Barang`, `StatusSinkron`, `TutupKasir`, serta alur hubungkan perangkat QR (`ADR-0029`).

---

## 2. Daftar Layar, Fungsi Rust/FFI, dan Audit Cek Login/Peran

Setiap baris mencantumkan **file dan nomor baris nyata** pada commit `6fd732e`.

### 2.1 Layar Masuk (`Screen::Masuk`)

| Fungsi UI | Fungsi `ata-ffi` | Fungsi `ata-core` | Cek login / peran saat ini | Celah / catatan untuk Langkah B |
| --- | --- | --- | --- | --- |
| Tampil daftar akun & status awal | `FfiMesinKasir::state_saat_ini` (`crates/ata-ffi/src/lib.rs:570`) | `MesinKasir::state_saat_ini` (`crates/ata-core/src/ui/mod.rs:659`) → `baca_daftar_pengguna_aktif` (`crates/ata-core/src/ui/baca.rs:151`) | Tidak perlu login (memang sebelum login). Tidak membocorkan `pin_hash` (`crates/ata-core/src/ui/tipe.rs:140-148`). | Aman; tetap jangan tampilkan `role` di dropdown UI. |
| Validasi ketikan PIN | `validasi_input_pin_ffi` (`crates/ata-ffi/src/tampilan_thin_ui.rs:83`) | `validasi_input_pin_sedang_diketik` (`crates/ata-core/src/pin_dan_bawaan.rs:15`) | Fungsi murni (tanpa akses DB). | **Celah di `main`:** `BATAS_PANJANG_PIN = 12` (`pin_dan_bawaan.rs:11`), wajib diubah ke **`6`** (`ADR-0046`) di Langkah B. |
| Masuk dengan PIN | `FfiMesinKasir::dispatch(FfiAction::Login)` (`crates/ata-ffi/src/lib.rs:583`) | `jalankan_aksi` (`crates/ata-core/src/ui/aksi.rs:80-98`) → `login_pin` (`crates/ata-core/src/sesi.rs:296-309`) | Cek `pastikan_unduhan_awal_selesai` (`aksi.rs:49-57`), akun aktif/pemilik shift (`sesi.rs:340-347`), kunci 5x salah (`sesi.rs:357-397`), Argon2id (`sesi.rs:365`). | Mode terbatas `ADR-0036`: bila `active == 0` & pemilik shift terbuka, langsung ke `Screen::TutupKasir`. Kolom PIN wajib dikosongkan tiap percobaan (`PETA-ATURAN.md` §6). |
| Mode Latihan | `boleh_pasang_klien_sinkron_ffi` (`crates/ata-ffi/src/tampilan_thin_ui.rs:168`) | `boleh_pasang_klien_sinkron` (`crates/ata-core/src/ui/tampilan.rs:138-143`) | Fungsi murni: menolak sambung ke server bila `sedang_mode_latihan == true`. | DB terpisah (`ata.db` vs `ata_toko.db`, `ADR-0029`); data contoh hanya di build debug (`#[cfg(feature = "dev-seed")]`, `lib.rs:652-662`). |
| Daftar toko mandiri & reset email | *(belum ada)* | *(belum ada)* | — | **TUNDA** (lihat `ADR-0047` di PR #133). |

### 2.2 Layar Buka Kasir (`Screen::BukaKasir`)

| Fungsi UI | Fungsi `ata-ffi` | Fungsi `ata-core` | Cek login / peran saat ini | Celah / catatan untuk Langkah B |
| --- | --- | --- | --- | --- |
| Validasi input modal awal | `parse_rupiah_non_negatif_ffi` (`crates/ata-ffi/src/tampilan_thin_ui.rs:157`) | `parse_rupiah_non_negatif` (`crates/ata-core/src/uang.rs`) | Fungsi murni (validasi rupiah bulat `>= 0`). | Pastikan UI hanya menerima digit dan memanggil Rust untuk validasi. |
| Buka shift kasir | `FfiMesinKasir::dispatch(FfiAction::OpenSession)` (`crates/ata-ffi/src/lib.rs:588`) | `jalankan_aksi` (`crates/ata-core/src/ui/aksi.rs:110-132`) → `buka_kasir` (`crates/ata-core/src/sesi.rs:467-532`) | `pastikan_unduhan_awal_selesai` (`aksi.rs:49-57`), `segarkan_status_kasir_aktif` (`aksi.rs:60-62`), `hanya_tutup_shift` ditolak (`aksi.rs:64-74`), `wajib_login` (`aksi.rs:111`), `pastikan_pengguna_aktif` (`sesi.rs:478`), `opening_cash >= 0` (`sesi.rs:468`). | **Belum memakai `TiketAksi`** (Q1 di `RANCANGAN-GERBANG-TIKET.md:48`). Setelah sukses, Rust otomatis pindah ke `Screen::Jual` (`aksi.rs:130`). |
| Tutup ringkasan tutup kasir terakhir | `dispatch(FfiAction::DismissLastClose)` (`crates/ata-ffi/src/lib.rs:637`) | `jalankan_aksi` (`crates/ata-core/src/ui/aksi.rs:395-402`) | Tidak memanggil `wajib_login` secara eksplisit; dibatasi kondisi `screen == Screen::BukaKasir && last_close.is_some()`. | Risiko rendah (hanya kosongkan state RAM). |
| Keluar / Logout | `dispatch(FfiAction::Logout)` (`crates/ata-ffi/src/lib.rs:587`) | `jalankan_aksi` (`crates/ata-core/src/ui/aksi.rs:99-104`) | Boleh dipanggil siapa saja (mengosongkan `cashier` & kembali ke `Screen::Masuk`). | Aman. |

### 2.3 Layar Jual (`Screen::Jual`)

| Fungsi UI | Fungsi `ata-ffi` | Fungsi `ata-core` | Cek login / peran saat ini | Celah / catatan untuk Langkah B |
| --- | --- | --- | --- | --- |
| Pindai barcode | `dispatch(FfiAction::Scan)` (`crates/ata-ffi/src/lib.rs:590`) | `jalankan_aksi` (`crates/ata-core/src/ui/aksi.rs:133-152`) | `segarkan_status_kasir_aktif` + blokir `hanya_tutup_shift` (`aksi.rs:60-74`) + `wajib_login` (`aksi.rs:134`). | **Perhatikan:** `MesinKasir::cari_barcode_tepat` (`crates/ata-core/src/ui/mod.rs:668-675`) tidak mengecek login (belum diekspor ke FFI). |
| Cari barang | `dispatch(FfiAction::Search)` (`crates/ata-ffi/src/lib.rs:591`) | `jalankan_aksi` (`crates/ata-core/src/ui/aksi.rs:153-158`) | `segarkan_status_kasir_aktif` + `wajib_login` (`aksi.rs:154`). | Aman untuk cek login. |
| Tambah barang (1 satuan / bebas) | `dispatch(FfiAction::AddItem)` (`lib.rs:592`) / `tambah_satu_produk` (`tampilan_thin_ui.rs:385`) | `jalankan_aksi` (`aksi.rs:159-167`) → `tambah_barang` (`penjualan.rs:360`) | `pastikan_unduhan_awal_selesai` + `wajib_login` (`aksi.rs:163`). | **Celah fungsi langsung:** `tambah_barang` di `penjualan.rs:360` tidak meminta tiket izin (lihat `RANCANGAN-GERBANG-TIKET.md:53`). |
| Pratinjau jual satuan/berat/nominal | `pratinjau_jual_satuan` (`crates/ata-ffi/src/tampilan_thin_ui.rs:317`) | `pratinjau_jual_satuan_db` (`crates/ata-core/src/pratinjau_satuan.rs:267`) | **TIDAK cek login!** Langsung memanggil `self.mesin.dengan_db(...)` (`tampilan_thin_ui.rs:328-341`). | **CELAH (`ZERO TRUST`):** harus cek login di Langkah B (atau pindahkan ke metode `MesinKasir` yang cek login). |
| Buka keranjang satuan | `buat_keranjang_satuan` (`crates/ata-ffi/src/barang_satuan.rs:383`) | `buat_keranjang` (`crates/ata-core/src/penjualan.rs:319`) + `pilih_keranjang_aktif` (`ui/mod.rs:600`) | **TIDAK cek login, peran, maupun `hanya_tutup_shift`!** Memanggil `self.mesin.dengan_db(...)` (`barang_satuan.rs:393-398`). | **CELAH KRITIS (`ZERO TRUST`):** dapat membuat keranjang di DB tanpa login. Wajib ditutup di Langkah B. |
| Tambah baris jual satuan/nominal | `tambah_baris_jual_satuan` (`crates/ata-ffi/src/barang_satuan.rs:349`) | `tambah_barang_satuan` (`crates/ata-core/src/penjualan.rs:496`) | **TIDAK cek login, peran, maupun `hanya_tutup_shift`!** Memanggil `self.mesin.dengan_db(...)` (`barang_satuan.rs:362-367`). | **CELAH KRITIS (`ZERO TRUST`):** dapat mengubah keranjang di DB tanpa login. Wajib ditutup di Langkah B. |
| Tombol `+` / `−` baris | `langkah_jumlah_baris` (`crates/ata-ffi/src/tampilan_thin_ui.rs:354`) | `ubah_qty_baris_stepper_db` (`crates/ata-core/src/pratinjau_satuan.rs:369`) | **TIDAK cek login, peran, maupun `hanya_tutup_shift`!** Memanggil `self.mesin.dengan_db(...)` (`tampilan_thin_ui.rs:370-377`). | **CELAH KRITIS (`ZERO TRUST`):** dapat mengubah/menghapus baris keranjang tanpa login. Wajib ditutup di Langkah B. |
| Ubah jumlah / hapus baris | `dispatch(SetQty / RemoveLine)` (`lib.rs:599-608`) | `jalankan_aksi` (`aksi.rs:168-200`) | `segarkan_status_kasir_aktif` + blokir `hanya_tutup_shift` + `wajib_login`. | **Catatan Q4:** audit pencatatan `hapus_baris` belum ada (`RANCANGAN-GERBANG-TIKET.md:64-70`). |
| Tahan / lanjut / batal keranjang | `dispatch(HoldCart / ResumeCart / DropCart)` (`lib.rs:609-620`) | `jalankan_aksi` (`aksi.rs:234-293`) | `segarkan_status_kasir_aktif` + blokir `hanya_tutup_shift` + `wajib_login`. | **Catatan Q4:** audit pencatatan `batalkan_keranjang` belum ada (`RANCANGAN-GERBANG-TIKET.md:64-70`). |
| Mode jual yang diizinkan / satuan bawaan / format jumlah | `mode_jual_yang_diizinkan_ffi`, `satuan_bawaan_ffi`, `format_qty_milli_ffi` (`tampilan_thin_ui.rs:59,112,145`) | Fungsi murni di `pratinjau_satuan.rs` & `pin_dan_bawaan.rs` | Fungsi murni (tanpa akses DB). | Aman. |
| Diskon manual & persetujuan atasan | *(belum diekspor di `FfiAction`)* | `Action::SetLineDiscount`, `Action::SetCartDiscount`, `Action::Approve` (`ui/tipe.rs:85-111`) | `Approve` masih `FeatureNotAvailable` (`aksi.rs:77-79`). | **TUNDA** di UI sampai tiket Q6/Q7 siap. |

### 2.4 Layar Bayar & Struk (`Screen::Bayar`)

| Fungsi UI | Fungsi `ata-ffi` | Fungsi `ata-core` | Cek login / peran saat ini | Celah / catatan untuk Langkah B |
| --- | --- | --- | --- | --- |
| Bayar tunai | `dispatch(FfiAction::PayCash)` (`crates/ata-ffi/src/lib.rs:621-629`) | `jalankan_aksi` (`crates/ata-core/src/ui/aksi.rs:294-332`) → `bayar_tunai` (`crates/ata-core/src/penjualan.rs:1161`) | `pastikan_unduhan_awal_selesai` (`aksi.rs:49-57`), `segarkan_status_kasir_aktif` + blokir `hanya_tutup_shift` (`aksi.rs:60-74`), `wajib_login` (`aksi.rs:299`). | Belum memakai `TiketAksi` (`RANCANGAN-GERBANG-TIKET.md:58`). Setelah sukses memicu sinkron latar non-blocking (`ui/mod.rs:721-731`). |
| Navigasi ke layar Bayar | `dispatch(FfiAction::Navigate(Bayar))` (`lib.rs:589`) | `validasi_navigasi` (`crates/ata-core/src/ui/aksi.rs:463-489`) | `wajib_login`, wajib ada sesi terbuka, dan keranjang aktif tidak kosong (`aksi.rs:476-487`). | Aman. |
| Cetak ulang / lapor hasil cetak | *(belum diekspor di `FfiAction`)* | `Action::Reprint`, `Action::PrintResult` (`ui/aksi.rs:403-445`) | `wajib_login` (`aksi.rs:404,430`). | **TUNDA** di UI MVP awal sampai printer disiapkan & diekspor ke FFI. |
| Pembayaran non-tunai (QRIS/transfer/EDC/kasbon) | *(belum ada)* | *(belum ada)* | — | **TUNDA** (`ROADMAP.md` `4D.2`). |

### 2.5 Layar Barang (`daftar` & `tambah barang`)

| Fungsi UI | Fungsi `ata-ffi` | Fungsi `ata-core` | Cek login / peran saat ini | Celah / catatan untuk Langkah B |
| --- | --- | --- | --- | --- |
| Lihat daftar barang & satuan | `daftar_barang_dengan_satuan` (`crates/ata-ffi/src/barang_satuan.rs:233`) | Query SQL langsung lewat `self.mesin.dengan_db(...)` (`barang_satuan.rs:236-343`) | **TIDAK cek login maupun peran!** | **CELAH (`ZERO TRUST`):** siapa pun sebelum login bisa membaca seluruh katalog & harga barang. Wajib cek login di Langkah B. |
| Validasi form barang / satuan | `validasi_form_barang_ffi`, `validasi_satuan_tambahan_ffi` (`tampilan_thin_ui.rs:225,254`) | `validasi_form_barang.rs` | Fungsi murni (tanpa akses DB). | Aman. |
| Simpan barang baru | `simpan_barang_baru` (`barang_satuan.rs:164`) / `simpan_barang_baru_isi_utuh` (`tampilan_thin_ui.rs:394`) | `terbitkan_tiket_tambah_barang` (`otorisasi.rs:186`) → `simpan_barang_baru` (`buat_barang.rs:293`) | **SUDAH KUAT:** wajib login, wajib `Peran::Owner`, wajib PIN (`failed_tries`/`locked_until`), tiket `TiketAksi<TambahBarang>` sekali pakai, cek ulang di dalam transaksi (`buat_barang.rs:319`). | Menolak keras `harga_beli` / `harga_setor` (`buat_barang.rs:77-80`). |
| Ubah / hapus / stok opname barang | *(belum ada)* | *(belum ada)* | — | **TUNDA**. |

### 2.6 Layar Status Sinkron & Pendaftaran QR (`Screen::StatusSinkron`)

| Fungsi UI | Fungsi `ata-ffi` | Fungsi `ata-core` | Cek login / peran saat ini | Celah / catatan untuk Langkah B |
| --- | --- | --- | --- | --- |
| Tampil status sinkron | `FfiMesinKasir::state_saat_ini` (`lib.rs:570`) | `susun_view_state` → `susun_teks_status_sinkron` (`ui/tampilan.rs:83-129,169-250`) | Tidak perlu login untuk baca status ringkas via `state_saat_ini`; navigasi ke `Screen::StatusSinkron` lewat `dispatch(Navigate)` tetap mengecek `wajib_login` (`aksi.rs:467-469`). | Titik status di pojok kanan atas **hanya baca** (bukan toggle manual). |
| Pindai/tempel QR & validasi URL | `parse_qr_daftar_ffi` (`qr_dan_status_daftar.rs:120`), `validasi_base_url_https_ffi` (`url_uuid_hex.rs:13`) | `parse_qr_daftar` (`qr_dan_status_daftar.rs:56`) | Fungsi murni (sebelum perangkat terdaftar). | Wajib HTTPS saja (`PETA-ATURAN.md` §1). |
| Simpan identitas perangkat & bukti Ed25519 | `buat_bukti_daftar_ed25519` (`lib.rs:1031`), `simpan_identitas_perangkat*` (`lib.rs:1255,1264`) | `sinkron_turun.rs:1017,1030` | Sebelum ada akun; hanya sekali saat `device_state` kosong. | Seed Ed25519 wajib di-`fill(0)` di `finally` (`PETA-ATURAN.md` §2–3). |
| Picu / jeda / lanjutkan sinkron & unduh | `picu_unduh`, `picu_unduh_aplikasi_dibuka`, `jeda_unduh`, `lanjutkan_unduh`, `picu_sinkron` (`lib.rs:1330-1375`) | `ui/mod.rs:318-353,507` | Pemicu latar sistem (tidak memakai login manusia). | `jedaUnduh()` / `lanjutkanUnduh()` wajib dipanggil langsung di `onStart`/`onStop` (`PETA-ATURAN.md` §4). |

### 2.7 Layar Tutup Kasir (`Screen::TutupKasir`)

| Fungsi UI | Fungsi `ata-ffi` | Fungsi `ata-core` | Cek login / peran saat ini | Celah / catatan untuk Langkah B |
| --- | --- | --- | --- | --- |
| Navigasi ke Tutup Kasir | `dispatch(FfiAction::Navigate(TutupKasir))` (`lib.rs:589`) | `validasi_navigasi` (`crates/ata-core/src/ui/aksi.rs:470-475`) | `wajib_login` + wajib ada sesi terbuka. | Diizinkan juga bagi pemilik shift nonaktif (`hanya_tutup_shift`, `aksi.rs:64-74`). |
| Tutup shift kasir | `dispatch(FfiAction::CloseSession)` (`crates/ata-ffi/src/lib.rs:630-636`) | `jalankan_aksi` (`crates/ata-core/src/ui/aksi.rs:355-394`) → `tutup_kasir` (`crates/ata-core/src/sesi.rs:620-724`) | `wajib_login` (`aksi.rs:359`), `pastikan_pengguna_aktif_atau_pemilik_shift` (`sesi.rs:646`), validasi nominal non-negatif & `deposited_cash <= counted_cash` (`sesi.rs:624-638`). | **Belum wajib PIN saat menutup** (Q2 di `RANCANGAN-GERBANG-TIKET.md:49`) & belum memakai `TiketAksi`. |
| Kas masuk / kas keluar | *(belum diekspor di `FfiAction`)* | `Action::CashMove` (`ui/aksi.rs:333-354`) → `catat_kas` (`sesi.rs:541`) | `wajib_login` + `pastikan_pengguna_aktif` (`sesi.rs:560`). | **TUNDA** di UI sampai ekspor FFI + tiket Q3/Q6/Q7 selesai. |

---

## 3. Ringkasan Celah Izin yang Wajib Ditutup di Langkah B

1. **5 metode `FfiMesinKasir` melewati `dispatch` tanpa cek login / `hanya_tutup_shift`:**
   - `barang_satuan.rs:233` — `daftar_barang_dengan_satuan`
   - `barang_satuan.rs:349` — `tambah_baris_jual_satuan`
   - `barang_satuan.rs:383` — `buat_keranjang_satuan`
   - `tampilan_thin_ui.rs:317` — `pratinjau_jual_satuan`
   - `tampilan_thin_ui.rs:354` — `langkah_jumlah_baris`
2. **Aturan PIN 6 digit (`ADR-0046`):** belum diterapkan di `main` (`BATAS_PANJANG_PIN = 12` di `crates/ata-core/src/pin_dan_bawaan.rs:11` dan `MAKS_PANJANG_PIN = 12` di `crates/ata-server/src/bootstrap.rs:33`).
3. **Catatan penjaga:** `scripts/ui-target.conf` saat ini masih `status=belum_ada` (melarang folder `android/` dan berkas `.kt`/`.xml`/`.gradle`) dan **tidak disentuh** pada Langkah A ini.
4. **Fitur bertanda `TUNDA`:** Daftar akun toko mandiri (`ADR-0047`), reset/verifikasi email, diskon manual & persetujuan atasan di UI (`Action::Approve`), kas masuk/keluar di FFI (`Action::CashMove`), cetak ulang struk di FFI (`Action::Reprint`), pembayaran non-tunai, serta ubah/hapus barang.

---

## 4. Kriptografi per Layar

Semua klaim di bawah sudah diverifikasi langsung terhadap file dan nomor baris pada commit `6fd732e`:

| Mekanisme | Status | Bukti file & nomor baris | Layar terkait |
| --- | --- | --- | --- |
| **Argon2id** (hash & verifikasi PIN) | **Sudah tersambung** | `FfiAction::Login` (`crates/ata-ffi/src/lib.rs:583`) → `Action::Login` (`crates/ata-core/src/ui/aksi.rs:80-81`) → `login_pin` (`crates/ata-core/src/sesi.rs:296,306`) → `verifikasi_pin` (`crates/ata-core/src/sesi.rs:280-285,365`). Dipakai juga oleh `terbitkan_tiket_tambah_barang` (`crates/ata-core/src/otorisasi.rs:186,205`). | `Masuk`, `Barang` (tambah barang Owner), dan nantinya `TutupKasir` (Q2). |
| **SQLCipher** (enkripsi DB lokal) | **Inti siap; pembungkus kunci platform: `TUNDA`** | `FfiMesinKasir::buka` menerima `mut kunci_db: Vec<u8>` tepat 32 byte dan segera menimpa nol buffer sementara (`crates/ata-ffi/src/lib.rs:532-554`). Di `ata-core`, `KunciDb([u8; 32])` (`crates/ata-core/src/db.rs:68`) dipakai `buka_db` / `buka_dan_kunci_koneksi` untuk `PRAGMA key` (`crates/ata-core/src/db.rs:175,194-198`). Pembungkus kunci `AndroidKeyStore` (`AES/GCM/NoPadding`, `ata_db_key.bin` / `ata_toko_db_key.bin`, `PETA-ATURAN.md` §2): **`TUNDA`** sampai ada UI baru. | Seluruh 7 layar (saat membuka database aplikasi). |
| **Ed25519** (bukti daftar & tanda tangan perangkat) | **Ekspor FFI ada; penyimpanan seed platform: `TUNDA`** | Ekspor FFI tersedia: `buat_bukti_daftar_ed25519` (`crates/ata-ffi/src/lib.rs:1031`), `ed25519_public_key` (`crates/ata-ffi/src/lib.rs:1069`), dan `ed25519_sign` (`crates/ata-ffi/src/lib.rs:1086`). Penyimpanan `ata_device_seed.bin` terbungkus `AndroidKeyStore` di platform dan `fill(0)` di `finally` (`PETA-ATURAN.md` §2–3): **`TUNDA`** sampai ada UI baru. | `StatusSinkron` / pendaftaran perangkat QR (`ADR-0029`). |
| **`aws-lc-rs`** (enkripsi offline `harga_beli` / `harga_setor`) | **Di luar 7 layar kasir** | Diimplementasikan di `crates/ata-core/src/enkripsi_offline.rs:13-17,124,326` (X25519 + ML-KEM-768 + HKDF-SHA256 + AEAD). Tidak dipakai oleh 7 layar kasir MVP (`harga_beli`/`harga_setor` ditolak di `buat_barang.rs:77-80`). | Di luar 7 layar. |

**Aturan keras:**
- **Dilarang menanam kunci enkripsi, seed Ed25519, atau PIN/kata sandi asli di dalam kode** (termasuk UI, `ata-core`, `ata-ffi`, maupun `ata-server`).
- Buffer kunci DB dan seed sementara wajib segera ditimpa nol (`zeroize` / `fill(0)`) setelah dipakai (`crates/ata-ffi/src/lib.rs:665-671`, `PETA-ATURAN.md` §2).

