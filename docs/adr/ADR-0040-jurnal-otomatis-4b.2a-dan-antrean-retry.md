# ADR-0040: Pekerja Jurnal Otomatis `4B.2a` dan Antrean Retry/Periksa

- **Tanggal:** 2026-12-29
- **Status:** Disetujui pemilik
- **Disetujui oleh:** Pemilik proyek (2026-12-29)
- **Acuan:** `docs/Rancangan_Ata_akuntansi.md` bagian 2–6, `docs/adr/ADR-0038-bagan-akun-awal-4b.md`, `docs/rfc/RFC-0024-spek-jurnal-otomatis-4b.2a.md` (PR #71)

## Konteks

Tugas `4B.1` (`ADR-0038`) telah menyiapkan tabel buku besar dan 13 akun awal di PostgreSQL 19. Tugas `4B.2a` membangun pekerja otomatis yang membaca `outbox` dan mencatat jurnal berpasangan untuk kejadian yang sudah diproduksi oleh kode server saat ini.

## Keputusan

1. **Cakupan `4B.2a`:**
   - Memproses 6 `outbox.event_type` aktual: `opening_stock_recorded`, `session_opened`, `sale_completed`, `cash_moved`, `session_closed`, dan `checkpoint_recorded` (non-keuangan).
   - **`sale_cogs` (HPP) ditunda ke `4B.3`** (penjualan lama dari `4B.2a` akan di-*backfill* secara idempoten di `4B.3` tanpa mengubah jurnal `sale` lama).
   - Kategori kas `LAINNYA` mengikuti `ADR-0038` (Pilihan A → `5210 Beban Operasional` + tetap ditandai di daftar periksa pemilik).
   - Stok awal dengan `unit_cost = NULL` (`"modal belum diisi"`) **tidak dijurnal Rp 0**.
2. **JOIN di pekerja (penulis `outbox` tidak diubah):**
   - `store_id` dan `business_date` diambil melalui `SELECT` JOIN ke `cash_session` / `device`.
   - Total diskon baris dan pembagian bayar tunai vs non-tunai pada `sale_completed` diambil melalui `SELECT` dari `sale_line` dan `payment`.
3. **Antrean retry dan periksa (`server/migrations/0013_journal_retry_queue.sql`):**
   - **`journal_retry_queue`:** menyimpan status terkini per `(tenant_id, event_id)` (`pending_retry`, `needs_review`, `resolved`). **Boleh di-`UPDATE` statusnya** oleh `ata_app` (tidak boleh `DELETE`/`TRUNCATE`).
   - **`journal_retry_attempt`:** menyimpan **riwayat setiap percobaan secara *append-only*** (dilindungi trigger `no_change` yang menolak `UPDATE`/`DELETE`).
   - *Exponential backoff:* `10 dtk → 30 dtk → 2 mnt → 10 mnt → 1 jam`. Setelah `5` kali gagal berturut-turut, kejadian pindah ke `needs_review` tanpa memblokir kejadian lain.
   - Kedua tabel memakai RLS *fail-closed* (`app.tenant_id`).
4. **Pemisahan peran database:**
   - Peran `ata_outbox` hanya membaca `outbox` dan memperbarui `published_at` setelah jurnal berhasil di-commit (atau untuk kejadian non-keuangan).
   - Peran `ata_app` menulis `journal_entry`, `journal_line`, `accounting_period`, `journal_retry_queue`, dan `journal_retry_attempt` di dalam transaksi ber-RLS `app.tenant_id`.
5. **Kiriman terlambat & periode tertutup:**
   - Pekerja memastikan periode bulan berjalan terbuka secara idempoten (`pastikan_periode_bulanan_dari_tz_tx`).
   - Jika periode bulan `source_date` masih terbuka → `posting_date = source_date`.
   - Jika sudah ditutup atau belum dibuat → `posting_date` memakai tanggal bulan berjalan yang terbuka dengan tetap menyimpan `source_date` asli.

## Alasan

- Memisahkan `journal_retry_queue` (status saat ini) dan `journal_retry_attempt` (riwayat *append-only*) memudahkan pekerja memilih antrean retry sambil tetap menjaga jejak audit yang tidak bisa dihapus atau diubah.
- Menunda `sale_cogs` ke `4B.3` mencegah perhitungan HPP sementara yang berisiko membingungkan sebelum mesin rata-rata bergerak `i128` 4 desimal siap.
- Melakukan JOIN di pekerja menjaga perubahan tetap minimal dan langsung kompatibel dengan baris `outbox` lama.

## Akibat

- Penjualan kasir tidak pernah gagal hanya karena pembuatan jurnal gagal.
- Pada `4B.3`, seluruh `sale` yang sudah punya jurnal `sale` tetapi belum punya `sale_cogs` akan diproses *backfill* secara idempoten lewat `UNIQUE (tenant_id, source_type, source_id)`.
