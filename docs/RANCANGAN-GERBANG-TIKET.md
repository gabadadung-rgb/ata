# Rancangan Satu Gerbang Tiket Izin (`TiketAksi`) di `ata-core`

> **Status:** Rancangan saja (belum mengubah kode aplikasi maupun berkas penjaga).
> **Basis `main`:** `8b1483a` (`Merge pull request #130 from gabadadung-rgb/pr-k2-tiket-aksi`).
> **Acuan:** `docs/RANCANGAN-KEAMANAN.md` dan keputusan pemilik Q1–Q7 pada PR #131.

---

## 1. Jawaban Singkat: Apakah Semua Aksi Tulis Bisa Lewat Satu Gerbang?

**Tidak semua, tetapi seluruh aksi bisnis pengguna bisa lewat satu gerbang.**

- **Bisa lewat satu gerbang (`terbitkan_tiket`):** seluruh aksi tulis yang dilakukan manusia setelah login (tambah barang, buka/tutup kasir, kas masuk/keluar, keranjang, hapus baris, batal keranjang, diskon, bayar tunai, buka kunci pengguna, dan batal transaksi yang sudah dibayar saat nanti dibuat).
- **Tidak bisa lewat gerbang tiket pengguna:** fungsi buka database, login PIN, pendaftaran perangkat, sinkronisasi naik/turun, data contoh dev, dan jalan belakang `conn`/`conn_mut`/`dengan_db`. Masing-masing dijaga dengan cara khusus (bagian 4) dan dirinci satu per satu pada PR-G6 (bagian 5).

---

## 2. Desain Satu Gerbang Tanpa Cabang Bawaan `_`

Di `crates/ata-core/src/otorisasi.rs`:

1. Buat satu `enum JenisAksi` yang mendaftar **seluruh** aksi bisnis yang boleh mengubah data.
2. Buat satu fungsi tabel aturan `const fn aturan_aksi(aksi: JenisAksi) -> AturanAksi` menggunakan `match aksi { ... }` **tanpa cabang bawaan `_`**.
   - Jika ada pengembang menambah varian baru di `JenisAksi` dan lupa menulis aturannya, **kompilasi Rust langsung gagal** (*exhaustive match*).
3. `TiketAksi<A>` tetap memiliki seluruh field privat dan konstruktor `buat_internal` yang **privat** di `otorisasi.rs` (seperti PR #130), sehingga modul lain di `ata-core`, `ata-ffi`, maupun UI tetap tidak bisa memalsukan atau menyalin tiket.
4. Satu gerbang menerbitkan tiket bertipe spesifik per aksi dengan memeriksa `aturan_aksi(jenis_aksi)`:
   - Memeriksa pengguna sedang login, akun masih ada & aktif (dengan pengecualian terbatas tutup shift `ADR-0036`).
   - Memeriksa peran sesuai `aturan.peran_diizinkan`.
   - Untuk aksi sesi biasa: memeriksa batas diam **5 menit** (*idle timeout*).
   - Untuk aksi wajib PIN: memverifikasi PIN lewat `verifikasi_login_tx` (mencatat `failed_tries` / `locked_until` dan wajib `commit` walaupun gagal).
   - **Persetujuan di tempat (Q7):** untuk aksi berisiko saat kasir sedang login, `Owner` dapat mengetik ID + PIN-nya sendiri **tanpa logout kasir**. Tiket menyimpan dua identitas: **peminta** (kasir yang sedang login) dan **penyetuju** (`Owner` yang mengetik PIN). Salah PIN tetap dihitung (`failed_tries` / `locked_until`) pada akun `Owner` tersebut.
5. **Pemeriksaan ulang wajib di dalam transaksi (aturan keras):**
   - **Setiap fungsi tulis bertiket WAJIB memeriksa ulang `TiketAksi<A>` di dalam transaksi tulis SQLite (`Immediate`) sebelum menjalankan `INSERT`/`UPDATE`/`DELETE`**, mencakup:
     1. Tiket belum kedaluwarsa dan jam tidak mundur (`sekarang_ms >= diterbitkan_pada_ms && sekarang_ms <= berlaku_sampai_ms`).
     2. `tenant_id` dan `device_id` masih cocok dengan `device_state`.
     3. Akun penyetuju/pelaku masih ada di `app_user`, masih aktif (`active != 0`, kecuali aturan tutup shift `ADR-0036`), dan perannya masih cocok dengan `tiket.role`.
   - **Tes wajib** untuk setiap fungsi bertiket: tiket kedaluwarsa, jam mundur, akun dicabut setelah tiket terbit, peran diturunkan setelah tiket terbit, serta tanpa login / peran salah / PIN salah.
6. **Penjaga `otorisasi.rs`:** saat ini `scripts/cek-perubahan-penjaga.sh` **belum** menjaga `crates/ata-core/src/otorisasi.rs`. Langkah pertama (**PR-G1**) wajib memasukkannya ke daftar berkas penjaga.

---

## 3. Tabel Semua Aksi Tulis Bisnis (Sesuai Keputusan Pemilik Q1–Q7)

| Kelompok | Fungsi di `ata-core` | Siapa boleh | Perlu PIN | Catatan khusus | Status saat ini (`8b1483a`) |
| --- | --- | --- | --- | --- | --- |
| Tambah barang | `buat_barang.rs:simpan_barang_baru` | **Owner** (Q6; delegasi staf menyusul) | **Tiap kali** (Q7: Owner bisa di tempat) | Catat peminta & penyetuju. | **SUDAH** pakai `TiketAksi<TambahBarang>` (PR #130) |
| Buka kunci akun | `sesi.rs:buka_kunci_pengguna` | `Supervisor` / `Manager` / `Owner` (bukan diri sendiri; `sesi.rs:62`) | **Tiap kali** (PIN atasan) | Salah PIN tetap dihitung. | `UTANG-TIKET` |
| Buka kasir (shift) | `sesi.rs:buka_kasir` | **Kasir** & peran lebih tinggi (Q1) | **Cukup login** (diam 5 mnt) (Q1) | — | `UTANG-TIKET` |
| Tutup kasir (shift) | `sesi.rs:tutup_kasir` | Kasir / pemilik shift (termasuk peran dicabut `ADR-0036`) (Q2) | **Wajib PIN orang yang menutup** (Q2) | Salah PIN tetap dihitung. | `UTANG-TIKET` |
| Kas masuk | `sesi.rs:catat_kas` (`amount > 0`) | **Kasir** & peran lebih tinggi (Q3) | **Wajib PIN sendiri** (Q3) | Salah PIN tetap dihitung. | `UTANG-TIKET` |
| Kas keluar | `sesi.rs:catat_kas` (`amount < 0`) | **Owner** (Q6; delegasi staf menyusul) | **Tiap kali** (Q7: Owner bisa di tempat) | Catat peminta & penyetuju. | `UTANG-TIKET` |
| Buat keranjang | `penjualan.rs:buat_keranjang` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Cukup login** (diam 5 mnt) | — | `UTANG-TIKET` |
| Tambah barang ke keranjang | `penjualan.rs:tambah_barang`, `tambah_barang_satuan` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Cukup login** (diam 5 mnt) | — | `UTANG-TIKET` |
| Ubah jumlah baris | `penjualan.rs:ubah_jumlah_baris`, `pratinjau_satuan.rs:ubah_qty_baris_stepper_db` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Cukup login** (diam 5 mnt) | — | `UTANG-TIKET` |
| Hapus baris (belum dibayar) | `penjualan.rs:hapus_baris` | **Kasir** & peran lebih tinggi (Q4) | **Tanpa PIN ulang** (cukup login, diam 5 mnt) (Q4) | **WAJIB tercatat** (siapa, kapan, apa) & bisa dilihat Pemilik. **Belum ada di kode.** | `UTANG-TIKET` |
| Tahan & lanjutkan keranjang | `penjualan.rs:tahan_keranjang`, `lanjutkan_keranjang`, `lanjutkan_keranjang_segar` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Cukup login** (diam 5 mnt) | — | `UTANG-TIKET` |
| Batal keranjang (belum dibayar) | `penjualan.rs:batalkan_keranjang` | **Kasir** & peran lebih tinggi (Q4) | **Tanpa PIN ulang** (cukup login, diam 5 mnt) (Q4) | **WAJIB tercatat** (siapa, kapan, apa) & bisa dilihat Pemilik. **Belum ada di kode.** | `UTANG-TIKET` |
| Bayar tunai | `penjualan.rs:bayar_tunai` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Cukup login** (diam 5 mnt) | — | `UTANG-TIKET` |
| Diskon manual baris | `penjualan.rs:atur_diskon_baris` | **Owner** (Q6; delegasi staf menyusul) | **Tiap kali** (Q7: Owner bisa di tempat) | Catat peminta & penyetuju. | `UTANG-TIKET` |
| Diskon manual keranjang | `penjualan.rs:atur_diskon_keranjang` | **Owner** (Q6; delegasi staf menyusul) | **Tiap kali** (Q7: Owner bisa di tempat) | Catat peminta & penyetuju. | `UTANG-TIKET` |
| Batal transaksi (sudah dibayar) | *(belum ada fungsi di `ata-core`)* | **Owner** (Q4, Q6) | **Tiap kali** (Q7: Owner bisa di tempat) | Catat peminta & penyetuju; PR terpisah saat fitur dibuat. | Belum ada |
| Pilih keranjang aktif (RAM) | `ui/mod.rs:MesinKasir::pilih_keranjang_aktif` | **Tetap untuk UI**, semua peran aktif (Q5) | **Cek login** (Q5) | Tidak menulis SQLite, hanya ubah `active_cart_id` di RAM. | `UTANG-TIKET` |

### Bukti Audit Pencatatan Q4 (`hapus_baris` dan `batalkan_keranjang`)
Hasil pemeriksaan langsung di `main` `8b1483a`:
- **`crates/ata-core/src/penjualan.rs:631-657` (`hapus_baris`):**
  Hanya menjalankan `DELETE FROM cart_line WHERE cart_id = ?1 AND line_no = ?2`, `selaraskan_diskon_keranjang`, dan `naikkan_revisi`. **BELUM ADA** pencatatan siapa yang menghapus, kapan, dan barang/jumlah apa yang dihapus.
- **`crates/ata-core/src/penjualan.rs:1081-1110` (`batalkan_keranjang`):**
  Hanya menjalankan `UPDATE cart SET state = 'dropped' WHERE cart_id = ?1` dan `naikkan_revisi`. **BELUM ADA** pencatatan siapa yang membatalkan, kapan, dan isi keranjang apa yang dibatalkan.
- **Kesimpulan jujur:** syarat Q4 (*wajib tercatat siapa, kapan, apa, dan bisa dilihat Pemilik*) **BELUM ADA** di kode saat ini. Wajib dibangun pada **PR-G5** (tabel/log audit lokal + perintah sinkron ke server agar bisa dilihat Pemilik, atau migrasi skema baru sesuai ADR).

### Keputusan Pemilik yang Sudah Ditetapkan (Q1–Q7)
- **Q1:** Kasir boleh `buka_kasir`, cukup login (diam 5 menit).
- **Q2:** `tutup_kasir` wajib PIN orang yang menutup.
- **Q3:** Kas masuk (`catat_kas`, nominal positif) boleh kasir, dengan PIN sendiri.
- **Q4:** `hapus_baris` dan `batalkan_keranjang` *sebelum dibayar* boleh kasir tanpa PIN ulang, tetapi **wajib tercatat** (siapa, kapan, apa) dan bisa dilihat Pemilik. "Batal transaksi" yang wajib PIN Pemilik adalah transaksi yang **sudah dibayar**.
- **Q5:** `pilih_keranjang_aktif` tetap untuk UI, dengan cek login.
- **Q6:** Aksi berisiko hanya `Owner` dulu (delegasi staf menyusul).
- **Q7:** `Owner` mengetik PIN di tempat tanpa logout kasir. Catat **peminta** dan **penyetuju**. Salah PIN tetap dihitung (`failed_tries` / `locked_until` pada akun `Owner`).

---

## 4. Fungsi `TULIS` yang Tidak Bisa Lewat Gerbang & Cara Menjaganya

Ringkasan kelompok (rincian pemindahan **satu per satu** ada di **PR-G6** bagian 5):
1. **Jalan belakang DB (`PINTU-DB`, 3 baris):** `db.rs:conn`, `db.rs:conn_mut`, `ui/mod.rs:MesinKasir::dengan_db` -> ditutup (`pub(crate)`) di **PR-G3**.
2. **Buka DB & sesi pemilik file:** dijaga kunci enkripsi SQLCipher dari Keystore/platform.
3. **Login PIN (`sesi.rs:login_pin`):** batas 5x salah -> kunci bertahap 5/15/30/60 menit; kolom PIN dikosongkan tiap percobaan.
4. **Penerbit tiket (`otorisasi.rs:terbitkan_tiket_*`):** sudah dijaga kategori `PENERBIT-TIKET:` di `ata-cek-ast`.
5. **Pendaftaran perangkat:** hanya sekali saat `device_state` kosong; bukti Ed25519 + kode daftar sekali pakai di server.
6. **Sinkronisasi naik & turun:** rantai hash, `seq <= durable_seq`, tanda tangan v2 server, `restore_epoch`, atomic swap staging -> aktif, serta **wajib** autentikasi perangkat per permintaan (`BUG-0002`, `BUG-0011`) sebelum server dibuka ke internet.
7. **Dispatcher UI (`MesinKasir::dispatch`):** handler di `ui/aksi.rs` wajib lewat gerbang `TiketAksi`.
8. **Data contoh dev (`isi_data_contoh_dev`):** sudah di balik `#[cfg(feature = "dev-seed")]`.

---

## 5. Usulan PR Bertahap (Dimulai dari Menjaga `otorisasi.rs`)

1. **PR-G1 (Penjaga `otorisasi.rs`):**
   - Masukkan `crates/ata-core/src/otorisasi.rs` ke daftar berkas yang dilindungi di `scripts/cek-perubahan-penjaga.sh` (wajib label `disetujui-pemilik-penjaga`).
   - Tambah tes jebakan bahwa perubahan pada `otorisasi.rs` tanpa label membuat CI merah.
2. **PR-G2 (Kerangka Satu Gerbang `JenisAksi` + `aturan_aksi` + Persetujuan di Tempat):**
   - Tambah `enum JenisAksi` dan `const fn aturan_aksi` **tanpa cabang bawaan `_`**.
   - Tambah pelacakan aktivitas terakhir (**diam 5 menit**) dan dukungan dua identitas (**peminta** + **penyetuju** `Owner` tanpa logout kasir, Q7).
   - Uji seluruh kombinasi aturan (peran, PIN, diam 5 menit, akun nonaktif/dicabut, salah PIN dihitung ke `Owner`).
3. **PR-G3 (Tutup `PINTU-DB` — 3 baris -> 0):**
   - Pindahkan 6 pemanggil `dengan_db` di `ata-ffi` ke metode `MesinKasir` di `ata-core`.
   - Ubah `Database::conn`, `Database::conn_mut`, dan `MesinKasir::dengan_db` menjadi `pub(crate)`.
   - Hapus 3 baris `PINTU-DB` dan 3 baris `UTANG-TIKET` terkait dari `scripts/utang-keamanan.txt`.
4. **PR-G4 (Sesi & Kas Ber-tiket):**
   - Pindahkan `buka_kasir` (Q1), `tutup_kasir` (Q2), `catat_kas` (Q3/Q6/Q7), dan `buka_kunci_pengguna` lewat gerbang `TiketAksi`.
   - Setiap fungsi wajib memeriksa ulang tiket di dalam transaksi + tes serangan.
   - Hapus `actor_user_id` / `occurred_at_ms` / `business_date` mentah dari input UI.
5. **PR-G5 (Penjualan, Audit Q4, & Aksi Berisiko Ber-tiket):**
   - Pindahkan seluruh fungsi tulis `penjualan.rs`, `ubah_qty_baris_stepper_db`, dan `pilih_keranjang_aktif` (Q5) lewat gerbang `TiketAksi`.
   - **Bangun pencatatan audit Q4** untuk `hapus_baris` dan `batalkan_keranjang` (siapa, kapan, apa, dan bisa dilihat Pemilik; migrasi skema baru + sinkron).
   - Terapkan wajib PIN `Owner` di tempat (Q6, Q7) untuk `atur_diskon_baris` dan `atur_diskon_keranjang`, dengan pemeriksaan ulang tiket di dalam transaksi + tes serangan.
6. **PR-G6 (Rincian Pemindahan 36 Fungsi Sistem Keluar dari `UTANG-TIKET` -> 0):**
   Setiap entri `UTANG-TIKET` non-bisnis berikut dipindahkan keluar **satu per satu** ke kategori/perlakuan eksplisit berlabel di `ata-cek-ast` (atau diubah ke `pub(crate)`):

   | # | Berkas & Fungsi | Rencana | Alasan |
   | --- | --- | --- | --- |
   | 1 | `crates/ata-core/src/db.rs:Database::conn` | Ubah `pub(crate)` (PR-G3) | Jalan belakang SQL bebas; tidak boleh publik. |
   | 2 | `crates/ata-core/src/db.rs:Database::conn_mut` | Ubah `pub(crate)` (PR-G3) | Jalan belakang SQL bebas; tidak boleh publik. |
   | 3 | `crates/ata-core/src/ui/mod.rs:MesinKasir::dengan_db` | Ubah `pub(crate)` (PR-G3) | Jalan belakang `&mut Database`; tidak boleh publik. |
   | 4 | `crates/ata-core/src/db.rs:buka_db` | Kategori `INISIALISASI-DB` (atau `pub(crate)`) | Dipanggil saat membuka DB SQLCipher sebelum ada user login. |
   | 5 | `crates/ata-core/src/db.rs:buka_db_memori` | Kategori `INISIALISASI-DB` (atau `#[cfg(test)]`) | Dipanggil untuk membuka DB memori (tes) sebelum ada user login. |
   | 6 | `crates/ata-core/src/ui/mod.rs:MesinKasir::buka` | Kategori `INISIALISASI-DB` | Pintu masuk membuka aplikasi; dijaga kunci SQLCipher. |
   | 7 | `crates/ata-core/src/ui/mod.rs:MesinKasir::buka_memori` | Kategori `INISIALISASI-DB` | Pintu masuk membuka aplikasi di memori (tes); dijaga kunci SQLCipher. |
   | 8 | `crates/ata-core/src/enkripsi_sesi_dan_rotasi.rs:SesiPemilik::buka` | Kategori `INISIALISASI-SESI-PEMILIK` | Membuka sesi enkripsi pemilik file (deteksi konservatif `ata-cek-ast` karena nama `buka`). |
   | 9 | `crates/ata-core/src/sesi.rs:login_pin` | Kategori `PINTU-LOGIN` | Pintu masuk untuk mendapatkan sesi login; dijaga kunci 5x salah. |
   | 10 | `crates/ata-core/src/kunci_server_lokal.rs:simpan_trust_anchor` | Kategori `PENDAFTARAN-PERANGKAT` | Menyimpan kunci publik awal server saat pendaftaran perangkat (sekali pakai). |
   | 11 | `crates/ata-core/src/kunci_server_lokal.rs:terapkan_server_enc_key_tx` | Ubah `pub(crate)` atau `SINKRON-TURUN` | Helper internal transaksi untuk menerapkan kunci enkripsi server. |
   | 12 | `crates/ata-core/src/kunci_server_lokal.rs:tukar_staging_kunci_ke_aktif_tx` | Ubah `pub(crate)` atau `SINKRON-TURUN` | Helper internal transaksi atomic swap staging -> aktif kunci server. |
   | 13 | `crates/ata-core/src/master_barang_lokal.rs:terapkan_product_unit_tx` | Ubah `pub(crate)` atau `SINKRON-TURUN` | Helper internal transaksi untuk menerapkan satuan produk dari server. |
   | 14 | `crates/ata-core/src/master_barang_lokal.rs:terapkan_store_setting_tx` | Ubah `pub(crate)` atau `SINKRON-TURUN` | Helper internal transaksi untuk menerapkan pengaturan toko dari server. |
   | 15 | `crates/ata-core/src/master_barang_lokal.rs:tukar_staging_master_barang_ke_aktif_tx` | Ubah `pub(crate)` atau `SINKRON-TURUN` | Helper internal transaksi atomic swap staging -> aktif master barang. |
   | 16 | `crates/ata-core/src/sinkron_naik.rs:bersihkan_antrean_aman` | Kategori `SINKRON-NAIK` | Membuang antrean kirim hanya bila `seq <= durable_seq`. |
   | 17 | `crates/ata-core/src/sinkron_naik.rs:catat_error_sinkron_sementara` | Kategori `SINKRON-NAIK` | Mencatat status error sementara pekerja sinkron naik. |
   | 18 | `crates/ata-core/src/sinkron_naik.rs:jalankan_sinkron` | Kategori `SINKRON-NAIK` | Menjalankan siklus pengiriman perintah latar ke server. |
   | 19 | `crates/ata-core/src/sinkron_naik.rs:terapkan_balasan_perintah` | Kategori `SINKRON-NAIK` | Menerapkan balasan `accepted`/`rejected`/`durable_seq` dari server. |
   | 20 | `crates/ata-core/src/sinkron_naik.rs:terapkan_status_server_dan_ambil_batch` | Kategori `SINKRON-NAIK` | Mencatat status server dan mengambil batch perintah berikutnya. |
   | 21 | `crates/ata-core/src/ui/mod.rs:MesinKasir::picu_sinkron` | Kategori `SINKRON-NAIK` | Membangunkan thread pekerja sinkron naik. |
   | 22 | `crates/ata-core/src/sinkron_turun.rs:catat_error_unduh` | Kategori `SINKRON-TURUN` | Mencatat status error pekerja sinkron turun. |
   | 23 | `crates/ata-core/src/sinkron_turun.rs:mulai_atau_ulang_unduh_ulang` | Kategori `SINKRON-TURUN` | Memulai/mengulang unduh penuh sesuai `restore_epoch`. |
   | 24 | `crates/ata-core/src/sinkron_turun.rs:simpan_identitas_perangkat` | Kategori `PENDAFTARAN-PERANGKAT` | Menyimpan identitas toko/perangkat saat pendaftaran awal. |
   | 25 | `crates/ata-core/src/sinkron_turun.rs:simpan_identitas_perangkat_dengan_trust_anchor` | Kategori `PENDAFTARAN-PERANGKAT` | Menyimpan identitas perangkat beserta trust anchor Ed25519 awal. |
   | 26 | `crates/ata-core/src/sinkron_turun.rs:terapkan_paket_staging` | Kategori `SINKRON-TURUN` | Menerapkan paket terverifikasi ke tabel staging. |
   | 27 | `crates/ata-core/src/sinkron_turun.rs:terapkan_paket_staging_bytes` | Kategori `SINKRON-TURUN` | Varian bytes dari penerapan paket staging terverifikasi. |
   | 28 | `crates/ata-core/src/sinkron_turun.rs:terapkan_paket_unduh` | Kategori `SINKRON-TURUN` | Menerapkan paket unduh bertanda tangan v2 dari server. |
   | 29 | `crates/ata-core/src/sinkron_turun.rs:terapkan_paket_unduh_bytes` | Kategori `SINKRON-TURUN` | Varian bytes dari penerapan paket unduh bertanda tangan v2. |
   | 30 | `crates/ata-core/src/sinkron_turun.rs:terapkan_unduh_online` | Kategori `SINKRON-TURUN` | Orkestrasi satu siklus unduh online terverifikasi. |
   | 31 | `crates/ata-core/src/ui/mod.rs:MesinKasir::picu_unduh` | Kategori `SINKRON-TURUN` | Membangunkan thread pekerja sinkron turun. |
   | 32 | `crates/ata-core/src/ui/mod.rs:MesinKasir::picu_unduh_dengan_pemicu` | Kategori `SINKRON-TURUN` | Membangunkan thread pekerja sinkron turun dengan jenis pemicu. |
   | 33 | `crates/ata-core/src/ui/mod.rs:MesinKasir::simpan_identitas_perangkat` | Kategori `PENDAFTARAN-PERANGKAT` | Pembungkus `MesinKasir` untuk simpan identitas awal. |
   | 34 | `crates/ata-core/src/ui/mod.rs:MesinKasir::simpan_identitas_perangkat_dengan_trust_anchor` | Kategori `PENDAFTARAN-PERANGKAT` | Pembungkus `MesinKasir` untuk simpan identitas + trust anchor awal. |
   | 35 | `crates/ata-core/src/ui/mod.rs:MesinKasir::terapkan_paket_unduh_online` | Kategori `SINKRON-TURUN` | Pembungkus `MesinKasir` untuk menerapkan paket unduh online. |
   | 36 | `crates/ata-core/src/ui/mod.rs:MesinKasir::dispatch` | Kategori `DISPATCHER-UI` | Pintu tunggal penerus `Action` ke handler `ui/aksi.rs` yang ber-tiket. |
   | 37 | `crates/ata-core/src/ui/contoh_dev.rs:MesinKasir::isi_data_contoh_dev` | Kategori `DEV-SEED` | Khusus `#[cfg(feature = "dev-seed")]`; tidak ikut build rilis. |

   *(Catatan: total 55 `UTANG-TIKET` saat ini = 18 aksi bisnis pada bagian 3 + 37 entri di atas, ditambah 3 `PINTU-DB` yang sama dengan baris #1–#3.)*
7. **PR-G7 (Delegasi Izin Staf — RFC/ADR + Skema):**
   - Rancang tabel delegasi izin staf per aksi di SQLite + PostgreSQL + sinkron turun, lalu sambungkan ke `aturan_aksi` di `otorisasi.rs`.
8. **PR-G8 (Batal Transaksi Sudah Dibayar):**
   - Bangun perintah & fungsi batal/void untuk transaksi yang sudah dibayar (`sale`), wajib PIN `Owner` di tempat (Q4, Q6, Q7) dan pemeriksaan ulang tiket di dalam transaksi.
