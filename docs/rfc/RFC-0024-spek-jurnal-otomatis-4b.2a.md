# RFC-0024: Spesifikasi Pekerja Jurnal Otomatis `4B.2a` (Kejadian yang Sudah Ada)

- **Status:** Usulan (**dokumen saja — tunggu persetujuan pemilik sebelum menulis kode**)
- **Tanggal:** 2026-12-29
- **Acuan:** `docs/Rancangan_Ata_akuntansi.md` bagian 2–6; `docs/adr/ADR-0038-bagan-akun-awal-4b.md` (Disetujui); `docs/rfc/RFC-0020-spek-coa-dan-jurnal-4b.md` (Usulan); `docs/ROADMAP.md` tugas `4B.2a`
- **Cakupan:** hanya kejadian (`outbox.event_type`) yang **sudah diproduksi oleh kode server saat ini**. Perintah baru (`4C`–`4G`) dikerjakan di `4B.2b`.

## 1. Masalah dan Tujuan

Tugas `4B.1` (selesai, `ADR-0038`) sudah membangun tabel buku besar (`account`, `accounting_period`, `journal_entry`, `journal_line`) dan 13 akun awal di PostgreSQL 19. Langkah berikutnya (`4B.2a`) adalah membuat pekerja otomatis yang membaca `outbox` dan mencatat jurnal berpasangan secara **idempoten**, **seimbang**, dan **tidak pernah mengubah jurnal lama**.

## 2. Fakta Kode Saat Ini (Temuan Nyata dari Repo)

Hasil pemeriksaan langsung pada `crates/ata-server/src/store/` menunjukkan `outbox.event_type` yang sudah ditulis saat ini adalah:

| `outbox.event_type` | Lokasi kode | Isi payload saat ini | Kekurangan untuk jurnal `4B.2a` |
|---|---|---|---|
| `opening_stock_recorded` | `store/impor.rs:493` | `store_id`, `product_id`, `business_date`, `movement_id`, `source_id`, `qty`, `unit_cost` | Lengkap. Bila `unit_cost` = `NULL`, wajib dilewati (`"modal belum diisi"`) |
| `session_opened` | `store/sesi.rs` | `session_id`, `opening_cash` *(periksa field lengkap saat implementasi)* | Perlu `store_id` & `business_date` (bisa JOIN `cash_session`) |
| `sale_completed` | `store/penjualan.rs:487` | `sale_id`, `session_id`, `receipt_no`, `business_date`, `total`, `cart_discount`, `paid`, `change_due`, `needs_review`, `needs_amount_review` | Belum memuat `store_id`, rincian metode bayar (`payment`), dan jumlah diskon per baris (`sale_line.discount`). Worker perlu membaca `sale`/`sale_line`/`payment`/`cash_session` |
| `cash_moved` | `store/sesi.rs:282` | `movement_id`, `session_id`, `amount`, `category`, `reason`, `needs_review` | Belum memuat `store_id` & `business_date` (ambil via JOIN `cash_session`) |
| `session_closed` | `store/sesi.rs:343` | `session_id`, `counted_cash`, `difference`, `deposited_cash` | Belum memuat `store_id` & `business_date` (ambil via JOIN `cash_session`) |
| `checkpoint_recorded` | `store/sesi.rs:423` | checkpoint rantai | Non-keuangan (**tidak membuat jurnal**; langsung ditandai selesai) |

## 3. Pemetaan Jurnal `4B.2a` (Memakai 13 Akun Awal `ADR-0038`)

| `event_type` | `source_type` jurnal | `source_id` | Debit | Kredit | Catatan |
|---|---|---|---|---|---|
| `opening_stock_recorded` | `opening_stock` | `source_id` dari payload | `1310 Persediaan` | `3120 Ekuitas Saldo Awal` | Nilai = `round_half_away_from_zero(qty × unit_cost)`. Jika `unit_cost` = `NULL`: **tidak dijurnal Rp 0**, ditandai `"modal belum diisi"` |
| `session_opened` | `opening_float` | `session_id` | `1110 Kas Laci` | `1120 Kas Toko / Bank` | Hanya jika `opening_cash > 0` |
| `sale_completed` | `sale` | `sale_id` | `1110 Kas Laci` (tunai) atau `1210 Piutang Non-Tunai` (non-tunai) + `4120 Potongan Penjualan` (`cart_discount + sum(sale_line.discount)`) | `4110 Penjualan` (kotor) | Wajib seimbang tepat dalam rupiah bulat |
| `sale_completed` *(HPP)* | `sale_cogs` | `sale_id` | `5110 Beban HPP` | `1310 Persediaan` | **Pertanyaan terbuka #1:** hitung sederhana di `4B.2a` atau tunggu mesin rata-rata bergerak `4B.3`? |
| `cash_moved` (`LISTRIK_AIR`, `SEWA`, `PERLENGKAPAN`, `LAINNYA`) | `cash_move` | `movement_id` | `5210 Beban Operasional` | `1110 Kas Laci` | Kategori `LAINNYA` mengikuti `ADR-0038` (Pilihan A → `5210` + tetap ditandai di daftar periksa pemilik). Jika arah kas masuk (positif), Debit/Kredit dibalik |
| `cash_moved` (`GAJI`) | `cash_move` | `movement_id` | `5220 Beban Gaji & Upah` | `1110 Kas Laci` | Sesuai `ADR-0038` |
| `cash_moved` (`AMBIL_PRIBADI`) | `cash_move` | `movement_id` | `3130 Prive Pemilik` | `1110 Kas Laci` | Sesuai `ADR-0038` |
| `cash_moved` (`SETOR_BANK`) | `cash_move` | `movement_id` | `1120 Kas Toko / Bank` | `1110 Kas Laci` | Pindah kas internal |
| `session_closed` *(selisih)* | `session_diff` | `session_id` | Kurang: `5250 Selisih Kas` / Lebih: `1110 Kas Laci` | Kurang: `1110 Kas Laci` / Lebih: `5250 Selisih Kas` | Hanya jika `difference != 0` |
| `session_closed` *(setoran)* | `session_deposit` | `session_id` | `1120 Kas Toko / Bank` | `1110 Kas Laci` | Hanya jika `deposited_cash > 0` |
| `checkpoint_recorded` | *(tidak ada)* | — | — | — | Non-keuangan |

## 4. Aturan Teknis & Keamanan Pekerja

1. **Idempoten:** `journal_entry` sudah memiliki `UNIQUE (tenant_id, source_type, source_id)`. Jika worker diulang dua kali, `ON CONFLICT (tenant_id, source_type, source_id) DO NOTHING` memastikan jurnal tetap tepat satu.
2. **Pemisahan peran database (RLS *fail-closed*):**
   - `ata_outbox` (`0002_peran_dan_hak.sql`) hanya punya `SELECT` dan `UPDATE (published_at)` pada `outbox`.
   - Saat menulis `journal_entry`, `journal_line`, dan memastikan periode terbuka, worker memakai koneksi peran **`ata_app`** dengan `set_config('app.tenant_id', $1, true)` di dalam satu transaksi database.
   - `outbox.published_at` baru diisi **setelah** transaksi jurnal berhasil di-commit.
3. **Periode tertutup & kiriman terlambat (`ADR-0038`):**
   - Sebelum menulis jurnal, worker memastikan periode bulan berjalan terbuka secara idempoten (`pastikan_periode_bulanan_dari_tz_tx`).
   - Jika periode bulan `source_date` masih terbuka → `posting_date = source_date`.
   - Jika periode bulan `source_date` sudah ditutup atau belum pernah dibuat → `posting_date` memakai tanggal bulan berjalan yang terbuka, sedangkan `source_date` tetap tanggal asli kejadian.
4. **Kegagalan satu kejadian tidak mematikan kasir:** penjualan tetap tersimpan di tabel operasional; jika ada kejadian gagal dijurnal, dicatat error jelas tanpa menandai `published_at` agar dapat diulang atau diperiksa.

## 5. Daftar Pertanyaan / Keputusan Sebelum Kode `4B.2a` Ditulis

1. **Jurnal HPP (`sale_cogs`):** apakah `4B.2a` langsung menerbitkan `sale_cogs` sederhana dari `stock_balance.avg_cost` saat tersedia, atau `sale_cogs` ditunda ke `4B.3`?
2. **Kolom tambahan `outbox.payload`:** apakah cukup membaca `store_id` / `sale_line.discount` lewat `SELECT` JOIN di worker (tanpa mengubah kode penulis `outbox` yang sudah ada)? *(Saran: ya, lebih minimal dan aman untuk event lama yang sudah terlanjur ada di `outbox`.)*
3. **Persetujuan `RFC-0020`:** apakah aturan `source_type`/`source_id` dan kiriman terlambat di atas disetujui untuk dijadikan **ADR** tugas `4B.2a`?
