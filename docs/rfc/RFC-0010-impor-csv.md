# RFC-0010: Rincian Impor CSV Produk dan Stok Awal (Bagian 4.4 / Tugas 3.4)

- **Status:** Diterima (dicatat di `ADR-0019`)
- **Tanggal:** 2026-12-26
- **Terkait:** `docs/ROADMAP.md` tugas `3.4`, `docs/Rancangan_Ata_revisi.md` bagian 4, 5, 9, 10, 10.1, `docs/Rancangan_Ata_akuntansi.md` bagian 4 dan 7, `docs/adr/ADR-0014-postgresql-19-dan-skema-server.md`, `docs/adr/ADR-0017-daftar-perangkat.md`

## Masalah
Tugas `3.4` ("Impor CSV") merujuk `rancangan 4.4` yang belum ada di `docs/Rancangan_Ata_revisi.md`. Sebelum menulis kode, diperlukan kesepakatan tertulis mengenai:
1. Format kolom CSV produk, barcode, harga jual, stok awal, dan harga beli (`Rancangan_Ata_akuntansi.md` bagian 7).
2. Aturan validasi, penolakan baris rusak beserta nomor barisnya, dan pencegahan CSV injection / batas memori.
3. Sifat transaksi: atomik penuh vs parsial.
4. Idempotensi saat file CSV yang sama diimpor ulang.
5. Pemisahan harga beli agar **tidak pernah** dikirim ke HP kasir.
6. Antarmuka eksekusi (fungsi internal/CLI tanpa membuka endpoint HTTP tanpa login).
7. Kebutuhan migrasi database baru dan library/crate Rust baru (jika ada).

## Rancangan yang Diusulkan

### 1. Format Kolom CSV
- Encoding: UTF-8 valid (BOM UTF-8 di awal file ditolak).
- Pemisah kolom: koma (`,`), kutip ganda (`"`) sesuai RFC 4180, akhir baris `\n` atau `\r\n`.
- Baris pertama **wajib** berupa header persis:
  `sku,name,barcode,price_rp,opening_qty,opening_unit_cost`
- Penomoran baris mengikuti editor teks/spreadsheet: header = baris `1`, baris data pertama = baris `2`.
- Rincian kolom:
  | Kolom | Wajib? | Aturan | Penyimpanan DB |
  |---|---|---|---|
  | `sku` | Ya | Trim spasi tepi, tidak kosong, maks 64 char, tanpa karakter kontrol, tidak boleh diawali karakter formula (`=`, `+`, `-`, `@`, `\t`, `\r`) | `product.sku` |
  | `name` | Ya | Trim spasi tepi, tidak kosong, maks 200 char, tanpa karakter kontrol, tidak boleh diawali karakter formula | `product.name` |
  | `barcode` | Opsional | Jika diisi: maks 64 char, tanpa karakter kontrol, tidak boleh diawali karakter formula | `product_barcode.code` |
  | `price_rp` | Ya | Bilangan bulat rupiah `>= 0` (tanpa titik/koma/prefix `Rp`), masuk `i64` | `price.amount` (`bigint`) |
  | `opening_qty` | Opsional | Kosong = `0`; jika diisi: bilangan `>= 0` maks 3 angka desimal (diparsing **tanpa float** ke `qty_milli: i64`) | `stock_movement.qty_delta`, `stock_balance.on_hand` (`numeric(18,3)`) |
  | `opening_unit_cost` | Opsional* | Kosong = `NULL` ("modal belum diisi" sesuai akuntansi bagian 4); jika diisi: bilangan `>= 0` maks 4 angka desimal (diparsing **tanpa float** ke skala 10.000 `i64` / teks kanonik) | `stock_movement.unit_cost`, `stock_balance.avg_cost` (`numeric(18,4)`) |

### 2. Batas Keamanan & Memori
- Maks ukuran file CSV: **16 MiB**.
- Maks jumlah baris data: **50.000 baris**.
- Maks panjang satu baris mentah: **4.096 byte**.
- Semua baris divalidasi terlebih dahulu; setiap baris rusak mencatat `(nomor_baris, alasan)`.
- Duplikat `sku` atau `barcode` di dalam file yang sama ditolak beserta nomor barisnya.

### 3. Sifat Atomik & Idempotensi Impor Ulang
- **Atomik penuh (*all-or-nothing*):** Jika ada satu saja baris rusak (validasi atau konflik DB seperti `barcode` sudah dipakai `sku` lain), seluruh transaksi di-`ROLLBACK` dan semua error baris dikembalikan.
- Semua operasi memakai peran `ata_app` dan `set_config('app.tenant_id', $1, true)` di awal transaksi (*fail-closed*, Pilihan A).
- **Idempotensi:**
  - `product (tenant_id, sku)`: *insert* jika baru, *no-op* / perbarui `name` jika berbeda (opsi ditentukan di bawah).
  - `product_barcode (tenant_id, code)`: *no-op* jika mengarah ke `product_id` yang sama; **tolak dengan nomor baris** jika sudah dipakai `sku` berbeda.
  - `price (tenant_id, store_id, product_id)`: jika harga aktif saat ini sama dengan `price_rp` → *no-op*. Jika berbeda → tutup `recorded_at` harga lama (memakai hak `UPDATE (recorded_at)`) dan sisipkan baris baru.
  - **Stok awal:** dicatat memakai `reason = 'receive'` pada `stock_movement` (tanpa mengubah CHECK constraint di `0001_skema_inti.sql`) dan dijaga oleh tabel pelacak baru `opening_stock_import` di migrasi **`server/migrations/0005_product_import.sql`** (`PRIMARY KEY (tenant_id, store_id, product_id)`). Jika stok awal untuk `(tenant_id, store_id, product_id)` sudah pernah diimpor, impor ulang **tidak menggandakan** `stock_movement` maupun `stock_balance`.
  - Event `outbox` `opening_stock_recorded` ditulis satu kali saat stok awal pertama kali masuk (dibaca nanti oleh pekerja jurnal `4B.2` dengan peran `ata_outbox`, **bukan** oleh perangkat kasir).

### 4. Pemisahan Harga Beli (Anti-Bocor ke HP Kasir)
- `opening_unit_cost` hanya ditulis ke `stock_movement.unit_cost`, `stock_balance.avg_cost`, `opening_stock_import.unit_cost`, dan payload `outbox` internal akuntansi.
- **Tidak pernah** ditulis ke `product.attributes` maupun tabel `price`.
- Helper baca katalog kasir (`StorePg::ambil_katalog_kasir`) memakai struct `ItemKatalogKasir` yang **secara struktural tidak memiliki field harga beli**.

### 5. Migrasi Baru `server/migrations/0005_product_import.sql`
Migrasi lama `0001–0004` **tidak diubah**. Menambah satu tabel ber-tenant dengan RLS *fail-closed*:
- `opening_stock_import` (`tenant_id`, `store_id`, `product_id`, `business_date`, `movement_id`, `source_id`, `qty numeric(18,3)`, `unit_cost numeric(18,4)`, `imported_by uuid`, `imported_at timestamptz`)
- `PRIMARY KEY (tenant_id, store_id, product_id)`
- Hak `ata_app`: `SELECT, INSERT` saja (tanpa `UPDATE` dan tanpa `DELETE`).

### 6. Library / Crate Rust Baru
- **Usulan (Saran): Tidak menambah crate baru sama sekali (0 dependency baru).**
  Parser CSV RFC 4180 ketat ditulis langsung dengan Rust murni di `crates/ata-server/src/csv_import.rs` agar tidak mengubah `Cargo.lock`, bebas float/unwrap/panic, dan menerapkan batas panjang baris/jumlah baris langsung saat membaca.

## Pilihan yang Perlu Diputuskan Pemilik
1. **Sifat impor saat ada baris rusak:**
   - **A (Saran):** Atomik penuh (satu baris rusak → seluruh file ditolak, daftar semua baris rusak dikembalikan).
   - **B:** Parsial (baris valid disimpan, baris rusak dilewati dan dilaporkan).
2. **`opening_unit_cost` saat `opening_qty > 0`:**
   - **A (Saran):** Boleh kosong (`NULL`, dicatat sebagai "modal belum diisi" sesuai `Rancangan_Ata_akuntansi.md` bagian 4), sehingga pemilik tetap bisa mulai berjualan dan melengkapi modal nanti.
   - **B:** Wajib diisi (`>= 0`) bila `opening_qty > 0`.
3. **Antarmuka eksekusi impor CSV (tanpa endpoint HTTP tanpa login):**
   - **A (Saran):** Fungsi internal `StorePg::impor_produk_csv` + binary CLI `ata-import-csv` (menggunakan `ATA_DATABASE_URL` peran `ata_app`, `--tenant-id`, `--store-id`, `--imported-by`, `--business-date`, `--file`).
   - **B:** Fungsi internal `StorePg::impor_produk_csv` saja (tanpa CLI dulu, diuji lewat tes integrasi).
4. **Parser CSV:**
   - **A (Saran):** Tanpa crate baru (parser Rust murni ketat ~150 baris di `crates/ata-server/src/csv_import.rs`).
   - **B:** Tambah crate `csv` (pihak ketiga; versi dikunci di `Cargo.toml` dan `Cargo.lock`).

## Untung Rugi
- **Atomik penuh (1A)** mencegah data katalog setengah masuk yang membingungkan pemilik toko.
- **`opening_unit_cost` boleh kosong (2A)** sesuai `Rancangan_Ata_akuntansi.md` bagian 4 agar tidak memaksa pemilik menebak modal nol atau menghentikan persiapan toko.
- **Tanpa endpoint HTTP (3A)** menjaga permukaan serangan tetap minimal (konsisten dengan `ADR-0017`).
- **Tanpa crate baru (4A)** menjaga audit keamanan dan `cargo-deny` tetap ramping.
