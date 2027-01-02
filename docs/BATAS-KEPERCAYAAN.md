# Batas Kepercayaan & Matriks Penolakan Aksi

Dokumen ini mencatat arsitektur **pertahanan berlapis** proyek Ata (bahasa sederhana, merujuk pada [RANCANGAN-KEAMANAN.md](RANCANGAN-KEAMANAN.md) dan [RANCANGAN-GERBANG-TIKET.md](RANCANGAN-GERBANG-TIKET.md)).

## 1. Tiga Lapis Pertahanan

| Lapis | Status Kepercayaan | Tugas Utama |
|---|---|---|
| **1. UI Android (Kotlin / Compose)** | **Tidak dipercaya** | Hanya merender `ViewState` dari Rust dan mengirim niat pengguna (`Action` / input mentah). Tidak menghitung uang/stok, tidak memvalidasi aturan bisnis, dan tidak memutuskan izin/peran. Menyembunyikan menu atau tombol **bukan pengamanan**. |
| **2. `ata-core` (Rust lokal di HP)** | **Penjaga lokal** | Memeriksa ulang masukan, status aktif pengguna, peran, PIN (6 digit Argon2id), `TiketAksi<A>` sekali pakai, serta hitungan uang/stok dalam **satu transaksi database**. Gagal satu syarat = tolak. |
| **3. `ata-server` (Rust + PostgreSQL)** | **Wasit akhir** | HP juga **tidak dipercaya**. Saat sinkronisasi, server memeriksa ulang tanda tangan, nomor urut (`device_seq`), format, status perangkat, peran/izin, dan keseimbangan uang/stok. |

## 2. Matriks Penolakan per Aksi

| Aksi | Siapa yang Boleh | Pemeriksaan Wajib di `ata-core` | Status Tes Penolakan |
|---|---|---|---|
| **Navigasi ke layar `Barang`** (`Screen::Barang`) | **Owner** aktif (bukan `hanya_tutup_shift`) | Wajib login; `role == Peran::Owner && !hanya_tutup_shift`; selain itu ditolak `Unauthorized`. | Ditambahkan di PR Barang (`barang_rbac_dan_batas_kepercayaan.rs`) |
| **Tambah barang baru** (`PRODUCT_CREATE = 23`) | **Owner** aktif + PIN setiap simpan | Wajib `TiketAksi<TambahBarang>` dari `otorisasi::terbitkan_tiket_tambah_barang` (cek login, akun aktif, peran `Owner`, PIN benar); tolak teks `harga_beli` / `harga_setor`; validasi nama, SKU, satuan dasar `1_000`, dan harga jual bulat `> 0`. | Ada di `otorisasi.rs` & ditambah di PR Barang |
| **Harga beli / HPP** | Write-only (`PR Barang` Opsi A + `4E.1`) | Dienkripsi `aws-lc-rs` (`enkripsi_nominal_rupiah_terverifikasi`) ke tabel `harga_beli_amplop_wo` dalam transaksi yang sama dengan `PRODUCT_CREATE = 23`; tanpa kunci publik server = tolak; tanpa fungsi baca balik; tidak tampil di form/daftar/ekspor/log. | Ditambahkan di PR Barang (`harga_beli_wo_test.rs`) |
| **Diskon manual (baris & keranjang)** | **Owner** aktif + PIN tiap kali *(ketik di tempat saat kasir login)* | **Koreksi terencana PR Jual:** wajib tiket Owner ber-PIN sebelum UI diskon dibuat; saat ini belum dicek izinnya di `ata-core`. | Wajib di **PR Jual** |
| **Cari, pindai, tambah keranjang, ubah jumlah** | Kasir, Supervisor, Manager, Owner | Wajib login, sesi shift terbuka (untuk jual), `initial_sync_done != 0` untuk `AddItem`, barang aktif & punya harga. | Sebagian ada; dilengkapi di **PR Jual** |
| **Bayar tunai** (`PayCash`) | Kasir, Supervisor, Manager, Owner | Wajib login, sesi terbuka, keranjang tidak kosong, uang bayar cukup, idempoten (ketuk ganda = 1 struk). | Ada (`alur_kasir_lengkap.rs`); dilengkapi di **PR Bayar Tunai** |
| **Tutup kasir** (`CloseSession`) | Kasir, Supervisor, Manager, Owner | Wajib login, sesi terbuka, modal awal tidak dapat diubah, wajib setoran & PIN, selisih dihitung Rust. | Ada (`tutup_kasir.rs`); dilengkapi di **PR Tutup Kasir** |
| **Void & Retur** (`SALE_VOID = 9`, `SALE_RETURN = 8`) | **Supervisor atau Owner**, PIN 6 digit, alasan wajib (2 tombol terpisah) | `Action::Approve` masih menolak dengan `FeatureNotAvailable` sampai PR Void/Retur. | Menyusul setelah alur utama |
| **Ganti peran manual di UI** | **Dilarang / tidak ada** | Tidak ada fungsi ganti peran tanpa verifikasi PIN. | Tidak dibuat |
| **Sakelar Online/Offline palsu** | **Dilarang / tidak ada** | `ViewState.sync.connected` hanya berasal dari status koneksi jaringan asli. | Tidak dibuat |

## 3. Catatan Jalur Uji & APK Rilis

- Fitur `dev-seed` dan `daftar-lokal` hanya aktif pada APK **debug** untuk uji coba internal dan dilarang masuk ke APK **rilis**.
- Harga beli/HPP disembunyikan dari UI sampai tugas `4E.1` (enkripsi amplop write-only `aws-lc-rs`).
- **Catatan `ADR-0055` (belum dibuat):** secara matematis `margin = harga_jual - harga_beli`, sehingga mengirim nilai `margin` ke perangkat sama saja dengan mengirim `harga_beli`.

