# RFC-0005: Penggantian PostgreSQL 18 ke PostgreSQL 19 dan Desain Skema Server Inti

- **Tanggal:** 2026-12-26
- **Status:** Disetujui (menjadi `ADR-0014`)
- **Terkait:** `docs/ROADMAP.md` tugas `3.1`, `docs/Rancangan_Ata_revisi.md` bagian 4, 10, 10.1, 17.1–17.2

## Masalah
Tugas `3.1` di `docs/ROADMAP.md` meminta pemasangan PostgreSQL dan penerapan skema server inti (bagian 10), peran aplikasi, dan partisi (bagian 10.1). Rancangan awal menyebut PostgreSQL 18, sementara pemilik meminta memakai PostgreSQL 19 yang baru dirilis pada 19 November 2026.

Ada tiga hal yang perlu diputuskan dan dicatat:
1. Penggunaan **PostgreSQL 19.0** menggantikan PostgreSQL 18, beserta catatan kompatibilitas dan risikonya.
2. Perilaku kebijakan RLS ketika variabel `app.tenant_id` belum diatur di dalam transaksi.
3. Cara pengujian otomatis skema tanpa menambah dependensi Rust baru pada tugas `3.1`.

## Hasil Cek PostgreSQL 19
Berdasarkan Docker Hub dan PostgreSQL 19.0 Release Notes (rilis 19 November 2026):
- **Image Docker resmi tersedia:** `postgres:19` dan `postgres:19.0` (termasuk varian `19.0-trixie`, `19.0-bookworm`, `19.0-alpine3.25`).
- **Lokasi volume Docker (PG 18+):** `PGDATA` berada di `/var/lib/postgresql/19/docker`, sehingga volume di Docker Compose diarahkan ke `/var/lib/postgresql` (bukan `/var/lib/postgresql/data`).
- **`uuidv7()`:** tetap bawaan dan tidak mengalami perubahan yang merusak.
- **`btree_gist`:** default opclass untuk `inet` dan `cidr` berpindah ke GiST bawaan. Skema Ata tidak terdampak karena `EXCLUDE USING gist` pada tabel `price` hanya memakai `uuid` dan `tstzrange`.
- **RLS & partisi:** tidak ada perubahan yang merusak untuk `ROW LEVEL SECURITY`, `FORCE ROW LEVEL SECURITY`, `SET LOCAL`, atau `PARTITION BY RANGE`.
- **Perubahan default lain:** `jit` default `off`, `max_locks_per_transaction` naik dari 64 ke 128, `default_toast_compression` menjadi `lz4`, `log_lock_waits` menjadi `on`, dan autentikasi `md5` memunculkan peringatan (gunakan `scram-sha-256`).

## Pilihan
1. **Versi PostgreSQL:**
   - **A1:** Tetap PostgreSQL 18.
   - **A2:** Naik ke PostgreSQL 19.0 (`postgres:19.0-bookworm` yang dikunci versinya).
2. **Perilaku RLS bila `app.tenant_id` belum di-set:**
   - **B1 (sesuai teks rancangan):** `current_setting('app.tenant_id')::uuid` — langsung melempar error (*fail-closed* keras) jika ada query yang lupa menjalankan `SET LOCAL app.tenant_id`.
   - **B2:** `NULLIF(current_setting('app.tenant_id', true), '')::uuid` — tidak error, mengembalikan 0 baris.
3. **Alat pengujian tugas `3.1`:**
   - **C1:** Skrip bash + `psql` (`server/tests/uji_skema_pg.sh`) tanpa menambah crate Rust baru.
   - **C2:** Tambah crate server Rust beserta driver PostgreSQL sejak tugas `3.1`.

## Untung rugi
- **A2** memakai versi major terbaru dengan perbaikan performa (`max_locks_per_transaction` 128, `lz4`, `jit=off`, optimasi FK dan partisi). Risikonya: versi `19.0` masih sangat baru (~5 minggu), sehingga pembaruan minor wajib dipantau sebelum dipakai untuk toko sungguhan (jadwal minor PostgreSQL berubah menjadi tiap 2 bulan mulai Februari 2027).
- **B1** langsung menangkap bug aplikasi yang lupa memanggil `SET LOCAL app.tenant_id`, sehingga mencegah bug isolasi diam-diam.
- **C1** menjaga lingkup tugas `3.1` tetap kecil dan tidak mengunci pilihan library Rust server sebelum tugas `3.2`.

## Saran
A2, B1, C1. Pemilik proyek menyetujui **A2, B1, C1**.
