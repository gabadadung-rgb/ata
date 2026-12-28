# RFC-0017: Penanda Restore Server (`restore_epoch`), Tanda Acak Baris Log, dan Unduh Ulang Aman (`BUG-0057`)

- **Status:** Disetujui & diimplementasikan penuh melalui PR 1–PR 5 (`1A, 2A, 3A, 4B, 5A, a1`; `ADR-0033`–`ADR-0036`; PR #53 & PR #54 sudah di-merge; PR 5 menunggu CI hijau dan merge). *Catatan jujur:* uji *restore* pada PR 5 adalah **simulasi** di PostgreSQL uji, bukan `pg_restore` sungguhan; dan sebelum tugas 5.5 mengaktifkan `durable_seq > 0`, pengiriman ulang penjualan yang sempat diterima server bergantung pada `DURABLE_SEQ_AWAL = 0`.
- **Tanggal:** 2026-12-28
- **Keputusan pemilik yang sudah dikunci:**
  - **1A:** Saat unduh ulang berlangsung pada HP yang sudah pernah selesai unduh awal (`initial_sync_done == 1`), kasir **tetap boleh berjualan** memakai katalog terakhir dengan banner peringatan bahasa awam.
  - **2A:** Server membalas HTTP **`409 Conflict`** dengan JSON terstruktur (`RESYNC_REQUIRED` / `UPDATE_REQUIRED`) saat HP perlu mengunduh ulang atau memperbarui aplikasi.
  - **3A:** Buat model TLA+ kecil terpisah (`tla/UnduhRestore.tla`) pada PR 1 sebelum mengubah kode `ata-server` dan `ata-core`.
  - **4B:** Produk lama yang tidak ada di hasil unduh ulang **hanya dinonaktifkan** (`active = 0`), **tidak pernah `DELETE FROM product`**.
  - **5A:** Penanda `ATA_RESTORE_EPOCH` disimpan sebagai variabel lingkungan (UUID v4 acak di luar backup PostgreSQL) **ditambah** cek `system_identifier` cluster PostgreSQL saat startup bila diizinkan.
  - **a1:** Untuk `FK_PRODUCT_NOT_FOUND` pasca-restore, biarkan `quarantined_command` menahan perintah lalu pulihkan/tambahkan kembali `product_id` yang hilang (sebagai `active = 0` jika memang sudah tidak dijual) lewat alat pemulihan tim Ata agar jurnal & FK tetap murni.
  - **Ketergantungan `BUG-0059` (PR #44):** Antrean yang tertahan (`Quarantined`, `DeviceRejected`, `HashMismatch`, `UnsupportedVersion`) wajib memiliki coba ulang otomatis dengan jeda eksponensial berbatas atas dan saat aplikasi dibuka (`BUG-0059`, diperbaiki di PR #44 sebelum PR 2 tugas `4.3`).
- **Terkait:**
  - `docs/BUG.md` (`BUG-0057`, tingkat risiko **Tinggi**)
  - `docs/Rancangan_Ata_revisi.md` (bagian 6, 8, 12, 13, 14, 15, 17)
  - `docs/Rancangan_Ata_teknis.md` (bagian 1, 2.3, 2.4, 2.5, 3)
  - `docs/rfc/RFC-0011-unduh-data-kasir.md` dan `docs/adr/ADR-0020-unduh-data-kasir.md`
  - `docs/adr/ADR-0027-status-unduh-dan-backoff-otomatis.md`
  - `docs/adr/ADR-0018-kewajiban-tes-adversarial.md`
  - `docs/adr/ADR-0031-istilah-bahasa-awam-layar-pengguna.md`
  - `tla/Sinkronisasi.tla` dan `tla/Sinkronisasi.cfg`
  - `crates/ata-core/proto/unduh.proto`
  - `crates/ata-core/src/sinkron_turun.rs`, `crates/ata-core/src/sinkron_naik.rs`, `crates/ata-core/src/ui.rs`
  - `crates/ata-server/src/downlink.rs`, `crates/ata-server/src/handler.rs`, `crates/ata-server/src/store.rs`
  - `server/migrations/0001_skema_inti.sql`, `server/migrations/0006_sync_downlink.sql`
  - `crates/ata-core/migrations/0001_skema_awal.sql`, `0004_role_assignment.sql`, `0007_initial_sync_done.sql`

---

## Masalah (dalam Bahasa Awam)

Bayangkan pusat Ata seperti **buku catatan bernomor halaman** (`sync_tenant_cursor.last_seq`), dan HP kasir mencatat **halaman terakhir yang sudah dibaca** (`device_state.sync_cursor`).

Misalnya HP sudah membaca sampai halaman **10**. Lalu pusat Ata mengalami kerusakan dan harus **dipulihkan dari cadangan (backup) lama** yang baru sampai halaman **5**.

Setelah pulih, pemilik warung mengubah harga atau menambah barang baru. Perubahan baru itu mendapat nomor **6, 7, 8, ...**

Ketika HP kasir bertanya: *"Ada perubahan baru sesudah halaman 10?"*, kode server saat ini (`crates/ata-server/src/store.rs`, fungsi `ambil_paket_unduh`) hanya mencari baris `change_seq > 10`. Server menjawab *"Tidak ada perubahan"*. HP menganggap datanya sudah paling baru (`TidakAdaPerubahan` di `crates/ata-core/src/sinkron_turun.rs`).

Akibatnya:
- Perubahan harga, barang baru, pengguna baru, atau **pencabutan izin kasir** pada nomor `6..10` terlewat diam-diam.
- Bahkan kalau perubahan baru sudah mencapai halaman **12**, data halaman `6..10` di HP tetap berbeda dengan pusat Ata tanpa satu pun peringatan.

Pada `docs/BUG.md`, pemilik memilih **Pilihan B** (penanda `restore_epoch` + unduh ulang dari awal). Revisi 2 ini memasukkan keputusan `1A, 2A, 3A, 4B, 5A` serta menjawab tiga tambahan dari pemilik: **(a)** penjualan/kas yang belum `durable` ketika barang/pengguna/perangkat hilang sesudah restore, **(b)** penilaian tanda acak per baris `sync_change_log`, dan **(c)** penyederhanaan tanpa dukungan versi lama.

---

## 1. Penanda `restore_epoch` + Tanda Acak per Baris `sync_change_log` (Poin b)

### A. Lapisan 1 — `ATA_RESTORE_EPOCH` di luar database (`5A`)
- Kalau penanda `restore_epoch` **hanya disimpan di dalam database PostgreSQL**, maka saat database dipulihkan dari backup lama, penanda itu **ikut mundur** ke nilai lama.
- Karena itu, server membaca `ATA_RESTORE_EPOCH` (UUID v4 acak 16 byte) dari variabel lingkungan **di luar** backup database.
- Saat startup (*startup guard*):
  - Jika `ATA_RESTORE_EPOCH` kosong atau bukan UUID valid, server **menolak menyala** (*fail-closed*).
  - Nilai luar dicocokkan dengan tabel penanda di database (migrasi baru `server/migrations/0010_sync_restore_epoch.sql`). Jika berbeda, server mencatat epoch baru tersebut sebagai epoch aktif.
  - Skrip pemulihan resmi **wajib** membuat UUID `ATA_RESTORE_EPOCH` baru sebelum menyalakan server.

### B. Lapisan 2 — Penilaian usulan tanda acak per baris `sync_change_log` (`change_token`)
Usulan pemilik: **setiap baris baru di `sync_change_log` diberi tanda acak (UUID v4 16 byte, `change_token`); HP menyimpan tanda perubahan terakhir yang dibacanya (`sync_cursor_token`) dan mengirimkannya setiap kali meminta pembaruan. Bila tidak cocok dengan baris `change_seq` yang sama di server, server meminta HP mengunduh ulang (`409 RESYNC_REQUIRED`).**

#### Apakah ini menutup kasus operator lupa mengganti `ATA_RESTORE_EPOCH`?
**Ya — untuk hampir semua kasus nyata, ini jauh lebih kuat daripada `last_seq` saja!**
- Contoh: sebelum restore, baris `seq = 10` di server punya tanda acak `T_lama`. Setelah restore ke `seq = 5`, perubahan baru `6..10` ditulis ulang dan baris `seq = 10` yang baru mendapat tanda acak **`T_baru`** yang berbeda dari `T_lama`.
- Walau operator **lupa** mengganti `ATA_RESTORE_EPOCH` **dan** nomor `last_seq` server sudah melewati `10`, saat HP mengirim `(cursor = 10, cursor_token = T_lama)`, server melihat `T_baru != T_lama` → **server langsung membalas `409 RESYNC_REQUIRED`**.

#### Apa batas jujur dari `change_token`?
1. **HP dengan `cursor = 0`:** belum punya baris terakhir sehingga tidak ada `cursor_token` yang bisa dicek (tapi aman karena memang mulai dari awal).
2. **Restore ke titik yang lebih baru daripada `cursor` HP** (mis. HP baru di `5`, server tadinya di `10`, lalu di-restore ke `8`):
   - Baris `seq = 5` masih sama persis sehingga `T_5` cocok.
   - Ini **bukan masalah**: HP memang belum pernah membaca `9` atau `10` yang hilang, sehingga saat meminta `> 5` ia langsung menerima `6, 7, 8, 9', 10'` yang sah dari server hasil restore.
3. **Perubahan manual langsung di tabel `product`/`price`/`app_user` tanpa lewat `sync_change_log`:** karena tidak menulis baris baru di `sync_change_log`, `change_token` tidak ikut berubah. (Aturan kode server tetap mewajibkan semua mutasi data induk melalui helper pencatat `sync_change_log`.)
4. **Restore exact ke snapshot yang persis sama dengan `cursor` HP** (tidak ada perubahan yang menyimpang): `T_10` cocok dan data memang sama persis.

#### Apakah cek `system_identifier` PostgreSQL masih perlu?
**Tetap berguna sebagai pengaman tambahan yang murah, tetapi bukan lagi penjamin utama.**
- *Kapan membantu:* jika database dipulihkan secara fisik ke instalasi cluster PostgreSQL baru (`initdb` baru), `system_identifier` berubah sehingga *startup guard* langsung menolak menyala dan mengingatkan operator untuk memutar `ATA_RESTORE_EPOCH`.
- *Kapan tidak berubah:* restore `pg_dump` ke cluster yang sama atau snapshot VM yang sama tidak mengubah `system_identifier` — di sinilah `ATA_RESTORE_EPOCH` + `change_token` bekerja penuh.
- *Kesimpulan:* Dengan keputusan **5A**, kita tetap mempertahankan cek `system_identifier` (jika diizinkan oleh hak akses PostgreSQL), **dan** menambahkan `change_token` acak 16 byte per baris `sync_change_log`. Keduanya saling melengkapi dengan biaya sangat kecil (1 kolom UUID di `sync_change_log`, 1 kolom BLOB 16 byte di `device_state`, dan 1 field baru di `DownlinkPacket`).

---

## 2. Penjualan & Kas yang Belum `durable` Saat Barang, Pengguna, atau Perangkat Hilang Sesudah Restore (Poin a)

### Hasil pemeriksaan langsung pada kode saat ini
Saya memeriksa `server/migrations/0001_skema_inti.sql`, `crates/ata-server/src/store.rs`, dan `crates/ata-core/src/sinkron_naik.rs`:

| Yang hilang sesudah restore | Constraint di server (`0001_skema_inti.sql`) | Perilaku server saat ini (`store.rs`) | Apakah antrean HP macet? (`sinkron_naik.rs`) |
|---|---|---|---|
| **Barang (`product_id`)** yang dibuat sesudah titik backup, lalu terjual di HP | `sale_line` **punya FK** `sale_line_tenant_id_product_id_fkey` ke `product` (baris 195) | Mengembalikan `ErrorDomain::Permanen("FK_PRODUCT_NOT_FOUND")` (baris 1186) → menulis ke `quarantined_command` **tanpa memajukan `device.last_seq`** (baris 631–641) → membalas `422 QUARANTINED` | **YA, MACET.** `sinkron_naik.rs:875–885` menyimpan `StatusTahanSinkron::Quarantined` lalu berhenti. Perintah itu dan semua penjualan sesudahnya tertahan di HP. |
| **Pengguna (`cashier_id` / `approved_by`)** yang dibuat sesudah titik backup | `cash_session.cashier_id`, `sale.cashier_id`, dan `sale.approved_by` **TIDAK punya FK** ke `app_user` (baris 144, 161–162, 175) | Tidak gagal FK | **TIDAK macet.** Penjualan/sesi tetap masuk server dengan UUID pengguna tersebut. *(Risiko laporan: nama pengguna tidak ditemukan di master sampai dipulihkan/ditambahkan kembali.)* |
| **Perangkat (`device_id`)** yang didaftarkan sesudah titik backup | `command_log`, `cash_session`, dan `sale` **punya FK** ke `device` (baris 130, 144, 174) | Baris `device` tidak ditemukan (`store.rs:336–341`) → membalas `DEVICE_REJECTED` dengan `last_seq = 0` | **YA, MACET.** `sinkron_naik.rs:686` dan `888–897` menyimpan `StatusTahanSinkron::DeviceRejected` lalu berhenti. Semua penjualan HP tertahan. |

**Kabar baik soal kehilangan data:** Pada ketiga kasus di atas, karena `durable_seq` di HP **tidak maju** melewati perintah yang ditolak/dikarantina, fungsi `bersihkan_antrean_aman` (`sinkron_naik.rs:365`) **tidak pernah menghapus** baris `command` tersebut dari HP. Penjualan **tidak hilang**, tetapi antrean kirim **berhenti** sampai masalah di server diselesaikan.

### Penyelesaian yang dipilih (penjualan tidak boleh hilang)
1. **Untuk `FK_PRODUCT_NOT_FOUND` (barang hilang sesudah restore) — Dipilih `a1`:**
   - Server tetap **menolak** memasukkan `sale_line` yatim ke tabel penjualan resmi, dan `quarantined_command` menyimpan seluruh byte perintah penjualan (termasuk nama/harga).
   - Setelah restore, tim Ata/pemilik memulihkan atau membuat ulang `product_id` yang hilang (sebagai `active = 0` jika memang sudah tidak dijual) lewat alat pemulihan.
   - *Untung:* Integritas FK `sale_line` tetap utuh; penjualan tidak hilang; jurnal akuntansi tetap seimbang; tidak ada barang "hantu" dibuat diam-diam tanpa jejak audit.
   - *Koreksi penting soal "otomatis jalan lagi" (`BUG-0059` / PR #44):* Pada kode sebelum `BUG-0059` diperbaiki, antrean yang sudah berstatus `Quarantined` **tidak** otomatis jalan lagi sesudah produk dipulihkan — karena `siapkan_tanya_status` di `crates/ata-core/src/sinkron_naik.rs` hanya mengizinkan `PemicuSinkron::Manual`, sedangkan tombol **"Kirim sekarang"** sudah dihapus di Android (`ADR-0030`). Karena itu, **`BUG-0059` wajib diperbaiki di PR tersendiri (PR #44) sebelum PR 2 tugas `4.3`**, agar antrean tertahan dicoba ulang otomatis dengan jeda eksponensial berbatas atas (2 detik sampai 5 menit + jitter 0%–25%) dan saat aplikasi dibuka.
2. **Untuk `DEVICE_REJECTED` (perangkat hilang sesudah restore):**
   - Tim Ata memulihkan baris `device_id` lama dari data HP / audit backup pendaftaran agar antrean HP bisa dikirim ulang **tanpa mengganti `device_id`** untuk transaksi yang sudah terjadi sebelum restore. *(Penjualan baru sesudah pemulihan lokal tetap mengikuti aturan `draining` / `device_id` baru pada tugas `5.1`.)*
   - Sama seperti `Quarantined`, pemulihan otomatis antrean `DeviceRejected` di Android bergantung pada perbaikan **`BUG-0059` (PR #44)**.
3. **Untuk `cashier_id` / `approved_by` tidak dikenal di `app_user`:**
   - Karena tidak memacetkan antrean, cukup dicatat peringatan di server agar tim Ata/pemilik bisa memulihkan nama pengguna tersebut di master (untuk tampilan laporan).

*Catatan jujur:* Celah antrean macet akibat `FK_PRODUCT_NOT_FOUND` dan `DEVICE_REJECTED` pasca-restore **tidak diselesaikan langsung oleh `restore_epoch`**:
- Mekanisme coba ulang otomatis di HP diselesaikan lewat **`BUG-0059` (PR #44)**.
- Alat/prosedur pemulihan produk dan perangkat di server masuk ke jadwal alat pemulihan tugas `5.5`.

---

## 3. Unduh Ulang Aman di HP (`4B`: Hanya Nonaktifkan, Tidak Pernah Hapus Produk)

### Tabel yang TIDAK PERNAH disentuh
- `command` (jurnal & antrean kirim naik; dijaga trigger `command_no_update`)
- `sale`, `sale_line`, `cash_session`, `cash_movement`, `print_job`, `bug_report`
- Kolom identitas & rantai hash di `device_state`: `tenant_id`, `store_id`, `device_id`, `store_code`, `device_code`, `next_seq`, `head_hash`, `sent_seq`, `durable_seq`.

### Mekanisme *staging + atomic swap* (sesuai `4B`)
1. Saat server membalas `409 RESYNC_REQUIRED`, HP **tidak menghapus** data aktif.
2. HP menyimpan state persisten di `device_state` (migrasi lokal baru `crates/ata-core/migrations/0008_restore_epoch_dan_staging.sql`):
   - `server_restore_epoch` (BLOB 16 byte)
   - `sync_cursor_token` (BLOB 16 byte, NULL jika `sync_cursor = 0`)
   - `resync_target_epoch` (BLOB 16 byte, NULL jika tidak sedang unduh ulang)
   - `resync_cursor` (INTEGER)
   - `resync_cursor_token` (BLOB 16 byte)
3. Seluruh halaman dari `cursor = 0` sampai `has_more = false` disimpan ke 5 tabel sementara:
   `sync_staging_product`, `sync_staging_barcode`, `sync_staging_price`, `sync_staging_user`, `sync_staging_role`.
   - Setiap halaman tetap melewati validasi `ADR-0020` (hash BLAKE3, batas 1 MiB, batas jumlah item, kecocokan `tenant_id`/`store_id`, urutan `change_seq`, tanpa harga beli `BUG-0007`).
4. Begitu halaman terakhir (`has_more = false`) tiba, dalam **satu transaksi `BEGIN IMMEDIATE`**:
   - **`barcode`:** hapus baris lama, salin semua baris dari `sync_staging_barcode`.
   - **`price`:** hapus baris lama, salin semua baris dari `sync_staging_price`.
   - **`role_assignment`:** hapus baris lama, salin semua baris dari `sync_staging_role`.
   - **`product` (`4B`):** *upsert* semua produk dari `sync_staging_product`. Semua produk lama yang **tidak ada** di `sync_staging_product` disetel **`active = 0` (tidak pernah `DELETE FROM product`)**. Aman terhadap Foreign Key `cart_line` maupun audit lokal.
   - **`app_user`:** *upsert* semua pengguna dari `sync_staging_user` sambil **mempertahankan** `failed_tries` dan `locked_until` lokal (`ADR-0020`). Pengguna lama yang tidak ada di `sync_staging_user` disetel `active = 0` (aman terhadap FK `cash_session`, dan tidak bisa login lagi). Turunkan ulang `app_user.role` secara deterministik (`owner > manager > supervisor > cashier`).
   - Kosongkan seluruh tabel `sync_staging_*`.
   - Perbarui `device_state`: `server_restore_epoch = resync_target_epoch`, `sync_cursor = next_cursor_terakhir`, `sync_cursor_token = token_baris_terakhir`, bersihkan `resync_target_epoch = NULL`, `resync_cursor = 0`, `resync_cursor_token = NULL`, setel `initial_sync_done = 1`, dan reset error/retry unduh.
   - `COMMIT` atomik.

---

## 4. Terputus di Tengah & Kebijakan Jualan (`1A`)

- Bila koneksi putus, aplikasi ditutup, atau listrik HP mati di tengah halaman staging:
  - Katalog aktif di HP tetap utuh seperti sebelum unduh ulang.
  - Pekerja unduh latar melanjutkan dari `resync_cursor` + `resync_cursor_token` saat internet pulih.
  - Bila di tengah unduh ulang server ternyata **dipulihkan lagi** (`restore_epoch` berubah lagi), staging lama dibuang bersih dan dimulai ulang dari `cursor = 0` untuk epoch terbaru.
- Kebijakan jualan (**1A**):
  - Jika `initial_sync_done == 0` (HP baru didaftarkan, belum pernah selesai unduh pertama kali): penjualan tetap ditahan (`ADR-0024` / `ADR-0027`).
  - Jika `initial_sync_done == 1` lalu server dipulihkan: kasir **tetap boleh berjualan** memakai katalog terakhir di HP, sambil layar menampilkan pemberitahuan awam: *"Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."*

---

## 5. Penyederhanaan: Tanpa Dukungan Aplikasi Versi Lama (Poin c, dikoreksi `ADR-0034`)

Karena belum ada toko yang memakai aplikasi, **dukungan kompatibilitas mundur (`200 OK` untuk HP dengan `cursor > 0` tanpa `epoch`) dihapus** agar server lebih sederhana dan tidak ada celah terlewat diam-diam.

> **Koreksi `ADR-0034`:** Karena balasan pendaftaran perangkat (`POST /v1/devices/enroll`) tidak memuat `restore_epoch`, HP baru belum mengetahui `epoch` saat unduh pertama. Aturan di bawah mencegah kebuntuan HP baru tanpa melemahkan perlindungan `BUG-0057`.

- Di `GET /v1/sync/downlink`:
  - **`cursor = 0` dan `epoch` kosong:** **diizinkan.** Server membalas `200 OK` dan menyertakan `DownlinkPacket.restore_epoch` (epoch aktif server) agar HP baru dapat mempelajarinya. `cursor_token` tidak diperlukan saat `cursor = 0` (bila tetap dikirim dengan format rusak → `400 Bad Request`).
  - **`cursor = 0` dan `epoch` terisi tetapi tidak cocok (`epoch != server_epoch`):** server membalas HTTP **`409 Conflict`** dengan `{ "code": "RESYNC_REQUIRED", "server_epoch": "...", "detail": "..." }` (seragam dengan `NeedResync` pada `tla/UnduhRestore.tla`).
  - **`cursor > 0`:** `epoch` **dan** `cursor_token` **wajib dikirim** (UUID 16 byte). Jika salah satu hilang → HTTP **`409 Conflict`** dengan `{ "code": "UPDATE_REQUIRED", "detail": "..." }`. Jika format rusak → `400 Bad Request`.
  - **HP (PR 4) yang punya `cursor > 0` tetapi belum menyimpan `epoch`:** langsung memulai unduh ulang aman (staging) dari `cursor = 0` tanpa mengirim `epoch`, tidak menunggu `UPDATE_REQUIRED`.
- **Apakah anggapan ini berisiko?**
  - **Risiko rendah dan tetap aman terhadap kehilangan data.**
  - Jika ternyata ada 1 HP uji (misalnya HP pemilik sendiri) yang masih memakai APK lama:
    - HP tersebut **hanya tidak bisa mengunduh** pembaruan barang/harga sampai APK diperbarui.
    - **Tidak ada data HP yang hilang**, karena jalur kirim naik (`POST /v1/commands`) tidak ditolak oleh perubahan ini dan baris `command` lokal tidak pernah disentuh.

---

## 6. Model TLA+ (`3A`, diperbarui `ADR-0034`)

Dibuat model TLA+ kecil terpisah **`tla/UnduhRestore.tla`** + **`tla/UnduhRestore.cfg`** (tidak memperbesar `tla/Sinkronisasi.tla` yang memodelkan arah naik). HP baru dimulai **tanpa `epoch`** (`clientEpoch = 0`).

Yang dibuktikan:
1. `NoSilentMiss`: bila HP tidak sedang `resync` dan `clientEpoch == serverEpoch` serta `clientToken` cocok dengan server, tidak ada perubahan pasca-restore yang terlewat.
2. `AtomicCatalog`: katalog aktif tidak pernah tercampur setengah epoch lama dan setengah epoch baru.
3. `SalesAndOutboxSafe`: proses unduh ulang atau restore tidak pernah menghapus/mengurangi penjualan lokal maupun antrean kirim.
4. `TokenCatchesForgotEpoch`: ketika operator lupa memutar `restore_epoch` (`epochRotated = FALSE`) **dan** perubahan baru melewati `clientCursor`, ketidakcocokan `change_token` tetap memicu unduh ulang.
5. `EventuallyInitialSync` (*liveness* / kemajuan, `<>initialSyncDone`): HP baru yang mulai tanpa `epoch` wajib akhirnya menyelesaikan unduh pertama.
   - Uji negatif **`tla/UnduhRestoreEpochWajib.cfg`** (`RequireEpochAtZero = TRUE`, aturan lama): TLC **menemukan kebuntuan** (`EXIT=13`).
   - Uji negatif **`tla/UnduhRestoreTanpaToken.cfg`** (`CheckToken = FALSE`): TLC **menemukan pelanggaran `NoSilentMiss`** (`EXIT=12`).
   - Uji aturan baru **`tla/UnduhRestore.cfg`** (`RequireEpochAtZero = FALSE`, `CheckToken = TRUE`): TLC **lolos** (`EXIT=0`).

---

## 7. Daftar Tes & Pembagian PR

### Pembagian PR (tanpa menambah crate Rust baru; `Cargo.lock` tidak berubah)
1. **PR 1 — Keputusan & Model Formal (tanpa ubah kode aplikasi):**
   - `docs/adr/ADR-0033-penanda-restore-epoch-dan-change-token.md`
   - `tla/UnduhRestore.tla` dan `tla/UnduhRestore.cfg`
   - Draf runbook pemulihan server (rotasi `ATA_RESTORE_EPOCH` + catatan penanganan `FK_PRODUCT_NOT_FOUND` & perangkat hilang).
2. **PR 2 — Proto, Skema Server, Skema Lokal, dan Startup Guard:**
   - Tambah field opsional `bytes restore_epoch = 8;` dan `bytes last_change_token = 9;` pada `DownlinkPacket` di `crates/ata-core/proto/unduh.proto`.
   - Migrasi server baru `server/migrations/0010_sync_restore_epoch.sql`: tabel `sync_restore_epoch` + kolom `change_token uuid NOT NULL DEFAULT gen_random_uuid()` pada `sync_change_log` (migrasi `0001–0009` tidak diubah).
   - Migrasi lokal baru `crates/ata-core/migrations/0008_restore_epoch_dan_staging.sql`: kolom `server_restore_epoch`, `sync_cursor_token`, `resync_target_epoch`, `resync_cursor`, `resync_cursor_token` di `device_state` + 5 tabel `sync_staging_*` (migrasi `0001–0007` tidak diubah).
   - Pembacaan `ATA_RESTORE_EPOCH` dan cek `system_identifier` saat startup di `ata-server`.
3. **PR 3 — Server `GET /v1/sync/downlink` (mengikuti `ADR-0034`):**
   - `cursor = 0` tanpa `epoch` → `200 OK` + kembalikan `restore_epoch` aktif.
   - `cursor = 0` dengan `epoch != server_epoch` → `409 Conflict` (`{ "code": "RESYNC_REQUIRED", "server_epoch": "..." }`).
   - `cursor > 0`: wajibkan `epoch` dan `cursor_token`; tanpa itu → `409 Conflict` (`{ "code": "UPDATE_REQUIRED" }`).
   - Cek `epoch != server_epoch`, `cursor > last_seq`, atau `cursor_token != token_baris_server` → `409 Conflict` (`{ "code": "RESYNC_REQUIRED", "server_epoch": "..." }`).
   - Sertakan `restore_epoch` dan `last_change_token` di setiap `DownlinkPacket`.
   - **PERINGATAN DEPLOY:** Server dari PR 3 **JANGAN dipasang untuk dipakai HP** sampai PR 4 selesai, karena aplikasi Android sebelum PR 4 belum mengirim `epoch` dan `cursor_token` saat `cursor > 0` (akan menerima `409 UPDATE_REQUIRED` pada unduh lanjutan, walau kirim penjualan naik `POST /v1/commands` tetap berjalan dan data tidak hilang).
4. **PR 4 — `ata-core` (Staging, Atomic Swap `4B`, Lanjut Saat Putus) & Banner UI (`1A`):**
   - Implementasi staging & *atomic swap* (`product` hanya `active = 0`, tidak pernah `DELETE`) di `crates/ata-core/src/sinkron_turun.rs`.
   - HP dengan `cursor > 0` tetapi `server_restore_epoch IS NULL` langsung memulai unduh ulang dari `cursor = 0`.
   - Pembaruan pekerja unduh latar di `crates/ata-core/src/ui.rs` + banner peringatan awam (`ADR-0031`).
   - Adaptor Android meneruskan `epoch` (bila ada) & `cursor_token` serta membaca `409 RESYNC_REQUIRED` / `UPDATE_REQUIRED`.
5. **PR 5 — Penilaian Adversarial & Penutupan `BUG-0057`:**
   - Perbarui `docs/BUG.md` dan pastikan `./gate.sh penuh` + `pg-tests` hijau di CI.

### Daftar tes wajib (6 area adversarial `ADR-0018`)
1. **Keamanan:** anti-bocor `unit_cost`/`avg_cost` saat resync (`BUG-0007`); `failed_tries`/`locked_until` bertahan sesudah *atomic swap*; pengguna hilang menjadi `active = 0` dan gagal login; server menolak startup bila `ATA_RESTORE_EPOCH` kosong/rusak; `sync_restore_epoch` tidak bocor lintas tenant.
2. **Kondisi balap / paralel:** restore kedua terjadi di tengah staging halaman 3 dari 6 (staging diulang bersih dari 0); kasir jualan (`command` + `sale`) bersamaan dengan penulisan staging dan *atomic swap* (tanpa deadlock, rantai hash tidak berubah); dua permintaan unduh ulang tetap *single-flight*.
3. **Masukan rusak / ekstrem:** HP baru (`cursor = 0`, tanpa `epoch`) bisa menyelesaikan unduh pertama dan menerima `restore_epoch`; `cursor = 0` dengan `epoch` lama → `409 RESYNC_REQUIRED`; `epoch` atau `cursor_token` bukan UUID valid → `400`; `cursor > 0` tanpa `epoch` atau `cursor_token` → `409 UPDATE_REQUIRED`; `cursor_token` tidak cocok walau `ATA_RESTORE_EPOCH` **sengaja tidak diganti** → tetap `409 RESYNC_REQUIRED`; produk lama di `cart_line` tetap `active = 0` (tidak pernah di-`DELETE`); kasir lama di `cash_session` tetap `active = 0`.
4. **Isolasi tenant:** unduh ulang tenant A tidak pernah membaca atau memengaruhi `sync_change_log` / `sync_restore_epoch` tenant B.
5. **Batas memori & beban:** unduh ulang > 50 halaman tetap berlanjut otomatis sampai tuntas (batas 1 MiB per paket); *kill* paksa di tengah staging dan tepat sebelum `COMMIT` *atomic swap* menjaga katalog aktif tetap utuh.
6. **Belum teruji (wajib diuji saat tugas `5.5`):** latihan restore PostgreSQL sungguhan di server produksi, pemulihan produk/perangkat hilang untuk antrean `Quarantined`/`DeviceRejected`, serta uji HP Android asli di jaringan putus-nyambung.

---

## Ringkasan Keputusan & Urutan Selanjutnya

Seluruh pilihan dalam RFC-0017 sudah dikunci oleh pemilik: **`1A, 2A, 3A, 4B, 5A, a1`**.

Urutan kerja yang wajib dipatuhi sebelum PR 2 tugas `4.3`:
1. **PR #44 (`BUG-0059`):** Perbaikan coba ulang otomatis antrean tertahan (`Quarantined`, `DeviceRejected`, `HashMismatch`, `UnsupportedVersion`).
2. **PR #43 (`RFC-0017`):** Persetujuan & merge dokumen ini.
3. **PR 1 RFC-0017:** ADR keputusan + model `tla/UnduhRestore.tla` + draf runbook restore server.
4. **PR 2–PR 5 RFC-0017:** Skema/proto/startup guard → server `GET /v1/sync/downlink` → `ata-core` staging & atomic swap → penutupan `BUG-0057`.
