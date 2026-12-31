# Rancangan Satu Gerbang Tiket Izin (`TiketAksi`) di `ata-core`

> **Status:** Rancangan saja (belum mengubah kode aplikasi maupun berkas penjaga).
> **Basis `main`:** `8b1483a` (`Merge pull request #130 from gabadadung-rgb/pr-k2-tiket-aksi`).
> **Acuan:** `docs/RANCANGAN-KEAMANAN.md` (termasuk keputusan pemilik bagian C.5).

---

## 1. Jawaban Singkat: Apakah Semua Aksi Tulis Bisa Lewat Satu Gerbang?

**Tidak semua, tetapi seluruh aksi bisnis pengguna bisa lewat satu gerbang.**

- **Bisa lewat satu gerbang (`terbitkan_tiket`):** seluruh aksi tulis yang dilakukan manusia setelah login (tambah barang, buka/tutup kasir, kas masuk/keluar, keranjang, diskon, bayar tunai, batal, buka kunci pengguna).
- **Tidak bisa lewat gerbang tiket pengguna:** fungsi buka database, login PIN, pendaftaran perangkat, sinkronisasi naik/turun, data contoh dev, dan jalan belakang `conn`/`conn_mut`/`dengan_db`. Masing-masing dijaga dengan cara khusus (bagian 4).

---

## 2. Desain Satu Gerbang Tanpa Cabang Bawaan `_`

Di `crates/ata-core/src/otorisasi.rs`:

1. Buat satu `enum JenisAksi` yang mendaftar **seluruh** aksi bisnis yang boleh mengubah data.
2. Buat satu fungsi tabel aturan `const fn aturan_aksi(aksi: JenisAksi) -> AturanAksi` menggunakan `match aksi { ... }` **tanpa cabang bawaan `_`**.
   - Jika ada pengembang menambah varian baru di `JenisAksi` dan lupa menulis aturannya, **kompilasi Rust langsung gagal** (*exhaustive match*).
3. `TiketAksi<A>` tetap memiliki field privat dan konstruktor `buat_internal` yang **privat** di `otorisasi.rs` (seperti PR #130), sehingga modul lain di `ata-core`, `ata-ffi`, maupun UI tetap tidak bisa memalsukan atau menyalin tiket.
4. Satu fungsi gerbang `terbitkan_tiket` (atau *wrapper* tipis bertipe per aksi yang memanggil helper privat `terbitkan_internal(db, pengguna, pin, jam, jenis_aksi)`):
   - Membaca `aturan_aksi(jenis_aksi)`.
   - Memeriksa pengguna sedang login, akun masih ada & aktif (dengan pengecualian terbatas tutup shift `ADR-0036`).
   - Memeriksa peran sesuai `aturan.peran_diizinkan`.
   - Memeriksa batas diam 5 menit (**idle timeout**) untuk aksi jualan biasa, atau **wajib PIN setiap kali** untuk aksi berisiko (`aturan.wajib_pin`).
   - Memverifikasi PIN lewat `verifikasi_login_tx` (mencatat `failed_tries` / `locked_until` dan wajib `commit` walaupun gagal).
   - Hanya menerbitkan `TiketAksi<A>` bila seluruh syarat lolos.
   - Catatan penting: **jangan** mengganti `TiketAksi<TambahBarang>` menjadi `TiketAksi<JenisAksi>` biasa, karena penanda tipe `A` mencegah tiket *aksi lain* (mis. tiket tambah keranjang) dipakai untuk `simpan_barang_baru`. Gerbang tunggal tetap bisa mengembalikan tiket bertipe spesifik via *sealed trait* atau satu helper internal `terbitkan_internal` + fungsi bertipe per aksi yang wajib memanggil `aturan_aksi`.

### Masalah `ata-cek-ast` yang perlu dicatat
Saat ini `scripts/cek-perubahan-penjaga.sh` **belum** menjaga `crates/ata-core/src/otorisasi.rs`. Karena itu, langkah pertama yang paling penting (bagian 5) adalah memasukkan `crates/ata-core/src/otorisasi.rs` ke daftar berkas penjaga agar aturan izin tidak bisa diubah tanpa persetujuan pemilik.

---

## 3. Tabel Semua Aksi Tulis Bisnis

Keterangan kolom:
- **Siapa boleh:** mengikuti `docs/RANCANGAN-KEAMANAN.md` bagian C.5.
- **Perlu PIN:** *Tiap kali* = wajib masukkan PIN di saat aksi dilakukan; *Sesi (diam 5 mnt)* = cukup login aktif dan belum diam 5 menit; *Tanya pemilik* = belum jelas di rancangan, **tidak ditebak**.

| Kelompok | Fungsi di `ata-core` | Siapa boleh | Perlu PIN | Status saat ini (`8b1483a`) |
| --- | --- | --- | --- | --- |
| Tambah barang | `buat_barang.rs:simpan_barang_baru` | **Owner** (delegasi staf menyusul) | **Tiap kali** | **SUDAH** memakai `TiketAksi<TambahBarang>` (PR #130) |
| Buka kunci akun | `sesi.rs:buka_kunci_pengguna` | `Supervisor` / `Manager` / `Owner` (bukan diri sendiri; `sesi.rs:62`) | **Tiap kali** (sudah cek PIN atasan) | `UTANG-TIKET` (belum pakai `TiketAksi`) |
| Buka kasir (shift) | `sesi.rs:buka_kasir` | **Tanya pemilik (Q1)** | **Tanya pemilik (Q1)** | `UTANG-TIKET` |
| Tutup kasir (shift) | `sesi.rs:tutup_kasir` | Semua peran aktif + pemilik shift yang perannya dicabut (`ADR-0036`) | **Tanya pemilik (Q2)** | `UTANG-TIKET` |
| Kas masuk | `sesi.rs:catat_kas` (`amount > 0`) | **Tanya pemilik (Q3)** | **Tanya pemilik (Q3)** | `UTANG-TIKET` |
| Kas keluar | `sesi.rs:catat_kas` (`amount < 0`) | **Owner** (delegasi staf menyusul) | **Tiap kali** (aksi berisiko, C.5 #4) | `UTANG-TIKET` |
| Buat keranjang | `penjualan.rs:buat_keranjang` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Sesi (diam 5 mnt)** | `UTANG-TIKET` |
| Tambah barang ke keranjang | `penjualan.rs:tambah_barang`, `tambah_barang_satuan` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Sesi (diam 5 mnt)** | `UTANG-TIKET` |
| Ubah jumlah baris | `penjualan.rs:ubah_jumlah_baris`, `pratinjau_satuan.rs:ubah_qty_baris_stepper_db` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Sesi (diam 5 mnt)** | `UTANG-TIKET` |
| Hapus baris keranjang | `penjualan.rs:hapus_baris` | **Tanya pemilik (Q4)** | **Tanya pemilik (Q4)** | `UTANG-TIKET` |
| Tahan & lanjutkan keranjang | `penjualan.rs:tahan_keranjang`, `lanjutkan_keranjang`, `lanjutkan_keranjang_segar` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Sesi (diam 5 mnt)** | `UTANG-TIKET` |
| Bayar tunai | `penjualan.rs:bayar_tunai` | Semua peran aktif (kecuali `hanya_tutup_shift`) | **Sesi (diam 5 mnt)** | `UTANG-TIKET` |
| Diskon manual baris | `penjualan.rs:atur_diskon_baris` | **Owner** (delegasi staf menyusul) | **Tiap kali** (aksi berisiko, C.5 #4) | `UTANG-TIKET` |
| Diskon manual keranjang | `penjualan.rs:atur_diskon_keranjang` | **Owner** (delegasi staf menyusul) | **Tiap kali** (aksi berisiko, C.5 #4) | `UTANG-TIKET` |
| Batal keranjang / transaksi | `penjualan.rs:batalkan_keranjang` | **Owner** (delegasi staf menyusul) | **Tiap kali** (aksi berisiko, C.5 #4) | `UTANG-TIKET` |
| Pilih keranjang aktif (memori) | `ui/mod.rs:MesinKasir::pilih_keranjang_aktif` | **Tanya pemilik (Q5)** | **Tanya pemilik (Q5)** | `UTANG-TIKET` (tidak menulis DB, hanya ubah `active_cart_id` di RAM; ditandai TULIS karena nama/audit PR-K1) |

### Pertanyaan yang Wajib Dijawab Pemilik (Jangan Ditebak)
- **Q1 — Buka kasir (`buka_kasir`):** Siapa saja yang boleh membuka shift (Kasir juga boleh, atau hanya Supervisor/Manager/Owner)? Apakah cukup sesi aktif (diam 5 menit) atau wajib ketik PIN lagi?
- **Q2 — Tutup kasir (`tutup_kasir`):** Untuk kasir biasa maupun pemilik shift yang perannya dicabut (`ADR-0036`), apakah cukup sesi aktif (diam 5 menit) atau wajib ketik PIN lagi saat menutup shift?
- **Q3 — Kas masuk (`catat_kas` dengan nominal positif):** Sama dengan kas keluar (hanya Owner + wajib PIN tiap kali), atau boleh Kasir/Supervisor tanpa PIN ulang?
- **Q4 — Hapus baris di keranjang (`hapus_baris`) dan batal keranjang (`batalkan_keranjang`):** Di `RANCANGAN-KEAMANAN.md` disebut "batal transaksi" wajib PIN Owner. Apakah menghapus 1 baris sebelum dibayar (belum jadi transaksi) ikut dianggap berisiko (wajib PIN Owner), atau boleh kasir biasa? Dan apakah membatalkan keranjang *sebelum* dibayar juga wajib PIN Owner?
- **Q5 — `MesinKasir::pilih_keranjang_aktif`:** Apakah ini cukup diubah jadi `pub(crate)` (dipakai internal `ata-core`), atau tetap dibuka ke UI dengan cek sesi aktif?
- **Q6 — Delegasi staf (untuk nanti):** Untuk aksi berisiko (`simpan_barang_baru`, diskon manual, batal transaksi, kas keluar), sementara tabel delegasi staf belum dibuat, apakah kita pakai aturan **khusus `Owner` dulu** (sama seperti PR #130) untuk semua PR tahap berikut?
- **Q7 — Siapa yang boleh mengetik PIN persetujuan:** Jika kasir sedang login dan melakukan aksi berisiko (mis. diskon manual), apakah **Owner bisa memasukkan ID + PIN-nya sendiri tanpa logout** kasir (persetujuan di tempat), atau kasir harus logout dulu lalu Owner login?

---

## 4. Fungsi `TULIS` yang Tidak Bisa Lewat Gerbang & Cara Menjaganya

Seluruh fungsi berikut ada di `scripts/utang-keamanan.txt` saat ini (`55 UTANG-TIKET` + `3 PINTU-DB`), dan **tidak** cocok memakai `TiketAksi` pengguna:

| Kelompok | Fungsi | Alasan tidak lewat gerbang | Cara penjagaan |
| --- | --- | --- | --- |
| **Jalan belakang DB (`PINTU-DB`)** | `db.rs:conn`, `db.rs:conn_mut`, `ui/mod.rs:MesinKasir::dengan_db` | Membuka akses SQL bebas ke luar `ata-core`. | Ubah jadi `pub(crate)` setelah 6 pemanggil di `ata-ffi` dipindahkan ke metode `MesinKasir` di `ata-core` (PR-K3). |
| **Buka DB & inisialisasi** | `db.rs:buka_db`, `db.rs:buka_db_memori`, `ui/mod.rs:MesinKasir::buka`, `ui/mod.rs:MesinKasir::buka_memori`, `enkripsi_sesi_dan_rotasi.rs:SesiPemilik::buka` | Dijalankan saat aplikasi baru dibuka, belum ada user login. | Dilindungi kunci enkripsi SQLCipher dari Keystore/platform; `buka_db*` bisa dibatasi `pub(crate)` bila tidak dipakai di luar `ata-core`. |
| **Login PIN** | `sesi.rs:login_pin` | Pintu masuk untuk *mendapatkan* sesi (belum login). | Batas coba salah 5x -> kunci bertahap 5/15/30/60 menit; wajib kosongkan kolom PIN tiap percobaan; daftar eksplisit di `ata-cek-ast` (bukan `UTANG-TIKET`). |
| **Penerbit tiket** | `otorisasi.rs:terbitkan_tiket_tambah_barang` | Dijalankan untuk menerbitkan tiket. | Sudah dijaga kategori `PENERBIT-TIKET:` di `ata-cek-ast` (hanya di `otorisasi.rs`, wajib return `Result<TiketAksi<...>>`, wajib tes, hanya ubah `failed_tries`/`locked_until`). |
| **Pendaftaran perangkat** | `sinkron_turun.rs:simpan_identitas_perangkat*`, `ui/mod.rs:MesinKasir::simpan_identitas_perangkat*`, `kunci_server_lokal.rs:simpan_trust_anchor` | Hanya sekali saat perangkat belum punya toko/identitas. | Hanya diizinkan saat `device_state` kosong; verifikasi tanda tangan Ed25519 dan kode daftar sekali pakai di server. |
| **Sinkronisasi naik** | `sinkron_naik.rs:bersihkan_antrean_aman`, `catat_error_sinkron_sementara`, `jalankan_sinkron`, `terapkan_balasan_perintah`, `terapkan_status_server_dan_ambil_batch`, `ui/mod.rs:MesinKasir::picu_sinkron` | Proses latar / sistem, bukan aksi kasir. | Antrean hanya dibuang bila `seq <= durable_seq`; rantai hash; **wajib** autentikasi perangkat per permintaan (`BUG-0002`, `BUG-0011`) sebelum server dibuka ke internet. |
| **Sinkronisasi turun** | `sinkron_turun.rs:catat_error_unduh`, `mulai_atau_ulang_unduh_ulang`, `terapkan_paket_*`, `terapkan_unduh_online`, `kunci_server_lokal.rs:terapkan_server_enc_key_tx`, `tukar_staging_kunci_ke_aktif_tx`, `master_barang_lokal.rs:terapkan_product_unit_tx`, `terapkan_store_setting_tx`, `tukar_staging_master_barang_ke_aktif_tx`, `ui/mod.rs:MesinKasir::picu_unduh*`, `terapkan_paket_unduh_online` | Proses latar / sistem yang menerapkan data resmi dari server. | Verifikasi tanda tangan v2 server (`verify_key_ed25519`), `restore_epoch`, dan atomic swap staging -> aktif. Fungsi `*_tx` sebaiknya dibatasi `pub(crate)`. |
| **Dispatcher UI** | `ui/mod.rs:MesinKasir::dispatch` | Pembungkus yang meneruskan `Action` ke handler di `ui/aksi.rs`. | Handler di dalam `ui/aksi.rs` yang nantinya wajib lewat gerbang `terbitkan_tiket` dan memanggil fungsi ber-tiket. |
| **Data contoh dev** | `ui/contoh_dev.rs:MesinKasir::isi_data_contoh_dev` | Hanya untuk pengembangan dan pengujian. | Sudah di balik `#[cfg(feature = "dev-seed")]`; tidak dikompilasi di build rilis. |

---

## 5. Usulan PR Bertahap (Dimulai dari Menjaga `otorisasi.rs`)

1. **PR-G1 (Penjaga `otorisasi.rs`):**
   - Masukkan `crates/ata-core/src/otorisasi.rs` ke daftar berkas yang dilindungi di `scripts/cek-perubahan-penjaga.sh` (wajib label `disetujui-pemilik-penjaga`).
   - Sekalian tambah tes jebakan bahwa perubahan pada `otorisasi.rs` tanpa label membuat CI merah.
2. **PR-G2 (Kerangka Satu Gerbang `JenisAksi` + `aturan_aksi`):**
   - Di `crates/ata-core/src/otorisasi.rs`, tambah `enum JenisAksi` (dimulai dari `TambahBarang` + aksi sesuai jawaban Q1–Q7) dan `const fn aturan_aksi` **tanpa cabang bawaan `_`**.
   - Tambah pelacakan aktivitas terakhir (`aktivitas_terakhir_ms`) untuk aturan **diam 5 menit** pada aksi jualan biasa.
   - Uji seluruh kombinasi aturan (peran, PIN, diam 5 menit, akun nonaktif/dicabut).
3. **PR-G3 (Tutup `PINTU-DB` — pindahkan 6 pemanggil `dengan_db` di `ata-ffi`):**
   - Pindahkan keenam pemanggil `dengan_db` di `ata-ffi` (`simpan_barang_baru`, `daftar_barang_dengan_satuan`, `tambah_baris_jual_satuan`, `buat_keranjang_satuan`, `pratinjau_jual_satuan`, `langkah_jumlah_baris`) ke metode `MesinKasir` di `ata-core`.
   - Ubah `Database::conn`, `Database::conn_mut`, dan `MesinKasir::dengan_db` menjadi `pub(crate)`.
   - Hapus 3 baris `PINTU-DB` dari `scripts/utang-keamanan.txt` (`3 -> 0`).
4. **PR-G4 (Sesi & Kas Ber-tiket):**
   - Pindahkan `buka_kasir`, `tutup_kasir`, `catat_kas` (pisahkan aturan kas masuk vs kas keluar sesuai Q3), dan `buka_kunci_pengguna` lewat gerbang `TiketAksi`.
   - Hapus `actor_user_id` / `occurred_at_ms` / `business_date` mentah dari input UI.
5. **PR-G5 (Penjualan & Aksi Berisiko Ber-tiket):**
   - Pindahkan seluruh fungsi tulis `penjualan.rs` (`buat_keranjang`, `tambah_barang*`, `ubah_jumlah_baris`, `hapus_baris`, `tahan/lanjutkan`, `bayar_tunai`, `atur_diskon_*`, `batalkan_keranjang`) dan `ubah_qty_baris_stepper_db` lewat gerbang `TiketAksi`.
   - Terapkan wajib PIN tiap kali untuk aksi berisiko (`atur_diskon_*`, `batalkan_keranjang`, sesuai jawaban Q4/Q7).
6. **PR-G6 (Rapikan Pintu Sistem & `UTANG-TIKET`):**
   - Batasi helper internal (`*_tx`, `buka_db*`, dll.) menjadi `pub(crate)` bila tidak perlu publik.
   - Pisahkan pintu sistem sah (login, pendaftaran, sinkronisasi) dari `UTANG-TIKET` lewat kategori eksplisit berlabel di `ata-cek-ast` (dengan persetujuan pemilik), sehingga `UTANG-TIKET` mencapai `0`.
7. **PR-G7 (Delegasi Izin Staf — RFC/ADR + Skema):**
   - Rancang tabel delegasi izin staf per aksi di SQLite + PostgreSQL + sinkron turun, lalu sambungkan ke `aturan_aksi` di `otorisasi.rs`.
