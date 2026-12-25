# Rancangan Teknis MVP: Sinkronisasi, Data Kasir, dan Batas UI

Draf 25 Desember 2026 · pelengkap "Rancangan POS revisi.md" · belum ada kode aplikasi

## 1. Model TLA+ sinkronisasi

Berkas: `Sinkronisasi.tla` dan `Sinkronisasi.cfg`.

**Dimodelkan:** satu kasir, kirim ulang, kiriman ganda dan tidak berurutan, hub mati, satu perintah rusak yang dilewati operator, backup dan pemulihan pusat (sampai 2 kali), 4 perintah.

| Sifat | Arti | Hasil TLC |
|---|---|---|
| `AtMostOnce` | tidak ada perintah tercatat dua kali | lolos |
| `InOrder` | pusat hanya maju berurutan | lolos |
| `NoLoss` | tiap perintah ada di kasir atau di pusat | lolos dengan `SafePrune = TRUE` |
| `EventuallyAll` | semua akhirnya sampai, jika jaringan tidak gagal selamanya | lolos |

**Temuan:** dengan `SafePrune = FALSE` (antrean dihapus begitu dikonfirmasi), `NoLoss` dilanggar setelah pusat dipulihkan dari backup. Karena itu balasan pusat membawa dua angka (lihat 2.4).

**Belum dimodelkan:** beberapa perangkat, pemulihan perangkat dan `draining`, kuota stok, pembayaran terpisah, pengarsipan, dan pemeriksaan hash.

## 2. Format kiriman kasir ke pusat

### 2.1 Bentuk satu perintah

| Bagian | Isi |
|---|---|
| `header` | byte Protobuf (kolom di bawah) |
| `body` | byte Protobuf sesuai jenis perintah |
| `prev_hash` | 32 byte |
| `hash` | 32 byte |

| No | Kolom header | Tipe |
|---|---|---|
| 1 | `format_version` | uint32, mulai 1 |
| 2, 3, 4 | `tenant_id`, `store_id`, `device_id` | 16 byte |
| 5 | `device_seq` | uint64, mulai 1 |
| 6 | `command_id` | UUIDv7, 16 byte |
| 7 | `command_type` | enum |
| 8 | `occurred_at_ms` | int64, UTC |
| 9 | `business_date` | `YYYYMMDD` |
| 10 | `catalog_version` | uint64 |
| 11 | `actor_user_id` | 16 byte |

### 2.2 Cara hash

```
awal  = BLAKE3_derive_key("pos.genesis.v1", tenant_id || device_id)
hash  = BLAKE3_derive_key("pos.chain.v1",
          prev_hash || panjang(header) || header || panjang(body) || body)
panjang = 4 byte little-endian
```

- Byte dibuat **sekali** oleh `ata-core`, disimpan, lalu dikirim persis sama. Tidak pernah disusun ulang, sehingga tidak bergantung pada urutan kolom saat serialisasi.
- Nomor kolom Protobuf tidak pernah dipakai ulang. Perubahan arti memakai `format_version` baru.
- Pusat menerima semua versi yang pernah dirilis.
- Uang: int64 rupiah. Jumlah barang: int64 perseribu (`qty_milli`).

### 2.3 Jenis perintah

| Jenis | Isi utama | MVP |
|---|---|---|
| `SESSION_OPEN` | `session_id`, modal awal | ya |
| `SALE_COMPLETE` | `sale_id`, nomor struk, baris (barang, jumlah, harga, diskon, pajak), pembayaran, total | ya (tunai) |
| `CASH_MOVE` | `session_id`, nilai, kategori, alasan | ya |
| `SESSION_CLOSE` | uang dihitung, selisih, uang yang disetor | ya |
| `CHECKPOINT` | isi checkpoint dan tanda tangan | ya |
| `PAYMENT_RECORD`, `PAYMENT_STATUS` | pembayaran non-tunai sebelum penjualan selesai | pilot |
| `SALE_RETURN`, `SALE_VOID` | rujukan asal, persetujuan | pilot |
| `PRICE_OVERRIDE_SET`, `PRICE_OVERRIDE_REVOKE` | harga darurat | pilot |

Keranjang yang belum dibayar tidak dikirim.

### 2.4 Balasan pusat

Tiap balasan memuat `status`, `last_seq` (sudah tercatat), dan `durable_seq` (sudah masuk salinan yang dipakai untuk pemulihan).

| Status | Tindakan kasir |
|---|---|
| `ACCEPTED`, `DUPLICATE` | tandai terkirim |
| `GAP` | kirim lagi mulai `last_seq + 1` |
| `HASH_MISMATCH`, `QUARANTINED` | tahan, tampilkan peringatan; penjualan tetap jalan |
| `DEVICE_REJECTED` | minta daftar ulang; data lokal disimpan |
| `UNSUPPORTED_VERSION` | tahan sampai pusat diperbarui |

- Byte perintah boleh dibuang dari antrean hanya jika `device_seq ≤ durable_seq`.
- Jika `last_seq` dari pusat **turun**, pusat baru dipulihkan: kasir mengirim ulang mulai `last_seq + 1`.
- Konfirmasi dari hub tidak pernah menjadi alasan menghapus.

### 2.5 Arah turun (pusat ke kasir)

Kasir meminta perubahan sejak `cursor` terakhir: produk, barcode, harga, pengguna, peran, dan penanda hapus. Satu paket diterapkan dalam satu transaksi, lalu `cursor` dimajukan. Format yang sama, bertanda tangan, dipakai untuk paket USB.

## 3. Skema SQLite di kasir

Pengaturan: `journal_mode=WAL`, `synchronous=FULL`, `foreign_keys=ON`, dan enkripsi SQLCipher. ID berupa BLOB 16 byte, waktu berupa milidetik UTC.

```sql
CREATE TABLE device_state (
  one          INTEGER PRIMARY KEY CHECK (one = 1),
  tenant_id    BLOB NOT NULL,
  store_id     BLOB NOT NULL,
  device_id    BLOB NOT NULL,
  device_code  TEXT NOT NULL,
  next_seq     INTEGER NOT NULL,
  head_hash    BLOB NOT NULL,
  sent_seq     INTEGER NOT NULL DEFAULT 0,
  durable_seq  INTEGER NOT NULL DEFAULT 0,
  sync_cursor  INTEGER NOT NULL DEFAULT 0
) STRICT;

-- jurnal sekaligus antrean kirim
CREATE TABLE command (
  device_seq   INTEGER PRIMARY KEY,
  command_id   BLOB NOT NULL UNIQUE,
  header       BLOB NOT NULL,
  body         BLOB NOT NULL,
  prev_hash    BLOB NOT NULL,
  hash         BLOB NOT NULL
) STRICT;

CREATE TRIGGER command_no_update BEFORE UPDATE ON command
BEGIN SELECT RAISE(ABORT, 'command tidak boleh diubah'); END;

CREATE TABLE product (
  product_id BLOB PRIMARY KEY,
  sku        TEXT NOT NULL,
  name       TEXT NOT NULL,
  active     INTEGER NOT NULL DEFAULT 1
) STRICT;
CREATE INDEX product_name ON product (name COLLATE NOCASE);

CREATE TABLE barcode (
  code       TEXT PRIMARY KEY,
  product_id BLOB NOT NULL REFERENCES product
) STRICT;

CREATE TABLE price (
  product_id BLOB NOT NULL REFERENCES product,
  valid_from INTEGER NOT NULL,
  valid_to   INTEGER,
  amount     INTEGER NOT NULL CHECK (amount >= 0),
  PRIMARY KEY (product_id, valid_from)
) STRICT;

CREATE TABLE app_user (
  user_id      BLOB PRIMARY KEY,
  name         TEXT NOT NULL,
  role         TEXT NOT NULL,
  pin_hash     TEXT NOT NULL,
  failed_tries INTEGER NOT NULL DEFAULT 0,
  locked_until INTEGER,
  active       INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE cash_session (
  session_id    BLOB PRIMARY KEY,
  business_date INTEGER NOT NULL,
  cashier_id    BLOB NOT NULL REFERENCES app_user,
  opened_at     INTEGER NOT NULL,
  opening_cash  INTEGER NOT NULL,
  closed_at      INTEGER,
  counted_cash   INTEGER,
  deposited_cash INTEGER
) STRICT;
CREATE UNIQUE INDEX one_open_session ON cash_session ((1))
  WHERE closed_at IS NULL;

-- keranjang disimpan agar selamat saat aplikasi mati
CREATE TABLE cart (
  cart_id  BLOB PRIMARY KEY,
  revision INTEGER NOT NULL,
  state    TEXT NOT NULL CHECK (state IN ('open','held','paid','dropped')),
  sale_id  BLOB NOT NULL UNIQUE
) STRICT;

CREATE TABLE cart_line (
  cart_id    BLOB NOT NULL REFERENCES cart,
  line_no    INTEGER NOT NULL,
  product_id BLOB NOT NULL REFERENCES product,
  qty_milli  INTEGER NOT NULL CHECK (qty_milli > 0),
  unit_price INTEGER NOT NULL,
  discount   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (cart_id, line_no)
) STRICT;

CREATE TABLE sale (
  sale_id    BLOB PRIMARY KEY,
  session_id BLOB NOT NULL REFERENCES cash_session,
  device_seq INTEGER NOT NULL UNIQUE,
  receipt_no TEXT NOT NULL UNIQUE,
  total      INTEGER NOT NULL,
  paid       INTEGER NOT NULL,
  change_due INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  CHECK (paid - change_due = total)
) STRICT;

CREATE TABLE sale_line (
  sale_id    BLOB NOT NULL REFERENCES sale,
  line_no    INTEGER NOT NULL,
  product_id BLOB NOT NULL,
  name       TEXT NOT NULL,
  qty_milli  INTEGER NOT NULL,
  unit_price INTEGER NOT NULL,
  discount   INTEGER NOT NULL,
  tax        INTEGER NOT NULL,
  PRIMARY KEY (sale_id, line_no)
) STRICT;

CREATE TABLE cash_movement (
  movement_id BLOB PRIMARY KEY,
  session_id  BLOB NOT NULL REFERENCES cash_session,
  amount      INTEGER NOT NULL,
  category    TEXT NOT NULL,
  reason      TEXT NOT NULL
) STRICT;

CREATE TABLE stock_local (
  product_id BLOB PRIMARY KEY,
  qty_milli  INTEGER NOT NULL
) STRICT;

CREATE TABLE print_job (
  job_id  BLOB PRIMARY KEY,
  sale_id BLOB NOT NULL REFERENCES sale,
  state   TEXT NOT NULL CHECK (state IN ('waiting','done','failed'))
) STRICT;

CREATE TABLE bug_report (
  fingerprint TEXT PRIMARY KEY,
  body        BLOB NOT NULL,
  hits        INTEGER NOT NULL
) STRICT;
```

**Satu transaksi Bayar** (`BEGIN IMMEDIATE`): cek `cart.revision`; tulis `sale`, `sale_line`, `stock_local`, `command`, `print_job`; majukan `next_seq` dan `head_hash`; ubah keranjang menjadi `paid`.

## 4. Batas antara UI dan `ata-core`

Bentuknya satu pintu: UI mengirim **perintah**, `ata-core` mengembalikan **keadaan** layar. UI tidak menghitung apa pun dan tidak membaca database.

```
dispatch(action) -> hasil: ViewState | UiError
subscribe(observer)        // perubahan dari latar belakang
```

### 4.1 Perintah

| Perintah | Masukan |
|---|---|
| `Login` / `Logout` | pengguna, PIN |
| `OpenSession` | modal awal |
| `Scan` | kode barcode |
| `Search` | teks, halaman |
| `AddItem` | produk, jumlah |
| `SetQty` / `RemoveLine` | baris, jumlah, revisi keranjang |
| `SetDiscount` | baris, nilai, revisi |
| `HoldCart` / `ResumeCart` / `DropCart` | keranjang |
| `Approve` | PIN supervisor, permintaan |
| `PayCash` | keranjang, revisi, uang diterima |
| `CashMove` | nilai, alasan |
| `CloseSession` | uang dihitung |
| `Reprint` / `PrintResult` | penjualan atau pekerjaan cetak, hasil |
| `SyncNow` | tidak ada |

### 4.2 Keadaan

| Bagian | Isi |
|---|---|
| `screen` | Masuk, Buka kasir, Jual, Bayar, Tutup kasir, Status sinkron |
| `cashier`, `session` | nama, peran, tanggal bisnis |
| `cart` | revisi, baris, subtotal, diskon, pajak, total (sudah dihitung) |
| `payment` | total, uang diterima, kembalian |
| `search` | satu halaman hasil |
| `sync` | online, jumlah belum terkirim, waktu terakhir |
| `alerts` | tingkat, kode, pesan |
| `print_queue` | struk yang menunggu dicetak |

### 4.3 Aturan

- `PayCash` yang diulang untuk keranjang yang sama mengembalikan penjualan yang sama, sehingga ketuk ganda tidak membuat dua struk.
- Perintah dengan revisi lama ditolak (`STALE_CART`).
- Uang dan jumlah selalu bilangan bulat.
- `UiError` berupa kode tetap; teks bahasa ada di UI.
- Platform menyediakan ke `ata-core`: penyimpanan kunci, jam, dan lokasi berkas. Printer dan pemindai dijalankan UI.
- Antarmuka ini berversi dan disambungkan lewat UniFFI atau binding per platform.

## 5. Yang masih terbuka

- Pajak: harga sudah atau belum termasuk pajak, dan aturan pembulatannya.
- Nilai `durable_seq`: ditentukan oleh cara backup pusat, harus dibuktikan lewat latihan pemulihan.
- Berapa lama byte perintah disimpan setelah boleh dibuang.
- Model TLA+ untuk hal yang tercantum belum dimodelkan.
