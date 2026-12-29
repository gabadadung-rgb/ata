# RFC-0022: Spesifikasi Sesi Pemilik, `device_seq` Satu Rantai (A1), dan Enkripsi Antrean Offline

- **Status:** Usulan (belum disetujui; **jangan dikodekan**)
- **Tanggal:** 2026-12-29
- **Terkait:** `docs/rfc/RFC-0019-kebutuhan-sembako.md` (bagian 5, 5d, 6, 8.4), `docs/Rancangan_Ata_revisi.md` (bagian 6, 13.1, 13.3), `docs/Rancangan_Ata_teknis.md` (bagian 2), `crates/ata-server/Cargo.toml`, `crates/ata-ffi/Cargo.toml`, `crates/ata-core/Cargo.toml`

## Ringkasan status keputusan
- **Urutan `device_seq`:** diputuskan memakai **A1 (satu rantai per perangkat)**.
- **Pembatalan antrean offline:** **tidak menghapus** catatan antrean sebelum `durable_seq`; pembatalan selalu berupa **perintah baru** (`QUEUE_ITEM_CANCEL` / `COST_CORRECT`).
- **Bukti otorisasi offline:** diputuskan memakai **O1** (verifikasi PIN Argon2id lokal + tanda tangan Ed25519 perangkat; rantai hash BLAKE3 bukan tanda tangan; **tidak membuktikan identitas orangnya**).
- **Library kriptografi *envelope encryption*:** **BELUM diputuskan** (menunggu uji kompilasi Android; di VM saat ini **Android NDK** dan target Rust **`aarch64-linux-android`** belum terpasang).

---

## 1. Pemisahan Aksi Online Pemilik vs Antrean Offline

Untuk menghindari kontradiksi antara kewajiban token sesi berumur pendek dan kirim latar belakang saat layar dipakai kasir:

| Jalur | Pembuktian identitas yang dipakai | Kapan berlaku |
|---|---|---|
| **Aksi sensitif online langsung** (lihat laporan modal/laba, ubah RBAC, verifikasi non-tunai, setoran titipan online, tutup buku) | **Identitas perangkat** (Ed25519 / mTLS) + **token sesi pemilik berumur pendek** dari server | Hanya saat pemilik login & online; token dihapus dari memori saat *idle timeout* |
| **Antrean offline sensitif** (input `harga_beli` atau `harga_setor` saat tidak ada internet) | **Identitas perangkat** (Ed25519) + **bukti otorisasi offline** pelaku (`actor_user_id`, waktu, ID perintah, hash *ciphertext*, tanda tangan/bukti verifikasi PIN offline) | Dibuat saat pemilik membuka layar pemilik di HP; boleh dikirim latar belakang meski layar sedang dipakai kasir |

> *Catatan jujur:* rincian teknis bukti otorisasi offline (apakah cukup verifikasi hash Argon2id lokal + penandaan `actor_user_id` di rantai perangkat, atau perlu kunci tanda tangan per pengguna) perlu dikunci pada revisi berikutnya sebelum kode.

---

## 2. Keputusan `device_seq`: A1 (Satu Rantai per Perangkat)

Semua perintah dari satu HP—baik penjualan kasir maupun input pemilik yang terenkripsi—memakai **satu urutan `device_seq`** (`1, 2, 3, ...`) dan satu rantai hash `prev_hash`.

### 2.1 Apa yang terjadi jika satu perintah `harga_beli` dikarantina?
- **Karantina hanya menahan *pengiriman* perintah sesudahnya ke server, BUKAN penjualan di HP.**
- Kasir **tetap bisa berjualan, menerima pembayaran, dan menyimpan transaksi di SQLite lokal** tanpa berhenti.
- Perintah baru tetap masuk antrean lokal dan tetap terhubung ke rantai hash; begitu operator di server menyelesaikan perintah yang dikarantina (`ata-karantina lewati`), seluruh antrean penjualan sesudahnya otomatis mengalir lagi ke server.

### 2.2 Bagaimana pemilik tahu ada perintah yang dilewati?
1. Server mencatat penandaan lewati di tabel *append-only* (`quarantined_command` + `quarantine_financial_followup` sesuai tugas `4.4`) beserta nomor `device_seq` dan `command_id` aslinya.
2. Saat HP online (atau saat pemilik membuka layar pemilik online), server mengirim daftar **"Perlu dilengkapi / dilewati karantina"** yang memuat ID transaksi, jenis perintah (`STOCK_RECEIVE` / `COST_CORRECT` / dll.), dan alasan dilewati.
3. Di layar kasir biasa hanya muncul peringatan umum ("ada catatan menunggu pemeriksaan pemilik") **tanpa** membocorkan isi `harga_beli` atau `harga_setor`.

### 2.3 Bagaimana pemilik memasukkan ulang `harga_beli` yang dilewati?
1. Barang yang belum punya harga beli tetap berstatus `"modal belum diisi"` (tidak dianggap modal `Rp 0`).
2. Pemilik membuka daftar barang `"modal belum diisi"` / `"perlu dilengkapi"` di layar pemilik, lalu menginput ulang `harga_beli` (atau `harga_setor`) sebagai **perintah baru** (`COST_CORRECT` atau `STOCK_RECEIVE` baru yang merujuk `ref_command_id` yang dilewati).
3. Baris antrean lama yang dilewati **tidak dihapus** dan tetap tersimpan di `quarantined_command` server sebagai jejak audit.

### 2.4 Pembatalan sebelum terkirim (bila salah ketik offline)
- Sesuai keputusan sementara: catatan antrean lama **tidak dihapus** dari tabel `command` (meski trigger SQLite `command_no_update` hanya melarang `UPDATE` dan bukan `DELETE`, aturan kontrak kerja melarang membuang antrean sebelum `durable_seq`, dan menghapus baris akan memutus `prev_hash` / menciptakan celah `device_seq`).
- Jika pemilik sadar salah ketik sebelum HP online, `ata-core` menulis **perintah baru** (`QUEUE_ITEM_CANCEL` yang merujuk `command_id` lama). Saat server memproses keduanya berurutan, perintah lama dicatat tetapi langsung ditandai batal oleh perintah baru.

---

## 3. Pisah Komponen *Envelope Encryption* (Keduanya Wajib)

Sesuai peta kriptografi `docs/Rancangan_Ata_revisi.md` bagian 13.1, *envelope encryption* untuk `harga_beli` dan `harga_setor` terdiri dari **dua komponen wajib yang terpisah**:

1. **Pertukaran kunci (*hybrid key encapsulation*):** gabungan **`X25519` + `ML-KEM-768`** (rancangan bagian 13.1 baris 635), lalu diturunkan menjadi kunci simetris acak per catatan lewat HKDF.
2. **AEAD (enkripsi terautentikasi untuk isi pesan):** rancangan bagian 13.1 baris 634 menyebut **`AEGIS-256`** (jika ada instruksi AES) atau **`XChaCha20-Poly1305`** (jika tidak).

---

## 4. Verifikasi Resmi `aws-lc-rs 1.20.0`

Sumber primer yang diperiksa langsung (docs.rs untuk **`aws-lc-rs 1.20.0`**):
- Modul KEM: https://docs.rs/aws-lc-rs/latest/aws_lc_rs/kem/
- Modul AEAD: https://docs.rs/aws-lc-rs/latest/aws_lc_rs/aead/index.html
- Daftar seluruh item crate: https://docs.rs/aws-lc-rs/latest/aws_lc_rs/all.html

| Algoritma yang dibutuhkan rancangan | Tersedia di `aws-lc-rs 1.20.0`? | Bukti di dokumentasi resmi |
|---|---|---|
| **`ML-KEM-768`** (pertukaran kunci pasca-kuantum) | **YA** | `aws_lc_rs::kem::ML_KEM_768` (`NIST FIPS 203 ML-KEM-768 algorithm`) |
| **`X25519`** (pertukaran kunci klasik) | **YA** | `aws_lc_rs::agreement::X25519` (tercantum di `all.html`) |
| **`HKDF-SHA256` / `384` / `512`** | **YA** | `aws_lc_rs::hkdf::HKDF_SHA256` dkk. (tercantum di `all.html`) |
| **`AEGIS-256`** (AEAD rancangan 13.1) | **TIDAK** | Tidak ada di modul `aead` maupun `all.html` |
| **`XChaCha20-Poly1305`** (AEAD rancangan 13.1) | **TIDAK** | Tidak ada di API publik `aws_lc_rs::aead`. Yang tersedia hanya `CHACHA20_POLY1305` (RFC 7539, nonce 96-bit), `AES_128_GCM`, `AES_192_GCM`, `AES_256_GCM`, `AES_128_GCM_SIV`, dan `AES_256_GCM_SIV` (`NONCE_LEN` = 96-bit) |

> Library lain yang sudah ada di repo:
> - `zeroize = "=1.9.2"` (sudah di `crates/ata-ffi/Cargo.toml` dan `Cargo.lock`) — untuk menghapus buffer rahasia dari memori.
> - `ed25519-dalek = "=3.0.0"` (sudah di `crates/ata-ffi/Cargo.toml`) — hanya untuk tanda tangan Ed25519, bukan pertukaran kunci/AEAD.

**Catatan tambahan dari docs.rs:** `aws_lc_rs::kem::DecapsulationKey::new` dapat mengimpor kunci privat dari *raw bytes* hasil `key_bytes()`, tetapi tidak bisa memulihkan `EncapsulationKey` darinya (jadi kunci publik harus disimpan terpisah di server).

---

## 5. Perbandingan Opsi Library Kriptografi (Belum Diputuskan)

### Opsi 1 — **Sesuai rancangan persis** (`aws-lc-rs` + crate AEAD baru untuk `AEGIS-256` / `XChaCha20-Poly1305`)
- Pertukaran kunci: `X25519` + `ML-KEM-768` memakai **`aws-lc-rs 1.20.0`** (sudah ada di `Cargo.lock`).
- AEAD: tambah crate baru untuk **`AEGIS-256`** dan/atau **`XChaCha20-Poly1305`** (mis. dari keluarga RustCrypto `chacha20poly1305` — **nama & versi wajib dicek, diaudit, dan disetujui pemilik dulu**).
- **Untung:** patuh 100% pada peta kripto `Rancangan_Ata_revisi.md` bagian 13.1 (baik `X25519+ML-KEM-768` maupun `AEGIS-256`/`XChaCha20-Poly1305`, nonce 192-bit yang sangat aman terhadap nonce acak pada `XChaCha20-Poly1305`).
- **Rugi:** tetap menambah minimal satu library baru untuk AEAD, dan `aws-lc-rs` di Android tetap harus lolos uji kompilasi dulu.

### Opsi 2 — **Menyimpang di AEAD saja** (hanya `aws-lc-rs 1.20.0` + `zeroize`)
- Pertukaran kunci: `X25519` + `ML-KEM-768` memakai **`aws-lc-rs 1.20.0`**.
- AEAD: memakai **`AES_256_GCM`** atau **`CHACHA20_POLY1305`** (keduanya tersedia di `aws-lc-rs`, nonce 96-bit). *Catatan: karena setiap catatan punya kunci simetris acak sekali pakai hasil HKDF, risiko benturan nonce 96-bit pada `AES_256_GCM`/`CHACHA20_POLY1305` dapat ditekan dengan memakai nonce acak atau tetap `0` hanya bila kunci **dijamin** unik per pesan (wajib ditinjau ahli kripto).*
- **Untung:** **tidak menambah library baru sama sekali** ke `Cargo.lock`; lebih mudah dirawat dan diaudit.
- **Rugi:** **menyimpang** dari `Rancangan_Ata_revisi.md` bagian 13.1 (yang menyebut `AEGIS-256`/`XChaCha20-Poly1305`), sehingga wajib ADR perubahan peta kripto bila dipilih. Tetap butuh uji kompilasi `aws-lc-rs` di Android.

### Opsi 3 — **Menyimpang penuh di HP (crate Rust murni semua)**
- Pertukaran kunci: crate Rust murni untuk `X25519` + `ML-KEM-768` (mis. `x25519-dalek` + `ml-kem`).
- AEAD: crate Rust murni `chacha20poly1305` (`XChaCha20-Poly1305`).
- **Untung:** menghindari kode C/assembly `aws-lc-sys` di Android bila ternyata gagal atau terlalu besar.
- **Rugi:** menambah **beberapa library baru** (wajib persetujuan + audit `cargo-deny`), dan beberapa crate PQC Rust murni masih berstatus pra-1.0 / belum diaudit independen. Harus ditinjau sangat hati-hati sebelum dipilih.

---

## 6. Rencana Uji Kompilasi Android untuk `aws-lc-rs` (**Jangan Dijalankan Dulu**)

Tujuan: membuktikan `aws-lc-rs 1.20.0` (dengan `kem::ML_KEM_768` dan `agreement::X25519`) bisa dikompilasi dan lolos tes untuk target Android sebelum opsi 1 atau 2 dipilih.

1. **Prasyarat lingkungan (di luar repo atau di branch percobaan terpisah setelah disetujui):**
   - Pastikan Android NDK dan target Rust Android (`aarch64-linux-android`, dan opsional `armv7-linux-androideabi`, `x86_64-linux-android` untuk emulator) sudah terpasang.
   - Pastikan `cmake`, `clang`, dan alat build yang dibutuhkan `aws-lc-sys` tersedia di lingkungan build.
2. **Percobaan build terisolasi (tanpa mengubah kode utama):**
   - Tambahkan `aws-lc-rs = { version = "=1.20.0", default-features = false, features = ["aws-lc-sys"] }` hanya pada branch uji / proyek uji sementara.
   - Uji `cargo check` / `cargo build --release --target aarch64-linux-android` (dan target 32-bit/emulator bila perlu).
   - Catat apakah muncul error toolchain NDK, `bindgen`, ukuran binary `.so` yang bertambah, dan lama waktu kompilasi.
3. **Uji runtime dasar di perangkat/emulator Android:**
   - Buat pasangan kunci `ML_KEM_768` dan `X25519` di server, kirim kunci publik ke Android, lakukan enkapsulasi di Android, dekapsulasi ulang di server, pastikan *shared secret* sama persis.
   - Ukur waktu enkripsi satu catatan di HP termurah (agar tidak mengganggu target simpan `< 20 ms` di `Rancangan_Ata_revisi.md` bagian 3).
4. **Kriteria lulus/gagal:**
   - **Lulus:** build bersih tanpa error NDK, ukuran `.so` wajar, dan tes silang Android ↔ server hijau. Lanjut memilih Opsi 1 atau Opsi 2.
   - **Gagal:** catat penyebabnya dan laporkan ke pemilik untuk meninjau Opsi 3.

---

## 7. Keamanan Kunci Publik Server, Pengikatan AAD, Rotasi Kunci, dan Batas Perlindungan (Jujur)

- Kunci publik enkripsi server (`ServerEncKeyChange` di `RFC-0021`) **wajib ditandatangani Ed25519** (bukan `alg_suite = 0` polos seperti unduhan online dev saat ini di `unduh.proto:28`).
- Server **tidak pernah mengirim** `harga_beli`, `harga_setor`, atau HPP kembali ke HP kasir (dijaga `CHECK` anti-bocor di `sync_change_log` dan pengujian `BUG-0007`).
- **Pengikatan AAD (*Associated Authenticated Data*) wajib:** setiap operasi enkripsi AEAD atas *ciphertext* `harga_beli`/`harga_setor` **wajib** menyertakan AAD baku yang memuat:
  - label domain/versi (mis. `"ata.secret.aad.v1"`),
  - `tenant_id` (16 byte),
  - `device_id` (16 byte),
  - `command_id` (16 byte),
  - `enc_key_id` (16 byte),
  - `line_no` (4 byte little-endian, `uint32`), dan
  - `product_id` (16 byte).
  Tujuannya agar *ciphertext* tidak dapat disalin atau dipindahkan ke tenant lain, perangkat lain, perintah lain, kunci lain, baris lain, maupun barang lain — bila satu byte saja berubah, dekripsi gagal.
- Saat rotasi kunci, server tetap menyimpan kunci privat lama dalam masa transisi agar antrean offline dari HP yang lama tidak terhubung tetap bisa didekripsi.
- Setiap *ciphertext* wajib menyertakan `enc_key_id` dan `alg_suite` (`Rancangan_Ata_revisi.md` bagian 13.1 baris 642).
- Pembersihan teks terbuka di memori: di Rust gunakan `zeroize::Zeroizing`; di UI Android (Kotlin), hindari menaruh `harga_beli` dalam `String` berumur panjang—kirim sebagai `ByteArray` sementara yang segera dinolkan setelah diteruskan ke `ata-core`.

### Pilihan bukti otorisasi offline (untuk input sensitif pemilik)
| Pilihan | Cara kerja | Untung | Rugi |
|---|---|---|---|
| **O1. Verifikasi PIN Argon2id lokal + tanda tangan Ed25519 perangkat** *(saran awal)* | Saat pemilik membuka layar pemilik di HP, PIN diverifikasi ke hash Argon2id lokal. Perintah sensitif mencatat `actor_user_id` dan waktu, lalu **ditandatangani oleh kunci Ed25519 perangkat**. *(Catatan tegas: rantai hash `prev_hash`/`hash` memakai **BLAKE3**, **bukan** tanda tangan kriptografis.)* | Sederhana, tidak perlu manajemen kunci privat tambahan per pengguna. | **Tidak membuktikan identitas orangnya** — hanya membuktikan perintah berasal dari HP terdaftar. Jika HP dikuasai penuh, penyerang bisa memalsukan `actor_user_id`. |
| **O2. Kunci tanda tangan Ed25519 per pengguna** | Tiap pemilik/supervisor punya pasangan kunci Ed25519 sendiri yang dibungkus di SQLCipher dan dibuka oleh PIN saat login. | Bukti kriptografis terpisah antara *perangkat* dan *orang*. | Jauh lebih rumit: butuh distribusi kunci publik pengguna, rotasi, pemulihan saat lupa PIN/ganti HP. |

### Batas perlindungan yang jujur
Enkripsi *envelope* **bukan perlindungan mutlak**. Yang dilindungi dan yang **tidak** terlindungi:
- **Terlindungi:** data setelah selesai dienkripsi di database lokal/antrean HP, selama transit di jaringan, serta dari kasir yang memakai layar kasir biasa (tidak ada tampilan harga beli/HPP dan tidak ada kiriman balik dari server).
- **Tidak terlindungi sepenuhnya:**
  1. Saat pemilik mengetik angka di HP, teks terbuka sempat berada di **layar**, **RAM**, dan berpotensi lewat **aplikasi keyboard Android** (mis. fitur *clipboard*/saran ketik).
  2. Jika HP sudah di-*root*, dipasangi *malware*/*keylogger*, atau ada orang yang mengintip layar/merekam saat pemilik mengetik, angka tetap bisa bocor.
  3. Di sisi JVM/Android, pembersihan memori tidak dijamin seketika oleh *garbage collector* (hanya bisa diperkecil risikonya dengan `ByteArray` sementara dan segera dinolkan).
  4. Jika HP dikuasai penuh oleh penyerang saat sedang dipakai, penyerang dapat memalsukan input **sebelum** dienkripsi (sesuai `Rancangan_Ata_revisi.md` bagian 13.3).

---

## 8. Persetujuan Supervisor untuk `SALE_VOID = 9` dan `AGENT_VOID = 21` (Offline & Lintas Shift)

Keputusan pemilik: batal transaksi penjualan (**`SALE_VOID = 9`**) maupun batal transaksi agen (**`AGENT_VOID = 21`**) cukup dengan **persetujuan supervisor** (termasuk untuk *void* lintas shift, dengan **sumber kas pengembalian wajib dicatat**) dan dibuat sebagai **transaksi baru**.

### Cara kerja saat offline
1. Kasir/supervisor membuka menu batal pada transaksi yang ingin dibatalkan, mengisi **alasan wajib**, dan (jika lintas shift) **wajib memilih sumber kas pengembalian** (`Kas Laci` shift aktif atau `Kas Toko / Bank`).
2. Supervisor memasukkan PIN-nya di layar persetujuan.
3. `ata-core` memverifikasi PIN terhadap **hash Argon2id** supervisor yang sudah tersimpan lokal di tabel `app_user` serta memastikan pengguna punya peran `supervisor` (atau lebih tinggi: `manager`/`owner`) di `role_assignment`.
4. Percobaan PIN salah dibatasi dan memicu penguncian sementara (`app_user.failed_tries` dan `locked_until`).
5. Jika sah, `ata-core` membuat perintah baru `SALE_VOID = 9` atau `AGENT_VOID = 21` (memuat rujukan transaksi asal, `approved_by`, `reason`, dan `refund_cash_source` bila lintas shift) lalu memasukkannya ke rantai hash `device_seq`. Transaksi lama tidak pernah dihapus atau diubah.

### Cara server memeriksa persetujuan supervisor
Saat `SALE_VOID = 9` atau `AGENT_VOID = 21` tiba di server:
1. Periksa `approved_by` ada pada tabel `app_user` di `tenant_id` yang sama.
2. Periksa `role_assignment` untuk memastikan `approved_by` memiliki peran `supervisor`, `manager`, atau `owner` pada `store_id` terkait (atau `store_id IS NULL` = semua toko).
3. Periksa status `app_user.active` dan riwayat pencabutan peran:
   - Jika pengguna/peran sah saat ini → terima normal.
   - Jika pengguna sudah dinonaktifkan atau perannya sudah dicabut di server (mis. karena HP lama offline) → **transaksi tetap diterima agar rantai kasir tidak macet**, tetapi **diberi tanda periksa** (*review flag*) untuk ditinjau pemilik/operator (sejalan dengan pola `BUG-0014`).
4. Periksa rujukan transaksi asal (`ref_sale_id` / `ref_agent_tx_id`) serta pastikan `refund_cash_source` terisi bila lintas shift.

### Batas perlindungan saat offline (jujur)
- **Pencabutan akses terlambat:** jika akses supervisor sudah dicabut di server tetapi HP masih offline, PIN supervisor masih bisa lolos sampai HP tersambung dan mengunduh pembaruan `role_assignment`/`app_user` (sesuai `Rancangan_Ata_revisi.md` bagian 8).
- **Risiko PIN pendek:** jika HP dicuri dan enkripsi lokal berhasil ditembus, PIN pendek lebih mudah ditebak secara offline; karena itu database lokal wajib tetap memakai SQLCipher.

---

## Keputusan yang masih diminta dari pemilik
1. Izin memasang **Android NDK** dan target Rust **`aarch64-linux-android`** (atau menjalankan uji kompilasi di komputer lain yang sudah punya NDK) untuk menguji kompilasi `aws-lc-rs 1.20.0` di folder sementara di luar repo.
2. Setelah uji kompilasi Android selesai, pilih **Opsi 1** (patuh penuh peta kripto 13.1), **Opsi 2** (hemat library dengan AEAD dari `aws-lc-rs`, ubah peta kripto lewat ADR), atau **Opsi 3** (Rust murni).
