# ADR-0038: Bagan Akun Awal (13 Akun) dan Skema Buku Besar 4B.1

- **Tanggal:** 2026-12-29
- **Status:** Disetujui pemilik untuk `4B.1` (termasuk keputusan kategori kas `LAINNYA` = pilihan A)
- **Acuan:** `docs/Rancangan_Ata_akuntansi.md` bagian 1–6, `docs/ROADMAP.md` tugas `4B.1`
- **Terkait:** `docs/rfc/RFC-0020-spek-coa-dan-jurnal-4b.md` (masih Usulan di PR #61), `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md` (nomor migrasi server bergeser ke `0013+`)

## Konteks

Tugas `4B.1` membangun fondasi buku besar akuntansi di PostgreSQL 19 (`server/migrations/0012_buku_besar.sql`). Kasir dan pemilik tidak pernah melihat istilah debit atau kredit; semua jurnal dibuat oleh server.

Di `docs/Rancangan_Ata_akuntansi.md` bagian 6 sudah ada rancangan 4 tabel (`account`, `accounting_period`, `journal_entry`, `journal_line`) dan 4 pengaman database (*trigger*). Sebelum menulis migrasi, perlu dipastikan:
1. Daftar akun awal yang ditanam sekarang versus yang menunggu fitur sembako.
2. Pengaman *foreign key* lintas tenant dan lintas toko pada tabel buku besar.
3. Pilihan akun tujuan untuk kategori kas keluar/masuk **`LAINNYA`** sebelum tugas `4B.2` (mesin jurnal otomatis) dimulai.

## Keputusan

### 1. Daftar 13 akun yang ditanam pada `4B.1`

Pada `4B.1`, setiap tenant baru atau tenant lama yang disiapkan (`seed_akun_mvp`) menerima **13 akun** berikut (idempoten dengan `ON CONFLICT DO NOTHING`):

| Kode | Nama akun | Jenis (`kind`) | Kegunaan singkat (bahasa awam) |
|---|---|---|---|
| `1110` | Kas Laci | `asset` | Uang tunai di laci kasir. |
| `1120` | Kas Toko / Bank | `asset` | Uang simpanan toko di brankas atau rekening bank. |
| `1210` | Piutang Non-Tunai (Belum Diverifikasi) | `asset` | Uang penjualan QRIS/EDC/non-tunai yang sudah tercatat di kasir, tetapi belum dipastikan cair ke rekening. |
| `1310` | Persediaan | `asset` | Nilai barang dagangan yang masih ada di toko. |
| `3110` | Modal / Setoran Pemilik | `equity` | Uang atau nilai yang disetor pemilik ke toko. |
| `3120` | Ekuitas Saldo Awal | `equity` | Penyeimbang nilai stok dan kas saat toko mulai memakai Ata. |
| `3130` | Prive Pemilik | `equity` | Uang toko yang diambil pemilik untuk keperluan pribadi. |
| `4110` | Penjualan | `revenue` | Total penjualan kotor sebelum potongan harga. |
| `4120` | Potongan Penjualan | `revenue` | Diskon harga untuk pembeli (saldo normal di sisi Debit, mengurangi penjualan bersih). |
| `5110` | Beban HPP | `expense` | Harga pokok barang yang sudah terjual. |
| `5210` | Beban Operasional | `expense` | Biaya rutin toko seperti listrik, air, sewa, perlengkapan. |
| `5220` | Beban Gaji & Upah | `expense` | Pembayaran gaji atau upah karyawan. |
| `5250` | Selisih Kas | `expense` | Kekurangan uang saat tutup kasir (bila lebih, dibalik ke sisi Kredit). |

**Akun sembako yang ditunda (BELUM ditanam di `4B.1`):** `1130`, `1220`, `1230`, `2110`, `2120`, `4210`, `4220`, `4910`, `5230`, `5240`, `5910`. Akun-akun ini baru ditambahkan lewat migrasi atau *seed* baru ketika fitur sembako yang memakainya benar-benar dikerjakan.

### 2. Pengaman *foreign key* dan RLS *fail-closed*

Selain constraint di `docs/Rancangan_Ata_akuntansi.md` bagian 6, migrasi `0012_buku_besar.sql` menambahkan:
- `account.tenant_id REFERENCES tenant`
- `accounting_period.tenant_id REFERENCES tenant`
- `journal_entry.tenant_id REFERENCES tenant`
- `FOREIGN KEY (tenant_id, store_id) REFERENCES store` pada `journal_entry`
- `ENABLE ROW LEVEL SECURITY` dan `FORCE ROW LEVEL SECURITY` pada keempat tabel dengan kebijakan `tenant_only` berbasis `current_setting('app.tenant_id')::uuid` (gagal tertutup bila `app.tenant_id` belum diset).
- Hak `ata_app`:
  - `account`: `SELECT, INSERT` (tidak boleh `UPDATE`, `DELETE`, `TRUNCATE`).
  - `accounting_period`: `SELECT, INSERT, UPDATE (closed_at)` (hanya kolom `closed_at` dan hanya transisi satu arah `NULL -> terisi` dengan pengaman trigger `period_update_guard`; `tenant_id`, `start_date`, `end_date` tidak boleh diubah; tidak boleh `DELETE`, `TRUNCATE`).
  - `journal_entry`: `SELECT, INSERT` (trigger `entry_frozen` juga menolak `UPDATE`/`DELETE`; tidak boleh `TRUNCATE`).
  - `journal_line`: `SELECT, INSERT` (trigger `line_frozen` juga menolak `UPDATE`/`DELETE`; tidak boleh `TRUNCATE`).

### 3. Pilihan akun tujuan untuk kategori kas `LAINNYA` (**Diputuskan: Pilihan A**)

Di `docs/Rancangan_Ata_akuntansi.md` bagian 1, kategori kas keluar `LAINNYA` wajib diberi catatan dan masuk daftar periksa pemilik. Untuk **4B.2** nanti, server harus tahu akun mana yang dipakai saat kasir memilih kategori `LAINNYA`:

| Pilihan | Akun tujuan | Untung | Rugi |
|---|---|---|---|
| **A (DIPILIH)** | Masuk ke `5210 Beban Operasional` sambil tetap ditandai di daftar periksa pemilik | Tidak perlu menambah akun baru sekarang; laporan untung langsung mencerminkan uang keluar. | Jika ternyata transaksi itu adalah beli barang atau ambil pribadi (bukan beban), pemilik perlu membetulkannya lewat jurnal koreksi setelah diperiksa. |
| **B** | Tambah akun baru khusus penampungan, misalnya `1990 / 5990 Kas Lainnya (Belum Diklasifikasi)` | Jelas terpisah dari biaya operasional rutin sehingga akuntan mudah melihat angka yang belum dibereskan. | Menambah 1 akun baru di luar 13 akun saat ini; saldo penampungan bisa menumpuk bila pemilik lupa memeriksa. |
| **C** | Jangan dijurnal otomatis; tahan di daftar periksa sampai pemilik memilih kategori pasti | Tidak ada jurnal yang perlu dibalik jika kasir salah tekan. | Selama belum diperiksa pemilik, buku kas laci di server tidak cocok dengan uang fisik di laci saat tutup kasir. |

**Keputusan pemilik untuk `LAINNYA`:** **Pilihan A** — dicatat sementara ke `5210 Beban Operasional` sambil tetap ditandai di daftar periksa pemilik untuk ditinjau/dikoreksi bila perlu.

### 4. Pergeseran nomor migrasi di RFC-0021

Karena `server/migrations/0012_buku_besar.sql` dipakai untuk `4B.1`, seluruh rancangan nomor migrasi server di `RFC-0021` (PR #61) bergeser dari `0012+` menjadi `0013+`. Catatan pergeseran ini sudah ditambahkan ke PR #61.

### 5. Penyiapan bagan akun & periode bulanan, syarat `4B.2`, dan usulan kiriman terlambat

- **Toko baru (`ata-bootstrap-toko`):** di dalam transaksi yang sama saat `tenant` dan `store` dibuat, server menanam 13 akun awal dan membuat 2 periode bulanan terbuka (**bulan berjalan + 1 bulan ke depan** berdasarkan `store.timezone`). Aman diulang (`ON CONFLICT DO NOTHING`).
- **Toko lama (`ata-siapkan-buku-besar`):** perintah operator hanya menerima **`--tenant-id <uuid>`** (tanpa `--semua-tenant`), wajib memakai peran non-admin (`ata_app`), dan tidak melonggarkan RLS *fail-closed*. Aman dijalankan ulang tanpa membuka kembali periode yang sudah ditutup.
- **Syarat wajib untuk `4B.2`:** saat mesin jurnal berjalan, periode bulan berjalan dibuat otomatis secara idempoten (aman diulang, dan periode yang sudah ditutup tidak pernah dibuka kembali).
- **Usulan aturan untuk kiriman terlambat (untuk dibahas & dikunci di `4B.2`):**
  - Jika bulan asal kejadian (`source_date`) masih memiliki periode **terbuka**, bukukan di periode bulan asal tersebut (`posting_date = source_date`).
  - Jika periode bulan asal sudah **ditutup** atau **tidak pernah dibuat**, bukukan di periode **bulan berjalan** yang terbuka dengan tetap menyimpan `source_date` asli kejadian.

## Akibat

- Buku besar siap menampung jurnal seimbang, berurutan, dan tidak bisa diubah langsung di tingkat database PostgreSQL 19.
- Data lintas tenant atau lintas toko ditolak oleh *foreign key* dan RLS *fail-closed*.
- `4B.1` tidak menambah ketergantungan library baru di `Cargo.toml` / `Cargo.lock`. Tanggal periode dan tanggal jurnal dikirim sebagai teks ISO (`YYYY-MM-DD`) dan diubah menjadi `::text::date` di SQL.
