# ADR-0026: Aturan `device_code`, `store_code`, dan CLI `ata-buat-kode-daftar`

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (tugas `4.2b.1`)
- **Terkait:** `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/adr/ADR-0024-sambungan-android-ke-server.md`, `docs/adr/ADR-0025-validasi-bootstrap-toko.md`, `crates/ata-server/src/enroll.rs`, `crates/ata-server/src/store.rs`, `crates/ata-server/src/bin/ata-buat-kode-daftar.rs`, `crates/ata-server/tests/kode_daftar_cli_pg.rs`

## Konteks
Agar aplikasi Android dapat mendaftar dan mengetahui kode toko (`store_code`) dari server, serta agar operator dapat membuat kode daftar sekali pakai tanpa membuka endpoint HTTP admin, diperlukan pembaruan pada `BalasanDaftarPerangkat` dan CLI internal `ata-buat-kode-daftar`.

## Keputusan
1. **Validasi `device_code`:** wajib `1..=16` karakter setelah `trim()`, hanya boleh huruf ASCII `A-Z`, `a-z`, angka `0-9`, dan tanda hubung `-`.
2. **`store_code` pada `BalasanDaftarPerangkat`:** `tukar_kode_daftar` membaca `store.store_code` dalam transaksi pendaftaran yang sama dan mengembalikannya di JSON balasan `POST /v1/devices/enroll`.
3. **CLI `ata-buat-kode-daftar`:**
   - Memakai ulang `pastikan_peran_bukan_admin` (`ADR-0025`) sehingga menolak peran database `superuser` maupun non-superuser yang memiliki `BYPASSRLS`, baik di awal CLI maupun di dalam `StorePg::buat_kode_daftar`.
   - Mencetak `tenant_id`, `store_id`, `code_id`, `device_code`, `ttl_seconds`, dan `enrollment_code` sekali pakai ke stdout.
   - Tidak menambah library baru (`Cargo.lock` tidak berubah).

## Alasan
- Menjaga kode perangkat singkat, aman dipakai di UI/QR/nama perangkat, dan bebas karakter aneh.
- Menjaga isolasi tenant RLS *fail-closed* bahkan jika operator keliru memberikan kredensial superuser atau `BYPASSRLS`.
