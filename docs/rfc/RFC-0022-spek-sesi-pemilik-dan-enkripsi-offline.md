# RFC-0022: Spesifikasi Sesi Pemilik, `device_seq` Satu Rantai (A1), dan Enkripsi Antrean Offline

- **Status:** **Disetujui** (2026-12-29 oleh pemilik proyek)
- **Tanggal:** 2026-12-29
- **Terkait:** `docs/rfc/RFC-0019-kebutuhan-sembako.md` (bagian 5, 5d, 6, 8.4), `docs/Rancangan_Ata_revisi.md` (bagian 6, 13.1, 13.3), `docs/Rancangan_Ata_teknis.md` (bagian 2), `crates/ata-server/Cargo.toml`, `crates/ata-ffi/Cargo.toml`, `crates/ata-core/Cargo.toml`

## Ringkasan status keputusan
- **Urutan `device_seq`:** diputuskan memakai **A1 (satu rantai per perangkat)**.
- **Pembatalan antrean offline:** **tidak menghapus** catatan antrean sebelum `durable_seq`; pembatalan selalu berupa **perintah baru** (`QUEUE_ITEM_CANCEL` / `COST_CORRECT`).
- **Bukti otorisasi offline:** diputuskan memakai **O1** (verifikasi PIN Argon2id lokal + tanda tangan Ed25519 perangkat; rantai hash BLAKE3 bukan tanda tangan; **tidak membuktikan identitas orangnya**).
- **Library kriptografi *envelope encryption*:** **DIPUTUSKAN (`ADR-0042`)** — cukup **`aws-lc-rs 1.20.0`** (Opsi 2, tanpa pustaka AEAD baru). Sudah **lolos uji bangun Android `aarch64-linux-android`**, baik berdiri sendiri (`2.4M` / `2.1M` *stripped*) maupun **digabung dengan SQLCipher (`vendored-openssl`) di `ata-ffi`** tanpa bentrok simbol (`11M` / `8.6M` *stripped*).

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

### Opsi 2 — **Dipilih pemilik (`ADR-0042`): menyimpang di AEAD saja** (hanya `aws-lc-rs 1.20.0` + `zeroize`)
- Pertukaran kunci: `X25519` + `ML-KEM-768` memakai **`aws-lc-rs 1.20.0`**.
- AEAD: memakai **`AES_256_GCM`** atau **`CHACHA20_POLY1305`** (keduanya tersedia di `aws-lc-rs`, nonce 96-bit). *Catatan: karena setiap catatan punya kunci simetris acak sekali pakai hasil HKDF, risiko benturan nonce 96-bit pada `AES_256_GCM`/`CHACHA20_POLY1305` dapat ditekan dengan memakai nonce acak atau tetap `0` hanya bila kunci **dijamin** unik per pesan (wajib ditinjau ahli kripto).*
- **Untung:** **tidak menambah library baru sama sekali** ke `Cargo.lock`; lebih mudah dirawat dan diaudit.
- **Rugi:** **menyimpang** dari `Rancangan_Ata_revisi.md` bagian 13.1 (yang menyebut `AEGIS-256`/`XChaCha20-Poly1305`), dicatat di `ADR-0042`.

### Opsi 3 — **Menyimpang penuh di HP (crate Rust murni semua)**
- Pertukaran kunci: crate Rust murni untuk `X25519` + `ML-KEM-768` (mis. `x25519-dalek` + `ml-kem`).
- AEAD: crate Rust murni `chacha20poly1305` (`XChaCha20-Poly1305`).
- **Untung:** menghindari kode C/assembly `aws-lc-sys` di Android bila ternyata gagal atau terlalu besar.
- **Rugi:** menambah **beberapa library baru** (wajib persetujuan + audit `cargo-deny`), dan beberapa crate PQC Rust murni masih berstatus pra-1.0 / belum diaudit independen. Harus ditinjau sangat hati-hati sebelum dipilih.

---

## 6. Hasil Uji Bangun Android untuk `aws-lc-rs 1.20.0` (2026-12-29)

- **Lokasi uji:** `/tmp/uji-aws-lc-rs-android` (folder sementara di luar repo utama; sudah dihapus setelah uji selesai).
- **Toolchain:** `rustc 1.100.0`, `cargo 1.100.0`, target `aarch64-linux-android` (`arm64-v8a`, `android-24`), Android NDK `28.2.13676358` (r28c), `/usr/bin/cmake`.
- **Cakupan API yang dibangun:** `kem::ML_KEM_768`, `agreement::X25519`, `hkdf::HKDF_SHA256`, `aead::AES_256_GCM`, dan `aead::CHACHA20_POLY1305` (`aws-lc-rs = "=1.20.0"`, `aws-lc-sys v0.48.0`).
- **Hasil:** **LULUS** (exit code `0`) dalam **`21.00s`** (real `21.028s`).
- **Ukuran `.so`:** **`2.4M`** (sebelum strip) / **`2.1M`** (sesudah `llvm-strip`). Simbol `uji_kripto_ok` terverifikasi lewat `llvm-nm -D`; dependensi dinamis hanya `libdl.so` dan `libc.so`.
- **Uji bangun gabungan `aws-lc-rs` + SQLCipher di `ata-ffi` (salinan repo sementara `/tmp/uji-ata-ffi-aws-lc`, sudah dihapus):**
  - `aws-lc-rs = "=1.20.0"` (`aws-lc-sys v0.48.0`) + `rusqlite = "=0.44.0"` (`bundled-sqlcipher-vendored-openssl`, `openssl-src 400.1.0+4.1.0`, `sqlcipher-src 421.0.0`), `libprotoc 3.21.12`, fungsi `#[uniffi::export] pub fn uji_gabung_aws_lc_rs_sqlcipher() -> i32`.
  - **Hasil:** **LULUS tanpa bentrok simbol** (link akhir `2.97s`, `libata_ffi.so` **`11M`** / **`8.6M`** *stripped*, simbol UniFFI ekspor terverifikasi, `NEEDED`: `libdl.so`, `liblog.so`, `libm.so`, `libc.so`).
- **Belum diuji (wajib pada `4P.2` / `5.6`):**
  1. Uji jalan (enkapsulasi/dekapsulasi/AEAD) di HP atau emulator Android asli.
  2. Target 32-bit `armv7-linux-androideabi` (bila diperlukan).
  3. Pengukuran waktu enkripsi per catatan pada HP termurah terhadap target `< 20 ms`.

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
- **Pengikatan penurunan kunci HKDF-SHA256 (transkrip penuh):** `info` pada `HKDF_SHA256.expand` wajib mengikat: `aad_bytes`, `alg_suite` (4 byte little-endian), `server_x25519_pub` (32 byte), panjang + `server_mlkem768_pub`, `x25519_ephemeral_pub` (32 byte), serta panjang + `mlkem_ciphertext`. Mengubah satu parameter saja menghasilkan kunci simetris berbeda sehingga dekripsi AEAD gagal.
- **Verifikasi tanda tangan Ed25519 v2 kunci publik server sebelum enkripsi (`ADR-0044`, menggantikan format v1):**
  - Domain baku **`"ata.server_enc_key.v2"`** wajib mengikat:
    1. label domain `"ata.server_enc_key.v2"`,
    2. `tenant_id` (16 byte UUID),
    3. `enc_key_id` (16 byte UUID),
    4. `alg_suite` (4 byte little-endian, `1 = AES_256_GCM` atau `2 = CHACHA20_POLY1305`),
    5. `x25519_pub` (32 byte),
    6. panjang `mlkem768_pub` (4 byte little-endian) + `mlkem768_pub`.
  - Tujuannya agar kunci milik satu tenant atau satu algoritma tidak dapat disalin atau dipalsukan ke tenant maupun algoritma lain.
  - HP wajib memverifikasi tanda tangan v2 menggunakan *trust anchor* Ed25519 tepercaya sebelum menyimpan ke `server_enc_public_key` dan sebelum mengenkripsi (`enkripsi_nominal_rupiah_terverifikasi`).
- **Sumber *trust anchor* Ed25519 (32 byte) di HP (Keputusan pemilik 2B, `ADR-0044`):**
  - **HP baru:** menerima kunci verifikasi Ed25519 **hanya melalui TLS** pada balasan `POST /v1/devices/enroll`, lalu menyimpannya terpisah di tabel lokal `server_enc_verify_key`.
  - **Larangan tegas:** `server_enc_verify_key` **tidak boleh ditimpa** oleh `DownlinkPacket` / `ServerEncKeyChange` (sekali terisi, downlink tidak punya jalur tulis ke tabel tersebut).
  - **HP yang sudah terdaftar (sudah melewati enroll):**
    - **Urutan wajib:** HP baru **harus mengambil *trust anchor* (`server_enc_verify_key`) terlebih dahulu sebelum** memanggil `GET /v1/sync/downlink` untuk mengunduh/memverifikasi `ServerEncKeyChange`.
    - Jika HP **belum punya *trust anchor*** dan pengambilan *trust anchor* **gagal** (mis. jaringan putus, server belum siap, atau kunci berbeda dari yang tersimpan): **SELURUH downlink menunggu dan `sync_cursor` tidak maju** (diulang dengan backoff saat online kembali; **dilarang melewati `ServerEncKeyChange`** agar kunci tidak pernah terlewat). HP tidak boleh mengenkripsi data sensitif baru dengan kunci yang belum terverifikasi, **dan penjualan di kasir serta kirim penjualan (uplink `POST /v1/commands`) wajib tetap berjalan normal dan tidak boleh berhenti**.
    - **Tes wajib tambahan:** saat `server_enc_verify_key` lokal kosong dan pengambilan *trust anchor* gagal, pastikan seluruh downlink menunggu, `sync_cursor` **tidak maju**, `ServerEncKeyChange` **tidak dilewati**, dan penjualan/uplink `POST /v1/commands` tetap berjalan.
    - Jika server mengembalikan kunci yang berbeda dari `server_enc_verify_key` yang sudah tersimpan, HP **menolak** dan menampilkan peringatan untuk pemeriksaan pemilik (tidak menimpa diam-diam).
  - **Catatan jujur tentang autentikasi perangkat (`BUG-0002`, `BUG-0011`, `BUG-0026`):**
    - Saat ini **autentikasi perangkat (mTLS / tanda tangan Ed25519 per permintaan HTTP) BELUM terpasang** pada `POST /v1/commands` (`BUG-0002`), `GET /v1/sync/downlink` (`BUG-0011`), maupun `GET /v1/devices/status` (`BUG-0026`). Artinya, endpoint `GET /v1/devices/trust-anchor` juga belum bisa mengandalkan autentikasi perangkat sebelum tugas autentikasi perangkat tersebut selesai.
    - **Apakah aman hanya mengandalkan TLS untuk mengambil kunci publik?** **Cukup untuk melindungi dari penyadap pasif dan pengubah jalur di tengah jalan (MITM)** selama sertifikat TLS server asli dan tervalidasi penuh oleh Android (*tanpa* mematikan verifikasi sertifikat) — dan karena yang diambil adalah **kunci publik** (bukan kunci privat/rahasia toko). Namun, **TLS saja tidak membuktikan siapa pemanggilnya** (siapa pun yang tahu `tenant_id`/`device_id` dan bisa menjangkau server dapat menanyakan kunci publik tersebut) serta tidak melindungi jika server sendiri sudah dikuasai penyerang. Karena itu, **sebelum server dibuka keluar lokal / pilot `5.5`, autentikasi perangkat wajib ditutup** (lihat tugas di `docs/ROADMAP.md`).
    - **Cara server menentukan tenant** pada `GET /v1/devices/trust-anchor`: sementara sebelum autentikasi perangkat ada, server membaca `tenant_id` (dan `device_id` untuk verifikasi keberadaan perangkat di tenant tersebut dalam konteks RLS `set_config('app.tenant_id', ..., true)`) dari query parameter (pola sama dengan `GET /v1/devices/status`). Setelah autentikasi perangkat selesai, `tenant_id` **wajib** diturunkan/diverifikasi dari identitas perangkat yang terautentikasi (mTLS / kunci publik Ed25519 terdaftar), bukan dipercaya mentah dari query parameter.
  - Rotasi kunci penanda tangan Ed25519 itu sendiri membutuhkan prosedur otorisasi pemilik / pendaftaran ulang perangkat (*re-enroll*), bukan lewat downlink biasa.
- **Penyimpanan, cadangan, dan pemulihan kunci privat server (Keputusan pemilik 3A, `ADR-0044`):**
  - Kunci privat `X25519` + `ML-KEM-768` (aktif maupun pensiun) serta *seed* Ed25519 (32 byte) **tidak pernah** disimpan di repo git, kode, database PostgreSQL, atau HP kasir.
  - **Penyimpanan lokal server:** disimpan sebagai berkas di luar repo dan di luar database dengan izin akses **`0600`** (hanya dapat dibaca/tulis oleh user layanan server). Lokasi berkas diberikan lewat *environment variable* (`ATA_SERVER_ENC_KEYS_FILE` untuk kunci privat `X25519`/`ML-KEM-768` + salinan publik `ML-KEM-768`, dan `ATA_SERVER_ED25519_SEED_FILE` untuk *seed* Ed25519). Server wajib **menolak start** jika berkas punya izin lebih longgar dari `0600` (pada Linux) atau isinya rusak. Saat dimuat ke memori, seluruh byte rahasia dibungkus `zeroize::Zeroizing` dan dibersihkan otomatis saat `Drop`.
  - **Cadangan (*backup*):** wajib dicadangkan **dalam keadaan terenkripsi** (mis. dengan `age`/GPG memakai kunci pemulihan offline milik pemilik yang disimpan di dua lokasi aman terpisah), **terpisah dari dump database PostgreSQL**, dan disertai *checksum* SHA-256. Seluruh kunci **pensiun** tetap wajib ikut dicadangkan sampai benar-benar berstatus `purged`.
  - **Pemulihan (*restore*):** (1) verifikasi *checksum* SHA-256 arsip terenkripsi, (2) dekripsi hanya di host server tujuan langsung ke berkas berizin `0600`, (3) cocokkan kunci publik hasil muat dengan baris `active`/`retired` di `server_encryption_key` dan verifikasi ulang tanda tangan v2 sebelum server dibuka menerima trafik, (4) jika berkas kunci **hilang permanen**, *ciphertext* `harga_beli`/`harga_setor` yang sudah memakai kunci itu **tidak dapat dipulihkan** — server menerbitkan pasangan kunci baru, menandai catatan lama sebagai tidak terbaca untuk ditinjau/diinput ulang pemilik (`COST_CORRECT`), dan **tidak boleh** menebak modal `Rp 0`.
  - Saat rotasi kunci (`RotasiKunciServer`), server memindahkan kunci lama ke daftar **pensiun** dalam masa transisi agar antrean offline dari HP yang lama tidak terhubung tetap bisa didekripsi, lalu menghapus kunci pensiun hanya setelah dipastikan tidak ada lagi HP yang mungkin memakainya (`hapus_kunci_pensiun_aman` belum boleh disambungkan ke endpoint sebelum pelacakan per perangkat di migrasi `0015` tersedia).
- **Jam monotonik wajib pada `SesiPemilik`:** waktu untuk *idle lock* dan kedaluwarsa **wajib** berasal dari **jam monotonik** (`android.os.SystemClock.elapsedRealtime()` di Android, `std::time::Instant` di Rust), **bukan** jam dinding (`System.currentTimeMillis()` / `SystemTime::now()`), karena jam dinding yang dimundurkan ke sedikit sesudah aktivitas terakhir bisa memperpanjang sesi secara tidak sah. Sebagai pengaman tambahan (*fail-closed*), jika nilai yang masuk ternyata mundur (`sekarang_monotonik_ms < terakhir_aktif_ms`), sesi langsung dikunci dan token dihapus dari memori (`zeroize`).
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
- **Tahanan kasbon menunggak:** **PIN supervisor tidak bisa membuka tahanan kasbon menunggak** (disetujui pemilik) — wajib **PIN pemilik**. Bila HP sedang offline dan status tunggakan terbaru belum terunduh dari server, layar menampilkan peringatan jujur.

---

## Keputusan yang masih diminta dari pemilik
1. Meninjau usulan bahwa **PIN supervisor tidak bisa membuka tahanan kasbon menunggak** (wajib PIN pemilik).
2. Meninjau dan menyetujui `RFC-0022` secara keseluruhan sebelum kode `4P.2` dimulai (keputusan enkripsi `aws-lc-rs 1.20.0` sendiri sudah dicatat di `ADR-0042`).
