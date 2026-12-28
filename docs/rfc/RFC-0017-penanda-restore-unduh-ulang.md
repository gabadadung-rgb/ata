# RFC-0017: Penanda Restore Server (`restore_epoch`) dan Unduh Ulang Aman di Kasir (`BUG-0057`)

- **Status:** Usulan (menunggu persetujuan pemilik; **belum** ada kode aplikasi yang diubah)
- **Tanggal:** 2026-12-28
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
  - `crates/ata-core/src/sinkron_turun.rs`
  - `crates/ata-core/src/ui.rs`
  - `crates/ata-server/src/downlink.rs`, `crates/ata-server/src/handler.rs`, `crates/ata-server/src/store.rs`
  - `server/migrations/0006_sync_downlink.sql`
  - `crates/ata-core/migrations/0001_skema_awal.sql`, `0004_role_assignment.sql`, `0007_initial_sync_done.sql`

---

## Masalah (dalam Bahasa Awam)

Bayangkan pusat Ata seperti **buku catatan bernomor halaman** (`sync_tenant_cursor.last_seq`), dan HP kasir mencatat **halaman terakhir yang sudah dibaca** (`device_state.sync_cursor`).

Misalnya HP sudah membaca sampai halaman **10**. Lalu pusat Ata mengalami kerusakan dan harus **dipulihkan dari cadangan (backup) lama** yang baru sampai halaman **5**.

Setelah pulih, pemilik warung mengubah harga atau menambah barang baru. Perubahan baru itu mendapat nomor **6, 7, 8, ...**

Ketika HP kasir bertanya: *"Ada perubahan baru sesudah halaman 10?"*, kode server saat ini (`crates/ata-server/src/store.rs`, fungsi `ambil_paket_unduh`) hanya mencari baris `change_seq > 10`. Server menjawab *"Tidak ada perubahan"*. HP menganggap datanya sudah paling baru (`TidakAdaPerubahan` di `crates/ata-core/src/sinkron_turun.rs`).

Akibatnya:
- Perubahan harga, barang baru, pengguna baru, atau **pencabutan izin kasir** pada nomor `6..10` terlewat diam-diam.
- Bahkan kalau perubahan baru sudah mencapai halaman **12**, data halaman `6..10` di HP tetap bisa berbeda dengan pusat Ata tanpa satu pun peringatan.

Pada `docs/BUG.md`, pemilik sudah memilih **Pilihan B**: memakai **penanda pemulihan (`restore_epoch`)** agar HP selalu tahu saat pusat Ata baru dipulihkan dari backup, lalu melakukan **unduh ulang data induk dari awal** tanpa mengganggu penjualan dan antrean kirim di HP.

---

## Rancangan Pilihan B: `restore_epoch` + Unduh Ulang Bertahap

### 1. Bagaimana penanda PASTI berganti setiap server dipulihkan, dan apa yang terjadi kalau operator lupa?

#### Masalah jebakan utama
Kalau penanda `restore_epoch` **hanya disimpan di dalam database PostgreSQL**, maka saat database dipulihkan dari backup lama, penanda itu **ikut mundur** ke nilai lama! HP kasir tidak akan melihat perbedaan apa pun.

#### Solusi berlapis yang diusulkan
1. **Sumber kebenaran penanda berada DI LUAR backup database.**
   - Server membaca nilai penanda dari konfigurasi luar yang **tidak ikut** dalam backup database (misalnya variabel lingkungan `ATA_RESTORE_EPOCH` atau file state khusus di luar folder data/backup PostgreSQL).
   - Format nilainya adalah **UUID v4 acak 16 byte** (bukan angka urut `1, 2, 3`), sehingga memulihkan dari backup yang berbeda, dari mesin lain, atau dari lingkungan uji hampir mustahil menghasilkan nilai yang kebetulan sama.
   - Setiap kali server dinyalakan, nilai luar ini **dicocokkan** dengan nilai yang dicatat pada tabel penanda kecil di database (migrasi server baru `0010_sync_restore_epoch.sql`).

2. **Prosedur pemulihan (skrip restore) wajib membuat penanda baru.**
   - Saat operator menjalankan prosedur pemulihan server dari backup, skrip pemulihan **selalu** menghasilkan UUID `restore_epoch` baru dan menuliskannya ke konfigurasi luar server sebelum server dihidupkan kembali.
   - Jadi, selama server dipulihkan lewat skrip/runbook resmi, penanda **pasti** berganti.

3. **Jaring pengaman saat server menyala (*startup guard*) — apa yang terjadi kalau nilai berbeda?**
   - **Kasus normal (sesudah restore yang benar):** Nilai luar `ATA_RESTORE_EPOCH` **berbeda** dari nilai yang tercatat di tabel `sync_restore_epoch` di database (misalnya backup masih menyimpan UUID lama `A`, sedangkan konfigurasi luar sudah diganti menjadi UUID baru `B`). Server mengetahui bahwa database ini baru dipulihkan, lalu mencatat `B` sebagai epoch aktif baru di database (termasuk jejak waktu dan nilai lama untuk audit).
   - **Kasus konfigurasi kosong/rusak:** Jika `ATA_RESTORE_EPOCH` kosong atau bukan UUID valid, server **menolak menyala** (*fail-closed*) agar tidak diam-diam melayani HP dengan penanda yang salah.
   - **Kasus cadangan fisik ke cluster PostgreSQL baru:** Selain `ATA_RESTORE_EPOCH`, server juga dapat membaca identitas sistem cluster PostgreSQL (`system_identifier` dari `pg_control_system()`, bila tersedia/diizinkan). Jika `system_identifier` berubah (misalnya restore fisik ke instalasi PostgreSQL baru hasil `initdb` baru), server **wajib menolak menyala** sampai `ATA_RESTORE_EPOCH` ikut diganti — supaya operator langsung diingatkan bila lupa.

4. **Jaring pengaman kedua — bagaimana kalau operator lupa mengganti `ATA_RESTORE_EPOCH`?**
   - **Kondisi 1: `cursor` HP masih lebih besar dari `last_seq` server** (misalnya HP di `10`, backup baru sampai `5`).
     - Server **tetap mendeteksi** ketidakcocokan ini di `GET /v1/sync/downlink` (seperti *fallback* Pilihan A di `BUG-0057`), lalu memaksa HP melakukan unduh ulang dari `cursor = 0`.
     - Server juga menulis log peringatan tingkat tinggi agar tim Ata segera tahu ada kemungkinan `ATA_RESTORE_EPOCH` lupa diganti.
   - **Kondisi 2: Restore ke cluster fisik baru (`system_identifier` berbeda).**
     - *Startup guard* menahan server menyala sampai operator mengganti `ATA_RESTORE_EPOCH`.
   - **Kondisi 3 (jujur tentang batas matematis):**
     - Jika operator memulihkan **snapshot/pg_dump ke cluster yang `system_identifier`-nya sama**, **lupa** mengganti `ATA_RESTORE_EPOCH`, **DAN** setelah restore sudah ada perubahan baru yang membuat `last_seq` server melewati `cursor` HP — maka secara teknis **tidak ada data di server maupun di database** yang bisa membuktikan bahwa restore pernah terjadi.
     - Karena itu, kewajiban memakai skrip pemulihan resmi (yang otomatis membuat UUID baru dan memeriksa ulang konfigurasi) **tidak bisa dihilangkan 100%** oleh kode saja, dan harus dibuktikan lewat latihan pemulihan rutin di tugas `5.5`.

---

### 2. Bagaimana unduh ulang membersihkan barang, harga, dan pengguna lama di HP tanpa menyentuh penjualan serta antrean yang belum terkirim?

#### Tabel yang TIDAK PERNAH disentuh saat unduh ulang
Tabel transaksi dan antrean arah naik di SQLite/SQLCipher HP **tidak tersentuh sama sekali**:
- `command` (jurnal & antrean kirim ke pusat Ata; memiliki trigger pelindung `command_no_update`)
- `sale` dan `sale_line` (riwayat struk; `sale_line` menyimpan salinan nama & harga saat transaksi dan tidak punya Foreign Key ke `product`)
- `cash_session` dan `cash_movement` (sesi buka/tutup kasir & mutasi kas)
- `print_job` dan `bug_report`
- Kolom identitas & rantai hash pada `device_state`: `tenant_id`, `store_id`, `device_id`, `store_code`, `device_code`, `next_seq`, `head_hash`, `sent_seq`, `durable_seq`.

#### Tabel data induk arah turun yang disegarkan
Hanya 5 tabel ini yang disegarkan dari pusat Ata:
- `product`
- `barcode`
- `price`
- `app_user`
- `role_assignment`

#### Kenapa tidak boleh langsung `DELETE FROM product` / `DELETE FROM app_user`?
Di skema lokal saat ini (`crates/ata-core/migrations/0001_skema_awal.sql`), ada **Foreign Key (keterkaitan tabel)**:
- `barcode.product_id` → `product`
- `price.product_id` → `product`
- `cart_line.product_id` → `product` (barang yang sedang ada di keranjang terbuka/tertahan)
- `cash_session.cashier_id` → `app_user` (riwayat kasir yang pernah membuka sesi)

Kalau baris lama di `product` atau `app_user` dihapus paksa, SQLite akan menolak karena melanggar keterkaitan tabel (atau merusak keranjang dan riwayat sesi).

#### Perbandingan cara membersihkan data lama
| Pilihan | Cara kerja | Untung | Rugi |
|---|---|---|---|
| **Hapus langsung saat mulai unduh ulang** | Kosongkan `product`, `barcode`, `price`, `app_user`, `role_assignment`, lalu unduh dari halaman 1 | Lebih sedikit tabel sementara | **Bahaya:** kalau internet putus di tengah, katalog HP kosong dan kasir tidak bisa melayani pembeli |
| **Tampung dulu lalu tukar sekaligus (*staging + atomic swap*) — Saran** | Semua halaman dari `cursor = 0` sampai `has_more = false` ditampung di tabel sementara (`sync_staging_*`). Begitu lengkap, ditukar dalam **satu transaksi `BEGIN IMMEDIATE`** | Data lama tetap aman & utuh jika internet putus; tidak pernah ada katalog setengah jadi; `command` dan `sale` tidak disentuh | Membutuhkan tabel sementara tambahan (kecil karena hanya data induk) dan sedikit ruang disk ekstra selama unduh ulang |

#### Rincian langkah *staging + atomic swap* ("Tandai & Sapu")
1. Saat mendeteksi `restore_epoch` berubah (atau sinyal `RESYNC_REQUIRED` / `cursor > last_seq`), HP **tidak menghapus** data aktif.
2. HP menyimpan status persisten unduh ulang di `device_state` (migrasi lokal baru `0008_restore_epoch_dan_staging.sql`):
   - `server_restore_epoch` (BLOB 16 byte, epoch terakhir yang sudah diterapkan penuh)
   - `resync_target_epoch` (BLOB 16 byte, NULL jika tidak sedang unduh ulang)
   - `resync_cursor` (INTEGER, posisi halaman staging terakhir yang berhasil disimpan)
3. Tabel sementara `sync_staging_product`, `sync_staging_barcode`, `sync_staging_price`, `sync_staging_user`, dan `sync_staging_role` dikosongkan lalu diisi halaman demi halaman dari `cursor = 0` sampai `has_more = false`.
   - Setiap halaman tetap melewati validasi yang sama seperti unduhan biasa (`ADR-0020`): hash BLAKE3, batas ukuran 1 MiB, batas jumlah perubahan, kecocokan `tenant_id`/`store_id`, urutan `change_seq`, dan **tanpa harga beli** (`BUG-0007`).
   - Perubahan `UPSERT` dan `DELETE` (tombstone) diterapkan ke tabel `sync_staging_*`, **bukan** ke tabel aktif.
4. Begitu halaman terakhir (`has_more = false`) masuk dan seluruh halaman untuk `resync_target_epoch` selesai, HP menjalankan **satu transaksi `BEGIN IMMEDIATE`**:
   - **`barcode`:** hapus seluruh baris lama, salin semua baris dari `sync_staging_barcode`.
   - **`price`:** hapus seluruh baris lama, salin semua baris dari `sync_staging_price`.
   - **`role_assignment`:** hapus seluruh baris lama, salin semua baris dari `sync_staging_role`.
   - **`product`:**
     - *Upsert* seluruh produk dari `sync_staging_product`.
     - Untuk produk lama yang **tidak ada** di `sync_staging_product`:
       - Setel `active = 0` (nonaktif) jika masih dirujuk oleh `cart_line`.
       - Boleh dihapus dari `product` **hanya** jika tidak dirujuk `cart_line` (dan setelah `barcode`/`price` lama dibersihkan).
       - Dengan demikian, keranjang yang sedang terbuka tidak rusak secara database, dan barang lama yang hilang di backup pusat tidak bisa dijual baru.
   - **`app_user`:**
     - *Upsert* seluruh pengguna dari `sync_staging_user`, sambil **mempertahankan** `failed_tries` dan `locked_until` lokal (sesuai `ADR-0020`, agar kunci keamanan salah PIN tidak ter-reset!).
     - Untuk pengguna lama yang **tidak ada** di `sync_staging_user`: setel `active = 0` agar FK `cash_session.cashier_id` dan riwayat tutup kasir tetap utuh, namun pengguna tersebut **tidak bisa login lagi**.
     - Turunkan ulang kolom `app_user.role` dari `role_assignment` yang baru secara deterministik (`owner > manager > supervisor > cashier`, sesuai `ADR-0020`).
   - Kosongkan seluruh tabel `sync_staging_*`.
   - Perbarui `device_state`:
     - `server_restore_epoch = resync_target_epoch`
     - `sync_cursor = next_cursor_terakhir`
     - `resync_target_epoch = NULL`
     - `resync_cursor = 0`
     - `initial_sync_done = 1`
     - `downlink_last_at_ms = sekarang_ms`, reset `downlink_last_error_code = NULL`, `downlink_retry_count = 0`, `downlink_next_retry_at_ms = NULL`.
   - `COMMIT`. Jika HP mati mendadak sebelum `COMMIT`, SQLite membatalkan seluruh penukaran dan data aktif tetap utuh seperti sebelum penukaran.

---

### 3. Apa yang terjadi bila unduh ulang terputus di tengah, dan apakah kasir tetap bisa berjualan?

#### Bila terputus di tengah (internet putus, aplikasi ditutup, atau HP mati mendadak)
- Karena halaman 1..N selama unduh ulang hanya ditulis ke tabel `sync_staging_*`, tabel aktif (`product`, `barcode`, `price`, `app_user`, `role_assignment`) **tetap utuh** dan tidak pernah dalam keadaan setengah kosong.
- Posisi terakhir (`resync_target_epoch`, `resync_cursor`) tersimpan di `device_state` sehingga tidak hilang saat aplikasi ditutup atau HP restart.
- Ketika internet pulih atau aplikasi dibuka lagi:
  - Pekerja unduh latar (`crates/ata-core/src/ui.rs`) **melanjutkan** dari `resync_cursor` selama `restore_epoch` server masih sama dengan `resync_target_epoch`.
  - Jika saat melanjutkan ternyata server **dipulihkan lagi** (epoch server berubah menjadi `C`, berbeda dari `resync_target_epoch = B`), HP langsung membuang isi `sync_staging_*`, mengganti `resync_target_epoch = C`, mereset `resync_cursor = 0`, lalu mulai unduh ulang dari awal untuk epoch `C`.
  - Percobaan ulang memakai mekanisme *backoff* eksponensial ber-jitter yang sudah ada (`ADR-0027`), tanpa membekukan UI kasir.

#### Apakah kasir tetap bisa berjualan selama unduh ulang berlangsung?
Ini tergantung kondisi HP:
- **HP baru didaftarkan (`initial_sync_done == 0`):** Penjualan **tetap ditahan** sampai unduhan awal selesai penuh (sesuai perilaku saat ini di `ADR-0024`/`ADR-0027`). Tidak ada perubahan.
- **HP sudah selesai unduh awal (`initial_sync_done == 1`) lalu server dipulihkan:** Ada dua pilihan kebijakan untuk pemilik:
  - **Pilihan A (Saran):** Kasir **tetap boleh berjualan** memakai katalog terakhir di HP sambil unduh ulang berjalan di latar. Di layar muncul pemberitahuan bahasa awam: *"Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."*
    - *Untung:* Warung tidak lumpuh saat internet lambat/putus tepat ketika pusat Ata baru dipulihkan.
    - *Rugi:* Selama unduh ulang belum selesai, ada jendela waktu singkat di mana HP mungkin memakai harga/izin lama (sesuai sifat kasir offline-first).
  - **Pilihan B:** Tahan penjualan (kembali seperti `initial_sync_done == 0`) sampai unduh ulang selesai penuh.
    - *Untung:* Mencegah transaksi dengan harga atau izin lama selama masa pemulihan.
    - *Rugi:* Jika pemulihan terjadi di jam ramai dan internet warung putus, kasir berhenti total sampai unduh ulang tuntas.

*Rekomendasi:* **Pilihan A**, karena sesuai prinsip offline-first Ata (kasir tidak boleh macet hanya karena jaringan/server), dengan banner status yang jujur.

*Catatan penting untuk antrean naik:* Jika sebelum restore HP sempat mengirim transaksi yang nomornya kemudian "mundur" di server akibat restore, perlindungan tidak-hilang di arah naik tetap mengikuti mekanisme `durable_seq` / `last_seq` yang sudah ada di `docs/Rancangan_Ata_teknis.md` bagian 2.4 dan `tla/Sinkronisasi.tla`. Unduh ulang arah turun **tidak** menghapus atau mengubah `command`.

---

### 4. Apa yang terjadi pada HP dengan aplikasi versi lama?

Kode Protobuf saat ini (`crates/ata-core/proto/unduh.proto`) memakai `proto3` dengan `DownlinkEnvelope.format_version = 1`.

**Hal penting yang sering terlewat:**
Dalam `proto3`, aplikasi versi lama **akan mengabaikan field baru secara diam-diam**. Jadi kalau server hanya menambahkan `bytes restore_epoch = 8;` ke `DownlinkPacket` sambil tetap mengirim `format_version = 1` dan menjawab `200 OK`:
- HP versi lama akan lolos verifikasi hash dan menerima paket kosong `changes = []`.
- HP versi lama **tidak membaca** `restore_epoch`.
- Akibatnya, `BUG-0057` tetap terjadi diam-diam pada HP versi lama!

#### Strategi kompatibilitas yang diusulkan
1. **Di `crates/ata-core/proto/unduh.proto`:**
   - Tambahkan field baru yang **tidak mengubah** arti field `1..7`:
     - `bytes restore_epoch = 8;` pada `DownlinkPacket` (16 byte UUID).
   - Nomor field lama tidak pernah dipakai ulang (sesuai `docs/Rancangan_Ata_teknis.md` bagian 2.3).
   - `format_version` tetap `1` agar pembaca proto lama tidak rusak saat mengurai paket normal.
2. **Di `GET /v1/sync/downlink` (`crates/ata-server/src/downlink.rs` & `handler.rs`):**
   - Tambahkan query parameter opsional `epoch` (hex/UUID 16 byte) dan `resync` (opsional, untuk menandai permintaan bagian dari unduh ulang).
   - **Bila HP mengirim `epoch` (aplikasi versi baru):**
     - Jika `epoch == restore_epoch_server` dan `cursor <= last_seq_server`: jawab normal `200 OK` dengan Protobuf `DownlinkEnvelope` (termasuk field `restore_epoch = 8`).
     - Jika `epoch != restore_epoch_server` atau `cursor > last_seq_server`: jawab `409 Conflict` dengan JSON kecil terstruktur `{ "code": "RESYNC_REQUIRED", "restore_epoch": "<uuid>", "reason": "EPOCH_CHANGED" | "CURSOR_AHEAD" }`.
       - Catatan: HP baru langsung memulai/mengulang alur staging dari `cursor = 0` untuk `restore_epoch` tersebut (dan selama permintaan `cursor=0&epoch=<uuid_baru>&resync=1`, server mengirim halaman seperti biasa beserta `restore_epoch` di dalam paket yang di-hash!).
   - **Bila HP tidak mengirim `epoch` (aplikasi versi lama):**
     - Jika `cursor <= last_seq_server`: server **tetap melayani** `200 OK` seperti biasa (agar aplikasi lama tidak tiba-tiba mati di jam buka warung). Server mencatat log peringatan bahwa ada perangkat yang belum mengirim `epoch`.
     - Jika `cursor > last_seq_server`: server mengembalikan `409 Conflict` dengan kode `UPDATE_REQUIRED` (dan pesan awam bahwa aplikasi perlu diperbarui). Aplikasi lama akan menampilkannya sebagai error unduh sementara (`NETWORK_ERROR`/`INVALID_PACKET`) dan **tidak** diam-diam menganggap `TidakAdaPerubahan`!
   - **Catatan jujur tentang batas HP versi lama:** Apabila operator memulihkan server dari backup **dan** perubahan baru setelah restore sudah melewati `cursor` HP lama (`cursor <= last_seq_server`), HP lama yang tidak mengirim `epoch` tetap tidak bisa dideteksi hanya dari `cursor`. Oleh karena itu, **pembaruan aplikasi wajib** perlu dijadwalkan untuk semua HP kasir sebelum server sungguhan masuk produksi (`5.5`).

---

### 5. Apakah perlu model TLA+?

**Ya, disarankan membuat model TLA+ kecil yang terpisah (`tla/UnduhRestore.tla`).**

Alasannya:
- `tla/Sinkronisasi.tla` yang sudah ada memodelkan **arah naik** (kasir → hub → pusat, 4 perintah, `SafePrune`, `durable_seq`). Menambahkan logika arah turun + restore + staging ke dalam file itu akan memperbesar ruang keadaan dan memperlambat pengecekan model arah naik yang sudah rapi.
- Celah `BUG-0057` adalah contoh nyata bug **waktu & urutan** (*interleaving* antara backup, restore, perubahan baru pasca-restore, unduh ulang yang terputus di tengah, dan transaksi jualan lokal). Bug jenis ini sangat cocok dibuktikan dengan model TLA+ kecil.

**Apa yang akan diperiksa di `tla/UnduhRestore.tla`?**
- Variabel kecil: `serverEpoch`, `serverSeq`, `backup`, `clientEpoch`, `clientCursor`, `stagingEpoch`, `stagingCursor`, `clientCatalog`, `localSales`, `outbox`, `epochRotated`.
- Invarian keselamatan:
  1. `NoSilentMiss`: jika HP berada dalam kondisi "sinkron dengan server" (tidak sedang `resync`) dan `clientEpoch == serverEpoch`, maka tidak ada perubahan pasca-restore yang terlewat.
  2. `AtomicCatalog`: katalog aktif di HP tidak pernah berisi setengah dari epoch lama dan setengah dari epoch baru.
  3. `SalesAndOutboxSafe`: proses unduh ulang atau restore server **tidak pernah** menghapus/mengurangi `localSales` maupun `outbox`.
  4. `SafeFallbackWhenForgotEpoch`: ketika `epochRotated = FALSE` **dan** `clientCursor > serverSeq`, server tetap memicu unduh ulang.
- Uji batas asumsi (diharapkan gagal sebagai bukti jujur):
  - `epochRotated = FALSE` + perubahan baru melewati `clientCursor` → menunjukkan secara eksak bahwa `NoSilentMiss` terlanggar jika operator lupa memutar penanda **dan** `last_seq` sudah menyalip.

---

### 6. Daftar tes dan pembagian PR

#### Pembagian PR (kecil, bertahap, tanpa melanggar kontrak)
1. **PR 1 — Keputusan & Model Formal (tanpa ubah kode aplikasi):**
   - `docs/adr/ADR-0033-penanda-restore-epoch.md` (mencatat keputusan pemilik atas RFC-0017).
   - `tla/UnduhRestore.tla` dan `tla/UnduhRestore.cfg` (jika pemilik menyetujui pembuatan model TLA+).
   - Draf prosedur pemulihan server (runbook awal: selalu hasilkan UUID `ATA_RESTORE_EPOCH` baru sebelum menyalakan server).
2. **PR 2 — Protokol & Skema Database (migrasi baru saja, migrasi lama tidak disentuh):**
   - Tambah field `bytes restore_epoch = 8;` pada `DownlinkPacket` di `crates/ata-core/proto/unduh.proto`.
   - Migrasi server baru `server/migrations/0010_sync_restore_epoch.sql` (tabel `sync_restore_epoch` untuk mencatat penanda aktif & riwayat pergantian saat startup; tanpa mengubah `0001–0009`).
   - Migrasi lokal baru `crates/ata-core/migrations/0008_restore_epoch_dan_staging.sql` (kolom `server_restore_epoch`, `resync_target_epoch`, `resync_cursor` di `device_state`, serta 5 tabel `sync_staging_*`; tanpa mengubah `0001–0007`).
   - Pembacaan `ATA_RESTORE_EPOCH` dan *startup guard* di `ata-server`.
3. **PR 3 — Server `GET /v1/sync/downlink`:**
   - Query param opsional `epoch` dan `resync` di `crates/ata-server/src/downlink.rs` & `handler.rs`.
   - Validasi `epoch != server_epoch` dan *fallback* `cursor > last_seq` → `409 Conflict` (`RESYNC_REQUIRED` untuk klien baru, `UPDATE_REQUIRED` untuk klien lama tanpa `epoch`).
   - Sertakan `restore_epoch` di setiap `DownlinkPacket` (`crates/ata-server/src/store.rs`).
   - **Belum** mengubah perilaku aplikasi Android.
4. **PR 4 — `ata-core` (Staging, Atomic Swap, Lanjut Saat Putus) & Pesan UI:**
   - Logika `staging` dan penukaran atomik *mark-and-sweep* di `crates/ata-core/src/sinkron_turun.rs`.
   - Pembaruan pekerja unduh latar di `crates/ata-core/src/ui.rs` (termasuk reset staging bila `restore_epoch` berubah lagi di tengah jalan, serta banner status awam sesuai `ADR-0031`).
   - Pembaruan adaptor Android untuk meneruskan query `epoch` dan membaca `409 RESYNC_REQUIRED` / `UPDATE_REQUIRED`.
5. **PR 5 — Penilaian Adversarial & Penutupan `BUG-0057`:**
   - Pembaruan `docs/BUG.md` (`BUG-0057` → Ditutup / catatan yang masih ditunda ke `5.5` seperti uji restore server sungguhan).
   - Verifikasi `./gate.sh penuh` + `pg-tests` hijau di CI.

*Catatan dependensi:* Tidak ada crate/library Rust baru yang diusulkan (`Cargo.lock` tidak berubah).

#### Daftar tes wajib (mencakup 6 area adversarial `ADR-0018`)
1. **Keamanan:**
   - Paket unduh ulang (`resync`) tetap **tidak mengandung** `unit_cost`, `avg_cost`, atau `opening_unit_cost` (`BUG-0007`).
   - Nilai `failed_tries` dan `locked_until` pada `app_user` **tetap bertahan** sesudah *atomic swap*.
   - Pengguna yang dicabut/hilang dari backup pusat berubah menjadi `active = 0` sehingga **tidak bisa login** lagi sesudah *atomic swap*.
   - Startup server **menolak menyala** jika `ATA_RESTORE_EPOCH` kosong atau bukan UUID valid.
   - `sync_restore_epoch` tidak membocorkan data lintas tenant.
2. **Kondisi balap / paralel:**
   - Restore kedua terjadi **di tengah** unduh ulang halaman 3 dari 6: staging lama dibuang bersih, unduh ulang dimulai lagi dari `cursor = 0` untuk epoch terbaru.
   - Kasir menyimpan penjualan (`command` + `sale`) bersamaan dengan pekerja unduh latar menulis staging dan saat *atomic swap*: tidak ada *deadlock*, transaksi penjualan tidak hilang, `next_seq`/`head_hash`/`sent_seq`/`durable_seq` tidak berubah.
   - Dua permintaan unduh ulang bersamaan dari pekerja latar tetap *single-flight*.
3. **Masukan rusak / ekstrem:**
   - `epoch` pada query HTTP bukan UUID valid → `400 Bad Request`.
   - `restore_epoch` di dalam `DownlinkPacket` berubah di tengah halaman (beda dengan `resync_target_epoch`) → ditolak dan staging diulang bersih.
   - Produk lama yang masih ada di `cart_line` (keranjang terbuka) saat hilang di backup pusat → disetel `active = 0`, tidak menyebabkan error Foreign Key saat *atomic swap*.
   - Kasir lama yang masih dirujuk `cash_session` → disetel `active = 0`, tidak merusak riwayat tutup kasir.
   - HP versi lama tanpa query `epoch`: jika `cursor <= last_seq` tetap dilayani `200 OK`; jika `cursor > last_seq` ditolak `409 UPDATE_REQUIRED` (tidak diam-diam sukses).
4. **Isolasi tenant:**
   - Unduh ulang tenant A tidak pernah menghapus, mengubah, atau membaca baris tenant B di `sync_change_log` maupun `sync_restore_epoch`.
   - Paket dengan `tenant_id`/`store_id` salah saat mode staging ditolak dan tidak merusak staging maupun data aktif.
5. **Batas memori & beban:**
   - Unduh ulang dengan banyak halaman (`has_more = true` berulang melewati batas `MAKS_HALAMAN_PER_GELOMBANG_UNDUH = 50` halaman) tetap melanjutkan otomatis sampai tuntas tanpa melebihi batas 1 MiB per paket.
   - Putus koneksi / *kill* paksa di tengah staging dan tepat sebelum `COMMIT` *atomic swap*: data aktif tetap utuh, `resync_cursor` melanjutkan dari halaman terakhir yang tersimpan.
6. **Hal yang belum teruji (dicatat jujur sampai tugas `5.5`):**
   - Latihan pemulihan server PostgreSQL sungguhan (restore snapshot VM/backup di hosting produksi) dan verifikasi skrip rotasi `ATA_RESTORE_EPOCH`.
   - Uji fisik pada HP Android asli saat koneksi terputus-putus di tengah unduh ulang.

---

## Pilihan yang Perlu Diputuskan Pemilik Sebelum Kode Ditulis

1. **Kebijakan jualan saat unduh ulang berlangsung (untuk HP yang sudah pernah selesai unduh awal, `initial_sync_done == 1`):**
   - **A (Saran):** Tetap boleh berjualan memakai katalog terakhir + banner peringatan awam *"Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."*
   - **B:** Tahan penjualan sampai unduh ulang selesai penuh (seperti `initial_sync_done == 0`).
2. **Sinyal dari server saat `epoch` berbeda atau `cursor > last_seq`:**
   - **A (Saran):** HTTP `409 Conflict` dengan body JSON kecil (`RESYNC_REQUIRED` untuk klien baru yang mengirim `epoch`, `UPDATE_REQUIRED` untuk klien lama tanpa `epoch`).
   - **B:** Tetap HTTP `200 OK` dengan amplop Protobuf khusus berisi flag `resync_required`. *(Lebih rumit untuk klien lama karena tetap terlihat seperti `200 OK`.)*
3. **Pembuatan model TLA+ `tla/UnduhRestore.tla`:**
   - **A (Saran):** Ya, buat model kecil `tla/UnduhRestore.tla` di PR 1 sebelum mengubah kode `ata-server` dan `ata-core`.
   - **B:** Lewati model TLA+ untuk `BUG-0057` dan langsung andalkan tes otomatis Rust + PostgreSQL.
4. **Penanganan produk lama yang sudah tidak ada di backup pusat tetapi masih ada di `cart_line` (keranjang terbuka):**
   - **A (Saran):** Disetel `active = 0` (soft-disable) agar keranjang tidak rusak secara FK; barang tidak muncul lagi di pencarian jual baru. Produk yang tidak dirujuk `cart_line` boleh dihapus dari `product`.
   - **B:** Selalu `active = 0` untuk semua produk yang tidak ada di staging (tidak pernah `DELETE FROM product` sama sekali; lebih sederhana dan aman untuk audit lokal, ukuran tabel hanya bertambah sangat lambat).
5. **Cara menyimpan `ATA_RESTORE_EPOCH` di luar database:**
   - **A (Saran):** Variabel lingkungan `ATA_RESTORE_EPOCH` (UUID v4) yang di-set oleh skrip deploy/restore di luar backup database, **ditambah** cek `system_identifier` PostgreSQL saat startup jika diizinkan.
   - **B:** File state khusus di disk server (di luar folder backup PG), dirotasi oleh skrip restore.
