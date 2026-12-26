# Rancangan: POS dan Manajemen Toko

Draf revisi terpadu · 25 Desember 2026 · target performa dan ketahanan belum diuji

## 1. Ruang lingkup

Sistem melayani penjualan, stok, pembelian, dan laporan untuk toko ritel di Indonesia, sebagai layanan untuk banyak pemilik usaha (tenant). Kasir harus tetap bisa berjualan saat internet putus. Analitik dan AI adalah tambahan, bukan syarat agar kasir berjalan.

Keputusan dasar: skala rancangan 200.000 toko; PostgreSQL di pusat; SQLite di kasir; hub hanya menjalankan NATS; inti aplikasi (`ata-core`) dan layanan pusat ditulis dengan Rust (Tokio); UI kasir native per platform; pelatihan model prediksi memakai Python.

## 2. Beban rancangan (asumsi)

| Ukuran | Nilai |
|---|---|
| Pengguna terdaftar | 1 juta atau lebih |
| Toko aktif | 200.000 |
| Kasir per toko | 1–5 |
| Transaksi per toko per hari | rata-rata 200, batas atas 1.000 |
| Transaksi per hari | 40 juta |
| Rata-rata per detik (24 jam) | sekitar 460 |
| Target uji puncak | 20.000 transaksi per detik |
| Baris baru per hari (sekitar 18 per transaksi) | sekitar 720 juta |
| Data baru (4–10 KB per transaksi, dengan indeks) | 160–400 GB per hari, 58–146 TB per tahun, belum termasuk replika; **wajib diukur di tahap 1** |

Uji awal (PostgreSQL 16, 100.000 penjualan tunai, 5 barang per penjualan, data baru dimuat) menghasilkan sekitar **4,0 KB per penjualan** termasuk indeks dan outbox. Ini belum mencakup WAL, ruang kosong akibat pembaruan, QRIS, atau keranjang besar, jadi rentang sampai 10 KB dipakai untuk perencanaan.

## 3. Target layanan

| Ukuran | Target |
|---|---|
| Simpan transaksi di kasir (p99) | di bawah 20 ms, sudah tersimpan permanen |
| Cari barang dari barcode (p99) | di bawah 5 ms |
| Buka aplikasi setelah mati mendadak | di bawah 2 detik |
| Sinkronisasi ke pusat saat online | di bawah 1 menit |
| Penjualan tunai tanpa internet | minimal 5 tahun |
| Ketersediaan layanan pusat | 99,9% per bulan |
| Kehilangan data pusat maksimal (RPO) | 5 menit |
| Waktu pemulihan pusat (RTO) | 1 jam |

## 4. Arsitektur

| Lapisan | Teknologi | Tugas |
|---|---|---|
| Perangkat kasir | SQLite (WAL, `synchronous=FULL`) | penyimpanan lokal |
| Hub toko (toko multi-kasir) | NATS Server dengan JetStream (leaf node), `sync_interval: always` | sinkronisasi di LAN, antrean ke pusat |
| Sel pusat | aplikasi modular (API HTTPS) dan PostgreSQL 18 | buku besar resmi |
| Aliran kejadian | NATS JetStream | meneruskan outbox |
| Analitik | ClickHouse, diisi lewat CDC | laporan besar |
| Arsip | object storage (Parquet) | data lama |

Di kasir, transaksi dan antrean kirim (pola outbox) ditulis dalam satu transaksi database.

Penyimpanan hub: SSD dengan *power-loss protection* dan daya tahan tulis yang cukup; hindari eMMC. `sync_interval: always` diuji I/O-nya di pilot.

**Ditunda sampai terbukti perlu:** cache terpisah (Valkey), MQTT, Dataflow, Kubernetes, multi-region aktif-aktif, dan pencarian vektor.

### 4.1 Arsitektur sel

- Ada 4.096 shard logis berdasarkan tenant, dipetakan ke sel. Tiap sel punya PostgreSQL, antrean, dan aplikasi sendiri, sehingga kerusakan satu sel tidak menjatuhkan yang lain.
- Pada skala penuh mulai dari 32 sel: rata-rata 6.250 toko, 625 transaksi per detik saat uji puncak, dan sekitar 2–5 TB data 13 bulan per sel (belum termasuk replika), jika beban merata.
- MVP dan pilot cukup satu sel, tetapi `shard_id` sudah dipakai sejak awal.
- Layanan pusat kecil menyimpan direktori tenant → shard → sel dan identitas login. Layanan ini harus redundan. Perangkat menyimpan alamat selnya, sehingga tetap bisa mengirim saat direktori terganggu.
- Pemindahan shard: salin data, kejar perubahan, hentikan tulis sebentar, alihkan direktori, lalu verifikasi saldo.
- Tenant raksasa mendapat sel sendiri.

### 4.2 Multiplatform

Target kasir: Android (ponsel dan tablet), Windows, Linux, iOS, dan macOS. Web diperlakukan khusus.

- **Inti bersama:** `ata-core` (Rust) memuat aturan uang, stok, sinkronisasi, dan kriptografi, dipakai semua platform.
- **Antarmuka: native resmi tiap platform, setipis mungkin.** UI hanya menampilkan keadaan dan meneruskan aksi; harga, total, izin, stok, dan sinkronisasi diputuskan di `ata-core`.

| Platform | UI | Sambungan ke Rust |
|---|---|---|
| Android | Kotlin, Jetpack Compose | UniFFI |
| iOS dan macOS | Swift, SwiftUI (sebagian besar kode dipakai bersama) | UniFFI |
| Windows | C#, WinUI 3 | binding C# (misalnya `uniffi-bindgen-cs`, pihak ketiga; diuji dulu) |
| Linux | GTK 4 lewat `gtk4-rs` | langsung, sama-sama Rust |

- Antarmuka antara UI dan `ata-core` dibuat kecil dan berversi: perintah masuk, keadaan keluar. Uang dikirim sebagai bilangan bulat.
- Perilaku diuji sekali di `ata-core`; tiap UI cukup diuji tampilan dan alur utamanya.
- **Lapisan khusus per platform:** penyimpanan kunci (Android Keystore, Keychain/Secure Enclave, TPM di Windows dan Linux bila ada), printer, pemindai, EDC, dan pembaruan aplikasi. Perangkat tanpa pelindung kunci perangkat keras ditandai.
- **iOS:** proses latar belakang dibatasi sistem, jadi sinkronisasi diandalkan saat aplikasi terbuka. Distribusi lewat jalur Apple, dan printer atau EDC Bluetooth harus dicek kompatibilitasnya.
- **Urutan:** MVP satu platform dulu (usulan: Android), lalu Windows/Linux, lalu iOS/macOS.

**Perlakuan web:** untuk pemilik dan manajer (laporan, produk, harga, persetujuan) dan bersifat online. Jika dipakai sebagai kasir, hanya cadangan darurat: gangguan internet singkat, tunai saja, jumlah transaksi tertunda dibatasi, dan peringatan jelas. Web **tidak** ikut target offline 5 tahun dan tidak menyimpan kunci jangka panjang, harga pokok, atau data pelanggan.

**CI:** build Android, Windows, dan Linux di runner GitHub; iOS dan macOS butuh runner macOS, yang memakan jatah menit lebih besar pada repo privat, jadi dijalankan saat rilis atau tiap malam.

### 4.3 Pendaftaran perangkat

Pendaftaran perangkat kasir baru memakai kode daftar sekali pakai dan pembuktian kepemilikan kunci publik (**ADR-0017**).

1. **Pembuatan kode daftar:**
   - Dibuat dengan CSPRNG 128-bit untuk pasangan `(tenant_id, store_id)` beserta `device_code` yang dipesan (`device_code` tidak dipakai ulang sesuai bagian 6).
   - Database hanya menyimpan `code_hash` = `BLAKE3_derive_key("ata.enroll.code.v1", kode_raw)` (32 byte), bukan teks kode asli.
   - Masa berlaku default **15 menit** (batas aman 1 menit sampai 24 jam) dan dicek memakai jam PostgreSQL (`expires_at > now()`).
   - Sebelum layanan autentikasi pemilik/admin tersedia, pembuatan kode dijalankan lewat fungsi internal server (tidak dibuka sebagai endpoint HTTP tanpa login).
2. **Penukaran kode (`POST /v1/devices/enroll`):**
   - Perangkat membuat pasangan kunci **Ed25519** sendiri; kunci privat tidak pernah dikirim ke server (bagian 13.3).
   - Perangkat mengirim `tenant_id`, `enrollment_code`, `public_key` (32 byte Ed25519), dan `proof_signature` (64 byte tanda tangan Ed25519 atas `BLAKE3`/pesan baku berdomain `"ata.enroll.pop.v1"` yang memuat `tenant_id`, `code_hash`, dan `public_key`).
   - Dalam satu transaksi database dengan peran `ata_app` dan `set_config('app.tenant_id', $1, true)` (*fail-closed*), server mengunci baris kode (`FOR UPDATE`), memastikan belum dipakai (`used_at IS NULL`), belum dicabut (`revoked_at IS NULL`), belum kedaluwarsa (`expires_at > now()`), memverifikasi tanda tangan Ed25519, membuat baris `device` baru (`status = 'active'`, `last_seq = 0`, `last_hash = NULL`), lalu mengisi `used_at = now()` dan `used_by_device_id`.
   - Kode yang sudah dipakai (berurutan maupun serentak) ditolak dengan `409 Conflict`.
3. **Status perangkat:**
   - `active`: boleh mengirim perintah ke `/v1/commands`.
   - `draining`: hanya untuk pemulihan dari backup (bagian 6). Sampai model TLA+ `draining` selesai (tugas `5.1`), `/v1/commands` tetap menolak `draining` dengan `DEVICE_REJECTED`.
   - `revoked` dan `lost`: status akhir, tidak kembali ke `active`; semua perintah ditolak dengan `DEVICE_REJECTED`.

### 4.4 Impor CSV produk dan stok awal

Impor katalog awal dan stok awal mengikuti **ADR-0019** serta `docs/Rancangan_Ata_akuntansi.md` bagian 4 dan 7.

1. **Format baku (RFC 4180, UTF-8 tanpa BOM):**
   - Header baris pertama (`1`) wajib persis: `sku,name,barcode,price_rp,opening_qty,opening_unit_cost`.
   - Nomor baris dihitung mulai dari `1` (header) dan `2` (baris data pertama).
   - `price_rp`: bilangan bulat rupiah `i64 >= 0` (tanpa desimal/pemisah ribuan).
   - `opening_qty`: opsional (kosong = `0`), maks 3 desimal, diparsing tanpa float ke `qty_milli: i64` (`numeric(18,3)`).
   - `opening_unit_cost`: opsional (kosong = `NULL`, "modal belum diisi" sesuai akuntansi bagian 4), maks 4 desimal, diparsing tanpa float ke skala `10.000` (`i64`, disimpan `numeric(18,4)`).
2. **Validasi, keamanan, dan batas memori:**
   - Batas: ukuran file maks **16 MiB**, maks **50.000 baris data**, maks **4.096 byte** per baris mentah.
   - Baris rusak, kolom kurang/lebih, karakter kontrol, potensi CSV formula injection (awalan `=`, `+`, `-`, `@`, tab, CR pada `sku`/`name`/`barcode`), angka negatif/overflow, serta duplikat `sku` atau `barcode` dalam file ditolak beserta nomor barisnya.
3. **Atomik penuh dan idempoten:**
   - Satu baris rusak atau konflik database (`barcode` sudah dipakai `sku` berbeda) membatalkan seluruh transaksi (*all-or-nothing*).
   - Memakai peran `ata_app` dan `set_config('app.tenant_id', $1, true)` (*fail-closed*).
   - Stok awal dicatat dengan `reason = 'receive'` pada `stock_movement` dan dijaga oleh tabel `opening_stock_import` (`0005_product_import.sql`, `PRIMARY KEY (tenant_id, store_id, product_id)`), sehingga impor ulang tidak pernah menggandakan stok awal.
   - Event `outbox` `opening_stock_recorded` ditulis sekali saat stok awal pertama kali masuk (hanya untuk pekerja akuntansi internal peran `ata_outbox`).
4. **Pemisahan harga beli & antarmuka:**
   - `opening_unit_cost` hanya ditulis ke `stock_movement.unit_cost`, `stock_balance.avg_cost`, `opening_stock_import.unit_cost`, dan payload `outbox` internal akuntansi — **tidak pernah** dikirim ke HP kasir atau ditulis ke `product.attributes`/`price`.
   - Tidak ada endpoint HTTP impor tanpa login; impor dijalankan melalui fungsi internal `StorePg::impor_produk_csv` dan CLI `ata-import-csv`.

## 5. Data dan konsistensi

- Tiap kejadian punya ID unik (UUIDv7) sebagai kunci idempotensi.
- Stok, uang, dan poin dicatat sebagai mutasi yang hanya bisa ditambah. Saldo adalah turunan yang bisa dihitung ulang.
- Harga menyimpan kapan berlaku di toko dan kapan dicatat sistem. Struk menyimpan harga saat transaksi.
- Voucher, poin, dan promosi berkuota hanya bisa ditukar saat online.
- Penjualan offline tidak ditolak di pusat. Jika stok menjadi minus, sistem membuat tugas pemeriksaan.
- Barang langka memakai kuota per perangkat. Kuota milik perangkat yang belum tersambung tidak boleh dibagikan ulang.
- Data pelanggan disimpan terpisah. Isi transaksi yang di-hash hanya memuat ID rujukannya.

### 5.1 Penggabungan data

| Data | Cara |
|---|---|
| Penjualan dan mutasi stok | himpunan yang hanya bertambah (G-Set) |
| Keranjang atau pesanan meja bersama | OR-Set, jumlah barang pakai PN-Counter |
| Nama dan deskripsi produk | LWW per kolom dengan Hybrid Logical Clock, riwayat disimpan |
| Harga pusat | hanya pusat yang menulis, berversi |
| Harga darurat toko | catatan terpisah oleh manajer (lihat 5.2) |
| Stok langka, voucher, poin | kuota atau konfirmasi pusat |

### 5.2 Harga darurat saat offline

Manajer boleh membuat harga darurat di perangkat kasir. Catatan disebarkan ke kasir lain lewat NATS di hub. Catatan ini hanya berlaku di toko itu, punya masa berlaku dan nama pembuat, dan tidak mengubah harga pusat. Saat tersambung, catatan dikirim ke pusat untuk ditinjau dan bisa diakhiri oleh pemilik (`revoked_at`, `revoked_by`).

## 6. Sinkronisasi dan nomor

- **`device_seq`:** nomor urut per perangkat untuk semua perintah, dikirim berurutan. Pusat menyimpan `last_seq` secara permanen.
- **Kiriman ulang:** nomor yang sudah ada dengan hash sama dibalas dengan hasil lama. Hash berbeda ditahan untuk diperiksa. Nomor lama yang sudah tidak ada di log juga ditahan.
- **Celah nomor:** kiriman yang melompati nomor urut ditahan sampai bagian yang hilang tiba atau manajer menyatakannya hilang.
- **Pulih dari backup:** perangkat hasil pemulihan **wajib mendapat `device_id` baru**, karena nomor urutnya bisa mundur. Antrean yang belum terkirim dikirim apa adanya dengan `device_id` lama. Perangkat lama diberi status `draining`: hanya menerima nomor lanjutan yang rantai hash-nya tersambung, sampai `drain_until`, lalu menjadi `revoked`. Perangkat yang dicuri tidak memakai `draining`; kirimannya diperiksa manual.
- **Nomor struk:** `kode toko - kode perangkat - tanggal - urutan`. Perangkat membuatnya sendiri, sehingga tetap unik saat hub mati. Kode perangkat tidak dipakai ulang.
- **Toko tanpa hub:** perangkat mengirim langsung ke pusat lewat HTTPS.
- **Antrean hub:** stream tidak boleh membuang data karena umur. Jika penuh, NATS menolak pesan baru (`DiscardNew`). Kasir tetap menyimpan di SQLite dan menampilkan peringatan; tombol Bayar tidak boleh gagal karenanya.
- **Karantina:** satu perintah rusak menahan perintah sesudahnya. Operator boleh melewatinya dengan *tombstone* pada nomor itu: byte asli dan alasannya tetap disimpan, `last_seq` maju, dan rantai dilanjutkan dari `declared_hash`. Jika hash itu tidak bisa dipercaya, rantai ditandai putus di titik tersebut.
- **Konfirmasi:** kasir menandai terkirim ke hub setelah NATS mengonfirmasi simpan. Antrean di kasir baru boleh dibuang jika nomornya ≤ `durable_seq`, yaitu sudah masuk salinan pemulihan pusat. Konfirmasi biasa tidak cukup.
- **Arsip perintah:** byte asli setiap perintah disimpan pusat ke object storage, karena rantai hash tidak bisa diperiksa ulang dari baris tabel.

### 6.1 Saat gangguan

- Internet putus: perangkat dan hub tetap bertransaksi, lalu mengirim ulang saat tersambung.
- Hub mati: tiap perangkat lanjut sendiri dengan data lokal dan kuota stoknya.
- Perangkat rusak sebelum sinkron: transaksi aman hanya jika sudah tersalin ke hub atau media cadangan. Layar Jual selalu menampilkan jumlah transaksi yang belum tersalin.

## 7. Pembayaran, retur, dan tutup kasir

- Kartu diproses lewat EDC atau penyedia tersertifikasi. Aplikasi tidak menyimpan nomor kartu atau PIN.
- Status pembayaran: menunggu → lunas, gagal, atau kedaluwarsa. Tiap perubahan dicatat sebagai kejadian baru.
- QRIS dianggap lunas hanya setelah ada konfirmasi penyedia. Status menggantung dicek ulang, bukan ditebak.
- Satu penjualan boleh punya beberapa pembayaran. Penjualan selesai jika jumlah yang lunas sama dengan total. Sebelum itu ia masih draf di perangkat, dengan `sale_id` yang sudah dipesan.
- Saat offline, kasir menerima tunai, atau EDC yang punya koneksi sendiri.
- Retur dan pembatalan adalah transaksi baru yang merujuk transaksi asal, dengan otorisasi supervisor. Data lama tidak diubah. Jumlah retur tidak boleh melebihi jumlah yang dibeli.
- `business_date` penjualan dan semua pembayarannya mengikuti `cash_session`, sehingga tidak terbelah saat lewat tengah malam.
- **Pembayaran yatim:** jika sebagian sudah lunas lalu belanja dibatalkan, pengembalian dicatat sebagai `payment` negatif dengan persetujuan supervisor. Tutup kasir tidak selesai tanpa menampilkan pembayaran yang belum punya penjualan.
- **Jendela retur:** dibatasi (usulan 30 hari, paling lama 90 hari), agar transaksi asal masih ada di PostgreSQL. Retur di luar itu butuh proses manual.
- Tutup kasir mencocokkan uang fisik, EDC, dan QRIS dengan catatan sistem, lalu dengan mutasi rekening.

## 8. Pengguna dan peran

| Peran | Boleh | Perlu persetujuan |
|---|---|---|
| Kasir | jual, buka dan tutup kasir | retur, batal, diskon di atas batas |
| Supervisor | menyetujui retur dan batal, opname | selisih kas di atas batas |
| Manajer toko | pembelian, transfer, laporan toko, harga darurat | pesanan di atas batas nilai |
| Pemilik | harga, pengguna, semua laporan | tidak ada |

Saat offline, PIN supervisor diverifikasi terhadap hash Argon2id di perangkat, dengan batas percobaan. PIN pendek tetap bisa ditebak jika perangkat dicuri, jadi database lokal wajib terenkripsi. Pencabutan akses dari pusat baru berlaku setelah perangkat tersambung.

## 9. Pembelian, akuntansi, dan promosi

- Alur pembelian: pesanan → penerimaan barang → faktur pemasok → pembayaran. Stok hanya bertambah saat barang diterima, boleh sebagian.
- Jurnal dibuat dari kejadian outbox secara berpasangan, dengan total debit sama dengan kredit. Koreksi lewat jurnal pembalik.
- Harga jual dan uang disimpan sebagai bilangan bulat rupiah. Harga pokok disimpan 4 angka desimal (usulan metode: rata-rata bergerak).
- Nilai baris = jumlah × harga satuan, dibulatkan setengah ke atas ke rupiah di perangkat. Pusat memakai aturan yang sama.
- Promosi ditulis pusat, berversi, dan punya masa berlaku. Struk menyimpan ID, versi, dan nilai diskon.
- Rata-rata bergerak dihitung menurut **urutan kedatangan di pusat** (`recorded_at`). Penjualan offline yang terlambat tidak mengubah jurnal lama; selisih material dikoreksi dengan jurnal penyesuaian di akhir periode.
- `unit_cost` dan `avg_cost` tidak disinkronkan ke perangkat kasir.
- Bagan akun, metode harga pokok, dan perlakuan pajak (termasuk harga sudah atau belum termasuk pajak) perlu dikonfirmasi akuntan.

## 10. Skema inti (PostgreSQL 18)

Semua tabel ber-tenant diawali `tenant_id`.

```sql
CREATE EXTENSION IF NOT EXISTS btree_gist;

CREATE TABLE tenant (
  tenant_id uuid PRIMARY KEY DEFAULT uuidv7(),
  shard_id  int  NOT NULL CHECK (shard_id BETWEEN 0 AND 4095),
  name      text NOT NULL
);

CREATE TABLE store (
  tenant_id  uuid NOT NULL REFERENCES tenant,
  store_id   uuid NOT NULL DEFAULT uuidv7(),
  store_code text NOT NULL,
  timezone   text NOT NULL,
  PRIMARY KEY (tenant_id, store_id),
  UNIQUE (tenant_id, store_code)
);

CREATE TABLE device (
  tenant_id   uuid NOT NULL,
  device_id   uuid NOT NULL,
  store_id    uuid NOT NULL,
  device_code text NOT NULL,
  public_key  bytea NOT NULL,
  status      text NOT NULL CHECK (status IN
    ('active','draining','revoked','lost')),
  drain_until timestamptz,
  last_seq    bigint NOT NULL DEFAULT 0,
  last_hash   bytea,  -- ujung rantai, untuk memeriksa prev_hash
  PRIMARY KEY (tenant_id, device_id),
  UNIQUE (tenant_id, store_id, device_code),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store
);

CREATE TABLE app_user (
  tenant_id uuid NOT NULL REFERENCES tenant,
  user_id   uuid NOT NULL DEFAULT uuidv7(),
  name      text NOT NULL,
  pin_hash  text,
  active    boolean NOT NULL DEFAULT true,
  PRIMARY KEY (tenant_id, user_id)
);

CREATE TABLE role_assignment (
  tenant_id uuid NOT NULL,
  user_id   uuid NOT NULL,
  role      text NOT NULL CHECK (role IN
    ('cashier','supervisor','manager','owner')),
  store_id  uuid,  -- kosong = semua toko
  UNIQUE NULLS NOT DISTINCT (tenant_id, user_id, role, store_id),
  FOREIGN KEY (tenant_id, user_id) REFERENCES app_user,
  FOREIGN KEY (tenant_id, store_id) REFERENCES store
);

CREATE TABLE product (
  tenant_id  uuid NOT NULL REFERENCES tenant,
  product_id uuid NOT NULL DEFAULT uuidv7(),
  sku        text NOT NULL,
  name       text NOT NULL,
  attributes jsonb NOT NULL DEFAULT '{}',
  PRIMARY KEY (tenant_id, product_id),
  UNIQUE (tenant_id, sku)
);

CREATE TABLE product_barcode (
  tenant_id  uuid NOT NULL,
  code       text NOT NULL,
  product_id uuid NOT NULL,
  PRIMARY KEY (tenant_id, code),
  FOREIGN KEY (tenant_id, product_id) REFERENCES product
);

CREATE TABLE price (
  tenant_id   uuid NOT NULL,
  store_id    uuid NOT NULL,
  product_id  uuid NOT NULL,
  valid_at    tstzrange NOT NULL,
  recorded_at tstzrange NOT NULL DEFAULT tstzrange(now(), NULL),
  amount      bigint NOT NULL CHECK (amount >= 0),
  EXCLUDE USING gist (tenant_id WITH =, store_id WITH =,
    product_id WITH =, valid_at WITH &&, recorded_at WITH &&),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, product_id) REFERENCES product
);

CREATE TABLE price_override (
  tenant_id   uuid NOT NULL,
  override_id uuid NOT NULL,
  store_id    uuid NOT NULL,
  product_id  uuid NOT NULL,
  valid_at    tstzrange NOT NULL,
  amount      bigint NOT NULL CHECK (amount >= 0),
  created_by  uuid NOT NULL,
  revoked_at  timestamptz,
  revoked_by  uuid,
  PRIMARY KEY (tenant_id, override_id),
  CHECK ((revoked_at IS NULL) = (revoked_by IS NULL)),
  FOREIGN KEY (tenant_id, revoked_by) REFERENCES app_user,
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, product_id) REFERENCES product,
  FOREIGN KEY (tenant_id, created_by) REFERENCES app_user
);

-- Penjaga kiriman ganda: partisi waktu agar bisa di-DROP.
-- Keunikan lintas partisi dijaga oleh kunci baris device + last_seq.
CREATE TABLE command_log (
  tenant_id    uuid NOT NULL,
  device_id    uuid NOT NULL,
  device_seq   bigint NOT NULL,
  command_id   uuid NOT NULL,
  payload_hash bytea NOT NULL,
  received_at  timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, device_id, device_seq, received_at)
) PARTITION BY RANGE (received_at);
CREATE INDEX ON command_log (tenant_id, command_id);

CREATE TABLE quarantined_command (
  tenant_id     uuid NOT NULL,
  device_id     uuid NOT NULL,
  device_seq    bigint NOT NULL,
  payload       bytea NOT NULL,  -- byte asli, apa adanya
  declared_hash bytea,
  reason        text NOT NULL,
  skipped_by    uuid,            -- diisi saat operator melewati
  skipped_at    timestamptz,
  PRIMARY KEY (tenant_id, device_id, device_seq),
  CHECK ((skipped_at IS NULL) = (skipped_by IS NULL)),
  FOREIGN KEY (tenant_id, device_id) REFERENCES device
);

CREATE TABLE cash_session (
  tenant_id     uuid NOT NULL,
  session_id    uuid NOT NULL,
  device_id     uuid NOT NULL,
  business_date date NOT NULL,
  opened_at     timestamptz NOT NULL,
  opening_cash  bigint NOT NULL,
  closed_at     timestamptz,
  counted_cash  bigint,
  difference    bigint,
  PRIMARY KEY (tenant_id, session_id),
  FOREIGN KEY (tenant_id, device_id) REFERENCES device
);

CREATE TABLE sale (
  tenant_id         uuid NOT NULL,
  business_date     date NOT NULL,
  sale_id           uuid NOT NULL,
  store_id          uuid NOT NULL,
  device_id         uuid NOT NULL,
  device_seq        bigint NOT NULL,
  session_id        uuid NOT NULL,
  receipt_no        text NOT NULL,
  sale_type         text NOT NULL CHECK (sale_type IN
    ('sale','return','void')),
  -- tanpa FK: transaksi asal bisa sudah diarsipkan
  ref_business_date date,
  ref_sale_id       uuid,
  cashier_id        uuid NOT NULL,
  approved_by       uuid,
  total             bigint NOT NULL,
  occurred_at       timestamptz NOT NULL,
  recorded_at       timestamptz NOT NULL DEFAULT now(),
  prev_hash         bytea NOT NULL,
  hash              bytea NOT NULL,
  PRIMARY KEY (tenant_id, business_date, sale_id),
  UNIQUE (tenant_id, business_date, receipt_no),
  CHECK ((sale_type = 'sale') = (ref_sale_id IS NULL)),
  CHECK ((ref_sale_id IS NULL) = (ref_business_date IS NULL)),
  CHECK (sale_type = 'sale' OR approved_by IS NOT NULL),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, device_id) REFERENCES device,
  FOREIGN KEY (tenant_id, session_id) REFERENCES cash_session
) PARTITION BY RANGE (business_date);
CREATE INDEX ON sale (tenant_id, ref_business_date, ref_sale_id)
  WHERE ref_sale_id IS NOT NULL;

CREATE TABLE sale_line (
  tenant_id     uuid NOT NULL,
  business_date date NOT NULL,
  sale_id       uuid NOT NULL,
  line_no       int  NOT NULL,
  product_id    uuid NOT NULL,
  qty           numeric(18,3) NOT NULL CHECK (qty <> 0),
  unit_price    bigint NOT NULL,
  discount      bigint NOT NULL DEFAULT 0,
  tax           bigint NOT NULL DEFAULT 0,
  promo_id      uuid,
  promo_version int,
  ref_line_no   int,  -- baris asal untuk retur
  PRIMARY KEY (tenant_id, business_date, sale_id, line_no),
  FOREIGN KEY (tenant_id, business_date, sale_id) REFERENCES sale,
  FOREIGN KEY (tenant_id, product_id) REFERENCES product
) PARTITION BY RANGE (business_date);

CREATE TABLE payment (
  tenant_id     uuid NOT NULL,
  business_date date NOT NULL,  -- mengikuti cash_session
  payment_id    uuid NOT NULL,
  session_id    uuid NOT NULL,
  sale_id       uuid NOT NULL,  -- tanpa FK: bisa mendahului sale
  method        text NOT NULL CHECK (method IN ('cash','edc','qris')),
  amount        bigint NOT NULL,  -- negatif untuk pengembalian
  provider      text,
  provider_ref  text,
  PRIMARY KEY (tenant_id, business_date, payment_id),
  FOREIGN KEY (tenant_id, session_id) REFERENCES cash_session
) PARTITION BY RANGE (business_date);

-- Penjaga referensi penyedia lintas bulan (hanya non-tunai)
CREATE TABLE payment_ref (
  tenant_id     uuid NOT NULL,
  provider      text NOT NULL,
  provider_ref  text NOT NULL,
  business_date date NOT NULL,
  payment_id    uuid NOT NULL,
  PRIMARY KEY (tenant_id, provider, provider_ref)
);

CREATE TABLE payment_event (
  tenant_id     uuid NOT NULL,
  business_date date NOT NULL,  -- sama dengan payment
  event_id      uuid NOT NULL,
  payment_id    uuid NOT NULL,
  status        text NOT NULL CHECK (status IN
    ('pending','paid','failed','expired')),
  occurred_at   timestamptz NOT NULL,
  PRIMARY KEY (tenant_id, business_date, event_id),
  FOREIGN KEY (tenant_id, business_date, payment_id) REFERENCES payment
) PARTITION BY RANGE (business_date);

CREATE TABLE cash_movement (
  tenant_id   uuid NOT NULL,
  movement_id uuid NOT NULL,
  session_id  uuid NOT NULL,
  amount      bigint NOT NULL,
  reason      text NOT NULL,
  PRIMARY KEY (tenant_id, movement_id),
  FOREIGN KEY (tenant_id, session_id) REFERENCES cash_session
);

CREATE TABLE stock_movement (
  tenant_id     uuid NOT NULL,
  business_date date NOT NULL,
  movement_id   uuid NOT NULL,
  store_id      uuid NOT NULL,
  product_id    uuid NOT NULL,
  qty_delta     numeric(18,3) NOT NULL,
  unit_cost     numeric(18,4),
  reason        text NOT NULL CHECK (reason IN
    ('sale','void','receive','return','transfer','count','waste')),
  source_id     uuid NOT NULL,
  PRIMARY KEY (tenant_id, business_date, movement_id)
) PARTITION BY RANGE (business_date);

CREATE TABLE stock_balance (
  tenant_id  uuid NOT NULL,
  store_id   uuid NOT NULL,
  product_id uuid NOT NULL,
  on_hand    numeric(18,3) NOT NULL,
  avg_cost   numeric(18,4) NOT NULL DEFAULT 0,
  version    bigint NOT NULL,
  PRIMARY KEY (tenant_id, store_id, product_id)
);

CREATE TABLE chain_checkpoint (
  tenant_id       uuid NOT NULL,
  business_date   date NOT NULL,
  device_id       uuid NOT NULL,
  first_seq       bigint NOT NULL,
  last_seq        bigint NOT NULL,
  kind            text NOT NULL CHECK (kind IN ('periodic','close')),
  chain_hash      bytea NOT NULL,
  prev_checkpoint bytea NOT NULL,
  frontier        jsonb NOT NULL DEFAULT '{}',
  catalog_version bigint NOT NULL,
  alg_suite       smallint NOT NULL,
  key_id          uuid NOT NULL,
  sig_classic     bytea NOT NULL,
  sig_pqc         bytea,
  PRIMARY KEY (tenant_id, business_date, device_id, last_seq),
  CHECK (first_seq <= last_seq),
  CHECK (kind <> 'close' OR sig_pqc IS NOT NULL)
) PARTITION BY RANGE (business_date);

CREATE TABLE outbox (
  tenant_id    uuid NOT NULL,
  event_id     uuid NOT NULL DEFAULT uuidv7(),
  event_type   text NOT NULL,
  payload      jsonb NOT NULL,
  created_at   timestamptz NOT NULL DEFAULT now(),
  published_at timestamptz,
  PRIMARY KEY (tenant_id, event_id, created_at)
) PARTITION BY RANGE (created_at);
CREATE INDEX ON outbox (event_id) WHERE published_at IS NULL;

-- RLS untuk semua tabel ber-tenant
DO $$
DECLARE t text;
BEGIN
  FOREACH t IN ARRAY ARRAY['tenant','store','device','app_user',
    'role_assignment','product','price','price_override','command_log',
    'quarantined_command','payment_ref','product_barcode',
    'sale','sale_line','payment','payment_event','cash_session',
    'cash_movement','stock_movement','stock_balance',
    'chain_checkpoint','outbox']
  LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('CREATE POLICY tenant_only ON %I USING
      (tenant_id = current_setting(''app.tenant_id'')::uuid)', t);
  END LOOP;
END $$;
```

### 10.1 Aturan pemakaian skema

- Peran database aplikasi bukan pemilik tabel, bukan superuser, tanpa `BYPASSRLS`, dan tidak diberi akses langsung ke partisi. Penerbit outbox memakai peran terpisah dengan kebijakan RLS sendiri pada tabel `outbox` (baca dan tandai terkirim untuk semua tenant); tanpa itu ia tidak bisa membaca antrean.
- Atur tenant dengan `SET LOCAL app.tenant_id` di dalam transaksi, agar tidak terbawa lewat connection pool.
- Tabel buku besar (`sale`, `sale_line`, `payment`, `payment_event`, `stock_movement`, `cash_movement`, `chain_checkpoint`, `command_log`) tidak diberi hak `UPDATE` dan `DELETE`.
- `UPDATE` hanya untuk: `price` (menutup `recorded_at`), `price_override` (pencabutan), `device`, `stock_balance`, `cash_session` (tutup kasir), `quarantined_command`, `outbox` (`published_at`), dan data induk.
- Partisi dibuat otomatis sebelum dibutuhkan: bulanan untuk buku besar, mingguan untuk `command_log`, harian untuk `outbox`.
- Belum termasuk: pembelian, jurnal, definisi promosi, pelanggan, voucher, poin, dan kuota stok.

### 10.2 Alur satu penjualan di pusat

Dalam satu transaksi database:

1. Kunci baris `device`. Jika `device_seq` ≤ `last_seq`, cari di `command_log`: hash sama dibalas hasil lama; berbeda atau tidak ditemukan, ditahan.
2. Catat `command_log`, `sale`, `sale_line`, `payment`, `payment_ref` (non-tunai), `payment_event`, dan `stock_movement`.
3. Perbarui `stock_balance` dalam urutan (`store_id`, `product_id`) agar tidak saling mengunci.
4. Perbarui `last_seq` dan tulis `outbox`.

Karena `command_log` dipartisi waktu, database tidak lagi menjamin keunikan `device_seq` dan `command_id` lintas partisi. Jaminannya ada pada langkah 1, sehingga wajib diuji dan dimodelkan di TLA+.

### 10.3 Penulisan berkelompok di pusat

- Satu transaksi database hanya untuk **satu tenant**. Kumpulkan yang tiba dalam 20 ms, paling banyak 500 transaksi.
- `SET LOCAL app.tenant_id` dijalankan di awal transaksi, **sebelum** `SAVEPOINT` pertama. `ROLLBACK TO SAVEPOINT` membatalkan `SET LOCAL` yang dibuat sesudah savepoint itu.
- Jika satu penjualan gagal, pisahkan dengan `SAVEPOINT` agar yang lain tetap tersimpan.
- Konfirmasi ke NATS atau kasir **hanya setelah commit**.
- Urutan per perangkat dijaga. Gabungkan perubahan saldo per (`store_id`, `product_id`).
- Beban puncak hanya sekitar 12 transaksi per sel per 20 ms, jadi manfaat kelompok harus diukur.

## 11. Penyimpanan dan ketahanan

- Data 13 bulan terakhir ada di PostgreSQL. Data lebih lama diarsipkan sebagai Parquet. Urutan pelepasan partisi ada di 11.2.
- Kiriman lama dari perangkat yang lama offline tetap diterima: pusat membuat ulang partisi bulan yang dibutuhkan. Jurnal untuk periode tertutup dibukukan di periode berjalan, dengan tanggal asli tetap tercatat.
- Tiap sel punya replika sinkron di zona lain dan salinan asinkron di region lain. Pemulihan dari backup diuji rutin.
- Data pribadi dienkripsi dengan kunci per subjek. Menghapus kunci membuat datanya tidak terbaca, dengan tetap mengikuti kewajiban simpan.

### 11.1 Segmen dan kompresi (cadangan dan arsip)

- Segmen disegel tiap 10.000 kejadian, 64 MB, atau tutup kasir. Manifesnya memuat rentang urutan, hash isi, hash byte tersimpan, versi format, versi kamus, dan checkpoint terkait.
- Tulis ke file sementara, `fsync`, `rename`, `fsync` direktori (sesuai sistem operasi), lalu baca ulang dan cocokkan hash.
- Data mentah baru boleh dihapus setelah ada dua salinan terverifikasi di media berbeda. Hash hanya mendeteksi kerusakan; pemulihan butuh salinan lain.
- Data disusun per kolom, nomor urut dan waktu disimpan sebagai selisih, lalu dipadatkan dengan Zstandard. Kompresi dilakukan sebelum enkripsi.
- Kamus kompresi disimpan berversi dan ikut dicadangkan.
- Tombstone CRDT baru dibuang setelah frontier semua perangkat aktif melewatinya. Perangkat yang dinyatakan hilang dikeluarkan dari hitungan dan harus daftar ulang.

### 11.2 Pengarsipan otomatis

**Rutin (berdasarkan umur):** tiap bulan, partisi yang lebih tua dari 13 bulan dipindahkan ke object storage. Berlaku untuk `sale`, `sale_line`, `payment`, `payment_event`, `stock_movement`, dan `chain_checkpoint`.

**Pengaman (berdasarkan pemakaian disk per sel, angka awal usulan):**

| Disk terpakai | Tindakan |
|---|---|
| 70% | peringatan; arsipkan partisi tertua lebih awal |
| 80% | arsipkan terus sampai di bawah 70%, tetapi 3 bulan terakhir tidak disentuh |
| 85% | panggil operator: tambah disk atau pindahkan shard ke sel lain |

**Urutan aman untuk tiap partisi:**

1. Pastikan bulannya sudah ditutup. Ekspor dari replika ke Parquet, dengan kecepatan dibatasi dan di luar jam sibuk.
2. Baca ulang dari object storage, lalu cocokkan jumlah baris, total nilai, dan hash.
3. Simpan manifes (bulan, sel, lokasi, hash). Pastikan ada salinan kedua di region lain.
4. Simpan saldo stok penutup bulan itu, agar saldo tetap bisa dihitung ulang.
5. Baru lepas dan hapus partisinya (`sale_line` sebelum `sale`, `payment_event` sebelum `payment`).

Jika satu langkah gagal, data **tidak dihapus** dan operator diberi tahu. Menghapus partisi dipakai karena `DELETE` baris demi baris membebani server dan tidak langsung mengembalikan ruang disk.

Kiriman terlambat untuk bulan yang sudah diarsipkan masuk ke partisi baru, lalu diarsipkan sebagai file tambahan; file lama tidak ditimpa.

**Tabel lain:**

- `command_log`: partisi mingguan, di-`DROP` setelah lewat 90 hari (`last_seq` tetap permanen di `device`).
- `outbox`: partisi harian, di-`DROP` setelah 7 hari **hanya jika semua barisnya sudah terkirim**.
- `payment_ref`: disimpan 13 bulan, dibersihkan bertahap dengan `DELETE` (hanya non-tunai).

## 12. Mode offline jangka panjang

Ruang simpan bukan kendala utama: 1.000 transaksi per hari × 4 KB sekitar 1,5 GB per tahun, atau 7,3 GB per 5 tahun.

| Risiko | Penanganan |
|---|---|
| Perangkat rusak atau hilang | hub toko dan cadangan terenkripsi harian ke media eksternal yang disimpan terpisah; pemulihan diuji |
| Jam bergeser atau diubah | nomor urut jadi acuan; peringatkan jika jam mundur |
| Harga, produk, pengguna usang | harga darurat oleh manajer, atau paket bertanda tangan dari pusat lewat USB |
| Aturan pajak berubah | tarif berversi dengan tanggal berlaku, lewat paket yang sama |
| Akses tidak bisa dicabut dari pusat | pencabutan lokal oleh manajer, atau lewat paket USB |
| Pembaruan aplikasi | tidak wajib agar tetap berjalan; lisensi dan kunci data lokal tidak boleh kedaluwarsa sendiri |
| **Sertifikat TLS perangkat sudah kedaluwarsa** | jalur daftar ulang dengan bukti kunci perangkat dan persetujuan manajer; transaksi lama tetap diterima |
| Format data lama | pusat menerima semua versi format yang pernah dirilis |

Data tertunda dikirim bertahap tanpa mengganggu kasir.

## 13. Keamanan dan kepatuhan

- Akses berbasis peran, MFA untuk admin, dan log audit yang tidak bisa diubah pengguna.
- Data pelanggan dikumpulkan seperlunya, dengan persetujuan dan masa simpan yang jelas sesuai UU No. 27 Tahun 2022.
- Kewajiban pajak (termasuk selama offline), ketentuan QRIS, dan cakupan PCI DSS diperiksa bersama konsultan atau penyedia sebelum peluncuran.

### 13.1 Peta kriptografi

| Titik | Pilihan |
|---|---|
| Kasir, hub, pusat, antarlayanan | TLS 1.3 dua arah, X25519MLKEM768 |
| SQLite di perangkat | AES-256 lewat ekstensi enkripsi seperti SQLCipher atau SEE (SQLite standar tidak mengenkripsi); kunci dibungkus perangkat keras |
| Disk database terkelola | AES-256 bawaan penyedia |
| Kolom pribadi, arsip, backup | AEGIS-256 jika ada instruksi AES, XChaCha20-Poly1305 jika tidak |
| Pembungkusan kunci lintas lokasi | gabungan X25519 dan ML-KEM-768 |
| Rantai transaksi dan keutuhan file | BLAKE3 |
| Bukti transaksi | Ed25519 berkala, ditambah ML-DSA-65 saat tutup kasir |
| Pembaruan aplikasi | Ed25519 dan SLH-DSA |
| Kata sandi dan PIN | Argon2id |
| Login admin | passkey (FIDO2) |

Tiap data terenkripsi atau bertanda tangan menyimpan ID algoritma dan versi kunci. Koneksi yang belum mendukung pilihan di atas dicatat sebagai celah pasca-kuantum.

### 13.2 Rantai dan tanda tangan

- hash baru = BLAKE3(hash sebelumnya, isi kejadian dalam format baku berversi). Dihitung di dalam transaksi simpan.
- Tanda tangan dibuat oleh pekerja latar belakang, sehingga tombol Bayar tidak menunggunya.
- Checkpoint ditandatangani Ed25519 tiap 100 transaksi atau tiap menit. Saat tutup kasir ditambah ML-DSA-65 yang mencakup seluruh rantai sampai titik itu.
- Yang ditandatangani: label tujuan, tenant, perangkat, jenis checkpoint, rentang urutan, hash rantai, checkpoint sebelumnya, frontier, versi katalog, ID algoritma, dan ID kunci.
- Sebelum tutup kasir, bukti hanya dilindungi tanda tangan klasik.

| Cara | Tambahan tanda tangan per hari |
|---|---|
| ML-DSA-65 per transaksi (3.309 byte) | sekitar 132 GB |
| Ed25519 (64 byte), paling banyak satu per transaksi | paling banyak 2,6 GB |
| ML-DSA-65 saat tutup kasir, per perangkat: 2–3 perangkat per toko, 1–2 kali tutup | sekitar 1,3–4 GB |

### 13.3 Kunci dan batas

- Kunci dibuat di perangkat saat pendaftaran, bisa dicabut, dan dirotasi berkala.
- Kunci utama disimpan di HSM, dengan persetujuan lebih dari satu orang dan pemulihan yang diuji.
- Jika perangkat keras kasir belum mendukung ML-DSA, kuncinya berupa perangkat lunak yang dibungkus kunci perangkat keras.
- Perangkat yang dikuasai penyerang bisa memalsukan data yang belum terkirim. Kasir curang dan bug hak akses butuh kontrol terpisah.
- Ukur di perangkat termurah, cek dukungan pustaka, lalu minta tinjauan ahli kriptografi dan uji penetrasi.

## 14. Pemulihan otomatis dan pelaporan bug

### 14.1 Pulih sendiri

| Gangguan | Tindakan otomatis |
|---|---|
| Aplikasi atau pekerja latar macet | dimulai ulang oleh pengawas (watchdog) |
| Kirim gagal | ulang dengan jeda yang makin panjang dan acak |
| Satu kiriman selalu gagal diproses | dikarantina dan dilaporkan. Perangkat lain tetap jalan; kiriman berikutnya dari perangkat yang sama menunggu sampai operator melewatinya dengan tombstone (bagian 6) |
| Saldo tidak cocok dengan mutasi | saldo dihitung ulang dari mutasi, selisihnya dicatat |
| Database lokal rusak (`PRAGMA quick_check`) | file rusak disimpan, pulihkan dari cadangan, daftar ulang dengan `device_id` baru |
| Versi baru berulang kali mati (misal 3 kali dalam 10 menit) | kembali ke versi sebelumnya |
| Fitur tambahan bermasalah | dimatikan lewat konfigurasi bertanda tangan; penjualan tunai tetap jalan |

**Batas yang tidak boleh dilanggar:**

- Riwayat transaksi tidak pernah diubah atau dihapus otomatis. Yang boleh dibangun ulang hanya data turunan.
- Selisih uang, pembayaran menggantung, dan hash yang tidak cocok tidak diperbaiki otomatis; diteruskan ke manusia.
- Perubahan skema database harus tetap bisa dibaca versi sebelumnya, agar bisa kembali versi dengan aman.
- Kode perbaikan (termasuk usulan AI) harus lewat tinjauan developer, pengujian, dan rilis bertanda tangan.

### 14.2 Laporan bug ke server

- Isi: versi aplikasi, jenis perangkat, kode kesalahan, jejak tumpukan (stack trace), langkah terakhir, hasil pemulihan.
- **Tanpa** data pelanggan, PIN, kunci, atau isi struk.
- Disimpan di antrean terpisah dengan batas ukuran (misal 50 MB). Dikirim setelah transaksi penjualan, dan bisa diekspor ke USB saat lama offline.
- Kesalahan yang sama digabung menjadi satu laporan dengan hitungan, agar server tidak kebanjiran.
- Diterima layanan terpisah dari buku besar, sehingga lonjakan laporan tidak mengganggu penjualan.

### 14.3 Peringatan dan perbaikan

| Tingkat | Contoh | Peringatan |
|---|---|---|
| Kritis | data berisiko hilang, hash tidak cocok, database rusak | developer segera, dan layar kasir |
| Tinggi | versi kembali otomatis, kiriman dikarantina | developer di hari yang sama |
| Biasa | gangguan yang pulih sendiri | rangkuman harian |

Perbaikan dirilis bertahap: 1% toko, lalu 10%, lalu semua. Rilis berhenti otomatis jika tingkat kesalahan naik.

## 15. AI dan analitik (panduan)

Belum ada data penjualan. Akurasi belum bisa dijanjikan; bagian ini menetapkan cara membuktikannya.

### 15.1 Prinsip

- Angka berasal dari query dan model statistik. Model bahasa hanya memahami pertanyaan dan menjelaskan hasil.
- Prediksi selalu disertai rentang, peluang, jumlah data, dan tingkat keyakinan.
- Jika data tidak cukup, jawabannya "belum bisa diprediksi".
- AI tidak berada di jalur tombol Bayar. Uang, harga, stok, dan pesanan hanya berubah setelah disetujui manusia, tercatat, punya batas nilai, dan bisa dibatalkan.

### 15.2 Kemampuan, berurutan

| Urutan | Kemampuan | Metode awal | Syarat data (usulan) |
|---|---|---|---|
| 1 | Prakiraan stok dan saran pesanan | rata-rata bergerak dan musiman sebagai pembanding; lalu gradient boosting dengan prediksi kuantil. Barang jarang laku memakai metode Croston atau sejenisnya | 3 bulan; pola tahunan seperti Lebaran butuh lebih dari setahun |
| 2 | Simulator harga | elastisitas harga dengan model Bayesian hierarkis, diperkuat uji harga | beberapa perubahan harga yang tercatat |
| 3 | Tanya-jawab bahasa biasa | model bahasa memanggil fungsi laporan yang sudah diuji, bukan menulis SQL bebas | data transaksi yang bersih |
| 4 | Agen tindakan | menyusun draf pesanan, promo, atau transfer untuk disetujui | kemampuan 1–3 lolos ukuran mutu |
| Kemudian | baca nota pemasok, deteksi kecurangan, kenali barang lewat kamera, pesanan suara | dinilai satu per satu | data contoh yang cukup |

### 15.3 Data yang dicatat sejak MVP

- Penjualan per barang, harga, diskon, dan promo.
- Riwayat perubahan harga dan waktunya.
- Kapan stok habis. Tanpa ini, barang kosong terbaca sebagai tidak diminati.
- Stok masuk, harga beli, lama kirim pemasok, barang rusak atau kedaluwarsa.
- Hari libur, tanggal gajian, acara setempat, toko tutup.
- Harga pesaing jika tersedia (diisi manual).
- Saran AI, keputusan manusia (diterima, diubah, ditolak), dan hasilnya.

Tabel untuk stok habis, kalender kejadian, harga pesaing, dan saran AI belum ada di skema bagian 10. Satuan barang juga harus baku (dus, pak, bungkus).

### 15.4 Simulator "kalau harga naik"

Masukan: barang, toko, harga baru, dan lama periode. Keluaran: perubahan penjualan (rentang), peluang laba kotor naik, dampak ke barang lain jika datanya cukup, dan alasan tingkat keyakinan.

- Batas impas dihitung pasti, tanpa AI: penurunan volume maksimal = 1 − (untung lama ÷ untung baru). Contoh: modal Rp3.000, harga Rp3.500 → Rp3.850, batasnya sekitar 41%.
- Data lama hanya menunjukkan hubungan, belum tentu sebab. Untuk bukti lebih kuat, coba harga baru di sebagian toko dan bandingkan dengan toko serupa.
- Harga di luar rentang yang pernah terjadi ditandai sebagai perkiraan lemah.

### 15.5 Ukuran mutu (angka awal usulan)

| Ukuran | Syarat tampil ke pengguna |
|---|---|
| Kesalahan prakiraan (WAPE), diuji pada periode yang tidak dipakai melatih | minimal 10% lebih kecil daripada pembanding sederhana |
| Kalibrasi rentang 80% | kenyataan masuk rentang pada 75–85% kasus |
| Tanya-jawab | semua angka pada kumpulan soal uji sama dengan hasil query |
| Setelah rilis | prediksi dibandingkan dengan kenyataan tiap minggu; model yang memburuk kembali ke pembanding sederhana |

### 15.6 Operasional dan privasi

- Model dilatih dan dijalankan di layanan terpisah, memakai data analitik, tidak membebani database transaksi.
- Prakiraan dikirim ke toko dengan tanggal pembuatan, sehingga bisa dibaca saat offline dan terlihat jika sudah usang.
- Data tiap tenant terpisah. Penggabungan data antar-tenant untuk melatih model butuh persetujuan.
- Data pribadi disaring sebelum dikirim ke model. Teks dari nota atau nama barang diperlakukan sebagai data, bukan perintah.
- Tiap prediksi menyimpan versi model. Biaya model bahasa dibatasi per tenant.

### 15.7 Mencari data awal

Data publik atau dari toko lain boleh untuk mencoba alur, dengan izin dan lisensi yang jelas. Data buatan hanya untuk menguji perangkat lunak. Akurasi hanya dinilai dari data toko yang memakai sistem.

### 15.8 Teknologi dan model bertingkat

| Tingkat | Dipakai untuk | Teknologi | Biaya |
|---|---|---|---|
| 1. Rumus dan statistik | peringatan stok, batas impas, prakiraan, simulator, tombol pertanyaan siap pakai | kode Rust di kasir; Python (StatsForecast, LightGBM, PyMC) di pusat; DoWhy atau EconML untuk menilai uji harga | komputasi server sendiri, tanpa biaya per pemakaian |
| 2. Model kecil di server sendiri (saat pemakaian ramai) | memahami pertanyaan dan menjelaskan hasil | model open-weight (misalnya Qwen, Gemma, atau Llama; cek lisensi) | sewa GPU, dibayar juga saat menganggur |
| 3. API berbayar | pertanyaan sulit; baca nota jika tingkat 2 belum cukup | model bahasa dengan tool calling (misalnya Claude, Gemini, atau GPT) | per pemakaian |

- Permintaan naik tingkat hanya jika tingkat di bawahnya tidak bisa menjawab. Aturan kenaikannya diuji, bukan sekadar percaya pada keyakinan model.
- Di awal, tingkat 1 dan 3 saja. Tingkat 2 dipasang jika hitungan biaya menunjukkan lebih murah daripada API.
- Ada batas biaya per tenant, dan tingkat 3 bisa dimatikan. Saat mati atau offline, tingkat 1 tetap berjalan.
- Penyedia dan model bisa diganti; dipilih dengan soal uji bahasa Indonesia yang sama.
- Data yang dikirim ke API dibatasi seperlunya dan disaring dari data pribadi.

## 16. Layar aplikasi kasir

| Layar | Isi utama |
|---|---|
| Masuk | PIN, nama toko dan perangkat |
| Buka kasir | modal awal |
| Jual | pindai atau cari barang, keranjang, total, status online, jumlah belum tersalin |
| Bayar | metode, kembalian, status QRIS |
| Retur | cari struk asal, pilih barang, persetujuan |
| Tutup kasir | hitung uang, selisih, ringkasan |
| Status sinkron | jumlah belum terkirim, waktu sinkron terakhir |

## 17. Tahapan

| Tahap | Isi | Syarat lanjut |
|---|---|---|
| 1. MVP | model TLA+ sinkronisasi lebih dulu (17.3); layar Masuk, Buka kasir, Jual, Bayar (tunai), Tutup kasir, Status sinkron; pemulihan dasar dan laporan bug; pencatatan data untuk AI (15.3); satu sel | uji putus internet dan cabut listrik tanpa transaksi hilang atau ganda |
| 2. Pilot 1–3 toko | QRIS, EDC, retur, pembelian | selisih kas dan stok dalam batas yang disepakati |
| 3. Perluasan | banyak sel, pemindahan shard, pemantauan | uji 20.000 transaksi per detik, mematikan sel, latihan pemulihan, saldo cocok dengan mutasi |
| 4. Analitik dan AI | prakiraan, usulan pembelian dan harga | lolos ukuran mutu (15.5) dan manfaat terukur dibanding cara manual |

### 17.1 Pengujian: laptop ringan, yang berat di GitHub

| Kapan | Di mana | Isi |
|---|---|---|
| Sebelum commit (target di bawah 2 menit) | lokal | `./gate.sh cepat`: cek format, dan tes paket yang diubah saja |
| Tiap push atau pull request | GitHub Actions | `./gate.sh penuh`: build, `cargo clippy`, semua tes, uji skema di PostgreSQL 18, tes kiriman ganda dan putus jaringan |
| Tiap malam atau dipicu manual | GitHub Actions | simulasi mati mendadak berulang, migrasi data, uji prakiraan AI |
| Sebelum rilis | perangkat fisik dan server uji | cabut listrik, printer, kecepatan di perangkat termurah, uji beban 20.000 TPS |

- Satu script gate dipakai di lokal dan di GitHub.
- Gate merah tidak boleh digabung ke cabang utama.
- Build rilis dibuat di GitHub, bukan di laptop.
- Pakai cache build dan batalkan run lama saat ada push baru, agar hemat menit.
- Data toko asli dan kunci rahasia tidak dimasukkan ke repo; rahasia disimpan di GitHub Secrets.
- Repo privat punya jatah menit gratis terbatas, dan satu job di runner bawaan GitHub dibatasi sekitar 6 jam.

### 17.2 Daftar tes berat di CI

| Kelompok | Alat | Isi | Kapan |
|---|---|---|---|
| Dependensi | `cargo deny` | celah keamanan, lisensi, sumber paket, versi ganda | tiap PR dan tiap malam |
| Kebocoran rahasia | gitleaks | kunci atau kata sandi yang ikut ter-commit | tiap PR |
| Semua tes | `cargo nextest` (doctest tetap lewat `cargo test --doc`) | unit dan integrasi | tiap PR |
| Database pusat | container PostgreSQL 18 | skema, migrasi dari versi lama, isolasi RLS antar-tenant, penulisan bersamaan | tiap PR |
| Database kasir | SQLite dengan SQLCipher | migrasi, enkripsi, proses dimatikan paksa saat menyimpan | tiap PR (singkat), tiap malam (ribuan kali) |
| Sinkronisasi | NATS dalam container | kiriman ganda, acak, putus, hub mati | tiap PR |
| Aturan uang dan stok | `proptest` | pembulatan, saldo = jumlah mutasi, retur tidak melebihi beli | tiap PR |
| Masukan rusak | `cargo fuzz` | pembaca format kiriman dan segmen | tiap malam |
| Kode `unsafe` | Miri | hanya jika ada kode `unsafe` sendiri | tiap malam |
| Cakupan tes | `cargo llvm-cov` | bagian yang belum teruji | tiap malam |
| Build target | Android, Windows, Linux; iOS dan macOS | sesuai urutan platform (4.2) | tiap malam dan rilis |
| Prakiraan AI | skrip uji | ukuran mutu 15.5 dengan data contoh | saat kode model berubah |

Tes lolos di runner GitHub tidak menggantikan uji cabut listrik dan uji kecepatan di perangkat asli.

### 17.3 Verifikasi formal: TLA+ dan Kani

> **CATATAN PENTING**
>
> 1. **Model TLA+ sinkronisasi ditulis dan lolos TLC sebelum coding sinkronisasi dimulai.** Kesalahan protokol paling murah diperbaiki di tahap ini, apalagi kasir yang lama offline sulit dipaksa memperbarui format.
> 2. Kani dipasang setelah `ata-core` ada.
> 3. **Lolos TLA+ dan Kani bukan berarti bebas bug.** Yang diperiksa terbatas pada model dan batas masukan yang ditentukan.
> 4. Status saat ini: model sinkronisasi dasar (`Sinkronisasi.tla`) sudah lolos TLC; pemulihan perangkat, `draining`, kuota, pembayaran, dan pengarsipan belum dimodelkan. Harness Kani **belum ditulis**. Rincian di "Rancangan POS teknis.md".

**TLA+ (diperiksa dengan TLC)** memeriksa rancangan protokol, sebaiknya ditulis sebelum kodenya.

| Model | Yang harus selalu benar |
|---|---|
| Sinkronisasi kasir → hub → pusat | tiap perintah tercatat paling banyak sekali; yang sudah dikonfirmasi tidak hilang; urutan `device_seq` terjaga; antrean akhirnya terkirim jika koneksi pulih |
| Pulih dari backup | nomor urut tidak terpakai ulang pada `device_id` yang sama |
| Kuota stok offline | total penjualan tidak melebihi stok yang dibagikan |
| Karantina dan `draining` | melewati satu nomor tidak menghilangkan yang lain; perangkat lama tidak bisa menambah kiriman setelah ditutup |
| Pembayaran terpisah | tiap pembayaran lunas berakhir pada penjualan atau pengembalian |
| Pengarsipan | partisi tidak dihapus sebelum salinannya terverifikasi |

**Kani** memeriksa kode Rust di `ata-core` untuk semua masukan dalam batas yang ditentukan.

| Sasaran | Yang dibuktikan |
|---|---|
| Hitungan uang dan pembulatan | tidak overflow, tidak panic, hasil sesuai aturan |
| Pembaca format kiriman | masukan rusak tidak menyebabkan panic |
| Aturan nomor urut dan retur | nomor lama atau melompat ditahan; retur tidak melebihi beli |

**Di CI:** Kani dan model TLA+ kecil dijalankan saat kode atau model terkait berubah; TLA+ dengan batas lebih besar tiap malam.

**Batasnya:** hasil TLA+ berlaku untuk model, bukan kode; hasil Kani berlaku sampai batas masukan yang diperiksa dan tidak mencakup konkurensi. Keduanya melengkapi tes biasa dan uji cabut listrik.

## 18. Yang perlu diputuskan

- Platform pertama untuk MVP (4.2, usulan: Android).
- Jenis barang, termasuk perlu tidaknya nomor batch atau tanggal kedaluwarsa.
- Penyedia pembayaran dan sistem akuntansi.
- Anggaran dan tim, termasuk siapa yang mengoperasikan puluhan sel.
- Membangun sendiri atau memakai POS yang sudah ada.
