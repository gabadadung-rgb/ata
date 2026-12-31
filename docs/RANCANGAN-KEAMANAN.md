# Rancangan Keamanan Ata (Berbasis `main` `5369d39`)

> **Asumsi ancaman:** UI dan HP bisa dikuasai penyerang (memodifikasi UI, memanggil FFI secara langsung dengan parameter palsu, membaca memori proses UI, atau memutus/memutar balik jam & jaringan).
> Dokumen ini **hanya rancangan dan audit** dari commit `5369d39` (setelah PR #123 merge). Tidak ada kode, tes, maupun berkas penjaga yang diubah pada PR ini.

---

## A. Tiket Izin (*Capability Token* Bertipe di `ata-core`)

### 1. Prinsip Tiket Bertipe Khusus
- Setiap fungsi di `ata-core` yang **mengubah data** wajib menerima tiket bertipe khusus, misalnya `TiketAksi<A>` (dengan `A` sebagai penanda jenis aksi seperti `BuatBarang`, `BukaKasir`, `CatatKas`, `TutupKasir`, `BayarTunai`, `BukaKunciPengguna`).
- Konstruktor tiket **tidak `pub`** (hanya `pub(crate)` / privat di modul `otorisasi`), sehingga **tidak bisa** dibuat oleh `ata-ffi`, UI baru, maupun kode luar crate.
- **Tanpa tiket yang sah, kode gagal dikompilasi** (*compile-time guarantee*).
- Tiket **hanya** dapat diterbitkan oleh fungsi penerbit di `ata-core` setelah:
  1. Memeriksa pengguna sedang login dan masih aktif (`active = 1`, atau pengecualian terbatas tutup shift `ADR-0036`).
  2. Memeriksa peran pengguna (`Peran`) mengizinkan jenis aksi `A`.
  3. Mengambil identitas pelaku, peran, dan jam/tanggal bisnis **langsung dari state/jam internal `ata-core`**, bukan dari masukan UI.

### 2. Sifat Tiket
- **Satu orang, satu jenis aksi:** tiket menyimpan `user_id`, `role`, `tenant_id`, `device_id`, `session_token_id` (acak/monotonik), dan jenis aksi `A` (tidak bisa dipakai untuk aksi lain).
- **Berumur pendek:** memiliki `berlaku_sampai_ms` (TTL pendek; diusulkan di bagian C.5 karena belum ada angka baku di rancangan).
- **Hangus saat logout atau peran dicabut:**
  - `ata-core` menyimpan nomor generasi sesi aktif (`generasi_sesi`) dan mengecek ulang terhadap `app_user.active` serta `app_user.role` di dalam transaksi tulis database.
  - Saat logout atau saat sinkronisasi turun menonaktifkan/mengubah peran pengguna, `generasi_sesi` dinaikkan sehingga seluruh tiket lama langsung ditolak.

### 3. Yang Tidak Boleh Ditentukan UI
UI **hanya** mengirim pilihan/ketikan mentah pengguna (mis. `product_id`, jumlah, teks input nominal pembayaran, teks barcode, PIN). UI **dilarang** mengirimkan atau menentukan:
- `actor_user_id` (pelaku)
- `role` (peran)
- `unit_price` / `sell_price` (harga jual resmi diambil dari tabel `price` / `product_unit` di `ata-core`)
- `total` / `change_due` (dihitung di `ata-core` dan diverifikasi ulang di `ata-server`)
- `business_date` / `occurred_at_ms` (diambil dari `SumberJam` internal `ata-core`, bukan parameter bebas dari UI)

### 4. Daftar Fungsi Terdampak & Jalan Lain Menulis ke Database yang Harus Ditutup

#### a. Fungsi pengubah data publik di `ata-core` yang belum memakai tiket
| Lokasi | Fungsi | Masalah saat ini |
| --- | --- | --- |
| `crates/ata-core/src/buat_barang.rs:289` | `simpan_barang_baru` | Menerima `actor_user_id`, `occurred_at_ms`, `business_date` dari pemanggil; **tidak** cek login maupun peran. |
| `crates/ata-core/src/sesi.rs:467` | `buka_kasir` | Menerima `actor_user_id`, `occurred_at_ms`, `business_date` mentah di `InputBukaKasir`. |
| `crates/ata-core/src/sesi.rs:541` | `catat_kas` | Menerima `actor_user_id`, `occurred_at_ms`, `business_date` mentah di `InputKasGerak`. |
| `crates/ata-core/src/sesi.rs:620` | `tutup_kasir` | Menerima `actor_user_id`, `occurred_at_ms`, `business_date` mentah di `InputTutupKasir`. |
| `crates/ata-core/src/sesi.rs:419` | `buka_kunci_pengguna` | Sudah cek PIN atasan & `boleh_buka_kunci()`, tetapi masih menerima `actor_user_id` & `sekarang_ms` mentah (belum berupa tiket + jam internal). |
| `crates/ata-core/src/penjualan.rs:319,360,496,564,631,664,720,757,784,800,1081,1161` | `buat_keranjang`, `tambah_barang`, `tambah_barang_satuan`, `ubah_jumlah_baris`, `hapus_baris`, `atur_diskon_baris`, `atur_diskon_keranjang`, `tahan_keranjang`, `lanjutkan_keranjang`, `lanjutkan_keranjang_segar`, `batalkan_keranjang`, `bayar_tunai` | Belum mewajibkan tiket bertipe khusus. |
| `crates/ata-core/src/ui/mod.rs:385,394,431` | `simpan_identitas_perangkat`, `simpan_identitas_perangkat_dengan_trust_anchor`, `terapkan_paket_unduh_online` | Pintu tulis langsung ke `device_state` / katalog lokal (perlu dibatasi khusus proses sistem/pendaftaran). |

#### b. Pintu tulis FFI di `ata-ffi` yang masih terbuka
| Lokasi | Fungsi | Masalah saat ini |
| --- | --- | --- |
| `crates/ata-ffi/src/barang_satuan.rs:161` | `FfiMesinKasir::simpan_barang_baru` | Mengekspor langsung `simpan_barang_baru` lewat `self.mesin.dengan_db(...)` dengan `actor_user_id`, `occurred_at_ms`, dan `business_date` dari UI! |
| `crates/ata-ffi/src/barang_satuan.rs:328,362` | `tambah_baris_jual_satuan`, `buat_keranjang_satuan` | Perlu lewat jalur ber-tiket (tidak boleh bypass pemeriksaan sesi/peran). |
| `crates/ata-ffi/src/tampilan_thin_ui.rs:385,394` | `tambah_satu_produk`, `simpan_barang_baru_isi_utuh` | Jalur pintas tulis UI yang wajib ikut aturan tiket. |

#### c. Jalan belakang (*backdoor*) akses database langsung yang wajib ditutup
1. **`Database::conn()` dan `Database::conn_mut()`** (`crates/ata-core/src/db.rs:148,153`): keduanya `pub`, sehingga crate luar (`ata-ffi`, alat CLI, dll.) bisa menjalankan SQL `INSERT`/`UPDATE`/`DELETE` bebas tanpa tiket.
   - **Solusi:** ubah menjadi `pub(crate)` (khusus modul internal `ata-core`; untuk tes gunakan `#[cfg(test)]` atau helper khusus tes).
2. **`MesinKasir::dengan_db`** (`crates/ata-core/src/ui/mod.rs:587`): `pub fn dengan_db` menyerahkan `&mut Database` langsung ke pemanggil luar. Saat ini ada **6 pemanggil di `ata-ffi`**:
   - `crates/ata-ffi/src/barang_satuan.rs:204` (`simpan_barang_baru`)
   - `crates/ata-ffi/src/barang_satuan.rs:216` (`daftar_barang_dengan_satuan`)
   - `crates/ata-ffi/src/barang_satuan.rs:343` (`tambah_baris_jual_satuan`)
   - `crates/ata-ffi/src/barang_satuan.rs:373` (`buat_keranjang_satuan`)
   - `crates/ata-ffi/src/tampilan_thin_ui.rs:330` (`pratinjau_jual_satuan`)
   - `crates/ata-ffi/src/tampilan_thin_ui.rs:371` (`langkah_jumlah_baris`)
   - **Syarat agar tidak memutus fitur:** sebelum `dengan_db` ditutup (`pub(crate)` / khusus `uji-internal`), keenam operasi di atas **wajib dipindahkan dulu** menjadi metode khusus pada `MesinKasir` di `ata-core` (khususnya `simpan_barang_baru` lewat metode ber-tiket `TiketAksi<TambahBarang>`).
3. **`crates/ata-core/src/ui/contoh_dev.rs`**: menulis langsung ke `device_state`, `app_user`, `product`, `barcode`, `price` — wajib dipastikan hanya aktif di belakang feature `dev-seed`.

#### d. Daftar pintu yang sengaja TANPA tiket izin dan cara menjaganya
Tidak semua fungsi memakai tiket pengguna (karena dipanggil sebelum login atau oleh proses sistem). Pintu berikut wajib dijaga ketat dan didaftarkan eksplisit agar tidak berubah menjadi jalan belakang:

| Kelompok pintu | Contoh fungsi | Cara penjagaan |
| --- | --- | --- |
| **Login & cek PIN** | `login_pin`, `verifikasi_pin`, `buka_kunci_pengguna` | Dibatasi laju coba salah (5 kali → kunci bertahap 5/15/30/60 menit di `sesi.rs:21,69-81`); kolom PIN dikosongkan tiap percobaan; `buka_kunci_pengguna` menolak buka kunci diri sendiri dan wajib PIN atasan aktif. |
| **Pendaftaran perangkat** | `buat_bukti_daftar_ed25519`, `simpan_identitas_perangkat*` | Hanya berjalan **sekali** saat perangkat belum terdaftar; `POST /v1/devices/enroll` tanpa retry otomatis, memverifikasi tanda tangan Ed25519 (`proof_signature`) dan kode daftar sekali pakai di server. |
| **Sinkronisasi arah naik & turun** | `picu_sinkron`, `picu_unduh*`, `terapkan_paket_unduh_online` | Tidak memakai tiket kasir; dijaga oleh rantai hash perintah (`prev_hash`/`hash`), verifikasi tanda tangan v2 server (`verify_key_ed25519`), serta **wajib autentikasi perangkat per permintaan (mTLS / tanda tangan Ed25519) sebelum server dibuka ke internet** (`BUG-0002`, `BUG-0011`). |
| **Operasi baca / pratinjau murni** | `state_saat_ini`, `cari_barcode_tepat`, `daftar_barang_dengan_satuan`, `pratinjau_jual_satuan`, `validasi_*`, `format_*` | Tidak pernah menulis ke database; tidak pernah mengembalikan kolom sensitif (`pin_hash`, `harga_beli`, `harga_setor`). |
| **Data contoh dev** | `isi_data_contoh_dev` (`contoh_dev.rs`) | Hanya dikompilasi saat feature `dev-seed` aktif; tidak ikut build rilis. |

---

## B. Status Kondisi Keamanan Saat Ini

Legenda:
- **ADA** = sudah ada di kode **dan** punya tes otomatis (keduanya dikutip).
- **SEBAGIAN** = sebagian perlindungan sudah ada, tetapi ada celah penting yang belum tertutup.
- **TIDAK ADA** = belum diimplementasikan di `main` saat ini.

| # | Poin | Status | Bukti (`berkas:baris` & tes) | Yang belum / celah |
| --- | --- | --- | --- | --- |
| 1 | Server memeriksa ulang pelaku, peran, harga, total | **SEBAGIAN** | **Total/pembayaran/kembalian:** `crates/ata-server/src/store/penjualan.rs:32-160` (`validasi_uang_penjualan`).<br>**Peran untuk admin CLI:** `crates/ata-server/src/store/daftar.rs:106-112` & `impor.rs:64-70` (cek `owner`/`manager` aktif).<br>**Status perangkat & `store_id`:** `crates/ata-server/src/store/perintah.rs:62-96,166-205`.<br>**Batas `business_date`:** `crates/ata-server/src/store/perintah.rs:106-119,411-435` dan `cek_partisi.rs:55`. | Pada `POST /v1/commands` (`crates/ata-server/src/store/perintah.rs:451,582`), `actor_user_id` hanya disalin sebagai `cashier_id`; **server tidak memeriksa ulang apakah `actor_user_id` aktif atau punya peran yang sah**, dan **belum ada** autentikasi mTLS/tanda tangan perangkat per perintah (`BUG-0002`, `BUG-0011` — **wajib sebelum server dibuka ke internet**). Harga satuan (`line.unit_price`) belum dicocokkan ulang dengan **harga yang berlaku saat `occurred_at_ms` transaksi terjadi** di tabel `price` server. |
| 2 | Penguncian PIN setelah salah berulang | **ADA** (lokal di `ata-core`) | `crates/ata-core/src/sesi.rs:21` (`BATAS_PERCOBAAN_SALAH = 5`), `sesi.rs:69-81` (`durasi_kunci_ms`: 5/15/30/60 menit), `sesi.rs:357-397` (`login_pin` + `verifikasi_login_tx`), `sesi.rs:419-458` (`buka_kunci_pengguna`).<br>**Tes:** `pin_salah_berulang_mengunci_bertahap_dan_reset_saat_benar` (`sesi.rs:1002`), `buka_kunci_offline_oleh_atasan` (`sesi.rs:1067`), `validasi_error_pin_akses_revisi_dan_fitur_fase1` (`crates/ata-core/tests/alur_kasir_lengkap.rs:450`). | Catatan: bila penyerang menguasai jam perangkat (`sekarang_ms` maju), batas waktu kunci lokal bisa dilewati. |
| 3 | Catatan perubahan uang, stok, harga yang tidak bisa dihapus diam-diam | **SEBAGIAN** | **Server PostgreSQL:** `server/migrations/0002_peran_dan_hak.sql:29-38` (`ata_app` hanya `SELECT, INSERT` tanpa `UPDATE/DELETE` pada `sale`, `sale_line`, `payment`, `payment_event`, `stock_movement`, `cash_movement`, `chain_checkpoint`, `command_log`). Trigger immutable buku besar di `server/migrations/0012_buku_besar.sql:128,132` (`entry_frozen`, `line_frozen`) dan `0013_journal_retry_queue.sql:39`.<br>**Lokal SQLite:** `crates/ata-core/migrations/0001_skema_awal.sql:28` (`command_no_update`).<br>**Tes:** `server/tests/uji_skema_pg.sh`. | Di lokal SQLite (`crates/ata-core/migrations/0001_skema_awal.sql:28`), ada trigger `BEFORE UPDATE ON command`, **tetapi belum ada trigger `BEFORE DELETE`** pada `command`. Di server, tabel `price` dan `product` masih bisa di-`UPDATE` terbatas (`0002_peran_dan_hak.sql:73,80`), dan log audit perubahan peran/harga/login gagal belum terpisah (`BUG-0005`). |
| 4 | Enkripsi data di HP dan pencabutan HP hilang | **SEBAGIAN** | **Enkripsi DB lokal:** SQLCipher di `crates/ata-core/src/db.rs:175` (`buka_db`), diuji oleh `runtime_sqlcipher_aws_lc_rs_ed25519_satu_proses` (`crates/ata-core/tests/uji_runtime_android_4p2.rs:45`) dan `bug_0058_banyak_thread_buka_sqlcipher_di_proses_baru` (`crates/ata-core/tests/bug_0058_sqlcipher_init.rs:88`).<br>**Penolakan HP berstatus bukan `active`:** `crates/ata-server/src/store/perintah.rs:91-96,195-205`.<br>**Skema status `active/draining/revoked/lost`:** `server/migrations/0001_skema_inti.sql:28`. | Pembungkus kunci SQLCipher/seed di Android Keystore ikut terhapus bersama `android/` (tercatat di `docs/PETA-ATURAN.md` bagian 2). **Fungsi/endpoint admin untuk mencabut HP hilang (`revoke`/`lost`) dan mencabut kode daftar belum ada** (`BUG-0003`, `BUG-0004`). |
| 5 | Cadangan data dan uji pemulihan | **SEBAGIAN** | **Restore guard & E2E `pg_dump`/`pg_restore` 19:** `crates/ata-server/src/restore_epoch.rs:9,84` (`ATA_RESTORE_EPOCH`).<br>**Tes:** `e2e_pg_dump_dan_pg_restore_19_penuh_rekonsiliasi` (`crates/ata-server/tests/unduh_restore_e2e_pg.rs:1299`), `startup_guard_menolak_db_hasil_restore_sebelum_migrasi_0010` (`crates/ata-server/tests/restore_epoch_pg.rs:247`).<br>**Backup file kunci operator:** `crates/ata-server/src/kunci_file.rs:426-440`. | **Belum ada** skrip/penjadwal cadangan otomatis database produksi di luar server beserta jadwal uji pemulihan rutin. `durable_seq` server masih `0` (`crates/ata-server/src/proto_api.rs:9-11`), sehingga antrean HP memang tidak dibuang sebelum backup produksi aktif. |
| 6 | Batas aksi berisiko saat offline (mis. kasbon) | **TIDAK ADA** | Pencarian `kasbon` / `kredit` / `limit` pada `crates/ata-core/src/` tidak menemukan implementasi batas kasbon/kredit/aksi berisiko offline. | Belum ada aturan maupun tes batas kasbon/pelanggan atau persetujuan PIN atasan untuk aksi berisiko offline. |

### Catatan Khusus: Jam HP Tidak Dipercaya — Apa yang Diperiksa Server
- Server **sudah** memeriksa `business_date` agar merupakan tanggal kalender valid dan berada dalam rentang `BATAS_BAWAH_BUSINESS_DATE` s.d. `(now() AT TIME ZONE 'UTC')::date + 31` (`crates/ata-server/src/store/perintah.rs:106-119,411-435`, `cek_partisi.rs:55`). Bila di luar batas, perintah dikarantina (`INVALID_BUSINESS_DATE`).
- Server **sudah** memeriksa `business_date` transaksi cocok dengan `cash_session.business_date` (`crates/ata-server/src/store/sesi.rs:111-116,136-140`).
- **Yang belum diperiksa server:** `occurred_at_ms` dari HP disimpan langsung ke database (`perintah.rs:458,571,584,604`) tanpa dibanding-cek dengan waktu terima server (`received_at`). Ke depannya, server wajib mencatat `received_at` sebagai waktu resmi terima, menandai perintah dengan selisih `occurred_at_ms` jauh dari `received_at`, serta mencocokkan harga transaksi terhadap riwayat harga yang berlaku pada waktu transaksi (bukan hanya harga terbaru).

---

## C. Rencana Perbaikan, Pagar CI, dan Keputusan Pemilik

### 1. Pagar CI untuk Pintu Baru (Dikerjakan PERTAMA)
- Pagar CI dipasang **sebelum** perubahan besar kode:
  1. Lubang lama yang sudah ada saat ini (`Database::conn`/`conn_mut`, `MesinKasir::dengan_db`, fungsi mutasi lama tanpa tiket) dicatat dalam **daftar utang sementara yang hanya boleh berkurang** (tidak boleh bertambah baris baru).
  2. Gagal bila ada `#[uniffi::export]` baru yang memodifikasi data atau menerima `actor_user_id`, `role`, `unit_price`, `total`, atau `business_date` langsung dari UI.
  3. Gagal bila ada fungsi mutasi baru di `ata-core` tanpa `TiketAksi<...>` atau tanpa tes serangan (tanpa login, salah peran, tiket kedaluwarsa/idle 5 menit, tiket aksi lain, akun dicabut/nonaktif).

### 2. Pagar CI untuk UI Baru (Bahasa & Folder Apa Pun)
- **Jangan pernah lolos hanya karena folder UI belum ada.**
- Tetapkan berkas konfigurasi `ui-target.conf` (`status=belum_ada` atau `status=aktif:<direktori>:<bahasa>`).
- Selama `status=belum_ada`, pagar CI **menolak** bila muncul berkas UI/frontend baru di repo (`*.kt`, `*.swift`, `*.dart`, `*.ts`, `*.tsx`, `*.js`, `*.jsx`, `*.vue`, `*.svelte`, `*.qml`, `*.slint`).
- Saat bahasa UI baru sudah diputuskan nanti, pemilik mengubah `ui-target.conf` ke `status=aktif:<folder>:<bahasa>` dan **dalam PR yang sama** memasang pemeriksa tipis UI beserta tes jebakannya.

### 3. Urutan Perbaikan dalam PR Kecil (Paling Berbahaya Dulu)
1. **PR-K1 (Pagar CI Pertama):** Tambah pagar CI anti-pintu-baru (dengan daftar utang lubang lama yang hanya boleh berkurang) dan pagar `ui-target.conf` untuk UI baru.
2. **PR-K2 (Kritis — Tiket Izin):** Tambah tipe `TiketAksi<A>` (privat, satu orang, satu aksi, sekali pakai, berumur pendek 60 detik, cek ulang `active` + `role` + `tenant_id` + `device_id` di transaksi DB) dan langsung dipakai di `simpan_barang_baru`.
   - **Keputusan sementara PR-K2 (Opsi A):** khusus `Peran::Owner`; peran lain ditolak.
   - **Pekerjaan menyusul (PR terpisah):** delegasi **izin staf dari Pemilik** per aksi (tambah barang, ubah harga, kasbon, diskon manual, batal transaksi, kas keluar) beserta RFC/ADR, migrasi skema SQLite + PostgreSQL, dan sinkronisasi turun.
3. **PR-K3 (Kritis — Tutup `dengan_db` tanpa memutus fitur):** Pindahkan seluruh **6 pemanggil `dengan_db`** di `ata-ffi` (termasuk `simpan_barang_baru`) menjadi metode pada `MesinKasir` di `ata-core`, lalu ubah `dengan_db` dan `Database::conn`/`conn_mut` menjadi `pub(crate)`.
4. **PR-K4 (Tinggi — Sesi & Penjualan Ber-tiket):** Pindahkan `buka_kasir`, `catat_kas`, `tutup_kasir`, `buka_kunci_pengguna`, dan seluruh fungsi tulis `penjualan.rs` ke `TiketAksi<A>` (termasuk wajib PIN Pemilik/staf berizin untuk kasbon, diskon manual, batal transaksi, dan kas keluar, serta pengecualian tutup shift saja bila peran dicabut saat shift buka).
5. **PR-K5 (Tinggi — Verifikasi Server & Autentikasi Perangkat):**
   - Verifikasi ulang `actor_user_id`/peran dan bandingkan harga satuan dengan **harga yang berlaku saat `occurred_at_ms` transaksi terjadi** (bila beda: tetap disimpan dan diberi tanda periksa pemilik).
   - Catat `received_at` server dan tandai bila `occurred_at_ms` menyimpang jauh.
   - **Wajib sebelum server dibuka ke internet:** pasang autentikasi perangkat per permintaan (`BUG-0002`, `BUG-0011` — mTLS / tanda tangan Ed25519).
6. **PR-K6 (Tinggi — Pencabutan HP Hilang):** Aktifkan fungsi/CLI/endpoint pencabutan HP hilang (`revoke`/`lost`) dan kode daftar (`BUG-0003`, `BUG-0004`).
7. **PR-K7 (Sedang — Cadangan & Pemulihan):** Pasang penjadwal backup otomatis produksi di luar server + uji pemulihan rutin, lalu baru pertimbangkan `durable_seq > 0`.
8. **PR-K8 (Sedang — Batas Kasbon & Audit):** Terapkan penolakan kasbon bila melewati batas pelanggan serta log audit terpisah (`BUG-0005`).

### 4. Apa yang TIDAK Bisa Dicegah Rancangan Ini
1. **HP yang sudah di-root / diambil alih penuh saat kasir sedang login aktif:** penyerang dengan kendali penuh OS bisa membaca memori proses atau memanggil fungsi sebagai kasir yang sedang login.
2. **Manipulasi jam perangkat lokal** saat offline (bisa memengaruhi timer diam 5 menit atau penguncian PIN lokal; server tetap mendeteksi penyimpangan besar lewat perbandingan `occurred_at_ms` vs `received_at`).
3. **Pengubahan langsung file SQLite oleh penyerang yang memiliki kunci dekripsi perangkat** (hanya terdeteksi saat sinkron ke server lewat rantai hash `prev_hash`/`hash`).
4. **Penyalahgunaan wewenang sah oleh pemilik/atasan** (mis. meminjamkan PIN, atau akses superuser PostgreSQL).
5. **Kerusakan fisik/kehilangan perangkat** sebelum data sempat tersinkron ke server.

### 5. Keputusan Pemilik (Sudah Diputuskan)
1. **Umur tiket izin:** Jualan biasa berlaku selama login dan **terkunci otomatis bila diam 5 menit**. Aksi berisiko **wajib meminta PIN setiap kali**.
2. **Tambah barang dan ubah harga:** Hanya **Pemilik**, atau staf yang secara eksplisit diberi izin oleh Pemilik.
3. **Harga berbeda di server:** Tetap disimpan dan **diberi tanda periksa** untuk pemilik. Perbandingan dilakukan terhadap **harga yang berlaku saat transaksi terjadi**, bukan hanya harga terbaru.
4. **Aksi berisiko:** Kasbon, diskon manual, batal transaksi, dan kas keluar — **wajib PIN Pemilik atau staf yang diberi izin**. Kasbon yang **melewati batas pelanggan ditolak**.
5. **Peran dicabut saat shift terbuka:** Pengguna tersebut **hanya boleh menyelesaikan tutup shift** (selaras `ADR-0036`).
6. **Bahasa/teknologi UI baru:** Diputuskan nanti. Pagar `ui-target.conf` mulai dari `status=belum_ada`.
