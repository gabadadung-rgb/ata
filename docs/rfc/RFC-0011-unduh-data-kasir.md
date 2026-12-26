# RFC-0011: Unduh Data ke Kasir (Arah Turun / Tugas 4.1)

- **Status:** Diterima (dicatat di `ADR-0020`, pilihan pemilik: 1A, 2A, 3A, 4A)
- **Tanggal:** 2026-12-26
- **Terkait:** `docs/ROADMAP.md` tugas `4.1`, `docs/Rancangan_Ata_revisi.md` bagian 5, 5.1, 6, 8, 9, 10, 10.1, 12, 13.1–13.3, 17.1–17.3, `docs/Rancangan_Ata_teknis.md` bagian 2.5 dan 3, `docs/adr/ADR-0014-postgresql-19-dan-skema-server.md`, `docs/adr/ADR-0015-perketat-gate-ci.md`, `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/adr/ADR-0018-kewajiban-tes-adversarial.md`, `docs/adr/ADR-0019-impor-csv.md`, `docs/BUG.md` (`BUG-0007`, `BUG-0010`)

## Masalah
Tugas `4.1` ("Unduh data ke kasir (teknis 2.5)") membutuhkan rancangan baku sebelum menulis kode agar:
1. Format paket unduh arah turun (produk, barcode, harga, pengguna, peran, dan penanda hapus/tombstone) memakai format Protobuf berversi yang sama untuk jalur online maupun paket USB bertanda tangan.
2. Mekanisme `cursor` perubahan di server PostgreSQL 19 bersifat urut, stabil, dan **tidak pernah melewatkan baris** akibat transaksi yang commit terlambat (*out-of-order*).
3. Penerapan satu paket di database SQLite/SQLCipher lokal (`ata-core`) bersifat atomik dalam satu transaksi, dan `device_state.sync_cursor` hanya maju setelah commit berhasil.
4. Menutup `BUG-0007` (anti-bocor harga beli `unit_cost`/`avg_cost` ke perangkat kasir) dan `BUG-0010` (paginasi berbasis `cursor` + batas ukuran halaman/paket agar aman untuk katalog besar).
5. Tidak menambah library/crate Rust baru jika tidak diperlukan, serta mematuhi seluruh aturan kontrak (`i64`, tanpa float, tanpa `unwrap`/`expect`/`panic`/`todo`/`unimplemented`/`unsafe`/`#[allow]`/`#[ignore]`).

## Rancangan yang Diusulkan

### 1. Format Paket Unduh Protobuf Berversi (`crates/ata-core/proto/unduh.proto`)
Memakai `package ata.unduh.v1;` dan dikompilasi oleh `prost-build` (`=0.14.6`) yang sudah ada di `crates/ata-core/build.rs`. Nomor kolom tidak pernah dipakai ulang; perubahan arti wajib memakai `format_version` baru.

**Amplop `DownlinkEnvelope` (dipakai sama untuk online & paket USB bertanda tangan):**
| No | Kolom | Tipe | Keterangan |
|---|---|---|---|
| 1 | `format_version` | `uint32` | Mulai `1`; versi tidak dikenal ditolak (*fail-closed*) |
| 2 | `payload` | `bytes` | Byte Protobuf dari `DownlinkPacket` (dibuat sekali, tidak disusun ulang saat verifikasi) |
| 3 | `payload_hash` | `bytes` | 32 byte: `BLAKE3_derive_key("ata.downlink.v1", format_version_le4 \|\| payload)` |
| 4 | `alg_suite` | `uint32` | `0 = tanpa tanda tangan (hanya online TLS dev)`, `1 = Ed25519` (wajib untuk USB) |
| 5 | `key_id` | `bytes` | 16 byte UUID kunci penanda tangan (wajib jika `alg_suite = 1`) |
| 6 | `signature` | `bytes` | 64 byte tanda tangan Ed25519 atas `payload_hash` (wajib jika `alg_suite = 1`) |

**Isi `DownlinkPacket`:**
| No | Kolom | Tipe | Keterangan |
|---|---|---|---|
| 1 | `tenant_id` | `bytes` | 16 byte UUID |
| 2 | `store_id` | `bytes` | 16 byte UUID |
| 3 | `from_cursor` | `int64` | Cursor awal yang diminta kasir (`>= 0`) |
| 4 | `next_cursor` | `int64` | Cursor tertinggi di paket ini (`>= from_cursor`) |
| 5 | `has_more` | `bool` | `true` jika masih ada halaman berikutnya |
| 6 | `generated_at_ms` | `int64` | Waktu UTC milidetik saat paket dibuat |
| 7 | `changes` | `repeated DownlinkChange` | Daftar perubahan berurutan menurut `change_seq` |

**Isi `DownlinkChange`:**
- `change_seq` (`int64`, mulai `1`)
- `operation` (`enum ChangeOperation`: `CHANGE_OP_UPSERT = 1`, `CHANGE_OP_DELETE = 2` sebagai *tombstone*)
- `oneof entity`:
  1. `ProductChange`: `product_id` (16 byte), `sku` (`string`), `name` (`string`), `active` (`bool`). **Secara struktural tidak memiliki** `attributes`, `unit_cost`, maupun `avg_cost`.
  2. `BarcodeChange`: `code` (`string`), `product_id` (16 byte).
  3. `PriceChange`: `product_id` (16 byte), `valid_from_ms` (`int64`), `valid_to_ms` (`optional int64`), `amount_rp` (`int64`, `>= 0`).
  4. `UserChange`: `user_id` (16 byte), `name` (`string`), `pin_hash` (`string`), `active` (`bool`).
  5. `RoleChange`: `user_id` (16 byte), `role` (`enum UserRole`: `cashier`, `supervisor`, `manager`, `owner`), `store_id` (`bytes`, kosong = semua toko).

Catatan `app_user.pin_hash`: di server kolom ini boleh `NULL`, sedangkan di SQLite lokal `TEXT NOT NULL`. Untuk `pin_hash` kosong/`NULL` di server, pengguna tetap dikirim dengan `pin_hash = ""` hanya jika `active = false`, atau **dilewati/ditolak login offline** oleh `ata-core` (tidak pernah dianggap cocok).

### 2. Mekanisme `cursor` Perubahan di PostgreSQL 19 (Tanpa Melewatkan Baris)
Masalah `BIGSERIAL` / `SEQUENCE` biasa atau `now()`: jika Transaksi A mendapat `seq = 100` dan Transaksi B mendapat `seq = 101`, lalu B commit duluan, kasir yang meminta `> 99` akan menerima `101` dan menaikkan `sync_cursor = 101`. Saat A commit belakangan, baris `100` **terlewat selamanya**.

**Perbandingan dua pilihan desain:**
| Pilihan | Cara kerja | Untung | Rugi |
|---|---|---|---|
| **A (Saran)** | Counter ter-serialisasi per tenant (`sync_tenant_cursor`) dikunci `FOR UPDATE` dalam transaksi mutasi data induk + tabel append-only `sync_change_log` | `cursor` tetap **satu `i64`/`bigint`** (cocok langsung dengan `device_state.sync_cursor` di SQLite); mustahil out-of-order; rollback tidak meninggalkan celah; mudah diaudit & diuji | Mutasi data induk dalam satu tenant diserialisasi oleh 1 kunci baris (aman karena data induk bukan jalur panas tombol Bayar/penjualan) |
| **B** | Composite cursor `xid8` + `pg_current_snapshot()` (`xmin`, `xmax`, `xip_list`) | Tidak ada kunci baris per tenant untuk mutasi data induk paralel | `cursor` menjadi komposit (butuh perubahan skema `device_state.sync_cursor` di SQLite), query snapshot jauh lebih rumit dan rawan bug saat wraparound/pengujian |

**Aturan anti-deadlock untuk Pilihan A:**
Setiap mutasi data induk (`product`, `product_barcode`, `price`, `app_user`, `role_assignment`) yang ingin tercatat di `sync_change_log` memanggil satu jalur baku (`catat_perubahan_sync(...)`) yang mengunci baris `sync_tenant_cursor` milik `tenant_id` tersebut. Karena hanya data induk (bukan penjualan) yang menyentuh tabel ini, tidak ada benturan dengan jalur `POST /v1/commands`.

### 3. Migrasi Database Baru (`server/migrations/0006_sync_downlink.sql`)
Migrasi lama `0001–0005` **tidak diubah**. Migrasi baru menambah:
1. `ALTER TABLE product ADD COLUMN active boolean NOT NULL DEFAULT true;` (menyelaraskan penonaktifan produk dengan skema SQLite lokal).
2. Tabel `sync_tenant_cursor`:
   - `tenant_id uuid PRIMARY KEY REFERENCES tenant`
   - `last_seq bigint NOT NULL DEFAULT 0 CHECK (last_seq >= 0)`
   - RLS *fail-closed* (`ENABLE` + `FORCE ROW LEVEL SECURITY`, `tenant_id = current_setting('app.tenant_id')::uuid`).
   - Hak `ata_app`: `SELECT, INSERT, UPDATE (last_seq)`.
3. Tabel `sync_change_log` (append-only, **tidak pernah** menyimpan harga beli):
   - `tenant_id uuid NOT NULL REFERENCES tenant`
   - `change_seq bigint NOT NULL CHECK (change_seq > 0)`
   - `store_id uuid` (`NULL` = berlaku untuk semua toko tenant tersebut)
   - `entity_type text NOT NULL CHECK (entity_type IN ('product','barcode','price','user','role'))`
   - `operation text NOT NULL CHECK (operation IN ('upsert','delete'))`
   - `entity_key text NOT NULL` (kunci stabil entitas untuk pelacakan/audit)
   - `payload jsonb NOT NULL` (hanya kolom aman kasir; `CHECK` menolak keberadaan key `unit_cost` dan `avg_cost`)
   - `created_at timestamptz NOT NULL DEFAULT now()`
   - `PRIMARY KEY (tenant_id, change_seq)`
   - Indeks `(tenant_id, store_id, change_seq)` untuk query paginasi per toko
   - RLS *fail-closed* (`ENABLE` + `FORCE ROW LEVEL SECURITY`, `tenant_id = current_setting('app.tenant_id')::uuid`).
   - Hak `ata_app`: `SELECT, INSERT` saja (tanpa `UPDATE` dan tanpa `DELETE`).
4. Fungsi SQL pembantu `ata_next_sync_seq(p_tenant_id uuid)` dan/atau penulisan lewat helper Rust di `StorePg` yang selalu memakai `set_config('app.tenant_id', $1, true)` di awal transaksi.

Catatan untuk data lama (yang diimpor sebelum `0006`):
- Jika toko sudah memiliki baris `product`/`product_barcode`/`price` sebelum `0006` diterapkan, migrasi `0006` dapat melakukan *backfill* awal atau menyediakan fungsi `catat_perubahan_sync` saat mutasi baru (lihat **Pilihan 2** di bawah).

### 4. Penerapan Atomik di SQLite/SQLCipher Lokal (`ata-core`)
Fungsi baru di `crates/ata-core/src/sinkron_turun.rs` (misal `terapkan_paket_unduh`):
1. Verifikasi amplop `DownlinkEnvelope`:
   - `format_version == 1` (selain itu ditolak).
   - Hitung ulang `BLAKE3_derive_key("ata.downlink.v1", ...)` dan cocokkan dengan `payload_hash`.
   - Jika sumber paket adalah USB (atau `alg_suite != 0`), wajib lolos verifikasi tanda tangan lewat trait `PemverifikasiTandaTangan` (*fail-closed*: jika tidak ada pemverifikasi atau tanda tangan tidak valid, paket langsung ditolak).
2. Dekode `DownlinkPacket` dengan batas ukuran ketat (`<= 1 MiB` dan `<= 1.000` perubahan).
3. Buka transaksi `BEGIN IMMEDIATE` di SQLite/SQLCipher:
   - Baca `tenant_id`, `store_id`, `sync_cursor` dari `device_state`.
   - Pastikan `packet.tenant_id == device_state.tenant_id` dan `packet.store_id == device_state.store_id` (cegah paket lintas tenant/toko).
   - Cek cursor:
     - `from_cursor > sync_cursor`: tolak dengan error `CursorMelompat` (cursor tidak maju).
     - `next_cursor < sync_cursor`: kembalikan `StatusTerap::SudahDiterapkan` (idempoten, cursor tidak mundur).
     - `next_cursor == sync_cursor`: jika `changes` kosong, no-op aman; jika tidak kosong, tolak sebagai tidak konsisten.
   - Validasi dan terapkan setiap `DownlinkChange` secara berurutan:
     - `ProductChange`: `UPSERT` ke `product` (`active = 1/0`); `DELETE` (tombstone) menandai `active = 0` agar foreign key dari `sale_line`/`cart_line` sejarah tidak rusak.
     - `BarcodeChange`: `UPSERT` ke `barcode`; `DELETE` menghapus baris dari `barcode`.
     - `PriceChange`: validasi `amount_rp >= 0`, `valid_to_ms` jika ada wajib `>= valid_from_ms`; `UPSERT` ke `price`; `DELETE` menghapus entri `(product_id, valid_from)`.
     - `UserChange`: validasi tidak ada karakter kontrol; `UPSERT` ke `app_user` (saat update, **pertahankan** `failed_tries` dan `locked_until` lokal agar sinkronisasi tidak mereset kunci keamanan PIN salah!); `DELETE` menandai `active = 0`.
     - `RoleChange`: disimpan sesuai **Pilihan 3** di bawah.
   - Pastikan `change_seq` di dalam paket selalu naik ketat (`seq > prev_seq`) dan `<= next_cursor`.
   - Perbarui `UPDATE device_state SET sync_cursor = ?1 WHERE one = 1` **hanya tepat sebelum `COMMIT`**.
4. Jika ada satu error saja atau listrik mati sebelum commit, seluruh transaksi *rollback* otomatis dan `sync_cursor` tetap di nilai sebelumnya.

### 5. Penutupan `BUG-0007` dan `BUG-0010`
- **Menutup `BUG-0007` (anti-bocor harga beli):**
  - Jalur unduh server **hanya** membaca `sync_change_log` (yang memiliki `CHECK` menolak key `unit_cost`/`avg_cost`) serta memakai struct tanpa field harga beli (`ItemKatalogKasir` dan struct pesan unduh di `unduh.proto`).
  - Query unduh tidak pernah menyentuh `stock_movement`, `stock_balance`, atau `opening_stock_import`.
  - Diubah juga pada `StorePg::impor_produk_csv` agar setiap produk/barcode/harga baru/berubah ikut mencatat baris ke `sync_change_log` (tanpa menyertakan `opening_unit_cost` sama sekali!).
  - Ditambahkan tes otomatis yang mengisi `opening_unit_cost = 77777` (nilai unik), lalu memastikan byte Protobuf & JSON paket unduh maupun `sync_change_log` **tidak mengandung** `unit_cost`, `avg_cost`, maupun angka harga beli tersebut.
- **Menutup `BUG-0010` (paginasi cursor & batas ukuran):**
  - Endpoint unduh `GET /v1/sync/downlink` (menerima parameter `tenant_id`, `store_id`, `cursor`, `limit`) memakai paginasi berbasis `change_seq > $cursor ORDER BY change_seq ASC LIMIT $limit + 1` untuk menghitung `has_more` secara akurat.
  - Batas default: **200 perubahan per paket**.
  - Batas maksimum keras: **1.000 perubahan per paket** (permintaan `limit > 1.000` ditolak atau dibatasi; lihat validasi ketat: `limit == 0` atau `limit > 1000` ditolak `400 Bad Request`).
  - Batas ukuran paket terenkode Protobuf: **1 MiB**. Jika menambah baris berikutnya akan melewati 1 MiB, server menghentikan halaman di baris sebelumnya dan mengirim `has_more = true` (kecuali 1 baris tunggal > 1 MiB yang dianggap rusak).
  - `StorePg::ambil_katalog_kasir` juga dilengkapi versi berpaginasi `ambil_katalog_kasir_halaman(tenant_id, store_id, after_sku, limit)` agar tidak menarik puluhan ribu SKU dalam satu `Vec` raksasa.

*Catatan keamanan jujur:* Sama seperti `POST /v1/commands` (`BUG-0002`), autentikasi perangkat (mTLS / tanda tangan Ed25519 per request HTTP) dijadwalkan pada tugas `5.5`. Selama `5.5` belum dikerjakan, risiko belum adanya autentikasi HTTP perangkat pada `GET /v1/sync/downlink` akan dicatat jujur di laporan adversarial & `docs/BUG.md`.

### 6. Library / Crate Rust Baru
- **Usulan: Tidak menambah crate baru sama sekali (0 dependency baru, `Cargo.lock` tidak berubah).**
  - Protobuf: `prost` + `prost-build` (`=0.14.6`) sudah ada di `ata-core` & `ata-server`.
  - Hash: `blake3` (`=1.8.9`, pure Rust) sudah ada di `ata-core` & `ata-server`.
  - Database lokal: `rusqlite` (`=0.44.0`, SQLCipher) sudah ada di `ata-core`.
  - Server HTTP/DB/Ed25519: `axum` (`=0.8.9`), `tokio-postgres` (`=0.7.18`), `aws-lc-rs` (`=1.20.0`) sudah ada di `ata-server`.
  - Di `ata-core`, verifikasi tanda tangan Ed25519 paket USB memakai trait `PemverifikasiTandaTangan` yang diinjeksi pemanggil (server/platform/tes), sehingga tidak perlu menambahkan `aws-lc-rs` (dependensi C/CMake) ke `ata-core` dan tidak berisiko mematahkan build Android.

## Pilihan yang Perlu Diputuskan Pemilik
1. **Mekanisme `cursor` di PostgreSQL 19:**
   - **A (Saran):** Counter ter-serialisasi per tenant (`sync_tenant_cursor` + `sync_change_log`), `cursor` tetap satu `i64`/`bigint` (cocok langsung dengan `device_state.sync_cursor`).
   - **B:** Composite cursor `xid8` + `pg_current_snapshot()` (tanpa kunci baris, tapi butuh perubahan tipe `sync_cursor` di SQLite dan query lebih rumit).
2. **Data induk lama yang sudah ada sebelum migrasi `0006`:**
   - **A (Saran):** Saat `0006` dijalankan, lakukan *backfill* otomatis produk/barcode/harga/pengguna/peran yang sudah ada ke `sync_change_log` (dalam satu blok migrasi per tenant) agar perangkat yang mulai dari `cursor = 0` langsung mendapat seluruh data toko yang sudah ada.
   - **B:** Tidak melakukan *backfill* di migrasi (hanya perubahan baru setelah `0006` yang masuk log; data lama diunduh lewat endpoint snapshot terpisah nanti).
3. **Penyimpanan peran (`role_assignment`) di SQLite lokal:**
   - **A (Saran):** Tambah migrasi baru `crates/ata-core/migrations/0004_role_assignment.sql` (tabel lokal `role_assignment`), lalu turunkan kolom `app_user.role` secara deterministik (`owner > manager > supervisor > cashier`, hanya untuk toko ini atau `store_id = ''`) setiap kali ada `RoleChange`.
   - **B:** Tanpa migrasi SQLite baru; hanya menyimpan satu `role` langsung di `app_user` (lebih sederhana, tetapi pencabutan salah satu dari banyak peran tidak akurat).
4. **Verifikasi tanda tangan Ed25519 paket USB di `ata-core`:**
   - **A (Saran):** Memakai trait `PemverifikasiTandaTangan` (*fail-closed*) tanpa menambah crate baru ke `ata-core`. Implementasi konkret Ed25519 di `ata-server` memakai `aws-lc-rs = "=1.20.0"` yang sudah ada.
   - **B:** Tambah langsung `aws-lc-rs = "=1.20.0"` ke `ata-core` (perlu verifikasi ulang build silang Android di CI).

## Untung Rugi
- **Pilihan 1A** menjamin nol data terlewat dengan kode paling sederhana dan langsung cocok dengan kolom `device_state.sync_cursor` yang sudah ada.
- **Pilihan 2A** memastikan toko yang sudah pernah mengimpor CSV di tugas `3.4` tidak kehilangan katalog saat pertama kali melakukan sinkronisasi di tugas `4.1`.
- **Pilihan 3A** menjaga pencabutan/perubahan peran multi-toko tetap akurat tanpa mengubah migrasi lokal `0001–0003`.
- **Pilihan 4A** menjaga `Cargo.lock` bersih dan mencegah risiko gagal build Android akibat kompilasi C `aws-lc-sys`.

## Rencana Tes & Penilaian Adversarial (`ADR-0018`)
Jika disetujui, setelah implementasi akan diuji 6 area wajib di GitHub Actions CI (`./gate.sh penuh` + `pg-tests`):
1. **Keamanan:** anti-bocor `unit_cost`/`avg_cost` (tutup `BUG-0007`), tanda tangan USB salah/hilang ditolak (*fail-closed*), `format_version` asing ditolak, RLS `ata_app` *fail-closed*.
2. **Kondisi balap / paralel:** dua transaksi mutasi data induk paralel (termasuk yang pertama sengaja ditahan lalu commit terlambat) tidak membuat baris terlewat oleh cursor.
3. **Masukan rusak / ekstrem:** byte Protobuf terpotong/rusak, `amount_rp < 0`, `valid_to < valid_from`, `from_cursor > sync_cursor`, `change_seq` tidak naik, `limit = 0` atau `limit > 1000`, paket lintas tenant/toko, karakter kontrol, nilai `i64::MAX`.
4. **Isolasi tenant:** tenant A tidak pernah menerima baris `sync_change_log` atau `sync_tenant_cursor` milik tenant B.
5. **Batas memori & beban:** paginasi katalog besar (banyak halaman beruntun dengan `has_more`), batas 1.000 item dan batas 1 MiB per paket (tutup `BUG-0010`), dan `ambil_katalog_kasir_halaman`.
6. **Hal yang belum teruji:** dicatat jujur (misalnya autentikasi mTLS/tanda tangan HTTP per perangkat yang ditunda ke `5.5`, build Android asli, serta uji beban 50.000 SKU penuh).
