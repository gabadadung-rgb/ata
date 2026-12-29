# RFC-0024: Spesifikasi Pekerja Jurnal Otomatis `4B.2a` (Kejadian yang Sudah Ada)

- **Status:** **Disetujui** (2026-12-29, lihat `docs/adr/ADR-0040-jurnal-otomatis-4b.2a-dan-antrean-retry.md`)
- **Tanggal:** 2026-12-29
- **Acuan:** `docs/Rancangan_Ata_akuntansi.md` bagian 2–6; `docs/adr/ADR-0038-bagan-akun-awal-4b.md` (Disetujui); `docs/rfc/RFC-0020-spek-coa-dan-jurnal-4b.md` (Usulan); `docs/ROADMAP.md` tugas `4B.2a` dan `4B.3`
- **Cakupan `4B.2a`:** hanya kejadian (`outbox.event_type`) yang **sudah diproduksi oleh kode server saat ini**, **TANPA `sale_cogs` (HPP)** karena `sale_cogs` **ditunda ke `4B.3`**. Perintah baru (`4C`–`4G`) dikerjakan di `4B.2b`.

## 1. Masalah dan Tujuan

Tugas `4B.1` (selesai, `ADR-0038`) sudah membangun tabel buku besar (`account`, `accounting_period`, `journal_entry`, `journal_line`) dan 13 akun awal di PostgreSQL 19. Langkah berikutnya (`4B.2a`) adalah membuat pekerja otomatis yang membaca `outbox` dan mencatat jurnal berpasangan secara **idempoten**, **seimbang**, **tahan gagal** (antrean periksa + ulang otomatis), dan **tidak pernah mengubah jurnal lama**.

## 2. Fakta Kode Saat Ini & Strategi JOIN di Pekerja

Penulis `outbox` yang sudah ada **tidak diubah** di `4B.2a`. Pekerja membaca kolom pelengkap lewat `SELECT` JOIN di dalam database saat memproses event:

| `outbox.event_type` | Lokasi kode | Sumber data pelengkap (JOIN) | Catatan |
|---|---|---|---|
| `opening_stock_recorded` | `store/impor.rs:493` | Sudah lengkap di payload (`store_id`, `product_id`, `business_date`, `movement_id`, `source_id`, `qty`, `unit_cost`) | Bila `unit_cost` = `NULL`, wajib dilewati (`"modal belum diisi"`) |
| `session_opened` | `store/sesi.rs` | JOIN `cash_session` untuk `store_id` & `business_date` | Hanya jika `opening_cash > 0` |
| `sale_completed` | `store/penjualan.rs:487` | JOIN `cash_session` (`store_id`, `business_date`), `payment` (tunai vs non-tunai), dan `sale_line` (`SUM(discount)`) | `sale_cogs` **tidak** dibuat di `4B.2a` (ditunda ke `4B.3`) |
| `cash_moved` | `store/sesi.rs:282` | JOIN `cash_session` untuk `store_id` & `business_date` | Kategori `LAINNYA` → `5210` + daftar periksa (`ADR-0038`) |
| `session_closed` | `store/sesi.rs:343` | JOIN `cash_session` untuk `store_id` & `business_date` | Selisih & setoran tutup kasir |
| `checkpoint_recorded` | `store/sesi.rs:423` | Tidak perlu JOIN | Non-keuangan (**tidak membuat jurnal**; langsung ditandai selesai) |

## 3. Pemetaan Jurnal `4B.2a` (Memakai 13 Akun Awal `ADR-0038`)

| `event_type` | `source_type` jurnal | `source_id` | Debit | Kredit | Catatan |
|---|---|---|---|---|---|
| `opening_stock_recorded` | `opening_stock` | `source_id` dari payload | `1310 Persediaan` | `3120 Ekuitas Saldo Awal` | Nilai = `round_half_away_from_zero(qty × unit_cost)`. Jika `unit_cost` = `NULL`: **tidak dijurnal Rp 0**, masuk daftar `"modal belum diisi"` |
| `session_opened` | `opening_float` | `session_id` | `1110 Kas Laci` | `1120 Kas Toko / Bank` | Hanya jika `opening_cash > 0` |
| `sale_completed` | `sale` | `sale_id` | `1110 Kas Laci` (tunai) atau `1210 Piutang Non-Tunai` (non-tunai) + `4120 Potongan Penjualan` (`cart_discount + sum(sale_line.discount)`) | `4110 Penjualan` (kotor) | Wajib seimbang tepat dalam rupiah bulat |
| `cash_moved` (`LISTRIK_AIR`, `SEWA`, `PERLENGKAPAN`, `LAINNYA`) | `cash_move` | `movement_id` | `5210 Beban Operasional` | `1110 Kas Laci` | `LAINNYA` mengikuti `ADR-0038` (Pilihan A → `5210` + tetap ditandai di daftar periksa pemilik). Jika kas masuk (positif), Debit/Kredit dibalik |
| `cash_moved` (`GAJI`) | `cash_move` | `movement_id` | `5220 Beban Gaji & Upah` | `1110 Kas Laci` | Sesuai `ADR-0038` |
| `cash_moved` (`AMBIL_PRIBADI`) | `cash_move` | `movement_id` | `3130 Prive Pemilik` | `1110 Kas Laci` | Sesuai `ADR-0038` |
| `cash_moved` (`SETOR_BANK`) | `cash_move` | `movement_id` | `1120 Kas Toko / Bank` | `1110 Kas Laci` | Pindah kas internal |
| `session_closed` *(selisih)* | `session_diff` | `session_id` | Kurang: `5250 Selisih Kas` / Lebih: `1110 Kas Laci` | Kurang: `1110 Kas Laci` / Lebih: `5250 Selisih Kas` | Hanya jika `difference != 0` |
| `session_closed` *(setoran)* | `session_deposit` | `session_id` | `1120 Kas Toko / Bank` | `1110 Kas Laci` | Hanya jika `deposited_cash > 0` |
| `checkpoint_recorded` | *(tidak ada)* | — | — | — | Non-keuangan |

## 4. Antrean Periksa, Ulang Otomatis (*Retry*), dan Keamanan

Sesuai `docs/Rancangan_Ata_akuntansi.md` bagian 3 nomor 6: *"Jika gagal, penjualan tetap tersimpan, kejadian masuk antrean periksa dan diulang."*

1. **Idempoten:** `journal_entry` memiliki `UNIQUE (tenant_id, source_type, source_id)`. Jika worker diulang dua kali, `ON CONFLICT (tenant_id, source_type, source_id) DO NOTHING` menjamin jurnal tetap tepat satu.
2. **Pemisahan peran database (RLS *fail-closed*):**
   - `ata_outbox` (`0002_peran_dan_hak.sql`) hanya punya `SELECT` dan `UPDATE (published_at)` pada `outbox`.
   - Saat menulis jurnal dan memastikan periode terbuka, worker memakai koneksi peran **`ata_app`** dengan `set_config('app.tenant_id', $1, true)` di dalam satu transaksi database.
   - `outbox.published_at` baru diisi **setelah** transaksi jurnal berhasil di-commit.
3. **Antrean periksa & ulang otomatis (usulan tabel baru lewat migrasi `0013+`):**
   - `journal_retry_queue` (RLS *fail-closed* per `tenant_id`, *append-only* status lewat catatan baru atau kolom operasional terisolasi sesuai keputusan ADR saat implementasi):
     - `tenant_id`, `event_id` (unik), `event_type`, `attempts` (penghitung percobaan), `next_retry_at` (*exponential backoff*: mis. 10 dtk → 30 dtk → 2 mnt → 10 mnt → 1 jam), `last_error`, `state` (`pending_retry` / `needs_review` / `resolved`).
   - **Error sementara** (timeout DB, deadlock): otomatis dijadwalkan ulang sesuai *backoff*.
   - **Error permanen / melewati batas percobaan** (mis. 5× gagal berturut-turut, data baris tidak lengkap, jurnal tidak seimbang): **tidak memblokir kejadian lain**; status diubah ke `needs_review` dan masuk **antrean periksa pemilik/operator**.
   - **Koreksi tidak pernah mengubah jurnal lama** — setelah masalah data/konfigurasi dibereskan, operator memicu ulang kejadian dari antrean periksa.
4. **Periode tertutup & kiriman terlambat (`ADR-0038`):**
   - Sebelum menulis jurnal, worker memastikan periode bulan berjalan terbuka secara idempoten (`pastikan_periode_bulanan_dari_tz_tx`).
   - Jika periode bulan `source_date` masih terbuka → `posting_date = source_date`.
   - Jika periode bulan `source_date` sudah ditutup atau belum pernah dibuat → `posting_date` memakai tanggal bulan berjalan yang terbuka, sedangkan `source_date` tetap tanggal asli kejadian.

## 5. Cara `4B.3` Menjurnal HPP (`sale_cogs`) untuk Penjualan Lama

Karena `sale_cogs` ditunda dari `4B.2a` ke `4B.3`, saat `4B.3` mulai aktif akan ada **penjualan lama** di tabel `sale` yang **sudah punya jurnal `sale`**, tetapi **belum punya jurnal `sale_cogs`**. Cara `4B.3` menanganinya secara aman:

1. **Pencarian penjualan lama tanpa HPP:** `4B.3` menjalankan proses *backfill* bertahap (atau pekerja terpisah) yang mencari semua `sale` milik tenant (`ORDER BY recorded_at, sale_id`) yang:
   - sudah ada jurnal `sale`, dan
   - **belum** punya baris `journal_entry` dengan `source_type = 'sale_cogs'` dan `source_id = sale.sale_id`.
2. **Perhitungan rata-rata bergerak secara berurutan:** `4B.3` memutar mutasi stok (`stock_movement`) sesuai urutan kedatangan (`recorded_at`) memakai aritmetika `i128` 4 desimal dan pembulatan *half away from zero*.
   - Jika saat penjualan terjadi barang sudah punya modal rata-rata → terbitkan jurnal **baru** `sale_cogs` (Debit `5110 Beban HPP` / Kredit `1310 Persediaan`).
   - Jika saat penjualan terjadi barang **belum pernah punya harga beli** (`"modal belum diisi"`) → jurnal `sale_cogs` tetap ditunda (tidak dianggap `Rp 0`), laporan untung ditandai `"belum lengkap"`, dan baru dijurnal sebagai `cost_adjust` saat harga beli masuk (`RFC-0020`).
   - Jika stok menjadi nol dan ada sisa pembulatan di `1310 Persediaan` → sisa pembulatan dijurnal ke `5110 Beban HPP`.
3. **Jurnal lama tidak disentuh & idempoten:**
   - Jurnal `sale` yang dibuat di `4B.2a` **tidak pernah di-UPDATE atau dihapus**.
   - `source_type = 'sale_cogs'` + `source_id = sale.sale_id` dilindungi `UNIQUE (tenant_id, source_type, source_id)`, sehingga proses *backfill* aman diulang berkali-kali tanpa pernah menggandakan HPP.
   - Jika periode bulan `source_date` penjualan lama **sudah ditutup**, `sale_cogs` dibukukan pada `posting_date` bulan berjalan yang terbuka dengan tetap menyimpan `source_date` asli penjualan (`ADR-0038`).

## 6. Keputusan yang Ditunggu Sebelum Kode `4B.2a` Ditulis

1. Apakah spesifikasi **antrean periksa + ulang otomatis** (backoff hingga 5× lalu `needs_review`) disetujui untuk dijadikan migrasi & **ADR** sebelum kode `4B.2a` dimulai?
2. Apakah penjelasan alur **backfill `sale_cogs` di `4B.3`** di atas sudah sesuai harapan pemilik?
