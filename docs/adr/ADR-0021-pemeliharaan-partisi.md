# ADR-0021: Pemeliharaan Partisi Otomatis dan Kiriman Offline Bulan Lama (`BUG-0012`)

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (Pilihan 1A, 2B, dengan tambahan `lock_timeout` error sementara dan rujukan `BUG-0013`)
- **Terkait:** `docs/BUG.md` (`BUG-0012`, rujukan `BUG-0013`), `docs/Rancangan_Ata_revisi.md` bagian 10.1 dan 11, `docs/adr/ADR-0014-postgresql-19-dan-skema-server.md`

## Konteks
Pada migrasi `0003_partisi.sql`, fungsi `ata_ensure_partitions` hanya dipanggil sekali saat migrasi (3 hari `outbox`, 2 minggu `command_log`, 2 bulan buku besar), bukan `SECURITY DEFINER`, tidak ada penjadwal otomatis, dan `ata_app` tidak bisa membuatnya. Akibatnya, setelah partisi awal habis atau saat perangkat offline mengirim transaksi bulan lama (rancangan bagian 11), penyimpanan gagal.

Pemeriksaan terhadap migrasi `0006_sync_downlink.sql` memastikan tidak ada tabel berpartisi baru di `0006` (`sync_tenant_cursor` dan `sync_change_log` adalah tabel biasa).

## Keputusan
1. **Migrasi baru `server/migrations/0007_pemeliharaan_partisi.sql` (tanpa mengubah `0001–0006`):**
   - Membuat peran kemampuan `ata_maint` (`NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOLOGIN`) tanpa hak baca/tulis tabel transaksi.
   - Mendefinisikan ulang `ata_ensure_partitions(p_ref_date date)` sebagai `SECURITY DEFINER` dengan `SET search_path = pg_catalog, public, pg_temp`, dimiliki oleh peran migrasi/admin pemilik tabel, dengan cakupan lebih lega:
     - `outbox` harian: hari ini + **7 hari** ke depan.
     - `command_log` mingguan: minggu ini + **4 minggu** ke depan.
     - 6 tabel buku besar bulanan (`sale`, `sale_line`, `payment`, `payment_event`, `stock_movement`, `chain_checkpoint`): bulan ini + **3 bulan** ke depan.
   - Memperkeras fungsi internal `ata_create_*_partition` dengan `search_path = pg_catalog, public, pg_temp`, daftar putih nama tabel (*allowlist*), dan pencabutan hak akses langsung partisi anak dari `PUBLIC, ata_app, ata_outbox, ata_maint`.
   - Menambah fungsi sempit `ata_ensure_business_date_partition(p_business_date date)` (`SECURITY DEFINER`, `SET search_path = pg_catalog, public, pg_temp`, `pg_advisory_xact_lock`):
     - Hanya membuat partisi bulanan untuk 6 tabel buku besar (tidak bisa memilih nama tabel).
     - Menolak `NULL`, tanggal `< 2020-01-01`, dan tanggal `> (now() AT TIME ZONE 'UTC')::date + 31`.
   - Hak eksekusi minimum (Pilihan 1A):
     - `ata_ensure_partitions(date)`: hanya `ata_maint`.
     - `ata_ensure_business_date_partition(date)`: hanya `ata_app` dan `ata_maint`.
     - Ketiga fungsi `ata_create_*_partition`: dicabut dari `PUBLIC, ata_app, ata_outbox, ata_maint`.

2. **Akun login `ata_maint_worker` dan `SET LOCAL ROLE ata_maint`:**
   - `ata_maint` tetap `NOLOGIN NOINHERIT` tanpa kata sandi di migrasi.
   - Di setiap lingkungan (lokal, CI, produksi), administrator membuat akun login khusus (kata sandi disimpan di secret manager, **jangan** ditulis di repo):
     ```sql
     -- Jalankan sebagai administrator PostgreSQL (ganti placeholder kata sandi dari secret manager)
     CREATE ROLE ata_maint_worker
       LOGIN
       NOINHERIT
       NOSUPERUSER
       NOCREATEDB
       NOCREATEROLE
       NOREPLICATION
       NOBYPASSRLS
       PASSWORD '<KATA_SANDI_DARI_SECRET_MANAGER>';

     GRANT ata_maint TO ata_maint_worker;
     ```
   - `ATA_MAINT_DATABASE_URL` memakai akun `ata_maint_worker`.
   - Setiap transaksi pemeliharaan partisi wajib menjalankan `SET LOCAL ROLE ata_maint;` dan `SET LOCAL lock_timeout = '5s';` di awal transaksi agar hak peran dan batas tunggu kunci tidak terbawa di pool koneksi.

3. **Alur penguncian aman di `ata-server`:**
   - Pembuatan partisi bulan lama dijalankan dalam **transaksi pendek terpisah** (`SET LOCAL lock_timeout = '5s';`) sebelum transaksi utama `terima_perintah` / `impor_produk_csv`:
     - Hanya setelah perangkat (atau otorisasi `owner`/`manager` untuk impor CSV) lolos pemeriksaan awal.
     - Hanya jika query ringan ke `pg_inherits`/`pg_class` menunjukkan ada partisi bulanan yang belum ada.
   - Jika pembuatan partisi gagal karena `lock_timeout` (`SQLSTATE 55P03`), server mengembalikan **error sementara** (`503 Service Unavailable`) agar perangkat mengirim ulang nanti — **tidak** dikarantina dan **tidak** memajukan `last_seq`.

4. **Startup *fail-fast* dan penjadwal berkala (Pilihan 2B):**
   - `ata-server` menolak menyala jika `ATA_MAINT_DATABASE_URL` kosong, kecuali opsi eksplisit dev/tes `ATA_DISABLE_PARTITION_SCHEDULER=1` diaktifkan (mencetak peringatan keras ke `stderr`).
   - Saat start (sebelum `bind_rustls` menerima request), server menjalankan `ata_ensure_partitions` sekali; jika gagal, server berhenti.
   - Pekerja latar belakang berjalan setiap **6 jam**; jika gagal, mencatat error jelas ke `stderr` dan mencoba ulang dalam **5 menit**.

## Alasan
- Menjaga prinsip hak paling minim (`ata_app` tidak punya `CREATE TABLE`, tidak bisa memanggil `ata_ensure_partitions` atau memilih nama tabel bebas).
- Mencegah `ACCESS EXCLUSIVE` lock pembuatan partisi memanjang atau membekukan transaksi penjualan aktif.
- Menjamin kiriman lama dari perangkat offline tetap diterima sesuai rancangan bagian 11.

## Akibat
- Deployment produksi dan CI wajib menyediakan akun `ata_maint_worker` dan mengisi `ATA_MAINT_DATABASE_URL`.
- Kiriman dengan `business_date` di luar batas valid (`< 2020-01-01` atau `> hari ini + 31 hari`, mis. jam HP salah) ditolak permanen dan berpotensi menahan antrean sampai karantina `BUG-0013` ditangani.
