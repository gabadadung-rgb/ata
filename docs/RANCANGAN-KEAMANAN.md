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
   - **Solusi:** ubah menjadi `pub(crate)` (khusus modul internal `ata-core`; untuk tes gunakan fitur `#[cfg(test)]` atau helper khusus tes).
2. **`MesinKasir::dengan_db`** (`crates/ata-core/src/ui/mod.rs:587`): `pub fn dengan_db` menyerahkan `&mut Database` langsung ke pemanggil luar (saat ini dipakai oleh `ata-ffi/src/barang_satuan.rs:204`).
   - **Solusi:** hapus/kunci `pub fn dengan_db` ke `pub(crate)` / khusus `cfg(feature = "uji-internal")` agar tidak ada jalan belakang di build produksi.
3. **Catatan jujur tentang `main`:** `crates/ata-core/src/ui/contoh_dev.rs` juga menulis langsung ke tabel `device_state`, `app_user`, `product`, `barcode`, `price` — wajib dipastikan hanya aktif di belakang feature `dev-seed`.

---

## B. Status Kondisi Keamanan Saat Ini

Legenda:
- **ADA** = sudah ada di kode **dan** punya tes otomatis (keduanya dikutip).
- **SEBAGIAN** = sebagian perlindungan sudah ada, tetapi ada celah penting yang belum tertutup.
- **TIDAK ADA** = belum diimplementasikan di `main` saat ini.

| # | Poin | Status | Bukti (`berkas:baris` & tes) | Yang belum / celah |
| --- | --- | --- | --- | --- |
| 1 | Server memeriksa ulang pelaku, peran, harga, total | **SEBAGIAN** | **Total/pembayaran/kembalian:** `crates/ata-server/src/store/penjualan.rs:32-160` (`validasi_uang_penjualan`).<br>**Peran untuk admin CLI:** `crates/ata-server/src/store/daftar.rs:106-112` & `impor.rs:64-70` (cek `owner`/`manager` aktif).<br>**Status perangkat & `store_id`:** `crates/ata-server/src/store/perintah.rs:62-96,166-205`. | Pada `POST /v1/commands` (`crates/ata-server/src/store/perintah.rs:451,582`), `actor_user_id` hanya disalin sebagai `cashier_id`; **server tidak memeriksa ulang apakah `actor_user_id` aktif atau punya peran yang sah** untuk perintah tersebut, dan **belum ada** autentikasi mTLS/tanda tangan perangkat per perintah (`BUG-0002`, `BUG-0011`). Harga satuan (`line.unit_price`) pada `validasi_uang_penjualan` dipakai langsung dari perintah, belum dicocokkan ulang ke tabel `price` server saat perintah tiba. |
| 2 | Penguncian PIN setelah salah berulang | **ADA** (lokal di `ata-core`) | `crates/ata-core/src/sesi.rs:21` (`BATAS_PERCOBAAN_SALAH = 5`), `sesi.rs:69-81` (`durasi_kunci_ms`: 5/15/30/60 menit), `sesi.rs:357-397` (`login_pin` + `verifikasi_login_tx`), `sesi.rs:419-458` (`buka_kunci_pengguna`).<br>**Tes:** `pin_salah_berulang_mengunci_bertahap_dan_reset_saat_benar` (`sesi.rs:1002`), `buka_kunci_offline_oleh_atasan` (`sesi.rs:1067`), `validasi_error_pin_akses_revisi_dan_fitur_fase1` (`crates/ata-core/tests/alur_kasir_lengkap.rs:450`). | Catatan: bila penyerang menguasai jam perangkat (`sekarang_ms` maju), batas waktu kunci lokal bisa dilewati. |
| 3 | Catatan perubahan uang, stok, harga yang tidak bisa dihapus diam-diam | **SEBAGIAN** | **Server PostgreSQL:** `server/migrations/0002_peran_dan_hak.sql:29-38` (`ata_app` hanya `SELECT, INSERT` tanpa `UPDATE/DELETE` pada `sale`, `sale_line`, `payment`, `payment_event`, `stock_movement`, `cash_movement`, `chain_checkpoint`, `command_log`). Trigger immutable buku besar di `server/migrations/0012_buku_besar.sql:128,132` (`entry_frozen`, `line_frozen`) dan `0013_journal_retry_queue.sql:39`.<br>**Lokal SQLite:** `crates/ata-core/migrations/0001_skema_awal.sql:28` (`command_no_update`).<br>**Tes:** `server/tests/uji_skema_pg.sh`. | Di lokal SQLite (`crates/ata-core/migrations/0001_skema_awal.sql:28`), ada trigger `BEFORE UPDATE ON command`, **tetapi belum ada trigger `BEFORE DELETE`** pada `command` (penghapusan hanya dijaga lewat konvensi `durable_seq`). Di server, tabel `price` dan `product` masih bisa di-`UPDATE` terbatas (`0002_peran_dan_hak.sql:73,80`), dan log audit khusus perubahan peran/harga/percobaan login gagal belum terpisah (`BUG-0005`). |
| 4 | Enkripsi data di HP dan pencabutan HP hilang | **SEBAGIAN** | **Enkripsi DB lokal:** SQLCipher di `crates/ata-core/src/db.rs:175` (`buka_db`), diuji oleh `runtime_sqlcipher_aws_lc_rs_ed25519_satu_proses` (`crates/ata-core/tests/uji_runtime_android_4p2.rs:45`) dan `bug_0058_banyak_thread_buka_sqlcipher_di_proses_baru` (`crates/ata-core/tests/bug_0058_sqlcipher_init.rs:88`).<br>**Penolakan HP berstatus bukan `active`:** `crates/ata-server/src/store/perintah.rs:91-96,195-205`.<br>**Skema status `active/draining/revoked/lost`:** `server/migrations/0001_skema_inti.sql:28`. | Pembungkus kunci SQLCipher/seed di Android Keystore ikut terhapus bersama `android/` (tercatat di `docs/PETA-ATURAN.md` bagian 2). **Fungsi/endpoint admin untuk mencabut HP hilang (`revoke`/`lost`) dan mencabut kode daftar belum ada** (`BUG-0003`, `BUG-0004`). |
| 5 | Cadangan data dan uji pemulihan | **SEBAGIAN** | **Restore guard & E2E `pg_dump`/`pg_restore` 19:** `crates/ata-server/src/restore_epoch.rs:9,84` (`ATA_RESTORE_EPOCH`).<br>**Tes:** `e2e_pg_dump_dan_pg_restore_19_penuh_rekonsiliasi` (`crates/ata-server/tests/unduh_restore_e2e_pg.rs:1299`), `startup_guard_menolak_db_hasil_restore_sebelum_migrasi_0010` (`crates/ata-server/tests/restore_epoch_pg.rs:247`).<br>**Backup file kunci operator:** `crates/ata-server/src/kunci_file.rs:426-440`. | **Belum ada** skrip/penjadwal cadangan otomatis database produksi ke penyimpanan terpisah (luar server) beserta jadwal uji pemulihan rutin. `durable_seq` server masih `0` (`crates/ata-server/src/proto_api.rs:9-11`), sehingga antrean HP memang tidak dibuang sebelum backup produksi aktif. |
| 6 | Batas aksi berisiko saat offline (mis. kasbon) | **TIDAK ADA** | Pencarian `kasbon` / `kredit` / `limit` pada `crates/ata-core/src/` tidak menemukan implementasi batas kasbon/kredit/aksi berisiko offline. | Belum ada aturan maupun tes batas nominal/jumlah aksi berisiko saat perangkat offline. |

---

## C. Rencana Perbaikan & Pagar CI

### 1. Pagar CI untuk Pintu Baru (Rust & Server)
Agar PR berikutnya tidak bisa menambah pintu tulis baru diam-diam, rencanakan skrip penjaga baru (di PR terpisah yang disetujui pemilik):
- **Cek statis `ata-core` & `ata-ffi`:**
  1. Gagal bila `Database::conn()` / `Database::conn_mut()` atau `MesinKasir::dengan_db` kembali menjadi `pub`.
  2. Gagal bila ada `#[uniffi::export]` baru yang memodifikasi data atau menerima `actor_user_id`, `role`, `unit_price`, `total`, atau `business_date` langsung dari UI.
  3. Gagal bila ada fungsi mutasi baru di `ata-core` yang tidak menerima `TiketAksi<...>` dan tidak terdaftar di daftar uji serangan (uji negatif: tanpa login, salah peran, tiket kedaluwarsa, tiket aksi lain, akun nonaktif/dicabut).

### 2. Pagar CI untuk UI Baru (Bahasa & Folder Apa Pun)
- **Jangan pernah lolos hanya karena folder UI belum ada.**
- Cara kerjanya:
  1. Tetapkan satu berkas deklarasi konfigurasi repo (mis. `ui-target.conf`), berisi `status=belum_ada` atau `status=aktif:<direktori>:<bahasa>`.
  2. Selama `status=belum_ada`, **pagar CI wajib menolak** bila muncul berkas UI/frontend baru di luar daftar folder yang diketahui (mis. `*.kt`, `*.swift`, `*.dart`, `*.ts`, `*.tsx`, `*.js`, `*.jsx`, `*.vue`, `*.svelte`, `*.qml`, `*.slint`).
  3. Saat UI baru dimulai, pemilik mengubah `ui-target.conf` ke `status=aktif:<folder>:<bahasa>` dan **dalam PR yang sama** wajib menambahkan aturan pemeriksa tipis UI untuk bahasa tersebut (lengkap dengan tes jebakan negatif dan positif, seperti `uji-cek-thin-ui.sh`).

### 3. Urutan Perbaikan dalam PR Kecil (Paling Berbahaya Dulu)
1. **PR-K1 (Kritis):** Tutup jalan belakang DB (`Database::conn`/`conn_mut` → `pub(crate)`, kunci `MesinKasir::dengan_db`).
2. **PR-K2 (Kritis):** Tambah tipe `TiketAksi<A>` (privat, satu orang, satu aksi, TTL, cek `generasi_sesi` + `active` + `role` di transaksi DB).
3. **PR-K3 (Kritis):** Pindahkan `simpan_barang_baru` (`ata-core` & `ata-ffi`) memakai `TiketAksi<BuatBarang>` + jam/pelaku internal + tes serangan lengkap.
4. **PR-K4 (Tinggi):** Pindahkan `buka_kasir`, `catat_kas`, `tutup_kasir`, `buka_kunci_pengguna`, dan seluruh fungsi tulis `penjualan.rs` ke `TiketAksi<A>`.
5. **PR-K5 (Tinggi):** Verifikasi ulang `actor_user_id`, peran, dan harga satuan terhadap tabel server pada `POST /v1/commands` (plus selesaikan `BUG-0002` / `BUG-0011`: autentikasi perangkat per perintah).
6. **PR-K6 (Tinggi):** Aktifkan fungsi/CLI/endpoint pencabutan HP hilang (`revoke`/`lost`) dan kode daftar (`BUG-0003`, `BUG-0004`).
7. **PR-K7 (Sedang):** Pasang pagar CI anti-pintu-baru & pagar `ui-target.conf` untuk UI baru **sebelum** menulis satu baris pun UI baru.
8. **PR-K8 (Sedang):** Rancang dan pasang penjadwal cadangan otomatis produksi + prosedur uji pemulihan rutin, lalu baru aktifkan `durable_seq > 0` setelah terbukti.
9. **PR-K9 (Rendah–Sedang):** Rancang batas aksi berisiko saat offline (sesuai jawaban pemilik pada C.5) dan log audit terpisah (`BUG-0005`).

### 4. Apa yang TIDAK Bisa Dicegah Rancangan Ini
1. **HP yang sudah di-root / diambil alih penuh saat kasir sedang login aktif:** penyerang dengan kendali penuh OS bisa membaca memori proses atau memanggil fungsi sebagai kasir yang sedang login.
2. **Manipulasi jam perangkat lokal** saat offline (bisa mempercepat lewatnya waktu penguncian PIN atau memengaruhi TTL tiket lokal).
3. **Pengubahan langsung file SQLite oleh penyerang yang memiliki kunci dekripsi perangkat** (hanya terdeteksi ketika data sampai di server lewat rantai hash `prev_hash`/`hash`).
4. **Penyalahgunaan wewenang sah oleh pemilik/atasan** (mis. kasir jujur yang meminjamkan PIN-nya ke orang lain, atau pemilik sengaja menghapus data di server dengan akses superuser PostgreSQL).
5. **Kerusakan fisik/kehilangan perangkat** sebelum data sempat tersinkron ke server (jeda antara transaksi dan sinkronisasi online).

### 5. Pertanyaan yang Belum Jelas (Perlu Keputusan Pemilik)
1. **Berapa lama umur satu tiket izin sebelum harus login/ketik PIN ulang?** (Contoh pilihan: 1 menit, 5 menit, atau selama shift aktif kecuali untuk aksi berisiko seperti tutup kasir/ubah barang/buka kunci?)
2. **Siapa saja yang boleh menambah barang baru (`simpan_barang_baru`)?** (Hanya Pemilik & Manajer, atau Kasir juga boleh?)
3. **Saat server menerima perintah penjualan yang harganya berbeda dari harga resmi di server**, harus: **(A)** tetap disimpan tapi diberi tanda periksa untuk pemilik (seperti aturan selisih total saat ini), atau **(B)** ditolak/dikarantina?
4. **Aksi apa saja yang dianggap "berisiko saat offline"** (mis. kasbon, diskon besar, batal transaksi, kas keluar) dan berapa batas maksimalnya (rupiah atau jumlah per shift)?
5. **Jika peran kasir berubah atau dicabut saat kasir masih di tengah shift**, apakah boleh menyelesaikan tutup shift saja (seperti `ADR-0036`) atau langsung dihentikan total?
6. **Bahasa/teknologi apa yang akan dipilih untuk UI baru**, agar pagar `ui-target.conf` bisa langsung disiapkan sejak PR-K7?
