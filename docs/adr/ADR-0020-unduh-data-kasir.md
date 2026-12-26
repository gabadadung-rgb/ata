# ADR-0020: Unduh Data ke Kasir (Arah Turun / Tugas 4.1)

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (pilihan 1A, 2A, 3A, 4A)
- **Terkait:** `docs/rfc/RFC-0011-unduh-data-kasir.md`, `docs/ROADMAP.md` tugas `4.1`, `docs/Rancangan_Ata_teknis.md` bagian 2.5 dan 3, `docs/Rancangan_Ata_revisi.md` bagian 5, 5.1, 6, 8, 9, 10, 10.1, 12, 13.1–13.3, `docs/adr/ADR-0014-postgresql-19-dan-skema-server.md`, `docs/adr/ADR-0018-kewajiban-tes-adversarial.md`, `docs/adr/ADR-0019-impor-csv.md`, `docs/BUG.md` (`BUG-0007`, `BUG-0010`)

## Konteks
Tugas `4.1` membutuhkan mekanisme sinkronisasi arah turun (pusat ke kasir) yang memakai format baku berversi untuk online maupun paket USB bertanda tangan, cursor PostgreSQL 19 yang tidak melewatkan baris saat transaksi commit terlambat, penerapan atomik di SQLite/SQLCipher lokal, serta penutupan `BUG-0007` (anti-bocor harga beli) dan `BUG-0010` (paginasi cursor & batas ukuran).

## Keputusan
1. **Format Protobuf baku berversi (`crates/ata-core/proto/unduh.proto`):**
   - `DownlinkEnvelope` (`format_version = 1`, `payload`, `payload_hash` BLAKE3 berdomain `"ata.downlink.v1"`, `alg_suite`, `key_id`, `signature` Ed25519) dipakai sama untuk jalur online maupun paket USB bertanda tangan.
   - `DownlinkPacket` memuat perubahan `product`, `barcode`, `price`, `user`, dan `role` (dengan operasi `UPSERT` dan `DELETE`/tombstone), uang bulat rupiah (`int64`), tanpa field harga beli.
2. **Mekanisme cursor PostgreSQL 19 (Pilihan 1A):**
   - Counter ter-serialisasi per tenant (`sync_tenant_cursor`, dikunci `FOR UPDATE` dalam transaksi mutasi data induk) dan tabel append-only `sync_change_log` dengan RLS *fail-closed* (`ata_app` + `set_config('app.tenant_id', $1, true)`).
   - `cursor` tetap satu `bigint`/`i64` (selaras langsung dengan `device_state.sync_cursor`), mustahil *out-of-order*, dan rollback tidak meninggalkan celah.
   - `sync_change_log.payload` memiliki `CHECK` yang menolak key `unit_cost` dan `avg_cost`.
3. **Migrasi server baru `server/migrations/0006_sync_downlink.sql` (Pilihan 2A):**
   - Migrasi `0001–0005` tidak diubah.
   - Menambah kolom `product.active boolean NOT NULL DEFAULT true`, tabel `sync_tenant_cursor`, tabel `sync_change_log`, dan indeks paginasi `(tenant_id, store_id, change_seq)`.
   - Melakukan *backfill* otomatis data induk yang sudah ada ke `sync_change_log` per tenant agar kasir yang mulai dari `cursor = 0` langsung menerima seluruh katalog/pengguna/peran eksisting.
4. **Penyimpanan peran dan penerapan atomik lokal di `ata-core` (Pilihan 3A):**
   - Migrasi lokal baru `crates/ata-core/migrations/0004_role_assignment.sql` tanpa mengubah migrasi `0001–0003`.
   - `terapkan_paket_unduh` berjalan dalam satu transaksi `BEGIN IMMEDIATE`: validasi amplop, hash BLAKE3, tanda tangan USB, kecocokan `tenant_id`/`store_id`, urutan `cursor`, penerapan perubahan (`failed_tries` dan `locked_until` lokal tetap dipertahankan), penurunan deterministik `app_user.role` (`owner > manager > supervisor > cashier`), lalu memajukan `device_state.sync_cursor` tepat sebelum `COMMIT`.
5. **Verifikasi tanda tangan paket USB tanpa crate baru (Pilihan 4A):**
   - `ata-core` memakai trait `PemverifikasiTandaTangan` (*fail-closed*) tanpa menambah crate kripto/C baru (menghindari risiko patahnya build silang Android).
   - `ata-server` menyediakan implementasi Ed25519 konkret memakai `aws-lc-rs = "=1.20.0"` yang sudah ada di `Cargo.lock`.
6. **Penutupan `BUG-0007` dan `BUG-0010`:**
   - Jalur unduh tidak pernah menyentuh `stock_movement`, `stock_balance`, atau `opening_stock_import`.
   - Endpoint `GET /v1/sync/downlink` memakai paginasi `cursor` (default 200, maks keras 1.000 item per paket, maks 1 MiB terenkode Protobuf).
   - `StorePg::ambil_katalog_kasir_halaman` ditambahkan untuk pembacaan katalog kasir berpaginasi.
7. **Tanpa crate Rust baru:** 0 dependency baru; `Cargo.lock` tidak berubah.

## Alasan
- Menjamin integritas arah turun (nol baris terlewat, atomik di lokal, anti-bocor harga beli) tanpa menambah dependensi baru atau mengubah migrasi lama.
- Menjaga kesederhanaan audit dan kompatibilitas build Android.

## Akibat
- Autentikasi perangkat (mTLS / tanda tangan HTTP per request) untuk `GET /v1/sync/downlink` mengikuti jadwal tugas `5.5` (sama seperti `BUG-0002` pada `POST /v1/commands`).
- Endpoint mutasi data induk web pemilik nantinya wajib memanggil helper `catat_perubahan_sync_tx` agar setiap perubahan selalu tercatat di `sync_change_log`.
