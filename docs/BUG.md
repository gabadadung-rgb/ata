# Daftar Temuan dan Bug Proyek Ata

Format mengikuti `.agents/rules/kontrak-kerja.md`: nomor, gejala, lokasi, dampak, pilihan perbaikan, keputusan pemilik, dan status.

---

## BUG-0001: Belum ada rate limit di `POST /v1/devices/enroll`
- **Gejala:** Endpoint pendaftaran perangkat publik belum membatasi jumlah permintaan per IP/tenant.
- **Lokasi:** `crates/ata-server/src/handler.rs` (`daftar_perangkat`).
- **Dampak:** Kode acak 128-bit tetap sangat sulit ditebak, tetapi permintaan massal dapat membebani CPU (verifikasi tanda tangan Ed25519) dan pool koneksi PostgreSQL saat server dibuka ke internet.
- **Pilihan perbaikan:** (A) Pasang rate limit di reverse proxy / middleware Axum saat deployment server sungguhan (tugas `5.5`). (B) Tambah middleware rate limit sekarang di tugas `3.3`.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.5` (sebelum dibuka ke internet / pilot toko).
- **Status:** Terbuka (ditunda ke `5.5`).

## BUG-0002: `POST /v1/commands` belum mengautentikasi request memakai kunci publik perangkat / mTLS
- **Gejala:** Kunci publik Ed25519 perangkat sudah tersimpan di tabel `device` hasil tugas `3.3`, tetapi endpoint penerima perintah masih membaca `tenant_id` dari header Protobuf tanpa memverifikasi mTLS atau tanda tangan HTTP per perintah.
- **Lokasi:** `crates/ata-server/src/handler.rs` (`terima_perintah`) dan `crates/ata-server/src/store.rs` (`terima_perintah`).
- **Dampak:** Aman selama belum dibuka ke jaringan publik; berisiko tinggi jika dipakai di server sungguhan sebelum autentikasi perangkat dipasang.
- **Pilihan perbaikan:** (A) Aktifkan mTLS/verifikasi tanda tangan Ed25519 per perintah pada tugas `5.5` sesuai `ADR-0016`. (B) Kerjakan lebih awal sebelum `5.5`.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.5` (dan wajib lolos tinjauan keamanan sebelum pilot).
- **Status:** Terbuka (ditunda ke `5.5`).

## BUG-0003: Belum ada fungsi admin pencabutan kode daftar (`revoke`) dan transisi status perangkat (`draining`/`revoked`/`lost`)
- **Gejala:** `StorePg` baru menyediakan `buat_kode_daftar`, `tukar_kode_daftar`, dan helper `StatusPerangkat::boleh_pindah_ke`. Belum ada fungsi DB/CLI untuk mencabut kode daftar belum terpakai atau mengubah status perangkat menjadi `draining`, `revoked`, atau `lost`.
- **Lokasi:** `crates/ata-server/src/store.rs` dan `crates/ata-server/src/enroll.rs`.
- **Dampak:** Operator belum punya jalur aplikasi untuk menandai perangkat hilang atau mencabut kode daftar yang salah buat tanpa akses SQL admin.
- **Pilihan perbaikan:** (A) Tambahkan bersama pemodelan TLA+ `draining` dan pemulihan perangkat pada tugas `5.1`. (B) Buat PR terpisah sebelum `5.1`.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.1`.
- **Status:** Terbuka (ditunda ke `5.1`).

## BUG-0004: Belum ada tes integrasi eksplisit untuk kode `revoked` dan konflik `device_code`/`public_key` ganda
- **Gejala:** Penolakan kode yang sudah dicabut (`revoked_at IS NOT NULL`) dan konflik unik `23505` (`device_code` ganda atau `public_key` ganda) sudah ditangani di kode dan constraint database (`0004_device_enrollment.sql`), tetapi belum memiliki test case terpisah di `daftar_perangkat_pg.rs`.
- **Lokasi:** `crates/ata-server/tests/daftar_perangkat_pg.rs`.
- **Dampak:** Rendah; jaminan sudah ada di kode dan constraint PostgreSQL, tetapi belum dibuktikan lewat skenario uji integrasi tersendiri.
- **Pilihan perbaikan:** (A) Tambahkan sekalian pada tugas `5.1` saat fungsi `revoke`/transisi status dibuat. (B) Tambah PR tes terpisah sekarang.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.1`.
- **Status:** Terbuka (ditunda ke `5.1`).

## BUG-0005: Belum ada log audit terpisah untuk pendaftaran perangkat berhasil/gagal berulang
- **Gejala:** Pendaftaran perangkat baru hanya memperbarui tabel `device` dan `device_enrollment_code`; belum ada catatan log audit khusus yang tidak bisa diubah untuk melacak percobaan gagal berulang atau siapa yang menyetujui.
- **Lokasi:** `crates/ata-server/src/store.rs` (`buat_kode_daftar`, `tukar_kode_daftar`).
- **Dampak:** Rendah selama pengembangan; menyulitkan investigasi keamanan saat sistem sudah beroperasi di toko.
- **Pilihan perbaikan:** (A) Tambahkan pada tugas `5.5` (sebelum pilot, sesuai rancangan bagian 13). (B) Buat tabel audit sekarang.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.5`.
- **Status:** Terbuka (ditunda ke `5.5`).

## BUG-0006: Validasi `name`/`sku`/`barcode` belum menolak karakter Unicode bidirectional override
- **Gejala:** Validator CSV menolak karakter kontrol ASCII/Unicode (`char::is_control`) dan awalan formula (`=`, `+`, `-`, `@`, `\t`, `\r`), tetapi belum menolak karakter pembalik arah teks Unicode seperti `U+202E`.
- **Lokasi:** `crates/ata-server/src/csv_import.rs` (`cek_aman_teks`).
- **Dampak:** **Rendah**; dapat mengecoh tampilan nama barang di UI/ekspor laporan, tetapi tidak merusak perhitungan uang/stok atau SQL.
- **Pilihan perbaikan:** (A) Tambahkan penolakan karakter bidi override (`U+202A..=U+202E`, `U+2066..=U+2069`) sebelum pilot. (B) Biarkan.
- **Keputusan pemilik:** Menunggu keputusan pemilik (usulan: ditunda ke sebelum pilot / `5.5`).
- **Status:** Terbuka (temuan adversarial tugas `3.4`).

## BUG-0007: Penjagaan anti-bocor harga beli belum diuji pada endpoint sinkronisasi katalog kasir
- **Gejala:** `StorePg::ambil_katalog_kasir` sudah memisahkan harga beli secara struktural (`ItemKatalogKasir`), tetapi endpoint unduh katalog ke HP kasir belum ada (dijadwalkan di tugas `4.1`).
- **Lokasi:** `crates/ata-server/src/store.rs` (`ambil_katalog_kasir`, `ambil_paket_unduh`), `crates/ata-core/proto/unduh.proto`, `server/migrations/0006_sync_downlink.sql`, `crates/ata-server/tests/unduh_data_pg.rs`.
- **Dampak:** **Sedang** (sebelum ditutup).
- **Pilihan perbaikan:** (A) Wajibkan tugas `4.1` memakai jalur tanpa kolom harga beli dan tambah tes otomatis payload Protobuf/JSON kasir tidak mengandung `unit_cost`/`avg_cost`.
- **Keputusan pemilik:** Disetujui di `RFC-0011` / `ADR-0020` (tugas `4.1`).
- **Status:** **Ditutup di tugas `4.1`** (`sync_change_log` punya `CHECK` menolak key `unit_cost`/`avg_cost`/`opening_unit_cost`, `unduh.proto` dan `PerubahanAmanKasir` tidak punya field harga beli, dan dibuktikan lewat tes `bug0007_anti_bocor_harga_beli_dan_constraint_db`).

## BUG-0008: Balapan paralel barcode sama (SKU beda) atau ubah harga bersamaan mengembalikan error database mentah
- **Gejala:** Jika dua impor paralel memasukkan barcode sama untuk SKU berbeda atau mengubah harga produk yang sama pada saat bersamaan, transaksi yang kalah tetap di-rollback secara atomik, tetapi error yang dikembalikan berupa `ErrorImporCsv::Database` (constraint `23505`/`23P01`), bukan `KonflikBaris`.
- **Lokasi:** `crates/ata-server/src/store.rs` (`impor_produk_csv`).
- **Dampak:** **Sedang**; tidak ada data rusak atau ganda, tetapi pesan error kurang ramah dan belum ada penguncian baris `product` (`FOR UPDATE`) sebelum mengubah `price`.
- **Pilihan perbaikan:** (A) Kunci baris `product` dengan `SELECT ... FOR UPDATE` saat update harga dan petakan error `23505` `product_barcode` ke `KonflikBaris` sebelum web pemilik dibuka.
- **Keputusan pemilik:** Menunggu keputusan pemilik (usulan: ditutup sebelum endpoint web pemilik / pilot).
- **Status:** Terbuka (temuan adversarial tugas `3.4`).

## BUG-0009: `validasi_tanggal_iso` belum memeriksa kalender valid (misal `2026-99-99`)
- **Gejala:** Format `YYYY-MM-DD` dicek dengan pola digit, sehingga tanggal tidak ada di kalender baru ditolak oleh PostgreSQL sebagai `ErrorImporCsv::Database`.
- **Lokasi:** `crates/ata-server/src/store.rs` (`validasi_tanggal_iso`).
- **Dampak:** **Rendah**; database tetap menolak tanggal tidak valid sehingga data tidak pernah rusak.
- **Pilihan perbaikan:** (A) Validasi bulan/hari kalender (termasuk tahun kabisat) di Rust sebelum membuka transaksi DB.
- **Keputusan pemilik:** Menunggu keputusan pemilik (usulan: perbaikan kecil sebelum pilot).
- **Status:** Terbuka (temuan adversarial tugas `3.4`).

## BUG-0010: `ambil_katalog_kasir` belum berpaginasi dan impor 50.000 baris belum diuji beban
- **Gejala:** Sebelumnya `ambil_katalog_kasir` mengembalikan seluruh produk toko dalam satu `Vec`, dan belum ada uji beban untuk impor 50.000 baris sekaligus.
- **Lokasi:** `crates/ata-server/src/store.rs` (`ambil_katalog_kasir`, `ambil_katalog_kasir_halaman`, `ambil_paket_unduh`, `impor_produk_csv`).
- **Dampak:** **Sedang** pada toko dengan katalog sangat besar (>10.000 SKU).
- **Pilihan perbaikan:** (A) Tambah paginasi kursor pada tugas `4.1` dan ukur performa impor 50.000 baris sebelum pilot (`5.6`).
- **Keputusan pemilik:** Paginasi ditutup di `4.1` (`ADR-0020`); uji beban 50.000 baris dijadwalkan pada `5.6`.
- **Status:** **Sebagian ditutup di tugas `4.1`** (`GET /v1/sync/downlink` berpaginasi `cursor` default 200 / maks 1.000 / maks 1 MiB dan `ambil_katalog_kasir_halaman` sudah tersedia dan diuji). Sisa: uji beban 50.000 baris ditunda ke `5.6`.

## BUG-0011: `GET /v1/sync/downlink` belum mengautentikasi perangkat dengan kunci publik / mTLS
- **Gejala:** Sama seperti `POST /v1/commands` (`BUG-0002`), endpoint `GET /v1/sync/downlink` masih membaca `tenant_id` dan `store_id` dari query parameter tanpa memverifikasi mTLS atau tanda tangan Ed25519 perangkat per permintaan HTTP.
- **Lokasi:** `crates/ata-server/src/handler.rs` (`unduh_data_kasir`).
- **Dampak:** **Tinggi** jika dibuka ke internet publik; aman selama pengembangan lokal/CI.
- **Pilihan perbaikan:** (A) Pasang autentikasi perangkat mTLS / tanda tangan Ed25519 bersama `BUG-0002` pada tugas `5.5`. (B) Pasang lebih awal sebelum `5.5`.
- **Keputusan pemilik:** Menunggu keputusan pemilik (usulan: ditutup bersama `BUG-0002` di tugas `5.5` sebelum pilot).
- **Status:** Terbuka (temuan adversarial tugas `4.1`, wajib ditutup sebelum pilot / `5.5`).

---

## Catatan keputusan lain (dibiarkan)
- **Perbedaan status HTTP `404` vs `409` vs `410` pada `POST /v1/devices/enroll`:** Dibiarkan karena risiko enumerasi pada kode acak 128-bit sangat kecil, sementara pesan error yang jelas membantu pengguna/kasir saat salah ketik atau kode kedaluwarsa.
