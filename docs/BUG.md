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

## BUG-0012: Partisi PostgreSQL tidak dibuat lagi setelah migrasi awal
- **Gejala:** Fungsi `ata_ensure_partitions` hanya dipanggil sekali saat migrasi: `outbox` dibuat untuk 3 hari (`0..2`), `command_log` untuk 2 minggu kalender (`0..1`), dan tabel buku besar bulanan (`sale`, `sale_line`, `payment`, `payment_event`, `stock_movement`, `chain_checkpoint`) untuk 2 bulan (`0..1`). Tidak ada penjadwal otomatis di repo, dan `ata_app`/`ata_outbox` dicabut hak eksekusinya (`REVOKE ALL`).
- **Lokasi:** `server/migrations/0003_partisi.sql`, `server/migrations/0007_pemeliharaan_partisi.sql`, `crates/ata-server/src/partisi.rs`, `crates/ata-server/src/store.rs`, `crates/ata-server/src/main.rs`, `crates/ata-server/src/handler.rs`.
- **Dampak:** **Kritis** (sebelum diperbaiki).
- **Pilihan perbaikan:** (A) Pekerja/penjadwal terpisah `ata_maint` + fungsi sempit `ata_ensure_business_date_partition(date)` (`SECURITY DEFINER`, `search_path = pg_catalog, public, pg_temp`, `lock_timeout = '5s'`, transaksi pendek terpisah, *fail-fast* startup `ATA_MAINT_DATABASE_URL`, `503` sementara bila `lock_timeout`).
- **Keputusan pemilik:** Disetujui (Pilihan 1A, 2B, dicatat di `ADR-0021`).
- **Status:** Ditutup (`ADR-0021`).
- **Catatan:** (a) dua kiriman offline serentak ke bulan lama yang sama belum diuji (`partisi_pg` dijalankan `--test-threads=1`); (b) `lock_timeout` pada impor CSV belum dibalas sebagai error sementara (masih dipetakan ke `ErrorImporCsv::Database`); (c) notifikasi kegagalan penjadwal partisi berkala dikerjakan di tugas `5.5`.

## BUG-0013: Perintah yang gagal permanen memacetkan antrean perangkat tanpa karantina
- **Gejala:** `simpan_karantina` hanya dipanggil untuk ketidaksesuaian hash/rantai. Penolakan database permanen (misalnya `provider_ref` ganda pada `payment_ref`), jenis perintah yang belum didukung di MVP, **atau perintah dengan `business_date` di luar batas valid `ata_ensure_business_date_partition` (`< 2020-01-01` atau `> hari ini + 31 hari`, misalnya akibat jam HP salah — terkait `BUG-0012`/`ADR-0021`)** hanya mengembalikan `Err(...)` (transaksi di-rollback tanpa menulis `quarantined_command` dan tanpa memajukan `last_seq`). *(Belum diuji skenario antrean macet.)*
- **Lokasi:** `crates/ata-server/src/store.rs` (`terima_perintah`, baris 350–415; `proses_sale_complete`, baris 936–942; `pastikan_partisi_bulan_terpisah`).
- **Dampak:** **Tinggi**; kiriman ulang perintah tersebut akan gagal terus-menerus dan menahan seluruh perintah berikutnya pada perangkat yang sama di balik status `GAP`.
- **Pilihan perbaikan:** (A) Tangkap error permanen (constraint unik domain / `command_type` belum didukung / `business_date` di luar batas) dan catat ke `quarantined_command` agar operator bisa melewatinya lewat alat karantina (tugas `4.4`). (B) Kerjakan pemetaan error permanen ke karantina sebelum tugas `4.2`/`4.3`.
- **Keputusan pemilik:** Disetujui dengan 1A (alat *tombstone* dipisah ke tugas `4.4`), 2A (error domain baru membalas `QUARANTINED`, error hash/rantai lama tetap `HASH_MISMATCH`), 3A (`SESSION_CLOSE` tanpa sesi masuk karantina permanen), serta 3 koreksi tambahan (`verifikasi_perintah` memisahkan `HASH_MISMATCH` / `UNSUPPORTED_VERSION` untuk jenis 6–11 / `QUARANTINED`, `UNSUPPORTED_VERSION` selalu membawa `last_seq` perangkat asli, deteksi partisi hilang memakai `SQLSTATE 23514` tanpa nama constraint + `routine = ExecFindPartition`). **Tugas `4.4` (alat operator untuk melewati perintah karantina / *tombstone*) wajib selesai sebelum pilot.**
- **Status:** Ditutup (diperbaiki pada branch `fix/bug-0013-karantina-permanen`, di-merge ke `main` lewat pull request).
- **Catatan untuk tugas `4.4`:** `simpan_karantina` memakai `ON CONFLICT DO NOTHING`, jadi hanya kiriman pertama per nomor yang tersimpan. Alat *tombstone* harus menangani kiriman lanjutan yang isinya berbeda. *(Alat operator `4.4` wajib selesai sebelum pilot; peringatan otomatis level Tinggi ke developer/operator masuk tugas `5.5`.)*
- **Belum diuji:**
  - Skenario `outbox` partisi hilang (yang diuji otomatis adalah `command_log` partisi hilang; jalurnya memakai fungsi `apakah_partisi_hilang_pg` yang sama).
  - Skenario `business_date` `2026-02-30` atau `hari ini + 60 hari` lewat HTTP (baru `2019-12-31` lewat HTTP dan `20260230` lewat unit test `tanggal_kalender_valid`).
  - Skenario kiriman yang sempat dikarantina (`skipped_at IS NULL`) lalu berhasil saat dikirim ulang setelah masalah diselesaikan.
  - Skenario `23505`/`23503`/`23514` dengan constraint di luar allowlist langsung dari PostgreSQL (baru diuji lewat unit test `allowlist_constraint_permanen_dan_tidak_dikenal`).
  - Skenario isolasi tenant khusus pada tabel `quarantined_command` (isolasi tenant sudah diuji di `terima_perintah_pg`).
  - Skenario dua kiriman paralel dengan `provider_ref` sama dari dua perangkat berbeda.
  - Belum diuji `lc_messages` non-Inggris secara langsung di container PG 19 (deteksi sudah bebas teks pesan karena memakai `code == "23514" && constraint().is_none() && routine() == Some("ExecFindPartition")`).

## BUG-0014: Kepemilikan perangkat dan status sesi kasir belum divalidasi saat tutup sesi maupun penjualan
- **Gejala:** `proses_session_close` menjalankan `UPDATE cash_session ... WHERE tenant_id = $1 AND session_id = $2` tanpa memeriksa apakah sesi dimiliki `device_id` pengirim dan apakah `closed_at IS NULL`, sehingga hasil hitung uang sesi yang sudah ditutup bisa tertimpa. `proses_sale_complete` juga langsung menyisipkan ke `sale` tanpa memeriksa apakah `session_id` masih buka dan dimiliki `device_id` pengirim. *(Belum diuji.)*
- **Lokasi:** `crates/ata-server/src/store.rs` (`proses_session_close`, baris 1058–1074; `proses_sale_complete`, baris 804–828).
- **Dampak:** **Tinggi**; berisiko merusak catatan tutup kasir (angka hitung uang/selisih tertimpa) atau memungkinkan transaksi dicatat ke sesi perangkat lain / sesi yang sudah ditutup.
- **Pilihan perbaikan:** (A) Validasi `device_id` dan `closed_at IS NULL` pada `proses_session_close` serta kepemilikan `device_id` (dan status buka) pada `proses_sale_complete`; jika tidak cocok, tolak atau karantina sesuai kebijakan sinkronisasi offline. (B) Tolak hanya pada `proses_session_close` dan catat peringatan pemeriksaan manusia untuk penjualan offline terlambat yang masuk setelah sesi ditutup.
- **Keputusan pemilik:** Disetujui dengan **1A** (`SALE_COMPLETE` dan `CASH_MOVE` pada sesi sudah ditutup tetap diterima dengan tanda periksa), **2B** (migrasi baru `0008_session_review_flag.sql` dengan RLS `FORCE` dan `ata_app` hanya `SELECT`/`INSERT`), **3A** (`business_date` berbeda dari `cash_session` dikarantina `BUSINESS_DATE_MISMATCH`), **4A** (dikerjakan di branch `fix/bug-0014-validasi-sesi-kasir`, terpisah dari `BUG-0015`).
- **Status:** Ditutup (diperbaiki pada branch `fix/bug-0014-validasi-sesi-kasir`, di-merge ke `main` lewat pull request).
- **Catatan alat tanda periksa:** Layar atau alat operator untuk melihat dan menyelesaikan isi tabel `session_review_flag` **belum ada**; dijadwalkan bersama alat operator karantina (`4.4`) dan wajib selesai sebelum pilot (`5.5`).
- **Belum diuji:**
  - `SESSION_CLOSE` dengan `header.business_date` berbeda dari `cash_session.business_date` lewat HTTP (baru diuji lewat unit test `validasi_sesi_transaksi_dan_tutup_bug0014`, sedangkan yang diuji lewat HTTP adalah `SALE_COMPLETE` dan `CASH_MOVE`).
  - Skenario perangkat berstatus `draining` secara khusus di `validasi_sesi_pg.rs` (sudah diuji sebelumnya di `daftar_perangkat_pg.rs`).
  - Skenario paralel `SESSION_CLOSE` + `SALE_COMPLETE` serentak dari dua perangkat berbeda ke `session_id` sama (yang diuji adalah dua `SESSION_CLOSE` serentak).

## BUG-0015: Angka total penjualan tidak dicocokkan ulang oleh server terhadap rincian baris dan pembayaran
- **Gejala:** `proses_sale_complete` langsung menyimpan `body.total`, `body.paid`, dan `body.change_due` ke tabel `sale` dan payload `outbox` tanpa memverifikasi kecocokan `body.total` dengan jumlah baris barang (`body.lines` memakai aturan pembulatan setengah ke atas `ata-core`), maupun kecocokan dengan jumlah pembayaran (`body.payments`) dan `paid - change_due = total`. *(Belum diuji.)*
- **Lokasi:** `crates/ata-server/src/store.rs` (`proses_sale_complete`, baris 781–960).
- **Dampak:** **Sedang**; perangkat yang rusak/buggy atau dimodifikasi dapat mengirim angka total yang tidak seimbang dengan rincian barang dan pembayaran, sehingga berisiko menimbulkan selisih pada buku besar/jurnal akuntansi (`4B`).
- **Pilihan perbaikan:** (A) Hitung ulang nilai baris dan total memakai fungsi uang `ata-core` di server; jika tidak cocok, tahan/karantina perintah untuk diperiksa manusia (sesuai prinsip tidak mengubah riwayat transaksi secara otomatis). (B) Catat selisih sebagai peringatan/karantina tanpa menolak data penjualan offline agar tetap tersimpan bukti aslinya.
- **Keputusan pemilik:** Disetujui dengan **2C** (data rusak/mustahil dikarantina; selisih angka akhir termasuk `paid < total` non-negatif tetap diterima `200 ACCEPTED` + tanda periksa), **3B** (migrasi baru `0009_cart_discount_dan_review_uang.sql` menambah `sale.cart_discount` dan tabel `sale_amount_review_flag` dengan RLS `FORCE`, `ata_app` hanya `SELECT`/`INSERT`), field baru `int64 cart_discount = 9;` pada `SaleCompleteBody` (`format_version` tetap `1`), dan branch terpisah `fix/bug-0015-validasi-total-penjualan`.
- **Status:** Ditutup (diperbaiki pada branch `fix/bug-0015-validasi-total-penjualan`, diajukan ke `main` lewat pull request).
- **Urutan pemasangan:** Terapkan migrasi `0009_cart_discount_dan_review_uang.sql` dan rilis server terlebih dahulu, **baru** perbarui aplikasi kasir agar mulai mengirim `cart_discount = 9`.
- **Catatan alat tanda periksa:** Layar atau alat operator untuk melihat dan menyelesaikan isi tabel `sale_amount_review_flag` **belum ada**; dijadwalkan bersama alat operator karantina (`4.4`) dan wajib selesai sebelum pilot (`5.5`).
- **Belum diuji:**
  - `PAYMENT_SUM_MISMATCH` dan `CHANGE_DUE_MISMATCH` lewat HTTP PG 19 (baru diuji di unit test `validasi_uang_penjualan_bug0015`; yang diuji lewat HTTP adalah `TOTAL_MISMATCH` dan `PAID_LESS_THAN_TOTAL`).
  - `qty_milli <= 0`, `cart_discount < 0`, `paid < 0`, `line.tax < 0`, `body.lines` kosong, dan overflow `i64` lewat HTTP PG 19 (baru diuji lewat unit test; yang diuji lewat HTTP adalah `payment.amount < 0`).
  - Pesan lama yang memiliki diskon keranjang sebelum patch (byte lama tanpa field `9`) belum disimulasikan langsung lewat HTTP — diharapkan masuk `200 ACCEPTED` + `TOTAL_MISMATCH`.

## BUG-0016: Kolom `paid` dan `change_due` belum tersimpan di tabel `sale` PostgreSQL
- **Gejala:** `SaleCompleteBody` mengirim `paid` (field 7) dan `change_due` (field 8) dan server menulisnya ke payload `outbox`, tetapi tabel `sale` di PostgreSQL (`0001_skema_inti.sql`) tidak memiliki kolom `paid` dan `change_due`.
- **Lokasi:** `server/migrations/0001_skema_inti.sql` (tabel `sale`) dan `crates/ata-server/src/store.rs` (`proses_sale_complete`).
- **Dampak:** **Rendah**; data tetap ada di `outbox` dan arsip perintah, tetapi cetak ulang struk langsung dari tabel `sale` server tidak bisa menampilkan uang bayar dan kembalian.
- **Pilihan perbaikan:** (A) Tambah kolom `paid` dan `change_due` lewat migrasi baru saat fitur cetak ulang struk server dibutuhkan. (B) Biarkan.
- **Keputusan pemilik:** Dicatat saja (tidak dicampur ke `BUG-0015`).
- **Status:** Terbuka (ditunda).

## BUG-0017: Kolom `deposited_cash` belum tersimpan di tabel `cash_session` PostgreSQL
- **Gejala:** `SessionCloseBody` mengirim `deposited_cash` (field 4) dan server menulisnya ke payload `outbox`, tetapi tabel `cash_session` di PostgreSQL (`0001_skema_inti.sql`) hanya memiliki `closed_at`, `counted_cash`, dan `difference`.
- **Lokasi:** `server/migrations/0001_skema_inti.sql` (tabel `cash_session`) dan `crates/ata-server/src/store.rs` (`proses_session_close`).
- **Dampak:** **Rendah**; nilai setor tetap ada di payload `outbox` dan arsip perintah, tetapi query langsung ke `cash_session` belum memuatnya.
- **Pilihan perbaikan:** (A) Tambah kolom `deposited_cash` lewat migrasi baru saat laporan tutup kasir server dibuat. (B) Biarkan.
- **Keputusan pemilik:** Dicatat saja (tidak dicampur ke `BUG-0015`).
- **Status:** Terbuka (ditunda).

## BUG-0018: `expected_cash` saat tutup kasir masih menjumlahkan seluruh `sale.total` dan `difference` belum dicocokkan ulang di server
- **Gejala:** Di `ata-core` (`crates/ata-core/src/sesi.rs`), rumus `expected_cash` menjumlahkan **semua `sale.total`** (`SELECT COALESCE(SUM(total), 0) FROM sale WHERE session_id = ?1`), belum memisahkan pembayaran non-tunai (QRIS/EDC). Selain itu, server menyimpan `difference` dari perangkat tanpa menghitung ulang `expected_cash` dan `difference`.
- **Lokasi:** `crates/ata-core/src/sesi.rs` (`tutup_sesi`, baris 618–636) dan `crates/ata-server/src/store.rs` (`proses_session_close`).
- **Dampak:** **Tinggi** bila QRIS/EDC sudah dipakai (uang di laci kasir akan salah hitung karena penjualan non-tunai ikut dianggap tunai); aman selama MVP hanya tunai.
- **Pilihan perbaikan:** (A) **Wajib ubah rumus `expected_cash` menjadi pembayaran tunai saja (`method = 'cash'`) sebelum QRIS/EDC dipakai**, dan verifikasi ulang `difference` di server. (B) Pisahkan validasi `difference` server sebagai tugas tersendiri sebelum pilot.
- **Keputusan pemilik:** Dicatat saja (tidak dicampur ke `BUG-0015`); **wajib diperbaiki sebelum QRIS/EDC dipakai**.
- **Status:** Terbuka (wajib sebelum QRIS/EDC).

## BUG-0019: Tabel `sale` SQLite lokal (`ata-core`) belum menyimpan kolom `cart_discount`
- **Gejala:** Diskon keranjang hanya disimpan di `cart.discount` SQLite lokal (`0003_kode_toko_dan_diskon_keranjang.sql`), tidak disalin ke tabel `sale` lokal saat `bayar_tunai`.
- **Lokasi:** `crates/ata-core/migrations/0001_skema_awal.sql` (tabel `sale`) dan `crates/ata-core/src/penjualan.rs` (`bayar_tunai`).
- **Dampak:** **Rendah**; total akhir sudah benar dan setelah `BUG-0015` nilai `cart_discount` tetap dikirim ke server, tetapi layar riwayat struk lokal yang hanya membaca tabel `sale` tidak bisa menampilkan diskon keranjang.
- **Pilihan perbaikan:** (A) Tambah kolom `cart_discount` di migrasi SQLite baru saat layar riwayat struk lokal dibuat. (B) Baca dari join `cart` (selama `cart` belum dibersihkan).
- **Keputusan pemilik:** Dicatat saja (tidak dicampur ke `BUG-0015`).
- **Status:** Terbuka (ditunda).

## BUG-0020: Kunci PIN bisa dilewati dengan memajukan jam HP
- **Gejala:** `login_pin` menyimpan `locked_until` sebagai waktu jam dinding (`sekarang_ms.saturating_add(durasi)`) dan hanya membandingkan `sekarang_ms < batas`. Jika jam HP dimajukan melewati `locked_until`, akun yang sedang terkunci langsung bisa login dengan PIN benar dan `failed_tries` direset ke `0`. *(Terbukti lewat tes `verifikasi_temuan_fase1::temuan_1_kunci_pin_bisa_dilewati_dengan_memajukan_jam`.)*
- **Lokasi:** `crates/ata-core/src/sesi.rs` (`verifikasi_login_tx`, baris 343–370) dan `crates/ata-core/src/ui.rs` (`Action::Login`, baris 776–778).
- **Dampak:** **Sedang**; penguncian bertahap (`ADR-0004` aturan A1) menjadi tidak efektif jika pengguna mengubah tanggal/jam perangkat ke depan untuk menebak PIN terus-menerus tanpa menunggu.
- **Pilihan perbaikan:** (A) Simpan waktu kunci memakai sumber waktu *monotonic* (mis. `elapsedRealtime()` Android sejak boot) yang digabung dengan jam dinding saat perangkat di-reboot (simpan sisa durasi + tanda *boot*), atau kunci permanen sampai dibuka atasan (`buka_kunci_pengguna`) jika terdeteksi jam melompat mundur/maju tidak wajar. (B) Tambah deteksi lompatan jam (*clock skew* dibanding waktu terakhir yang tersimpan di DB) dan tetap anggap terkunci bila jam melompat maju drastis sebelum diverifikasi server/atasan.
- **Keputusan pemilik:** Menunggu keputusan pemilik (belum diperbaiki).
- **Status:** Terbuka (terbukti dengan tes; tidak ada keputusan terkait manipulasi jam di `ADR-0004`).

## BUG-0021: Keranjang `open`/`held` tetap bisa dibayar setelah tutup kasir, dengan harga lama
- **Gejala:** `Action::CloseSession` hanya menutup sesi kasir dan mengosongkan `active_cart_id` di memori, tanpa membatalkan atau menyegarkan keranjang `open`/`held` di tabel `cart`. Saat sesi baru dibuka (bahkan setelah harga produk berubah di tabel `price`), keranjang `open` dari sesi lama masih bisa langsung dibayar (`PayCash`), dan keranjang `held` masih bisa dilanjutkan (`ResumeCart`) lalu dibayar memakai `cart_line.unit_price` lama. *(Terbukti lewat tes `verifikasi_temuan_fase1::temuan_2_keranjang_open_dan_held_bisa_dibayar_setelah_tutup_kasir_harga_lama`.)*
- **Lokasi:** `crates/ata-core/src/ui.rs` (`Action::CloseSession`, baris 1030–1058) dan `crates/ata-core/src/penjualan.rs` (`tambah_barang`, baris 343–357; `bayar_tunai`, baris 670–705).
- **Dampak:** **Tinggi**; toko bisa menjual barang dengan harga lama yang sudah kedaluwarsa (bahkan lintas hari/sesi), dan keranjang yang tertinggal saat tutup kasir diam-diam masuk ke sesi berikutnya.
- **Pilihan perbaikan:** (A) Saat `tutup_kasir`, otomatis tandai seluruh keranjang `open`/`held` menjadi `dropped` (atau tahan sampai diputuskan). (B) Saat `ResumeCart` atau `PayCash` lintas sesi/tanggal bisnis, segarkan `unit_price` dari tabel `price` aktif dan naikkan revisi (`STALE_CART`) agar kasir mengonfirmasi harga baru sebelum membayar. (C) Gabungkan (A) untuk keranjang `open` dan (B) untuk keranjang `held`.
- **Keputusan pemilik:** Disetujui dengan **Pilihan C** serta tambahan nomor 3–6: keranjang `open` otomatis dibatalkan saat tutup kasir (dengan peringatan di layar tutup kasir), keranjang `held` tetap disimpan dan disegarkan harganya saat dilanjutkan (beserta pemberitahuan harga lama/baru di layar jual dan hitung ulang diskon persen), dan keranjang `held` tetap bisa dibatalkan walau produk nonaktif atau tanpa harga.
- **Status:** Ditutup (diperbaiki pada branch `fix/bug-0021-keranjang-lintas-sesi`, diajukan ke `main` lewat pull request; menunggu izin merge).
- **Belum diuji:**
  - Tampilan banner peringatan keranjang terbuka di `LayarTutupKasir.kt` dan banner perubahan harga di `LayarJual.kt` belum diuji langsung di HP Android.
  - Skenario keranjang `held` dengan produk yang tidak memiliki harga aktif saat `ResumeCart` (`ErrorPenjualan::HargaTidakDitemukan`) belum punya tes otomatis terpisah (baru skenario produk nonaktif yang diuji di `keranjang_held_gagal_resume_bila_produk_nonaktif`, sedangkan produk tanpa harga sudah diuji untuk jalur pembatalan `DropCart`).
  - Skenario `price_changes` dibersihkan otomatis saat `HoldCart` / `PayCash` / `CloseSession` / `Logout` belum punya tes asersi terpisah.

## BUG-0022: Diskon persen tidak dihitung ulang saat jumlah barang berubah
- **Gejala:** `atur_diskon_baris` dan `atur_diskon_keranjang` langsung mengubah `Diskon::PersenBps(bps)` menjadi nominal rupiah bulat dan hanya menyimpan rupiahnya di `cart_line.discount` / `cart.discount`. Saat `ubah_jumlah_baris` dijalankan (naik maupun turun), nilai diskon persen tidak dihitung ulang (hanya dipotong jika melebihi nilai kotor baru). Contoh: 2 × 10.000 dengan diskon baris 10% (`2.000`) dan diskon keranjang 10% (`1.800`); saat qty diubah ke 4 (`40.000`), diskon tetap `2.000` & `1.800` (bukan `4.000` & `3.600`); saat qty diubah ke 1 (`10.000`), diskon tetap `2.000` & `1.800` (efektif > 20%). *(Terbukti lewat tes `verifikasi_temuan_fase1::temuan_3_diskon_persen_tidak_dihitung_ulang_saat_jumlah_berubah`.)*
- **Lokasi:** `crates/ata-core/src/penjualan.rs` (`ubah_jumlah_baris`, baris 451–469; `atur_diskon_baris`, baris 538–549; `atur_diskon_keranjang`, baris 572–582; `selaraskan_diskon_keranjang`, baris 1015–1030).
- **Dampak:** **Sedang**; total bayar bisa salah (rugi karena diskon terlalu besar saat qty turun, atau merugikan pembeli karena diskon terlalu kecil saat qty naik) apabila kasir mengubah jumlah barang setelah memberi diskon persen.
- **Pilihan perbaikan:** (A) Tambah kolom jenis/nilai diskon (mis. `discount_kind` + `discount_bps`) lewat migrasi SQLite baru di `cart_line` dan `cart` agar diskon persen selalu dihitung ulang tiap kali qty, baris, atau diskon baris berubah. (B) Hapus/reset diskon persen otomatis setiap kali qty atau isi keranjang berubah dan minta kasir memasukkan ulang.
- **Keputusan pemilik:** Disetujui dengan **Pilihan A** (migrasi SQLite `0005_jenis_diskon_keranjang.sql` + hitung ulang diskon persen saat qty berubah, baris dihapus, diskon baris berubah, maupun tambah barang baris baru dan gabung).
- **Status:** Ditutup (diperbaiki pada branch `fix/bug-0022-hitung-ulang-diskon-persen`, diajukan ke `main` lewat PR #23; menunggu izin merge).
- **Belum diuji:**
  - Penggabungan baris dengan diskon persen `0%` (`discount = 0`, `discount_kind = 'percent_bps'`) belum punya tes terpisah (kodenya sudah membatasi penggabungan hanya ke `discount_kind = 'nominal'`).
  - Migrasi naik langsung dari file DB SQLite versi `4` asli yang sudah berisi keranjang `open`/`held` (baru diuji dari skema kosong ke versi `5`).
  - Pengujian langsung di HP Android (uji manual setelah APK dari CI diunduh).

## BUG-0023: `catat_kas` tidak memeriksa tanda `amount` terhadap kategori
- **Gejala:** `catat_kas` hanya menolak `amount == 0`, tetapi tidak memeriksa tanda positif/negatif terhadap `CashMoveCategory`. Seluruh 6 kategori kas keluar (`ListrikAir`, `Gaji`, `Sewa`, `Perlengkapan`, `AmbilPribadi`, `SetorBank`) menerima nilai positif (`+25.000`), yang justru **menambah** `expected_cash` saat tutup kasir. *(Terbukti lewat tes `verifikasi_temuan_fase1::temuan_4_catat_kas_tidak_memeriksa_tanda_amount_terhadap_kategori`.)*
- **Lokasi:** `crates/ata-core/src/sesi.rs` (`catat_kas`, baris 512–525).
- **Dampak:** **Sedang**; kasir atau UI yang salah kirim tanda positif pada kategori biaya/setoran membuat `expected_cash` dan jurnal akuntansi (`4B`) menjadi kebalik (kas laci tampak bertambah, bukan berkurang).
- **Pilihan perbaikan:** (A) Tolak `amount >= 0` untuk kategori kas keluar (`ListrikAir`, `Gaji`, `Sewa`, `Perlengkapan`, `AmbilPribadi`, `SetorBank`) dan tetap izinkan positif/negatif untuk `Lainnya` (wajib alasan). (B) Buat `ata-core` otomatis memaksa tanda negatif untuk 6 kategori kas keluar bila API menerima besaran absolut positif (perlu dipastikan kontrak dengan UI/Android agar tidak terjadi ganda balik).
- **Keputusan pemilik:** Menunggu keputusan pemilik (belum diperbaiki).
- **Status:** Terbuka (terbukti dengan tes; tidak dibahas di `ADR-0004`).

## BUG-0024: `Action::CashMove` yang di-dispatch dua kali tercatat dua kali
- **Gejala:** `Action::CashMove` tidak menerima kunci idempotensi (`command_id`/`movement_id` atau *request id*) dari pemanggil; setiap `dispatch` selalu membuat UUID baru lewat `id_gen.id_baru()`. Akibatnya, dua `dispatch(Action::CashMove { ... })` yang identik (mis. ketuk ganda di UI) menyimpan 2 baris di `cash_movement`, 2 perintah `CASH_MOVE` di tabel `command`, dan memotong `expected_cash` dua kali lipat (`100.000 -> 60.000` untuk kas keluar `20.000`). *(Terbukti lewat tes `verifikasi_temuan_fase1::temuan_5_cash_move_dispatch_dua_kali_tercatat_dua_kali`.)*
- **Lokasi:** `crates/ata-core/src/ui.rs` (`Action::CashMove`, baris 265–269 dan 1008–1029).
- **Dampak:** **Sedang** (layar kas belum ada); ketuk ganda pada tombol kas keluar/masuk nantinya akan menggandakan mutasi kas laci, rantai perintah, dan jurnal akuntansi.
- **Pilihan perbaikan:** (A) Tambahkan `command_id` / `movement_id` opsional atau wajib pada `Action::CashMove` (idempotensi seperti `PayCash`, dibantu pengecekan `UNIQUE` pada `command.command_id` dan `cash_movement.movement_id`) agar ulangan permintaan yang sama mengembalikan hasil pertama tanpa mencatat ulang. (B) Terapkan kunci/nonce *idempotency* per layar form kas di UI + `ata-core`.
- **Keputusan pemilik:** Menunggu keputusan pemilik (belum diperbaiki).
- **Status:** Terbuka (terbukti dengan tes; belum dibahas di `ADR-0004`).

## BUG-0025: Header `LayarJual` terjepit di layar HP sempit
- **Gejala:** Pada layar HP sempit, `HeaderJualRingkas` menempatkan logo `A`, kode toko (`TOKO-CONTOH`), lencana `Offline`/`Online` (`PillStatus`), teks kasir (`Siti (Contoh) · Belum kirim: ...`), serta 3 tombol (`Tema`, `Tutup`, `Keluar`) dalam satu baris `Row`. Akibatnya lencana `Offline` terjepit menjadi garis vertikal tipis dan teks kasir terpotong menjadi `Siti (Contoh) · Belu...`. *(Terlihat dari screenshot uji HP pemilik `photo-20261227-074809-31ni4w.jpg`.)*
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/LayarJual.kt` (`HeaderJualRingkas`).
- **Dampak:** **Rendah**; hanya tampilan, tidak memengaruhi uang, stok, atau data.
- **Pilihan perbaikan:** (A) Susun header menjadi 2 baris di layar sempit (`!layarLebar`): baris 1 untuk identitas toko + status + kasir, baris 2 untuk tombol `Tema`, `Tutup`, `Keluar`; tetap 1 baris di layar lebar (`layarLebar`). (B) Biarkan dulu dan rapikan bersama polesan UI berikutnya.
- **Keputusan pemilik:** Disetujui dengan **Pilihan A** (diperbaiki di PR terpisah setelah PR #24 di-merge).
- **Status:** Ditutup (diperbaiki pada branch `fix/bug-0025-header-layar-jual`, diajukan ke `main` lewat pull request; menunggu izin merge).
- **Belum diuji:** Tampilan hasil perbaikan pada HP Android pemilik (setelah APK dari CI diunduh).

## BUG-0026: `GET /v1/devices/status` belum mengautentikasi perangkat dengan kunci publik / mTLS
- **Gejala:** Sama seperti `POST /v1/commands` (`BUG-0002`) dan `GET /v1/sync/downlink` (`BUG-0011`), endpoint tanya status `GET /v1/devices/status` membaca `tenant_id` dan `device_id` dari query parameter tanpa memverifikasi mTLS atau tanda tangan Ed25519 perangkat per permintaan HTTP.
- **Lokasi:** `crates/ata-server/src/handler.rs` (`status_perangkat`) dan `crates/ata-server/src/store.rs` (`status_perangkat`).
- **Dampak:** **Tinggi** jika server dibuka ke internet publik (siapa pun yang tahu `tenant_id` dan `device_id` bisa membaca `status`, `last_seq`, dan `durable_seq` perangkat tersebut); aman selama hanya dipakai untuk dev/CI/jaringan privat.
- **Pilihan perbaikan:** (A) Pasang autentikasi perangkat mTLS / tanda tangan Ed25519 bersama `BUG-0002` dan `BUG-0011` pada tugas `5.5` (wajib sebelum server dibuka ke internet / pilot). (B) Pasang lebih awal sebelum `5.5`.
- **Keputusan pemilik:** Wajib ditutup sebelum server dibuka ke internet (dicatat di tugas `4.2`).
- **Status:** Terbuka (wajib sebelum server dibuka ke internet / tugas `5.5`).

## BUG-0027: `picu_sinkron` memegang kunci state/DB saat menunggu jaringan, dan `dispatch(PayCash)` memanggilnya secara langsung
- **Gejala:**
  1. `MesinKasir::picu_sinkron` mengunci `self.dalam` (berisi state UI + koneksi SQLite) lalu menahan kunci tersebut selama seluruh `jalankan_sinkron(...)`, termasuk saat `pengirim.tanya_status(...)` dan `pengirim.kirim_perintah(...)` menunggu jaringan. Akibatnya aksi lain (`cari_barcode_tepat`, `state_saat_ini`, `dispatch`) ikut terblokir sampai balasan server datang atau timeout.
  2. `MesinKasir::dispatch(Action::PayCash)` memanggil `picu_sinkron(PemicuSinkron::SetelahTransaksi)` secara sinkron pada thread pemanggil, sehingga tombol **Bayar** menunggu seluruh round-trip jaringan.
  *(Terbukti lewat `crates/ata-core/tests/bug_0027_sinkron_blokir_ui.rs`: `PayCash` butuh **1.502 ms** dengan server tiruan 500 ms per request, dan `cari_barcode_tepat` timeout **> 150 ms** saat `picu_sinkron` tertahan di `tanya_status`.)*
- **Lokasi:** `crates/ata-core/src/ui.rs` (`picu_sinkron`, baris 649–665; `dispatch`, baris 904–915) dan `crates/ata-core/src/sinkron_naik.rs` (`jalankan_sinkron`).
- **Dampak:** **Tinggi** saat pengirim jaringan Android (`4.2b`) dipasang — melanggar target performa `simpan transaksi p99 < 20 ms` dan `cari barcode p99 < 5 ms`, serta dapat membuat layar kasir macet/ANR ketika internet lambat atau terputus. Tidak merusak transaksi lokal yang sudah ter-commit.
- **Pilihan perbaikan:** (A) Pecah `jalankan_sinkron` menjadi langkah baca/tulis pendek yang melepas kunci `self.dalam` **sebelum** setiap panggilan jaringan (`tanya_status` dan `kirim_perintah`), dan jalankan pemicu sinkron dari `PayCash` di thread latar belakang (pekerja sinkron terpisah). (B) Sama seperti (A) tetapi dengan koneksi SQLite kedua khusus pekerja latar belakang (lebih kompleks; butuh uji WAL concurrency).
- **Keputusan pemilik:** Disetujui Pilihan A beserta 5 syarat (dicatat di `docs/adr/ADR-0023-sinkron-non-blocking-bug-0027.md`).
- **Status:** Ditutup (diperbaiki pada PR `#27` dan di-merge ke `main`).

## BUG-0028: Error database dari pekerja sinkron latar didiamkan
- **Gejala:** Di `jalankan_pekerja_sinkron`, pemanggilan `inti.jalankan_siklus_langkah_pendek(...)` dibungkus `catch_unwind`, tetapi kode hanya memeriksa `hasil.is_err()` (panic luar). Nilai dalam `Ok(Err(UiError))` — misalnya error database lokal (`DbError`) atau error kunci internal (`InternalLock`) — diabaikan diam-diam tanpa dicatat ke status sinkron atau diberitahukan ke pengamat.
- **Lokasi:** `crates/ata-core/src/ui.rs` (`jalankan_pekerja_sinkron`, baris 923–928).
- **Dampak:** **Sedang**; bila database lokal atau kunci mengalami error saat sinkronisasi latar berjalan, pengguna/layar **Status sinkron** tidak mendapat tanda error dan tidak ada catatan di `last_error_code`.
- **Pilihan perbaikan:** (A) Tangani cabang `Ok(Err(err))`: catat kode error (mis. `DB_ERROR` / `INTERNAL_LOCK` dengan jadwal backoff) di `device_state` (tanpa membocorkan path/SQL mentah ke UI) lalu beri tahu pengamat. (B) Tambahkan juga penghitung/log diagnostic untuk laporan bug (`5.2`).
- **Keputusan pemilik:** Dicatat dulu, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (ditunda sesuai arahan pemilik).

## BUG-0029: Perintah `ata-bootstrap-toko` yang diulang membuat tenant ganda
- **Gejala:** Jika operator menjalankan `ata-bootstrap-toko` lebih dari sekali dengan `--tenant-name` dan `--store-code` yang sama, perintah selalu membuat `tenant_id` baru (`Uuid::now_v7()`) sehingga terbentuk tenant ganda di database tanpa penolakan atau mekanisme idempotensi.
- **Lokasi:** `crates/ata-server/src/bootstrap.rs` (`validasi_dan_hash_bootstrap`, `StorePg::bootstrap_toko`) dan `crates/ata-server/src/bin/ata-bootstrap-toko.rs`.
- **Dampak:** **Sedang** (data ganda/bingung di operasional bila operator tidak sengaja mengulang perintah bootstrap; tidak merusak transaksi kasir yang sudah ada karena tiap tenant tetap terisolasi RLS).
- **Pilihan perbaikan:** (A) Tambahkan argumen/kunci idempotensi opsional (mis. `--tenant-id` tetap atau tabel catatan bootstrap) agar pengulangan aman dan tidak membuat tenant baru. (B) Tambah constraint unik pada identitas tenant yang dipilih pemilik.
- **Keputusan pemilik:** Dicatat saja di `docs/BUG.md`, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (ditunda sesuai arahan pemilik).

## BUG-0030: `pastikan_peran_bukan_admin` belum memeriksa table owner dan hak warisan peran (`INHERIT`)
- **Gejala:** Pemeriksaan peran database hanya mengecek `rolsuper` dan `rolbypassrls` pada `current_user`, belum mengecek apakah peran tersebut adalah pemilik tabel (yang dapat melewati RLS tanpa `FORCE ROW LEVEL SECURITY`) atau mewarisi hak istimewa dari peran lain.
- **Lokasi:** `crates/ata-server/src/bootstrap.rs` (`pastikan_peran_bukan_admin`).
- **Dampak:** **Rendah** (selama CLI dijalankan memakai `ata_app` sesuai panduan; berpotensi melewati RLS jika salah konfigurasi peran).
- **Pilihan perbaikan:** Perluas kueri pemeriksaan ke hak kepemilikan tabel dan keanggotaan peran (`pg_auth_members`) atau aktifkan `FORCE ROW LEVEL SECURITY` bila diperlukan.
- **Keputusan pemilik:** Dicatat dan ditunda.
- **Status:** Terbuka (wajib ditutup sebelum produksi / tugas `5.5`).

## BUG-0031: `ata-bootstrap-toko` membaca PIN dari variabel lingkungan, belum mendukung stdin
- **Gejala:** `ATA_BOOTSTRAP_PIN` aman dari daftar argumen `ps`, tetapi masih dapat dibaca oleh user OS yang sama/root melalui `/proc/<pid>/environ` selama proses hidup.
- **Lokasi:** `crates/ata-server/src/bin/ata-bootstrap-toko.rs` (`jalankan`).
- **Dampak:** **Rendah** (hanya berisiko bila ada user/proses lain tak tepercaya pada host server operator yang sama).
- **Pilihan perbaikan:** Tambahkan opsi membaca PIN dari stdin / prompt terminal tersembunyi.
- **Keputusan pemilik:** Dicatat dan ditunda.
- **Status:** Terbuka (opsional sebelum produksi / tugas `5.5`).

## BUG-0032: `ata-bootstrap-toko` mengizinkan `role` non-owner diberi `--store-scope all`
- **Gejala:** Bila operator menulis `--role cashier --store-scope all`, CLI tidak menolaknya sehingga pengguna non-owner dapat memperoleh akses semua toko.
- **Lokasi:** `crates/ata-server/src/bin/ata-bootstrap-toko.rs` (`jalankan`, `parse_argumen`).
- **Dampak:** **Rendah** (operator internal, tetapi berisiko salah konfigurasi izin).
- **Pilihan perbaikan:** Batasi `--store-scope all` hanya untuk `owner` (atau minta konfirmasi eksplisit).
- **Keputusan pemilik:** Dicatat dan ditunda.
- **Status:** Terbuka (wajib ditutup saat alat admin/manajemen pengguna dibuat, `5.1` / web pemilik).

## BUG-0033: `store_code` bisa berupa `"-"` saja dan tidak dinormalisasi huruf besar/kecil
- **Gejala:** Validasi `store_code` mengizinkan nilai seperti `"---"`, serta menganggap `"T01"` dan `"t01"` berbeda di `UNIQUE(tenant_id, store_code)`.
- **Lokasi:** `crates/ata-server/src/bootstrap.rs` (`validasi_store_code`).
- **Dampak:** **Rendah** (membingungkan operasional bila salah ketik kapitalisasi atau tanda hubung).
- **Pilihan perbaikan:** Wajibkan minimal satu huruf/angka dan normalisasi ke huruf kapital atau indeks `lower(store_code)`.
- **Keputusan pemilik:** Dicatat dan ditunda.
- **Status:** Terbuka (opsional sebelum produksi / tugas `5.5`).

## BUG-0034: `pg_timezone_names` menerima nama POSIX/singkatan seperti `GMT+7`
- **Gejala:** Pengecekan ke `pg_timezone_names` meloloskan nama zona POSIX/singkatan (misalnya `GMT+7` yang tanda plus/minusnya terbalik dari ISO-8601).
- **Lokasi:** `crates/ata-server/src/bootstrap.rs` (`StorePg::bootstrap_toko`).
- **Dampak:** **Rendah** (risiko salah jam bila operator keliru memakai notasi `GMT+7` alih-alih `Asia/Jakarta`).
- **Pilihan perbaikan:** Batasi format zona waktu ke nama IANA (`Region/City`) selain `UTC`.
- **Keputusan pemilik:** Dicatat dan ditunda.
- **Status:** Terbuka (opsional sebelum produksi / tugas `5.5`).

## BUG-0035: Binary CLI `ata-bootstrap-toko` dan isolasi RLS `store`/`role_assignment` belum diuji langsung di PG 19
- **Gejala:** Tes `bootstrap_toko_pg.rs` baru memanggil `StorePg::bootstrap_toko` (belum menjalankan binary `ata-bootstrap-toko` langsung ke PG 19), belum menguji jalur `--store-scope store`, belum menguji peran non-superuser `BYPASSRLS` secara terpisah, dan tes RLS lintas tenant baru mengecek `app_user` serta `sync_change_log` (belum `store` dan `role_assignment`). Selain itu, flag CLI duplikat diam-diam menimpa nilai sebelumnya dan `InputBootstrapToko.tenant_id = Some(Uuid::nil())` belum ditolak.
- **Lokasi:** `crates/ata-server/tests/bootstrap_toko_pg.rs`, `crates/ata-server/src/bin/ata-bootstrap-toko.rs`.
- **Dampak:** **Sedang** (risiko regresi kecil pada parsing CLI atau kesalahan tak terduga saat dijalankan langsung di terminal produksi).
- **Pilihan perbaikan:** Tambah tes eksekusi binary `ata-bootstrap-toko` langsung ke PG 19, cek `store`/`role_assignment` pada tes RLS, dan tolak flag duplikat serta `Uuid::nil()`.
- **Keputusan pemilik:** Dicatat dan ditunda.
- **Status:** Terbuka (wajib ditutup sebelum produksi / tugas `5.5`).

## BUG-0036: Flag ganda di `ata-buat-kode-daftar` diam-diam menimpa nilai sebelumnya
- **Gejala:** Pada `parse_argumen` di `ata-buat-kode-daftar`, jika operator memberikan flag yang sama lebih dari sekali (misalnya `--device-code A --device-code B`), nilai terakhir diam-diam menimpa nilai sebelumnya tanpa pesan error.
- **Lokasi:** `crates/ata-server/src/bin/ata-buat-kode-daftar.rs` (`parse_argumen`).
- **Dampak:** **Rendah** (risiko salah ketik/perintah operator tidak terdeteksi).
- **Pilihan perbaikan:** Tolak flag duplikat dengan pesan error yang jelas.
- **Keputusan pemilik:** Dicatat saja, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (ditunda; wajib ditutup sebelum alat admin/produksi `5.5`).

## BUG-0037: `store_id` milik tenant lain di `ata-buat-kode-daftar` hanya berbalas `"db error"`
- **Gejala:** Ketika `ata-buat-kode-daftar` / `StorePg::buat_kode_daftar` dipanggil dengan `store_id` milik tenant lain, error yang dikembalikan hanya berupa pesan umum database (`"db error"` / error tidak berwenang yang kurang informatif bagi operator).
- **Lokasi:** `crates/ata-server/src/store.rs` (`buat_kode_daftar`) dan `crates/ata-server/src/bin/ata-buat-kode-daftar.rs`.
- **Dampak:** **Rendah** (keamanan RLS tetap aman, hanya pengalaman diagnostik operator yang kurang jelas).
- **Pilihan perbaikan:** Kembalikan error domain khusus yang jelas ketika toko tidak ditemukan pada tenant tersebut (tanpa membocorkan keberadaan toko tenant lain).
- **Keputusan pemilik:** Dicatat saja, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (ditunda; wajib ditutup sebelum alat admin/produksi `5.5`).

## BUG-0038: `initial_sync_done` bernilai `false` saat HP belum terdaftar
- **Gejala:** Ketika tabel `device_state` belum memiliki baris (`one = 1`), `baca_status_unduh_lokal` mengembalikan `initial_sync_done = false`, sehingga UI berpotensi menampilkan status seolah sedang menyiapkan data toko padahal perangkat belum didaftarkan.
- **Lokasi:** `crates/ata-core/src/ui.rs` (`baca_status_unduh_lokal`).
- **Dampak:** **Sedang** (membingungkan alur UI layar awal jika UI hanya memeriksa `initial_sync_done`).
- **Pilihan perbaikan:** Pisahkan status perangkat terdaftar (`device_registered: bool`) dari `initial_sync_done`, atau gunakan enum status kesiapan perangkat.
- **Keputusan pemilik:** Disetujui dengan **Pilihan A** (tambah `device_registered: bool` pada `SyncView`/`FfiSyncView`; `initial_sync_done: bool` tetap utuh agar kompatibel dengan migrasi `0007` dan tes lama).
- **Status:** Ditutup di tugas `4.2b.4` (`ADR-0028`).

## BUG-0039: Pembuat pesan bukti pendaftaran hanya ada di server, belum ada di core/FFI
- **Gejala:** Fungsi `pesan_bukti_kunci` hanya tersedia di `crates/ata-server/src/enroll.rs` dan belum tersedia di `ata-core` maupun `ata-ffi` untuk dipakai Android saat `POST /v1/devices/enroll`.
- **Lokasi:** `crates/ata-server/src/enroll.rs` (`pesan_bukti_kunci`), `crates/ata-ffi/src/lib.rs`.
- **Dampak:** **Sedang** (Android tidak boleh menyalin logika kriptografi di Kotlin agar tidak terjadi ketidakcocokan tanda tangan).
- **Pilihan perbaikan:** Pindahkan atau duplikasi teruji `pesan_bukti_kunci` ke `ata-core` dan ekspor lewat `ata-ffi`.
- **Keputusan pemilik:** Disetujui di `ADR-0029` (`hash_kode_daftar` dan `pesan_bukti_kunci` dipindah ke `ata-core` dengan `tenant_id: &[u8; 16]` tanpa crate `uuid` baru; `ata-server` tetap membungkus tanda tangan lama; `ata-ffi` mengekspor `buat_bukti_daftar_ed25519`).
- **Status:** Ditutup pada PR-1 (`4.2b.5a`).

## BUG-0040: `CURSOR_STALLED` dikenali dari teks pesan error
- **Gejala:** Di `jalankan_siklus_unduh_pendek`, error `CURSOR_STALLED` dikenali lewat `pesan.contains("cursor tidak maju")` alih-alih varian `ErrorUnduh` khusus.
- **Lokasi:** `crates/ata-core/src/ui.rs` (`jalankan_siklus_unduh_pendek`) dan `crates/ata-core/src/sinkron_turun.rs` (`ErrorUnduh`).
- **Dampak:** **Rendah** (rapuh bila suatu saat redaksi pesan error diubah).
- **Pilihan perbaikan:** Tambahkan varian `ErrorUnduh::CursorTidakMaju` pada enum `ErrorUnduh`.
- **Keputusan pemilik:** Dicatat saja, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (opsional sebelum produksi / tugas `5.5`).

## BUG-0041: Komentar `LIMIT_HALAMAN_UNDUH` salah, dan angka `50` tidak diberi nama
- **Gejala:** Komentar `LIMIT_HALAMAN_UNDUH` sebelumnya menyebut batas jumlah halaman padahal sebenarnya batas jumlah perubahan per halaman; angka `50` pada loop gelombang unduh ditulis langsung tanpa nama konstanta.
- **Lokasi:** `crates/ata-core/src/sinkron_turun.rs` (`LIMIT_HALAMAN_UNDUH`) dan `crates/ata-core/src/ui.rs` (`MAKS_HALAMAN_PER_GELOMBANG_UNDUH`).
- **Dampak:** **Rendah** (keterbacaan dan pemeliharaan kode).
- **Pilihan perbaikan:** Perbaiki komentar dan beri nama konstanta `MAKS_HALAMAN_PER_GELOMBANG_UNDUH`.
- **Keputusan pemilik:** Diperbaiki pada revisi PR #31.
- **Status:** Ditutup (diperbaiki pada revisi PR #31).

## BUG-0042: Validasi `store_code`/`device_code` berbalas `DbError` dan detail mentah sampai ke Kotlin
- **Gejala:** `MesinKasir::simpan_identitas_perangkat` memetakan semua `ErrorUnduh` (termasuk kesalahan validasi `store_code`/`device_code` dan `device_state` sudah ada) menjadi `UiErrorCode::DbError`, serta meneruskan string error mentah sebelum `ata-ffi` menyaring `DbError`.
- **Lokasi:** `crates/ata-core/src/ui.rs` (`simpan_identitas_perangkat`).
- **Dampak:** **Sedang** (UI sulit membedakan input salah dari kerusakan database).
- **Pilihan perbaikan:** Petakan error validasi ke `UiErrorCode::InvalidInput` dan error sudah ada ke kode konflik yang jelas; jangan meneruskan pesan SQL mentah.
- **Keputusan pemilik:** Disetujui di `ADR-0029` (pilihan `5B`: `InvalidInput` untuk validasi, varian baru `AlreadyRegistered` untuk `device_state` sudah ada, dan `DbError` tanpa teks SQL/path mentah).
- **Status:** Ditutup pada PR-1 (`4.2b.5a`).

## BUG-0043: Status unduh diperbarui di luar transaksi paket
- **Gejala:** Pada `terapkan_unduh_online`, pembaruan `downlink_last_at_ms`, reset error, dan reset retry dilakukan dengan `conn.execute(...)` setelah `terapkan_paket_unduh_bytes` sudah commit transaksi paket.
- **Lokasi:** `crates/ata-core/src/sinkron_turun.rs` (`terapkan_unduh_online`).
- **Dampak:** **Rendah** (bila aplikasi mati tepat di antara dua pernyataan, data paket dan `sync_cursor` sudah aman/konsisten, hanya kolom status unduh yang belum ikut diperbarui sampai siklus berikutnya).
- **Pilihan perbaikan:** Satukan pembaruan kolom status unduh ke dalam transaksi `BEGIN IMMEDIATE` yang sama.
- **Keputusan pemilik:** Dicatat saja, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (opsional sebelum produksi / tugas `5.5`).

## BUG-0044: `pasang_pemverifikasi_unduh` belum diekspor ke UniFFI
- **Gejala:** Metode `MesinKasir::pasang_pemverifikasi_unduh` sudah ada di `ata-core`, tetapi belum diekspor melalui `ata-ffi` ke Kotlin.
- **Lokasi:** `crates/ata-ffi/src/lib.rs`.
- **Dampak:** **Rendah** untuk unduhan online (`SumberPaket::Online` via HTTPS), **Sedang** bila kelak ingin memakai verifikasi tanda tangan amplop atau impor USB (`SumberPaket::UsbOffline`).
- **Pilihan perbaikan:** Ekspor trait foreign dan metode `pasang_pemverifikasi_unduh` saat verifikasi tanda tangan amplop dibutuhkan.
- **Keputusan pemilik:** Dicatat saja, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (wajib ditutup sebelum fitur impor offline / sebelum `5.5`).

## BUG-0045: Penghapusan seed Ed25519 terbatas (bukan `zeroize`, salinan di Kotlin tidak terhapus)
- **Gejala:** `ed25519_public_key` dan `ed25519_sign` di `ata-ffi` membersihkan buffer lokal dengan loop `black_box`, bukan memakai tipe `Zeroizing` dari crate `zeroize`, dan salinan array byte yang dibuat di sisi JVM/Kotlin tidak dapat dihapus dari memori secara pasti oleh Rust.
- **Lokasi:** `crates/ata-ffi/src/lib.rs` (`hapus_sementara_vec`, `hapus_sementara_array`, `ed25519_public_key`, `ed25519_sign`).
- **Dampak:** **Sedang** (pertahanan mendalam terhadap pembacaan memori proses pada perangkat yang di-root).
- **Pilihan perbaikan:** Gunakan `Zeroizing` di sisi Rust dan panggil `fill(0)` pada `ByteArray` seed di Kotlin segera setelah pemanggilan FFI selesai (`4.2b.5`).
- **Keputusan pemilik:** Disetujui di `ADR-0029` (pakai langsung `zeroize = "=1.9.2"` dari `Cargo.lock` di `ata-ffi` dan panggil `seed.fill(0)` di `finally` sisi Kotlin pada PR-3).
- **Status:** Ditutup (sisi Rust `ata-ffi` memakai `Zeroizing`/`Zeroize` pada PR-1 `4.2b.5a`; sisi Kotlin `seed.fill(0)` di blok `finally` pada `PengaturDaftarPerangkat.daftarkan` dan `PenyimpanSeedAndroid` pada PR-3 `4.2b.5c`).

## BUG-0046: Tes memakai `unwrap_or_default()` yang bisa menyembunyikan kegagalan
- **Gejala:** Helper `buat_amplop_bytes` di `unduh_otomatis_42b2.rs` memakai `.unwrap_or_default()` yang dapat mengembalikan `Vec::new()` diam-diam bila `bungkus_paket_online` gagal.
- **Lokasi:** `crates/ata-core/tests/unduh_otomatis_42b2.rs` (`buat_amplop_bytes`).
- **Dampak:** **Rendah** (hanya di kode tes; bila gagal tetap akan tertangkap saat decode amplop kosong, tetapi pesan error menjadi kurang langsung).
- **Pilihan perbaikan:** Ubah helper mengembalikan `Result<Vec<u8>, String>` dan teruskan dengan `?`.
- **Keputusan pemilik:** Dicatat saja, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (opsional pada perapian tes berikutnya).

## BUG-0047: Coba ulang unduh tidak dijadwalkan bila pencatatan error ke database gagal
- **Gejala:** Pada `jalankan_pekerja_unduh`, `jadwal_berikut` hanya diisi dari nilai kembalian `inti.catat_error_unduh_dan_notif(...)` yang membaca hasil penulisan ke SQLite (`downlink_next_retry_at_ms`). Bila pencatatan error ke database lokal gagal (misalnya lock/error SQLite sementara), `jadwal_berikut` bernilai `None` sehingga pekerja unduh tidak menjadwalkan percobaan ulang otomatis.
- **Lokasi:** `crates/ata-core/src/ui.rs` (`jalankan_pekerja_unduh`, baris 1047–1060).
- **Dampak:** **Sedang** (unduhan otomatis bisa berhenti diam-diam sampai dipicu ulang oleh `onStart` atau pemicu berkala; tidak merusak transaksi lokal atau antrean kirim).
- **Pilihan perbaikan:** (A) Jika pencatatan error ke DB gagal, tetap hitung jadwal backoff darurat di memori pekerja agar coba ulang tetap berjalan. (B) Tangani bersamaan dengan perbaikan pelaporan error DB pada `BUG-0028`.
- **Keputusan pemilik:** Dicatat saja, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (tingkat risiko **Sedang**; wajib ditutup sebelum pilot / tugas `5.5`).

## BUG-0048: Belum ada cara menjeda pekerja unduh saat aplikasi di latar
- **Gejala:** Pekerja unduh latar (`jalankan_pekerja_unduh`) terus menunggu `jadwal_bangun_ms` lewat `Condvar::wait_timeout` dan tetap menjalankan percobaan ulang otomatis selama objek `MesinKasir` hidup, belum ada API untuk menjeda/mengaktifkan kembali saat aplikasi Android berada di latar belakang (`onStop`/`onStart`).
- **Lokasi:** `crates/ata-core/src/ui.rs` (`jalankan_pekerja_unduh`, `KoordUnduh`, `jeda_unduh`, `lanjutkan_unduh`).
- **Dampak:** **Rendah** (berpotensi boros baterai dan kuota internet di latar belakang; tidak merusak uang, stok, atau data).
- **Pilihan perbaikan:** (A) Tambahkan kontrol jeda/lanjut (`jeda_unduh` / `lanjutkan_unduh`) yang dipanggil dari `MainActivity.onStop()`/`onStart()`. (B) Biarkan hidup bila pengujian Android di `4.2b.4` menunjukkan dampaknya kecil.
- **Keputusan pemilik:** Disetujui dengan **Pilihan A** (tidak ada coba ulang atau gelombang baru selama dijeda, dan `lanjutkan_unduh` meneruskannya).
- **Status:** Ditutup di tugas `4.2b.4` (`ADR-0028`).

## BUG-0049: Timeout baca (`readTimeout`) bukan batas waktu total satu respons HTTP
- **Gejala:** `HttpsURLConnection.readTimeout` (`10_000 ms`) hanya membatasi jeda antar panggilan `stream.read(...)`, bukan total durasi pengunduhan satu respons. Bila server mengirim data sangat lambat (*drip-feed* tiap beberapa detik), pembacaan di `bacaDenganBatas` bisa tertahan jauh melampaui 10 detik.
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt` (`bacaDenganBatas`, `TIMEOUT_BACA_MS`).
- **Dampak:** **Sedang** (pekerja sinkron/unduh bisa tertahan lama saat jaringan atau server bermasalah; tidak merusak data lokal atau memblokir tombol Bayar).
- **Pilihan perbaikan:** (A) Pasang batas tenggat total berbasis `System.nanoTime()` di dalam loop `bacaDenganBatas` (dan hentikan koneksi bila lewat tenggat). (B) Tangani saat pengerasan produksi (`5.5`).
- **Keputusan pemilik:** Dicatat saja, **jangan diperbaiki sekarang**.
- **Status:** Terbuka (tingkat risiko **Sedang**; wajib ditutup sebelum pilot / tugas `5.5`).

## BUG-0050: `openConnection()` dipanggil di luar blok `try` pada `KlienSinkronHttps.kt`
- **Gejala:** Pada `unduhHalaman`, `tanyaStatus`, dan `kirimPerintah`, `siapkanKoneksi(url, ...)` yang memanggil `pembuatKoneksi(url)` (`url.openConnection()`) dan menyetel properti koneksi berada di luar blok `try { ... } finally { conn.disconnect() }`. Jika terjadi `IOException` saat membuka koneksi atau menyetel properti, error mentah tidak dibungkus ke `FfiErrorUnduhJaringan` / `ErrorKirimJaringan` dan `disconnect()` tidak terpanggil bila objek koneksi sudah sempat dibuat.
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt` (`unduhHalaman`, `tanyaStatus`, `kirimPerintah`).
- **Dampak:** **Rendah** (kegagalan awal membuka koneksi bisa membocorkan error IO mentah ke pemanggil dan melewati `disconnect()`).
- **Pilihan perbaikan:** (A) Pindahkan `siapkanKoneksi(url, ...)` dan konfigurasi properti ke dalam blok `try` dengan `var conn: HttpURLConnection? = null` dan `finally { conn?.disconnect() }`.
- **Keputusan pemilik:** **Perbaiki di PR tugas `4.2b.4`**.
- **Status:** Ditutup di tugas `4.2b.4`.

## BUG-0051: Belum ada pemulihan alamat server ketika perangkat sudah terdaftar dan `initialSyncDone == true`
- **Gejala:** Jika perangkat sudah terdaftar (`deviceRegistered == true`) dan unduhan awal sudah selesai (`initialSyncDone == true`), lalu `ata_enroll_state.json` rusak atau `server_url` hilang/tidak valid, aplikasi tetap mengizinkan masuk dan berjualan dengan peringatan **"Sinkron berhenti"** dan tombol **"Coba lagi"** (antrean tidak dihapus). Namun, pemilik/admin belum bisa mengisi ulang `server_url` baru dari layar HP pada kondisi tersebut (di PR-4, isi ulang `server_url` sengaja dibatasi **hanya** saat `initialSyncDone == false` dengan dialog konfirmasi).
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/PengaturDaftarPerangkat.kt` (`evaluasiSaatDibuka`, `pulihkanUrlServerTerdaftar`) dan `android/app/src/main/java/id/ata/kasir/KasirViewModel.kt`.
- **Dampak:** **Sedang** (penjualan lokal tetap jalan normal dan antrean aman, tetapi sinkronisasi naik/turun berhenti permanen sampai ada alur pemulihan alamat server yang terautentikasi/terotorisasi admin).
- **Pilihan perbaikan:** (A) Tambahkan alur pemulihan URL server khusus peran pemilik/admin (mis. pindai QR konfigurasi server bertanda tangan atau verifikasi PIN pemilik) sebelum pilot (`5.5`). (B) Simpan cadangan `server_url` terenkripsi di `ata_toko.db` melalui migrasi lokal baru sehingga tidak bergantung penuh pada `ata_enroll_state.json`.
- **Keputusan pemilik:** Dicatat sebagai pekerjaan lanjutan pada PR-4 (`4.2b.5d`); isi ulang URL server saat ini hanya diizinkan saat `initialSyncDone == false` dengan dialog konfirmasi.
- **Status:** Terbuka (tingkat risiko **Sedang**; wajib diputuskan dan ditutup sebelum pilot / tugas `5.5`).

## BUG-0052: Penulisan state sesudah `withContext` di `KasirViewModel` memakai salinan lama
- **Gejala:** Di `KasirViewModel.kt`, fungsi `login`, `bukaKasir`, `pindaiAtauCari`, `cariProduk`, dan `kirimAksi` menulis `_state.value` dari salinan lama (`saatIni`/`terbaru`) sesudah `withContext(...)` selesai, sehingga perubahan status lain selagi menunggu (mis. `sinkronBerhenti`, `sibuk`, atau pergantian layar dari `Siap` ke layar lain) bisa tertimpa.
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/KasirViewModel.kt` (`login`, `bukaKasir`, `pindaiAtauCari`, `cariProduk`, `kirimAksi`) dan `android/app/src/main/java/id/ata/kasir/PengaturStateLayarKasir.kt`.
- **Dampak:** **Rendah** (hanya menyangkut konsistensi tampilan UI Android; tidak memengaruhi perhitungan uang, stok, maupun transaksi di `ata-core`).
- **Perbaikan yang diterapkan:** Menambahkan `PengaturStateLayarKasir.terapkanHasilAksi` (memakai `saatAksiSelesai`) dan mengubah seluruh penulisan sesudah `withContext(...)` pada kelima fungsi tersebut menjadi `_state.update { sekarang -> PengaturStateLayarKasir.terapkanHasilAksi(...) }`, dengan tes unit di `PengaturStateLayarKasirTest.kt`.
- **Catatan lanjutan:** Urutan `viewState` antara callback `pengamatState.saatBerubah` dan hasil `dispatch` aksi belum dijamin karena `FfiViewState` belum memiliki nomor urut / versi perubahan state monoton. Jika kelak ditemukan `viewState` lama menimpa yang baru dari callback, perlu ditambahkan nomor urut state di `ata-core`/`ata-ffi` melalui RFC/ADR terpisah.
- **Keputusan pemilik:** Disetujui untuk diperbaiki langsung pada PR #38 (`feat/4.2b.5d-android-ui-daftar`).
- **Status:** Ditutup sebagian di PR #38 (salinan lama sudah diperbaiki lewat `_state.update` + `terapkanHasilAksi`; jaminan urutan `viewState` tanpa nomor urut tetap dicatat sebagai keterbatasan yang diketahui).

## BUG-0053: `kembaliKePilihanAwal()`, `pilihModeContoh()`, dan `pilihModeToko()` belum menolak saat `konfirmasiDaftar()` masih berjalan di tingkat ViewModel
- **Gejala:** Pada UI, tombol kembali ke Pilihan Awal sudah dinonaktifkan selama `sedangMendaftar == true`. Namun di tingkat `KasirViewModel.kt`, fungsi `kembaliKePilihanAwal()`, `pilihModeContoh()`, dan `pilihModeToko()` belum memeriksa status `sedangMendaftar` sebelum memanggil `lepasMesinAktif()`. Jika terpanggil lewat celah transisi atau pengujian terprogram saat `POST /v1/devices/enroll` sedang berlangsung, `mesin` aktif dapat dilepas di tengah proses.
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/KasirViewModel.kt` (`pilihModeContoh`, `pilihModeToko`, `kembaliKePilihanAwal`, `konfirmasiDaftar`).
- **Dampak:** **Sedang** (hanya berlaku pada APK debug untuk mode contoh / pilihan awal; tidak membuka celah lintas tenant atau merusak data transaksi yang sudah tersimpan di server, tetapi dapat mengganggu pemulihan pendaftaran lokal bila terpanggil saat `enroll` aktif).
- **Pilihan perbaikan:** (A) Tambahkan penjaga `Boolean` / `AtomicBoolean` `sedangProsesDaftar` di `KasirViewModel` yang menolak `kembaliKePilihanAwal`, `pilihModeContoh`, dan `pilihModeToko` selama pendaftaran berjalan.
- **Keputusan pemilik:** Ditunda dari PR #38 (penilaian adversarial akhir PR #38; kode tidak diubah pada langkah ini).
- **Status:** Terbuka (tingkat risiko **Sedang**; wajib ditutup sebelum pilot / tugas `5.5`).

## BUG-0054: Kolom `teksManual` dan `inputUrl` belum membatasi panjang teks saat mengetik atau menempel
- **Gejala:** Validasi batas 1.024 byte di `ParserQrDaftar.parse()` dan validasi URL di `KlienSinkronHttps.validasiBaseUrlHttps()` baru berjalan saat tombol ditekan. Sebelum tombol ditekan, string sangat panjang yang ditempel pengguna tetap tersimpan di state memori UI (`teksManual` / `inputUrl`).
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/KasirViewModel.kt` (`perbaruiTeksManualQr`, `perbaruiInputUrlPulih`) dan `android/app/src/main/java/id/ata/kasir/LayarPendaftaran.kt`.
- **Dampak:** **Rendah** (masukan tetap ditolak saat diperiksa; hanya berpotensi memakai memori UI lebih besar sesaat bila pengguna menempel teks raksasa).
- **Pilihan perbaikan:** (A) Potong atau tolak teks melebihi batas wajar (mis. 1.024–2.048 karakter) di `perbaruiTeksManualQr` dan `perbaruiInputUrlPulih`.
- **Keputusan pemilik:** Ditunda dari PR #38 (penilaian adversarial akhir PR #38; kode tidak diubah pada langkah ini).
- **Status:** Terbuka (tingkat risiko **Rendah**; dapat ditutup saat pemolesan sebelum pilot / tugas `5.5`).

## BUG-0055: Tidak bisa keluar dari Mode Latihan kembali ke Pilihan Awal
- **Gejala:** Saat berada di Mode Latihan (`ata.db`), menekan tombol kembali ke Pilihan Awal di layar maupun tombol Kembali HP tidak melakukan apa pun (termasuk sesudah aplikasi ditutup lalu dibuka lagi).
- **Penyebab terverifikasi:** `isi_data_contoh_dev()` di `crates/ata-core/src/ui.rs` memasukkan baris ke `device_state WHERE one = 1`, sehingga `deviceRegistered` bernilai `true` di Mode Latihan. `KasirViewModel.kembaliKePilihanAwal()` sebelumnya berhenti lebih awal bila `deviceRegistered == true` tanpa membedakan Mode Latihan vs Mode Toko.
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/KasirViewModel.kt` (`kembaliKePilihanAwal`, `bukaModeContoh`, `bukaModeToko`), `android/app/src/main/java/id/ata/kasir/PengaturStateLayarKasir.kt`, dan `android/app/src/main/java/id/ata/kasir/MainActivity.kt`.
- **Dampak:** **Sedang** (pada APK debug, penguji terjebak di Mode Latihan dan tidak bisa kembali memilih Hubungkan ke Toko tanpa menghapus data aplikasi).
- **Perbaikan:** Melacak `sedangModeLatihan` di `KasirViewModel` dan memeriksa `PengaturStateLayarKasir.bolehKeluarKePilihanAwal(isDebugBuild, sedangModeLatihan, deviceRegistered)` serta `tombolKembaliHpKePilihanAwal(...)`. Larangan keluar kini hanya berlaku untuk **Mode Toko** yang sudah terdaftar, bukan Mode Latihan.
- **Keputusan pemilik:** Disetujui untuk diperbaiki langsung pada PR #39.
- **Status:** Ditutup, diuji pemilik di HP asli.

## BUG-0056: Teks layar di seluruh aplikasi masih memakai bahasa teknis
- **Gejala:** Layar pilihan awal, pendaftaran, konfirmasi, pemulihan, Status kirim data, Tutup kasir, Bayar, dan layar error menampilkan istilah teknis seperti `JSON`, `ata.db`, `ata_toko.db`, `build debug`, `server`, `server toko`, `HTTPS`, `ID Toko: <UUID>`, `Ata Core`, `ata-core`, `database`, `sinkron`/`tersinkron`, `perintah`, `QR lama`, `Versi inti`, dan pesan error `Keystore`.
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/` (`LayarPendaftaran.kt`, `LayarStatusSinkron.kt`, `LayarTutupKasir.kt`, `LayarBayar.kt`, `MainActivity.kt`, `KasirViewModel.kt`, `PengaturStateLayarKasir.kt`, `PengaturDaftarPerangkat.kt`).
- **Dampak:** **Rendah** (membingungkan kasir/pemilik warung nonteknis).
- **Perbaikan:** Menetapkan aturan istilah di `docs/adr/ADR-0031-istilah-bahasa-awam-layar-pengguna.md` (`"toko"` hanya warung pengguna, `"server"` -> `"pusat Ata"`, `"alamat toko"/"alamat server"` URL -> `"alamat pusat Ata"`, `"admin toko"` pemberi kode -> `"tim Ata"`, `"sinkron"/"tersinkron"` -> `"kirim data"/"terkirim"`, judul layar `"Status sinkron"` -> `"Status kirim data"`). Menghapus tampilan `ID Toko` dari dialog konfirmasi (alamat pusat Ata tetap tampil), menambah kalimat **"Kode didapat dari tim Ata."**, dan menyeragamkan error salah format menjadi **"Kode tidak dikenali. Minta kode baru."**. Format data di dalam QR tidak diubah dan tidak menambah library.
- **Keputusan pemilik:** Disetujui untuk diperbaiki langsung pada PR #39.
- **Status:** Ditutup, diuji pemilik di HP asli.

## BUG-0057: Cursor unduh HP lebih besar dari server sesudah restore membuat perubahan harga/barang terlewat diam-diam
- **Gejala:** Ketika server dipulihkan dari backup yang lebih lama daripada unduhan terakhir di HP, nomor urut perubahan (`sync_tenant_cursor.last_seq`) di server ikut mundur (misalnya dari `10` ke `5`). Saat pemilik mengubah harga atau menambah barang baru setelah restore, perubahan baru itu mendapat nomor `6, 7, ...`. Ketika HP meminta data dengan `cursor = 10`, server hanya mencari baris dengan `change_seq > 10` sehingga mengembalikan daftar kosong (`changes = []`, `next_cursor = 10`, `has_more = false`). HP menganggapnya `TidakAdaPerubahan` (sukses) sehingga perubahan harga, barang baru, pengguna baru, atau pencabutan peran pada nomor `6..10` **terlewat diam-diam** (dan HP juga tidak tahu bahwa data nomor `6..10` yang sudah ada di HP mungkin tidak lagi sama dengan server).
- **Lokasi:** `crates/ata-server/src/store.rs` (`ambil_paket_unduh`, baris 2981–3094, query `WHERE tenant_id = $1 AND change_seq > $3`) dan `crates/ata-core/src/sinkron_turun.rs` (`terapkan_paket_unduh`, baris 341–354).
- **Dampak:** **Tinggi** (setelah server dipulihkan dari backup lama, HP kasir bisa terus memakai harga/barang lama atau tidak menerima pencabutan akses pengguna tanpa peringatan apa pun).
- **Pilihan perbaikan:**
  - **(A) Deteksi otomatis dan unduh ulang dari awal (cursor `0`):** Server memeriksa `sync_tenant_cursor.last_seq` milik tenant. Jika `cursor` yang diminta HP **lebih besar** dari `last_seq` server, server mengirim tanda khusus (atau error terstruktur `CURSOR_AHEAD`) supaya HP sadar server baru dipulihkan dari backup, lalu HP otomatis mengulang unduhan dari awal (`cursor = 0`) dan menyamakan data induknya.
  - **(B) Gunakan penanda generasi/epoch database (`restore_epoch`) + unduh ulang dari awal:** Server menyimpan ID unik/nomor generasi backup di database (dibandingkan dengan yang disimpan di HP). Setiap kali server dipulihkan atau diganti dari backup lain, ID/nomor generasi berubah sehingga HP pasti tahu harus mengunduh ulang dari awal — **bahkan** jika server sudah terlanjur punya perubahan baru yang nomornya melewati cursor HP.
  - **(C) Penanda manual oleh operator:** Saat memulihkan server dari backup, operator menjalankan alat yang memaksa semua HP mengunduh ulang data induk (paling sederhana, tetapi rawan lupa dijalankan).
- **Keputusan pemilik:** Dipilih **(B)** (`restore_epoch` / ID generasi database) beserta `change_token` per baris `sync_change_log`, dipecah menjadi `RFC-0017` PR 1–PR 5 (`ADR-0033`–`ADR-0036`, `tla/UnduhRestore.tla`).
- **Perbaikan:**
  - PR 1 (`RFC-0017` + `tla/UnduhRestore.tla`), PR 2 (migrasi `0010_sync_restore_epoch.sql` + *startup guard*), PR 3 (`GET /v1/sync/downlink` `epoch`/`cursor_token` + `409 RESYNC_REQUIRED`/`UPDATE_REQUIRED`), PR 4a (PR #53: tabel `sync_staging_*`, *atomic swap*, `ADR-0035`, `ADR-0036`), PR 4b (PR #54: pekerja latar, login terbatas `hanya_tutup_shift`, FFI, Android), dan PR 5 (`crates/ata-core/tests/mati_mendadak_staging.rs` + `crates/ata-server/tests/unduh_restore_e2e_pg.rs`).
  - Catatan jujur: uji *restore* pada PR 5 adalah **simulasi** di PostgreSQL uji (memutar `sync_restore_epoch`, menghapus/menulis ulang baris `sync_change_log` dan perintah yang sempat diterima server), **bukan** `pg_restore` sungguhan.
- **Status:** Ditutup (PR #55 di-merge ke `main` pada `75500e7`; `BUG-0061` tetap ditunda; `BUG-0062` tetap terbuka sampai tugas `5.5`).

## BUG-0058: Kondisi balap inisialisasi SQLCipher saat beberapa thread membuka DB bersamaan (`sqlcipher not initialized`)
- **Gejala:** Pada log CI GitHub Actions run `52194549631` (job `161401833531`, commit `cc5d5c6`), 5 tes di `uji_gangguan_pg.rs` berjalan paralel dan satu tes (`skenario_5_perintah_rusak_hash_meleset_ditahan_kasir_tetap_jualan`) gagal saat membuka DB memori dengan pesan:
  `ERROR CORE sqlcipherCodecAttach: sqlcipher not initialized 1`
  dan error `PRAGMA key`: `"kunci database salah atau file rusak: An error occurred with PRAGMA key or rekey..."`.
  Pada run `52194555384` (job `161401851441`, commit yang sama), seluruh 5 tes lolos (`ok. 5 passed; 0 failed`).
- **Lokasi:** `crates/ata-core/src/db.rs` (`buka_db_memori`, baris 153–156, dan `siapkan_dan_migrasi`, baris 158–172 — belum ada penjaga inisialisasi satu kali sebelum `PRAGMA key`).
- **Dampak:** **Sedang** (pada HP normal biasanya hanya ada 1 DB dibuka saat mulai, tetapi bisa muncul bila dua komponen/DB dibuka serentak — misalnya saat pindah mode latihan ↔ mode toko atau di tes paralel).
- **Pilihan perbaikan:**
  - **(A, pernah dicoba di PR #42 — belum tuntas)** Lindungi pemanggilan `PRAGMA key` / inisialisasi SQLCipher pertama kali di `ata-core/src/db.rs` dengan `SQLCIPHER_SUDAH_SIAP: Mutex<bool>`.
  - **(B)** Sementara jalankan tes yang terkena dengan `--test-threads=1` (hanya menutupi gejala di tes, **tidak** memperbaiki kondisi balap di kode `ata-core`).
  - **(C, usulan baru — belum dikerjakan)** Pindahkan juga `Connection::open` / `Connection::open_in_memory` ke dalam penjaga inisialisasi satu kali di `ata-core/src/db.rs` (karena saat ini kedua pemanggilan tersebut masih berada **di luar** `SQLCIPHER_SUDAH_SIAP`, dan `siapkan_dan_migrasi` hanya mengunci `PRAGMA key` + baca pertama `sqlite_master`).
  - **(D, usulan baru — belum dikerjakan)** Selidiki pemanggilan `sqlcipher_activate()` / inisialisasi global OpenSSL+SQLCipher di `rusqlite`/`bundled-sqlcipher`, atau serialisasi penuh pembukaan koneksi SQLCipher selama `!*sudah_siap` (termasuk menangani kasus tes kunci salah yang membuka koneksi pertama kali).
- **Perbaikan sebelumnya (PR #42):** Menambahkan penjaga satu kali `SQLCIPHER_SUDAH_SIAP: Mutex<bool>` di `crates/ata-core/src/db.rs` pada pemanggilan `PRAGMA key` dan pembacaan pertama `sqlite_master` di `siapkan_dan_migrasi`, serta tes `crates/ata-core/tests/bug_0058_sqlcipher_init.rs` (30 proses baru × 16 thread serentak). Catatan: saat itu secara lokal gagal tidak muncul, sedangkan di CI pernah muncul pada run `52194549631`.
- **Kemunculan ulang (tugas `4.6`, 2026-12-29):** Muncul kembali saat menjalankan `cargo test -p ata-ffi --features dev-seed --all-targets` di VM (sebelum rerun lulus 14/14). Keluaran asli dari log:
  ```text
  2026-12-29 04:11:28.755: ERROR CORE sqlcipherCodecAttach: sqlcipher not initialized 1
  test alur_jual_cari_pindai_keranjang_tahan_dan_pulih_setelah_buka_ulang ... FAILED
  test kasus_salah_jual_dan_id_rusak_ditolak_dengan_kode_tetap ... ok

  thread 'alur_jual_cari_pindai_keranjang_tahan_dan_pulih_setelah_buka_ulang' (109687) panicked at crates/ata-ffi/tests/jual_keranjang.rs:70:54:
  called `Result::unwrap()` on an `Err` value: "DbError"
  ```
  Gejala identik dengan `BUG-0058` (`ERROR CORE sqlcipherCodecAttach: sqlcipher not initialized 1`). Saat `cargo test -p ata-ffi --features dev-seed --all-targets` dijalankan ulang, hasilnya 14/14 lolos.
- **Percobaan reproduksi sebelum perbaikan (2026-12-29):**
  - `jual_keranjang` (`--features dev-seed`) dijalankan ulang 30 kali: **0/30 gagal**.
  - `crates/ata-core/tests/bug_0058_sqlcipher_init.rs` (30 proses baru × 16 thread DB memori + 30 proses baru × 16 thread DB file): **0/60 proses gagal** (`ok. 2 passed; 0 failed`).
  - Jadi reproduksi sebelum perbaikan **belum terbukti**.
- **Keputusan pemilik:** Perbaiki dengan **opsi C** di PR terpisah tanpa `--test-threads=1` dan tanpa melemahkan enkripsi.
- **Perbaikan (opsi C):** `buka_dan_kunci_koneksi` di `crates/ata-core/src/db.rs` memindahkan `Connection::open` / `Connection::open_in_memory` ke dalam penjaga mutex `SQLCIPHER_SUDAH_SIAP` saat `!*sudah_siap`. Pengaturan enkripsi tidak diubah.
- **Status:** **Diperbaiki dengan opsi C (belum terbukti dapat dimunculkan ulang)** — menunggu pemantauan di CI dan pemakaian selanjutnya.

## BUG-0059: Antrean berstatus tertahan tidak pernah dikirim ulang otomatis di Android sejak tombol "Kirim sekarang" dihapus
- **Gejala:** Ketika antrean masuk status tertahan (`Quarantined`, `DeviceRejected`, `HashMismatch`, atau `UnsupportedVersion`), `siapkan_tanya_status` di `crates/ata-core/src/sinkron_naik.rs` hanya mengizinkan `PemicuSinkron::Manual` untuk mencoba ulang, sedangkan `simpan_tahan` mengatur `sync_retry_count = 0` dan `sync_next_retry_at_ms = NULL`. Sejak tombol **"Kirim sekarang"** dihapus di aplikasi Android (`ADR-0030`), tidak ada lagi pemicu `Manual` di layar. Akibatnya, walaupun masalah di server sudah diperbaiki (misalnya produk hilang sesudah restore sudah dipulihkan atau perangkat sudah diaktifkan lagi), antrean di HP tetap macet selamanya tanpa dicoba ulang otomatis.
- **Lokasi:** `crates/ata-core/src/sinkron_naik.rs` (`simpan_tahan`, `siapkan_tanya_status`, `terapkan_status_server_dan_ambil_batch`, dan `terapkan_balasan_perintah`).
- **Dampak:** **Tinggi** (penjualan lokal memang tidak hilang karena `durable_seq` tidak maju, tetapi antrean kirim tidak bisa pulih sendiri di HP tanpa intervensi manual/debug).
- **Bukti gagal sebelum perbaikan:** Tes `crates/ata-core/tests/bug_0059_retry_tertahan.rs` gagal (`0 passed; 3 failed`: status tertahan tidak menjadwalkan `next_retry_at_ms` sehingga tidak dicoba ulang otomatis).
- **Perbaikan:**
  - `simpan_tahan` menghitung jeda ulang eksponensial ber-jitter memakai `hitung_jeda_ulang_ms` (2 detik sampai batas atas dasar 5 menit + jitter 0%–25% = maks 375 detik), menaikkan `sync_retry_count`, dan menyimpan `sync_next_retry_at_ms`.
  - `siapkan_tanya_status` menghapus blokir permanen untuk antrean tertahan: `PemicuSinkron::SaatAplikasiDibuka` boleh melewati jeda *backoff* (selaras `ADR-0027`), sedangkan `PemicuSinkron::Berkala` dan `SetelahTransaksi` menghormati `sync_next_retry_at_ms` (dengan pengaman jam HP mundur jauh > 375 detik).
  - Saat `awal.held_status.is_some()`, `terapkan_status_server_dan_ambil_batch` tidak mereset `sync_retry_count` atau `sync_held_status` sampai minimal satu perintah benar-benar `Accepted`, sehingga server tidak dibanjiri bila penolakan masih berlanjut.
  - Tidak ada tombol baru, tidak ada library baru, dan `command` lokal tidak pernah dihapus selama `device_seq > durable_seq`.
- **Keputusan pemilik:** Diperbaiki di PR tersendiri sebelum PR 2 tugas `4.3` (sesuai arahan pemilik saat review `RFC-0017`).
- **Status:** Ditutup (diperbaiki dan di-merge lewat PR #44, CI `main` hijau pada run `52239640948`).

## BUG-0060: Tes `unduhan_lambat_tidak_memblokir_kasir_scan_atau_bayar` peka waktu (`355 ms > 250 ms`)
- **Gejala:** Pada CI `main` run `52291414891` (job `Gate penuh`, ID `161715637978`, commit `765a4e5`), tes `crates/ata-core/tests/unduh_otomatis_42b2.rs::unduhan_lambat_tidak_memblokir_kasir_scan_atau_bayar` gagal dengan pesan:
  `AddItem + PayCash terblokir oleh unduhan lambat: 355.833639ms` (batas keras `250 ms`).
  Padahal PR #50 tidak mengubah `ata-core`.
- **Lokasi:** `crates/ata-core/tests/unduh_otomatis_42b2.rs` (`PengunduhLambat` dan `unduhan_lambat_tidak_memblokir_kasir_scan_atau_bayar`, baris 489–588).
- **Dampak:** **Rendah** (tes *flaky* di runner CI saat beban paralel tinggi, membuat `Gate penuh` merah palsu tanpa ada bug nyata di produksi).
- **Perbaikan:** Mengganti `sleep(500ms)` dan batas waktu `durasi < 250ms` dengan sinyal sinkronisasi deterministik (`mpsc::channel`): pengunduh tiruan memberi sinyal saat masuk, lalu menunggu sinyal pelepas (`recv_timeout(3s)`) yang baru dikirim **sesudah** `cari_barcode_tepat`, `AddItem`, dan `PayCash` selesai. Jika kasir benar-benar terblokir oleh unduhan, sinyal pelepas tidak tiba sebelum batas tunggu sehingga tes tetap gagal tanpa menggantung.
- **Keputusan pemilik:** Catat sebagai `BUG-0060`, perbaiki di PR tersendiri tanpa menaikkan batas waktu dan tanpa `#[ignore]`, serta laporkan tes lain yang memakai batas waktu serupa tanpa mengubahnya.
- **Status:** Diperbaiki pada branch `fix/bug-0060-tes-unduhan-lambat-deterministik` (menunggu CI hijau dan merge).

## BUG-0061: Belum ada pembeda antara akun nonaktif biasa dan akun dicabut paksa (kasus curang/HP hilang)
- **Gejala:** Skema `app_user` dan paket sinkronisasi saat ini hanya memiliki satu penanda biner `active` (`1` = aktif, `0` = nonaktif). Dengan `ADR-0035` dan `ADR-0036` (Pilihan A untuk PR 4b), pengguna `active == 0` yang merupakan pemilik shift terbuka masih diizinkan melakukan login terbatas untuk menutup shift-nya sendiri. Belum ada status terpisah untuk pencabutan paksa akibat kecurangan atau HP hilang yang seharusnya memblokir akses login sama sekali, bahkan untuk menutup shift.
- **Lokasi:** `crates/ata-core/src/sesi.rs` (`verifikasi_login_tx`, `login_pin`, `pastikan_pengguna_aktif_atau_pemilik_shift`), `crates/ata-core/migrations/0001_skema_awal.sql`, dan `crates/ata-core/proto/unduh.proto` (`UserChange`).
- **Dampak:** **Sedang** (dalam kasus pencabutan paksa/curang, pemilik tetap ingin memutus akses login 100% tanpa celah login terbatas tutup shift; namun saat ini mode terbatas tidak dapat melakukan penjualan, kas masuk/keluar, buka shift baru, maupun persetujuan atasan).
- **Pilihan perbaikan:**
  - **(A)** Tambah kolom/status baru (mis. `revoked` / alasan penonaktifan) di server, `UserChange`, dan `app_user` agar pencabutan paksa memblokir login terbatas sekalipun.
  - **(B)** Biarkan satu penanda `active` sementara sampai fitur manajemen pengguna lanjutan dikerjakan; bila curang/HP hilang, gunakan pencabutan perangkat (`device.status = 'revoked' / 'lost'`).
- **Keputusan pemilik:** Dicatat sekarang dan **ditunda untuk nanti** (jangan dikerjakan di PR 4a maupun PR 4b).
- **Status:** Ditunda (dicatat saat review PR #53).

## BUG-0062: Risiko penjualan hilang permanen jika server di-restore melewati `durable_seq > 0` yang sudah dihapus dari HP
- **Gejala:** Saat ini `DURABLE_SEQ_AWAL = 0` (`crates/ata-server/src/proto_api.rs`), sehingga fungsi `bersihkan_antrean_aman` (`crates/ata-core/src/sinkron_naik.rs`) tidak pernah menghapus baris antrean `command` di HP. Ketika nanti `durable_seq > 0` diaktifkan di tugas `5.5`, HP akan membuang perintah dengan `device_seq <= durable_seq`. Apabila server kemudian di-restore dari cadangan (backup) yang titiknya **lebih lama** daripada `durable_seq` tersebut, penjualan yang sudah dihapus dari HP tidak bisa dikirim ulang dan berisiko **hilang permanen** (atau menimbulkan `GAP` pada rantai perintah perangkat).
- **Lokasi:** `crates/ata-server/src/proto_api.rs` (`DURABLE_SEQ_AWAL`), `crates/ata-core/src/sinkron_naik.rs` (`bersihkan_antrean_aman`, `terapkan_status_server_dan_ambil_batch`), dan prosedur backup/restore server (tugas `5.5`).
- **Dampak:** **Tinggi** (berpotensi menyebabkan kehilangan data penjualan permanen dan ketidaksesuaian jurnal/laporan bila `durable_seq > 0` diaktifkan tanpa jaminan backup & restore yang sejalan).
- **Pilihan perbaikan:**
  - **(A)** Hanya naikkan `durable_seq` sampai titik yang sudah **terkonfirmasi tersimpan di salinan backup/replikasi luar yang tahan banting** (bukan sekadar commit DB utama), dan larang prosedur restore memilih titik lebih lama dari `durable_seq` yang sudah diumumkan ke HP.
  - **(B)** Tetap simpan arsip terenkripsi perintah yang sudah `durable` di perangkat selama masa retensi tambahan sebelum benar-benar dihapus (pertahanan berlapis bila restore darurat terpaksa mundur).
  - **(C)** Tambahkan pemeriksaan/peringatan eksplisit saat HP mendeteksi `server.last_seq < lokal.durable_seq` agar tim Ata langsung mengetahui adanya celah data yang tidak bisa dikirim ulang secara otomatis.
- **Keputusan pemilik:** Dicatat sekarang dan **wajib diselesaikan sebelum `durable_seq > 0` diaktifkan di tugas `5.5`**.
- **Status:** Terbuka (tingkat risiko **Tinggi**; **wajib diselesaikan sebelum `durable_seq > 0` diaktifkan di tugas `5.5`**).

## BUG-0063: Belum ada alat CLI `cabut-akses` yang memperbarui `app_user`/`role_assignment` sekaligus menulis `sync_change_log`
- **Gejala:** Saat ini belum ada alat CLI khusus untuk mencabut akses pengguna (`app_user`/`role_assignment`) maupun perangkat (`device`). Jika operator hanya menjalankan SQL `UPDATE app_user` atau `DELETE role_assignment`, perubahan tersebut **tidak sampai ke HP kasir** karena HP hanya mengunduh perubahan lewat `sync_change_log` (yang diurutkan oleh `sync_tenant_cursor`).
- **Lokasi:** `crates/ata-server/src/bin/` (belum ada binary `cabut-akses`), `docs/runbook/restore-server.md`.
- **Dampak:** **Tinggi** (setelah restore server atau saat kasir/staf harus dicabut, akun yang seharusnya nonaktif berisiko tetap bisa login di HP bila `sync_change_log` lupa ditulis dalam satu transaksi yang sama).
- **Pilihan perbaikan:**
  - **(A)** Bangun alat CLI `cabut-akses` dalam PR terpisah sebelum pilot `5.5` yang dalam **satu transaksi atomik** memperbarui `app_user`/`role_assignment` (atau `device.status`), menaikkan `sync_tenant_cursor`, dan menulis `sync_change_log`, dengan persetujuan ganda (`executed_by_operator` + `approved_by` + `approval_note`).
- **Keputusan pemilik:** Disetujui saat tinjauan rencana tugas `4.4` — alat CLI `cabut-akses` dikerjakan sebagai **PR terpisah** dan **wajib selesai sebelum pilot `5.5`**.
- **Status:** Terbuka (tingkat risiko **Tinggi**; **wajib selesai sebelum pilot `5.5`**).

## BUG-0064: `KunciDb` (kunci SQLCipher 32 byte) belum memakai `zeroize` saat `Drop`
- **Gejala:** Struct `KunciDb([u8; 32])` menyimpan kunci enkripsi database SQLCipher dalam array byte biasa dengan `#[derive(Clone, PartialEq, Eq)]`, belum membungkus dengan `zeroize::Zeroizing` dan belum mengimplementasikan `Drop` untuk menolkan isi memori. *(Berbeda dari `BUG-0045` yang hanya membahas seed Ed25519 di `ata-ffi`.)*
- **Lokasi:** `crates/ata-core/src/db.rs:51-52` (`pub struct KunciDb([u8; 32])`).
- **Dampak:** **Rendah–Sedang** (kunci database lokal berpotensi tersisa lebih lama di memori setelah `KunciDb` selesai dipakai, mis. bila terjadi *memory dump* pada perangkat yang sudah di-*root*).
- **Pilihan perbaikan:**
  - **(A)** Bungkus field dalam `zeroize::Zeroizing<[u8; 32]>` (atau implementasikan `Drop` dengan `Zeroize` + `ZeroizeOnDrop`), dan tinjau hasil `ke_hex()` (`String`) agar juga memakai `Zeroizing<String>`.
  - **(B)** Biarkan sementara sampai audit keamanan pra-pilot `5.5`.
- **Keputusan pemilik:** Menunggu keputusan pemilik (belum dikerjakan di PR dokumen ini).
- **Status:** Terbuka.

## BUG-0065: Verifikasi tanda tangan Ed25519 di `ata-core` memakai `verify`, belum `verify_strict`
- **Gejala:** Verifikasi tanda tangan Ed25519 atas kunci publik server di `ata-core` memanggil `ed25519_dalek::VerifyingKey::verify(&payload, &sig)`, bukan `verify_strict(&payload, &sig)`. Pada `ed25519-dalek`, `verify` dapat menerima beberapa variasi tanda tangan non-kanonis (*malleability*). *(Catatan: di `ata-server`, `enroll.rs:213` dan `downlink.rs:525` memakai `aws_lc_rs::signature::UnparsedPublicKey::new(&ED25519, ...).verify(...)` yang tidak memiliki metode `verify_strict` terpisah; perlu diverifikasi terpisah apakah aturan RFC 8032 ketat sudah aktif bawaan di `aws-lc-rs 1.20.0`.)*
- **Lokasi:** `crates/ata-core/src/enkripsi_sesi_dan_rotasi.rs:103` (`vk.verify(&payload, &sig)`).
- **Dampak:** **Rendah–Sedang** (risiko *signature malleability* / penerimaan tanda tangan non-kanonis jika pemanggil menganggap representasi byte tanda tangan unik).
- **Pilihan perbaikan:**
  - **(A)** Ganti `vk.verify(&payload, &sig)` menjadi `vk.verify_strict(&payload, &sig)` di `crates/ata-core/src/enkripsi_sesi_dan_rotasi.rs:103` beserta tes negatif tanda tangan non-kanonis.
  - **(B)** Kerjakan bersamaan saat menaikkan tanda tangan kunci server ke format v2 (`ADR-0044`).
- **Keputusan pemilik:** Pilihan (B) — diselesaikan bersamaan dengan tanda tangan v2 (`ADR-0044`) pada PR #81 (`feat/4p2-pr1-tanda-tangan-v2`).
- **Status:** **Tertutup sebagian (bagian `ata-core` selesai di PR #81):** `KunciPublikServerBertanda::verifikasi` kini memakai `VerifyingKey::verify_strict` beserta tes negatif tanda tangan non-kanonis (titik identitas/torsion) yang lulus. **Verifikasi `aws-lc-rs` di `ata-server` (`enroll.rs:213`, `downlink.rs:525`) BELUM diperiksa dan jangan dianggap sudah tertutup.**

## BUG-0066: Prosedur "daftar ulang" saat rotasi kunci penanda tangan Ed25519 (*trust anchor*) belum jelas
- **Gejala:** Pada migrasi lokal `0009_server_enc_public_key.sql`, tabel `server_enc_verify_key` dilindungi trigger database agar tidak bisa diubah (`UPDATE`), dihapus (`DELETE`), atau ditimpa (`INSERT` ulang / `INSERT OR REPLACE`). Ini bagus untuk keamanan, tetapi jika server suatu saat harus mengganti kunci penanda tangan Ed25519 (*trust anchor*), prosedur "daftar ulang" (*re-enroll*) perangkat belum dirancang — termasuk bagaimana nasib antrean penjualan yang belum terkirim di database lokal HP.
- **Lokasi:** `crates/ata-core/migrations/0009_server_enc_public_key.sql` (`server_enc_verify_key`), `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md` (bagian 7), `docs/adr/ADR-0044-distribusi-kunci-publik-server-dan-tanda-tangan-v2.md`.
- **Dampak:** **Sedang–Tinggi** (saat rotasi darurat/kompromi kunci penanda tangan Ed25519, perangkat lama tidak dapat memverifikasi kunci enkripsi baru tanpa prosedur *re-enroll* yang aman dan bebas kehilangan antrean penjualan).
- **Pilihan perbaikan:**
  - **(A)** Rancang prosedur *re-enroll* di RFC/ADR terpisah yang memastikan seluruh antrean `command` belum terkirim diselesaikan/dicadangkan terlebih dahulu sebelum database lokal baru dibuat (atau menautkan identitas perangkat baru tanpa memutus rantai audit).
  - **(B)** Gunakan *root key* / sertifikat berantai (*cross-sign*) untuk merotasi *signing key* Ed25519 tanpa perlu *re-enroll* HP.
- **Keputusan pemilik:** Dicatat lewat PR #82; **jangan dikerjakan sekarang**.
- **Status:** Terbuka (ditunda untuk perancangan prosedur terpisah).

## BUG-0067: Crash `SIGABRT` (`double free or corruption (!prev)`) saat proses tes `unduh_otomatis_42b2` keluar di CI
- **Gejala:** Pada CI run `52654361368` (job `162947072201`, PR #90 `pull_request`), seluruh tes `unduh_otomatis_42b2` mencetak `test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.58s`, lalu tepat saat proses keluar terjadi abort `double free or corruption (!prev)` (`signal: 6, SIGABRT`). Run `push` sebelumnya (`52654354704`) pada commit yang sama lulus hijau.
- **Lokasi:** `crates/ata-core/tests/unduh_otomatis_42b2.rs`; tersangka utama di `crates/ata-core/src/ui/mod.rs:123-134` (`impl Drop for MesinKasir`) dan baris `232-250` (`ata-sync-worker` & `ata-downlink-worker` di-*detach* tanpa menyimpan `JoinHandle` / `join()`).
- **Dampak:** **Tinggi** (korupsi memori / *use-after-free* / *double free* saat proses berhenti atau saat *thread* latar belakang masih menyentuh `SQLCipher`/`OpenSSL` ketika destruktor global C/`atexit` berjalan).
- **Investigasi yang sudah dilakukan:**
  - Diulang 30 kali di `main` (`34a5012`): `0/30` gagal (tidak bereproduksi secara lokal — menunjukkan sifat *race* atau waktu keluar proses yang sensitif).
  - Diuji dengan **Valgrind 3.22.0** (`--skip database_lama_versi_6 --test-threads=4`, melewati `database_lama_versi_6` karena Argon2id terlalu lambat di Valgrind): **`ERROR SUMMARY: 0 errors from 0 contexts`**, `definitely lost: 0 bytes`, `indirectly lost: 0 bytes`. *(Tes `lebih_dari_50_halaman_has_more_berlanjut_otomatis` melewati batas waktu 10 detik karena perlambatan Valgrind.)*
  - Pemeriksaan kode menemukan dua *thread* pekerja (`ata-sync-worker` dan `ata-downlink-worker`) membuang `JoinHandle` langsung sehingga `MesinKasir::drop` tidak menunggu keduanya selesai sebelum `main()` keluar dan menjalankan destruktor global.
  - Selain itu `buat_db_versi_6_lama` di `unduh_otomatis_42b2.rs:170` membuka `Connection::open` langsung tanpa `pastikan_sqlcipher_siap()`.
  - **Penyebab pasti `double free` belum terbukti** karena crash belum berhasil direproduksi di lingkungan lokal maupun Valgrind.
- **Pilihan perbaikan:**
  - **(A) (Disarankan):** Simpan `Option<JoinHandle<()>>` pada `MesinKasir` dan panggil `join()` pada `Drop` (selama bukan dari *thread* pekerja sendiri), lalu pastikan `ata-sync-worker` / `ata-downlink-worker` berhenti cepat saat `berhenti = true` (bahkan jika sedang menunggu jaringan atau *backoff*). Uji ulang dengan 100+ pengulangan & Valgrind.
  - **(B):** Tambahkan juga `pastikan_sqlcipher_siap()` di `buat_db_versi_6_lama` agar seluruh pembukaan SQLCipher selalu lewat penjaga inisialisasi (`BUG-0058`).
  - **(C):** Biarkan hanya sebagai catatan sambil memantau apakah muncul lagi di CI.
- **Keputusan pemilik:** Dicatat dan diselidiki di PR draf terpisah; **menunggu keputusan pemilik** untuk perubahan kode.
- **Status:** Terbuka (penyebab pasti **belum terbukti**; *thread* *detach* di `MesinKasir` adalah tersangka kuat).

## BUG-0068: Aturan validasi URL HTTPS belum disatukan antara server dan Android di `ata-core`
- **Gejala:** Validasi URL dasar HTTPS masih ada di dua tempat terpisah: `crates/ata-server/src/qr_daftar.rs` (`validasi_server_url_https`) dan `android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt` (`validasiBaseUrlHttps`).
- **Lokasi:** `crates/ata-server/src/qr_daftar.rs` dan `android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt:779`.
- **Dampak:** **Rendah–Sedang** (risiko perbedaan kecil penerimaan/penolakan URL antara pembuat QR di server dan klien Android bila salah satu sisi diubah tanpa menyamakan sisi lain).
- **Pilihan perbaikan:**
  - **(A) (Disarankan):** Pindahkan satu sumber aturan validasi URL HTTPS ke `ata-core`, lalu pakai dari `ata-server` maupun `ata-ffi`/Android dalam PR terpisah.
- **Keputusan pemilik:** Dicatat lewat PR-2.8; jangan dikerjakan di PR-2.8 agar tidak ada salinan baru.
- **Status:** Terbuka (ditunda ke PR terpisah).

## BUG-0069: `parseUuidKeBytes` masih ada di Kotlin dan Rust
- **Gejala:** Fungsi pengurai UUID menjadi 16 byte masih ada di dua tempat: Kotlin (`android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt:963`) dan Rust (`crates/ata-core/src/qr_dan_status_daftar.rs`).
- **Lokasi:** `android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt:963` dan `crates/ata-core/src/qr_dan_status_daftar.rs` (`parse_uuid_ke_bytes`).
- **Dampak:** **Rendah** (duplikasi kecil aturan parsing UUID kanonik; bila salah satu diubah, sisi lain harus ikut diubah).
- **Pilihan perbaikan:**
  - **(A) (Disarankan):** Saat merapikan `KlienSinkronHttps.kt` di PR-2.9, arahkan seluruh pemanggil UUID Kotlin ke `uniffi.ata_ffi.parseUuidKeBytesFfi` dan hapus implementasi Kotlin.
- **Keputusan pemilik:** Diselesaikan di PR-2.9a (`parseUuidKeBytes` di Kotlin kini hanya meneruskan ke `uniffi.ata_ffi.parseUuidKeBytesFfi`, dan implementasi Rust berada tunggal di `crates/ata-core/src/url_uuid_hex.rs`).
- **Status:** Selesai (PR-2.9a).

## BUG-0070: Pesan error validasi URL pada alamat rusak berbeda antara PR-2.9a (`ata-core`) dan Kotlin lama
- **Gejala:** Setelah pemindahan `validasiBaseUrlHttps` ke `ata-core` pada PR-2.9a (`#121`, merge `e15c56d`), keputusan terima/tolak URL sama dengan Kotlin lama, tetapi **teks pesan error** pada alamat yang rusak/tidak valid **tidak sama** persis dengan Kotlin lama.
- **Lokasi:** `crates/ata-core/src/url_uuid_hex.rs` (`validasi_base_url_https`) dan `android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt` (`validasiBaseUrlHttps`).
- **Dampak:** **Rendah** (tidak memengaruhi keamanan maupun keputusan terima/tolak URL; hanya teks pesan pada kasus URL rusak).
- **Pilihan perbaikan:** (A) Terima perbedaan teks pesan karena perilaku terima/tolak sama. (B) Samakan satu per satu teks pesan error saat penyatuan aturan URL dengan server (`BUG-0068`).
- **Keputusan pemilik:** Perbedaan teks pesan **diterima** pada PR-2.9a; dicatat di sini saat PR-2.9b.
- **Status:** Diterima / Ditutup (catatan PR-2.9b).

---

## Catatan keputusan lain (dibiarkan)
- **Perbedaan status HTTP `404` vs `409` vs `410` pada `POST /v1/devices/enroll`:** Dibiarkan karena risiko enumerasi pada kode acak 128-bit sangat kecil, sementara pesan error yang jelas membantu pengguna/kasir saat salah ketik atau kode kedaluwarsa.
