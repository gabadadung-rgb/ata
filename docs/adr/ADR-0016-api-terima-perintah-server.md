# ADR-0016: API Rust HTTPS Penerima Perintah Server (`ata-server`)

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/rfc/RFC-0007-api-terima-perintah-server.md`, `docs/ROADMAP.md` tugas `3.2`, `docs/Rancangan_Ata_revisi.md` bagian 6, 10, 10.1–10.3, 13.1, 17.1–17.2, `docs/Rancangan_Ata_teknis.md` bagian 2.1–2.4, `docs/adr/ADR-0014-postgresql-19-dan-skema-server.md`

## Konteks
Tugas `3.2` membangun API Rust HTTPS untuk menerima perintah dari kasir dan mencatatnya ke PostgreSQL 19 sesuai alur `revisi 10.2` dan status balasan `teknis 2.4`, dengan tetap mematuhi RLS *fail-closed* peran `ata_app` dan tanpa mengubah migrasi `0001–0003`.

## Keputusan
1. **Crate baru `crates/ata-server`:**
   - Memakai ulang `ata-core::perintah` untuk decode Protobuf dan verifikasi rantai hash BLAKE3.
   - Menggunakan aturan lint workspace (`unsafe_code = "forbid"`, larangan `unwrap`/`expect`/`panic`/`todo`/`unimplemented`).
2. **Dependensi baru yang dikunci (`=`):**
   - `tokio = "=1.53.3"` (runtime async LTS sesuai rancangan bagian 1; dinaikkan dari `1.53.0` untuk menutup advisory `RUSTSEC-2026-0386`)
   - `axum = "=0.8.9"` (router & handler HTTP/HTTPS)
   - `axum-server = "=0.9.2"` fitur `tls-rustls` (HTTPS TLS dengan `aws-lc-rs`)
   - `rustls = "=0.23.48"` (menutup advisory keamanan `RUSTSEC-2026-0346` dan selaras rekomendasi PQC Rust Foundation)
   - `tokio-postgres = "=0.7.18"` (klien PostgreSQL async eksplisit)
   - `deadpool-postgres = "=0.14.2"` (pool koneksi async)
   - `uuid = "=1.26.0"` fitur `v7` (konversi UUID 16 byte ↔ PostgreSQL `uuid` dan pembuatan UUIDv7)
   - `serde = "=1.0.230"` & `serde_json = "=1.0.157"` (sudah ada di `Cargo.lock`)
   - `prost = "=0.14.6"` (sudah dipakai `ata-core`)
   - Dev-dependencies khusus tes: `reqwest = "=0.13.3"` dan `rcgen = "=0.14.10"`
   - Pengecualian `deny.toml` (`[bans].skip`, disetujui pemilik): `fallible-iterator@0.2.0` dan `wasi@0.11.1+wasi-snapshot-preview1` (duplikasi perantara).
3. **Pilihan A pada seluruh keputusan desain:**
   - Bungkus HTTP `POST /v1/commands`: JSON dengan field byte hex (`header`, `body`, `prev_hash`, `hash`).
   - Nilai `durable_seq`: `0` sampai mekanisme backup/replikasi pusat aktif dan teruji (tugas `5.5`).
   - Identitas tenant sementara: baca `tenant_id` dari `CommandHeader` Protobuf, jalankan `SET LOCAL app.tenant_id` di awal transaksi sebelum query pertama, lalu cocokkan `(tenant_id, store_id, device_id)` dengan baris `device` berstatus `active`. Autentikasi mTLS/tanda tangan perangkat dikunci pada tugas `3.3` / `5.5`.
   - Cakupan perintah: 5 perintah MVP (`SESSION_OPEN`, `SALE_COMPLETE`, `CASH_MOVE`, `SESSION_CLOSE`, `CHECKPOINT`). `cash_movement.category` disimpan sebagai awalan pada `reason` dan di payload `outbox` tanpa mengubah migrasi `0001`.
4. **Kepatuhan angka & hak database:**
   - Uang: `i64` rupiah bulat.
   - Jumlah barang (`qty_milli: i64`): diformat ke string desimal 3 angka (`"1.500"`) dan di-cast ke `numeric(18,3)` di SQL — tanpa `f32`/`f64`.
   - Koneksi wajib memakai peran `ata_app` (bukan superuser/pemilik tabel, tanpa `BYPASSRLS`).
   - `stock_balance` diperbarui berurutan menurut `(store_id, product_id)`.

## Alasan
- Menjamin `NoLoss` (`durable_seq = 0`), *idempotency* (`command_log` + kunci baris `device`), dan isolasi tenant *fail-closed* sejak awal.
- Tidak melonggarkan migrasi lama maupun keamanan TLS.

## Akibat
- Sertifikat dan kunci privat TLS tidak pernah dimasukkan ke repo; server membacanya dari variabel lingkungan (`ATA_TLS_CERT_PATH`, `ATA_TLS_KEY_PATH`).
- Sebelum dipakai di toko sungguhan, autentikasi mTLS/kunci perangkat (tugas `3.3` dan `5.5`) dan strategi backup `durable_seq` (tugas `5.5`) wajib diselesaikan.
