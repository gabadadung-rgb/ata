# ADR-0005: Keranjang, Diskon, Penomoran Struk, dan PayCash

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek

## Konteks
Tugas `1.5` di `docs/ROADMAP.md` meminta penerapan keranjang (`cart`, `cart_line`) dan pembayaran tunai (`PayCash`) dalam satu transaksi database (`BEGIN IMMEDIATE`), dengan bukti ketuk dua kali menghasilkan satu struk.

Pemilik proyek telah menyetujui tanpa penambahan library baru, dengan keputusan:
1. **A1 (`receipt_no`):** format `<store_code>-<device_code>-<YYYYMMDD>-<urutan_per_hari>`, urutan mulai dari `1` per `business_date`.
2. **B1 (ketuk ganda `PayCash`):** cek status `paid` terlebih dahulu sebelum cek `revision`. Jika keranjang sudah `paid`, kembalikan penjualan yang sudah ada (idempoten).
3. **C1 (stok minus offline):** `stock_local` boleh menjadi minus saat pembayaran offline agar kasir tidak terhambat.
4. **D1 (barang belum ada di `stock_local`):** tetap boleh dibayar, dan langsung dibuatkan baris baru dengan nilai `-qty_milli`.
5. **E3 (diskon baris dan diskon keranjang):** batas diskon baris dan diskon keranjang pada MVP adalah 0 sampai 100% nilai dasar (tidak boleh negatif dan tidak boleh melebihi nilai). Kolom `discount` ditambahkan ke tabel `cart` lewat migrasi baru `0003`.
6. **F1 (syarat sesi):** wajib sudah ada sesi kasir terbuka untuk membuat keranjang dan untuk `PayCash`.

## Keputusan
1. Menambahkan migrasi `crates/ata-core/migrations/0003_kode_toko_dan_diskon_keranjang.sql`:
   - `device_state.store_code TEXT NOT NULL DEFAULT ''`
   - `cart.discount INTEGER NOT NULL DEFAULT 0 CHECK (discount >= 0)`
2. Menaikkan `VERSI_SKEMA_TERBARU` di `ata-core::db` dari `2` ke `3`.
3. Menempatkan aturan keranjang dan `PayCash` di modul `ata-core::penjualan`.
4. `bayar_tunai` menjalankan seluruh perubahan dalam satu transaksi `BEGIN IMMEDIATE`:
   - Cek status keranjang (`paid` → kembalikan penjualan lama; selain `open` → tolak).
   - Cek `cart.revision` (`STALE_CART` bila berbeda).
   - Validasi sesi terbuka, pengguna aktif, `store_code` tidak kosong, keranjang tidak kosong.
   - Hitung ulang nilai baris, diskon baris, diskon keranjang, total, dan kembalian memakai `ata-core::uang`.
   - Buat `receipt_no` berurutan per `business_date`.
   - Simpan `sale`, `sale_line`, perbarui/sisipkan `stock_local`, simpan perintah `SALE_COMPLETE` + rantai hash BLAKE3 ke `command`, majukan `device_state.next_seq` & `head_hash`, simpan `print_job` berstatus `waiting`, dan ubah `cart.state` menjadi `paid`.
5. Tidak mengubah file Protobuf `perintah.proto` yang sudah dikunci ADR-0002; `cart.discount` sudah mengurangi `sale.total` dan `SaleCompleteBody.total`.

## Alasan
- Migrasi baru menjaga riwayat skema `0001` dan `0002` tetap utuh.
- Mengecek status `paid` sebelum `revision` menjamin ketuk ganda selalu idempoten meski UI terlambat memperbarui revisi.
- Mengizinkan stok minus offline sesuai `docs/Rancangan_Ata_revisi.md` bagian 5.
- Menggunakan `ata-core::uang` menjamin tidak ada angka pecahan (`float`) dan pembulatan konsisten (`1,5 × 3.333 = 5.000`).

## Akibat
- Perangkat yang akan menerima pembayaran tunai wajib memiliki `device_state.store_code` yang tidak kosong.
- `ata-core::penjualan` bebas dari `unsafe`, `unwrap()`, `expect()`, `panic!`, `todo!()`, dan `unimplemented!()`.
- `sale` dan `SaleCompleteBody` belum memiliki kolom terpisah khusus `cart_discount`; hanya `total` akhir (yang sudah dikurangi `cart.discount`) dan `sale_line.discount` (diskon per baris). Jika pusat nanti membutuhkan rincian diskon keranjang terpisah di luar `total`, perlu RFC/ADR baru untuk versi format perintah berikutnya.

## Catatan Pembaruan
- Bagian `cart_discount` pada ADR ini (Keputusan #5 dan Akibat #3) **sudah berubah oleh `BUG-0015`**: `SaleCompleteBody` kini memiliki field `int64 cart_discount = 9;` (`format_version` tetap `1`), dan server menyimpan kolom `sale.cart_discount` lewat migrasi `0009_cart_discount_dan_review_uang.sql`. Sementara itu, tabel `sale` di SQLite lokal (`ata-core`) masih belum memiliki kolom `cart_discount` (dicatat di `BUG-0019`).

