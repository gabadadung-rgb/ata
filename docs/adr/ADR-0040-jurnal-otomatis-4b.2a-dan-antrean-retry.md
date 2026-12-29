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
- Pekerja dijalankan dari proses server (`main.rs` lewat `jalankan_pekerja_jurnal` setiap 10 detik) apabila `ATA_OUTBOX_DATABASE_URL` dikonfigurasi (dijadikan wajib di produksi pada tugas `5.5`).
- **`published_at` kini berarti "sudah dijurnal" (atau dilewati sebagai non-keuangan).**
  - *Akibat bila `outbox` nanti punya pembaca lain* (mis. analitik ClickHouse, notifikasi, webhook): pembaca kedua **tidak boleh** hanya membaca `WHERE published_at IS NULL`, karena baris sudah ditandai selesai oleh pekerja jurnal.
  - *Solusi saat pembaca kedua ditambah:* buat tabel kursor terpisah per konsumen (mis. `outbox_consumer_cursor`) atau kirimkan `outbox` ke aliran kejadian (*fan-out broker*).
- Pada `4B.3`, seluruh `sale` yang sudah punya jurnal `sale` tetapi belum punya `sale_cogs` akan diproses *backfill* secara idempoten lewat `UNIQUE (tenant_id, source_type, source_id)`.

## Usulan Tindak Lanjut: Penyelesaian Penjualan dengan Selisih Pembayaran

*(Belum diimplementasikan di `4B.2a` — dicatat untuk dibahas bersama alat operator `BUG-0015` / layar pemilik.)*
1. Bila `sale_completed` gagal karena `tunai_bersih + non_tunai != total`, kejadian tetap aman di `outbox` dan berpindah ke `journal_retry_queue` (`state = 'needs_review'`) tanpa memblokir event lain.
2. Pemilik memeriksa data asli `sale`, `sale_line`, `payment`, dan bukti struk.
3. Pemilik mencatat **keputusan penyelesaian *append-only*** (siapa, alasan, dan perlakuan akuntansi: selisih ke `5250 Selisih Kas` / `4120 Potongan Penjualan`, atau pembatalan `SALE_VOID = 9` / jurnal koreksi).
4. Setelah beres, alat operator memindahkan baris antrean dari `needs_review` kembali ke `pending_retry` (`next_retry_at = now()`, tanpa menghapus riwayat lama di `journal_retry_attempt`), sehingga pekerja jurnal memproses ulang secara idempoten.
