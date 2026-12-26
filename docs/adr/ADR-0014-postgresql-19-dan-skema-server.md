# ADR-0014: PostgreSQL 19.0, Peran Aplikasi, RLS Fail-Closed, dan Partisi Awal

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/rfc/RFC-0005-postgresql-19-dan-skema-server.md`, `docs/ROADMAP.md` tugas `3.1`, `docs/Rancangan_Ata_revisi.md` bagian 4, 10, 10.1, 17.1–17.2

## Konteks
Tugas `3.1` menerapkan skema server inti bagian 10 serta aturan peran dan partisi bagian 10.1. Pemilik meminta penggunaan PostgreSQL 19 menggantikan PostgreSQL 18 yang tertulis pada rancangan awal.

## Keputusan
1. **Menggunakan PostgreSQL 19.0** (`postgres:19.0-bookworm`) di Docker Compose lokal dan sebagai layanan container di GitHub Actions CI.
   - Mount volume diarahkan ke `/var/lib/postgresql` mengikuti tata letak `PGDATA` PG 18+.
   - Autentikasi menggunakan `scram-sha-256`.
2. **Skema inti (`server/migrations/0001_skema_inti.sql`):**
   - Ekstensi `btree_gist` (hanya dipakai untuk `uuid` dan `tstzrange` pada `price`, tidak terdampak perubahan `inet`/`cidr` di PG 19).
   - 22 tabel ber-tenant sesuai rancangan bagian 10 dengan `ENABLE` dan `FORCE ROW LEVEL SECURITY`.
   - Kebijakan RLS `tenant_only` menggunakan `tenant_id = current_setting('app.tenant_id')::uuid` (Pilihan A: *fail-closed* keras bila `SET LOCAL app.tenant_id` lupa dipanggil).
3. **Pemisahan peran (`server/migrations/0002_peran_dan_hak.sql`):**
   - Pemilik tabel adalah peran migrasi/admin (bukan peran aplikasi).
   - `ata_app`: bukan superuser, tanpa `BYPASSRLS`, bukan pemilik tabel, dan tidak diberi akses langsung ke partisi. Tabel buku besar (`sale`, `sale_line`, `payment`, `payment_event`, `stock_movement`, `cash_movement`, `chain_checkpoint`, `command_log`) hanya diberi hak `SELECT` dan `INSERT` (tanpa `UPDATE` dan `DELETE`). `UPDATE` hanya diberikan pada tabel/kolom yang diizinkan bagian 10.1.
   - `ata_outbox`: peran terpisah (bukan superuser, tanpa `BYPASSRLS`, bukan pemilik tabel) dengan kebijakan RLS sendiri pada tabel `outbox` untuk membaca (`SELECT`) dan menandai terkirim (`UPDATE (published_at)`) lintas semua tenant.
4. **Partisi (`server/migrations/0003_partisi.sql`):**
   - Fungsi pembuat partisi otomatis: bulanan untuk buku besar (`sale`, `sale_line`, `payment`, `payment_event`, `stock_movement`, `chain_checkpoint`), mingguan untuk `command_log`, dan harian untuk `outbox`.
   - Tanpa `GRANT` langsung pada tabel partisi anak kepada `ata_app` maupun `ata_outbox`.
5. **Pengujian tanpa library Rust baru:**
   - Skrip `server/tests/uji_skema_pg.sh` memakai `psql` di dalam/terhubung ke container `postgres:19.0-bookworm`.

## Alasan
- Menjaga skema, RLS, hak akses, dan partisi persis mengikuti rancangan bagian 10 dan 10.1.
- `current_setting('app.tenant_id')::uuid` langsung gagal dengan pesan jelas bila kode lupa memanggil `SET LOCAL app.tenant_id`.
- Pemisahan `ata_app` dan `ata_outbox` memastikan kebocoran satu peran tidak membuka akses ke tabel atau hak yang tidak seharusnya.

## Akibat
- Karena PostgreSQL 19.0 baru dirilis (19 November 2026), rilis minor berikutnya wajib dipantau dan diperbarui sebelum dipakai di lingkungan toko sungguhan.
- Library Rust server dan API HTTPS baru ditambahkan pada tugas `3.2`.
