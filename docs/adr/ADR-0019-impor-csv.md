# ADR-0019: Impor CSV Produk dan Stok Awal (Bagian 4.4 / Tugas 3.4)

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/rfc/RFC-0010-impor-csv.md`, `docs/ROADMAP.md` tugas `3.4`, `docs/Rancangan_Ata_revisi.md` bagian 4.4, 5, 9, 10, 10.1, `docs/Rancangan_Ata_akuntansi.md` bagian 4 dan 7, `docs/adr/ADR-0014-postgresql-19-dan-skema-server.md`, `docs/adr/ADR-0017-daftar-perangkat.md`

## Konteks
Tugas `3.4` ("Impor CSV") memerlukan spesifikasi rinci karena rujukan `rancangan 4.4` belum ada di `docs/Rancangan_Ata_revisi.md`, termasuk pemuatan harga beli stok awal sesuai `Rancangan_Ata_akuntansi.md` bagian 7 yang tidak boleh dikirim ke HP kasir.

## Keputusan
1. **Rincian rancangan bagian 4.4:** ditambahkan ke `docs/Rancangan_Ata_revisi.md`.
2. **Format CSV baku:** header persis `sku,name,barcode,price_rp,opening_qty,opening_unit_cost`, UTF-8 valid tanpa BOM, RFC 4180, nomor baris mulai dari `1` (header) dan `2` (data pertama).
3. **Tanpa float:** `price_rp` bilangan bulat rupiah (`i64`), `opening_qty` diparsing ke `qty_milli: i64` (`numeric(18,3)`), `opening_unit_cost` diparsing ke skala 10.000 (`i64`, disimpan `numeric(18,4)`).
4. **Atomik penuh (Pilihan 1A):** satu baris rusak atau konflik DB menolak seluruh transaksi dan melaporkan semua baris rusak beserta nomor barisnya.
5. **`opening_unit_cost` opsional (Pilihan 2A):** boleh kosong (`NULL`, "modal belum diisi" sesuai akuntansi bagian 4).
6. **Antarmuka internal + CLI (Pilihan 3A):** `StorePg::impor_produk_csv` dan binary CLI `ata-import-csv` tanpa membuka endpoint HTTP baru tanpa login.
7. **Tanpa crate baru (Pilihan 4A):** parser CSV RFC 4180 ketat ditulis dengan Rust murni di `crates/ata-server/src/csv_import.rs` dengan batas ukuran file 16 MiB, maks 50.000 baris, maks 4.096 byte per baris, serta penolakan karakter kontrol dan potensi CSV formula injection.
8. **Migrasi baru `server/migrations/0005_product_import.sql`:** menambah tabel `opening_stock_import` ber-RLS *fail-closed* (`ata_app`, `SELECT, INSERT` saja) untuk menjamin idempotensi stok awal (`stock_movement` memakai `reason = 'receive'`) tanpa mengubah migrasi `0001–0004`.
9. **Anti-bocor harga beli ke kasir:** `opening_unit_cost` hanya masuk ke `stock_movement.unit_cost`, `stock_balance.avg_cost`, `opening_stock_import.unit_cost`, dan `outbox` akuntansi internal; `StorePg::ambil_katalog_kasir` memakai struct `ItemKatalogKasir` tanpa field harga beli.

## Alasan
- Menjaga integritas data katalog dan stok awal (atomik, idempoten, tanpa float).
- Mematuhi `Rancangan_Ata_akuntansi.md` bagian 4 dan 7 tanpa membuka permukaan serangan HTTP baru dan tanpa menambah dependensi baru di `Cargo.lock`.

## Akibat
- Endpoint HTTP impor CSV untuk pemilik baru dibuat setelah layanan autentikasi web pemilik tersedia.
- Pekerja jurnal akuntansi pada tugas `4B.2` akan membaca event `opening_stock_recorded` dari `outbox` memakai peran `ata_outbox`.
