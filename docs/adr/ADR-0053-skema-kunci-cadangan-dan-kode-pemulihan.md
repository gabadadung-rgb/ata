# ADR-0053: Skema Kunci Cadangan Terenkripsi dan Kode Pemulihan Tunggal

- **Tanggal:** 2027-01-02
- **Status:** Disetujui pemilik proyek
- **Terkait:** `PR 3` (CSV, Cadangan, Kode Pemulihan), `PR 5` (Margin Owner)

## Masalah
Pemilik toko membutuhkan cara:
1. Mencadangkan data toko (termasuk kunci margin owner di PR 5) ke file tanpa harus mengetik sandi setiap kali mencadangkan.
2. Memulihkan cadangan di HP baru.
3. Mengatur ulang PIN owner saat lupa PIN.

Semua harus berjalan **offline-first**, memakai **satu Kode Pemulihan** (tanpa sandi cadangan terpisah), tanpa menyimpan kode/kunci privat secara polos di HP.

## Keputusan
### 1. Kode Pemulihan (128-bit + checksum)
- Dibangkitkan di `ata-core` memakai CSPRNG `aws_lc_rs::rand::fill` sepanjang **16 byte (128 bit)**.
- Ditambah **2 byte checksum** dari `blake3::derive_key("ata-recovery-checksum-v1", &entropi)[0..2]` (total 18 byte = 144 bit).
- Disandikan dengan alfabet Base32 aman (tanpa `0`, `O`, `1`, `I`, `L`) berkelompok agar mudah disalin/dicatat, mis. `XXXXX-XXXXX-XXXXX-...`.
- Ditampilkan **sekali** saat diterbitkan. Di Android, layar penampilan memasang `FLAG_SECURE` agar tidak bisa di-screenshot.
- **Tidak pernah disimpan polos** di database, log, cadangan, atau pesan error.

### 2. Pemisahan Kunci Publik (HP) dan Kunci Privat (Kode Pemulihan)
Dari entropi 16 byte Kode Pemulihan:
- **Seed X25519** = `blake3::derive_key("ata-recovery-x25519-v1", &entropi)` (32 byte).
- Pasangan kunci statis penerima `(sk_rec, pk_rec)` diturunkan secara deterministik menggunakan `aws_lc_rs::agreement::X25519` (atau `PrivateKey::from_private_bytes` / RFC 7748 clamping via `curve25519-dalek` / `aws-lc-rs`).
- **HP hanya menyimpan `pk_rec` (32 byte)** dan **hash Argon2id** dari Kode Pemulihan (`recovery_key_state`), **bukan `sk_rec` dan bukan Kode Pemulihan polos**.
- **Membuat cadangan tanpa mengetik:** memakai *ephemeral* X25519 + `blake3::derive_key("ata-backup-dek-v1", shared || eph_pub || pk_rec)` + **AES-256-GCM** (`aws-lc-rs`).
- **Membuka cadangan:** pengguna wajib memasukkan Kode Pemulihan → Rust memvalidasi checksum → menurunkan `sk_rec` → menghitung *shared secret* → mendekripsi AEAD. Bila file diubah atau kode salah, AEAD gagal dan data lokal **tidak disentuh**.

### 3. Format File Cadangan Penuh (`ATABKP02`)
Header berversi terikat AAD (semua byte header masuk AAD AES-256-GCM):
- `magic`: `b"ATABKP02"` (8 byte)
- `version`: `u32` little-endian (`2`)
- `eph_pub`: 32 byte kunci publik ephemeral X25519
- `nonce`: 12 byte nonce acak AES-256-GCM (`aws_lc_rs::rand::fill`)
- `ciphertext_and_tag`: muatan terenkripsi berisi **seluruh tabel resmi toko** (`TABEL_CADANGAN_RESMI`: barang, satuan, stok & buku stok, riwayat harga, amplop harga beli, akun karyawan & hash PIN, izin & log izin, antrean periksa, shift, transaksi, catatan audit, dan salinan kunci margin owner terbungkus) + tag 16 byte GCM.
- Hanya tabel internal (`sqlite_sequence`) dan staging sementara (`sync_staging_*`) yang dikecualikan. Tes otomatis memeriksa `sqlite_master` agar setiap tabel baru yang lupa dimasukkan langsung membuat tes **merah**.

### 4. Lupa PIN, Pemulihan & Penguatan Tiket
- **Membuat cadangan** wajib memakai `terbitkan_tiket_cadangan_owner` (hanya Owner yang login dengan PIN terverifikasi di `ata-core`; kasir/non-owner ditolak).
- **Memulihkan cadangan** wajib memakai `terbitkan_tiket_pemulihan_db_kosong` (tiket hanya terbit bila `app_user`, `product`, dan `sale` terbukti kosong).
- **Reset PIN & pemulihan kunci margin** wajib memakai `terbitkan_tiket_pemulihan_terverifikasi` (tiket hanya terbit **sesudah** Kode Pemulihan cocok terhadap hash Argon2id pada `recovery_key_state` dan tidak terkunci).
- Percobaan gagal dibatasi (maks. **5 kali**, lalu terkunci sementara) dan dicatat di `recovery_audit_log` (*append-only*, rantai hash `blake3`).
- Setelah Kode Pemulihan dipakai, aplikasi meminta pemilik menerbitkan **kode baru** dan membuat **cadangan baru**, serta menegaskan bahwa **file cadangan lama masih dapat dibuka dengan kode lama**.
- Jika **PIN dan Kode Pemulihan sama-sama hilang**, data **tidak dapat dipulihkan** (jujur tanpa pintu belakang).

### 5. Identitas Perangkat Saat Pulih di HP Baru
Agar nomor urut perintah (`next_seq`) tidak pernah bentrok dengan HP lama yang mungkin masih mengirim data:
- Saat memulihkan ke DB kosong (`pulihkan_snapshot_semua_tabel_tx` dengan `ganti_identitas_perangkat = true`), **`device_id` diganti dengan UUID v7 baru**, `device_code` diberi sufiks unik baru, **`restore_epoch` dinaikkan `1`**, **`next_seq` dimulai kembali dari `1`**, dan `durable_seq` (bila ada) di-reset ke `0`.

### 6. Pengingat Cadangan & Pemilih File Android (SAF)
- `ata-core` mencatat `last_backup_at_ms` dan mengembalikan pesan pengingat bila belum pernah mencadangkan atau sudah melewati 7 hari.
- UI Android menggunakan **pemilih file Android (SAF `OpenDocument` / `CreateDocument`)** untuk impor/ekspor CSV dan buat/pulihkan file `.atabkp`, bukan kotak teks mentah.

## Akibat
- Nol library kripto baru: seluruhnya memakai `aws-lc-rs`, `blake3`, `argon2`, dan `zeroize` yang sudah ada.
- Pencurian file cadangan saja tidak cukup tanpa Kode Pemulihan.
- Seluruh data toko (termasuk kunci margin owner yang dienkripsi ke kunci publik pemulihan) ikut aman dipulihkan ke HP baru maupun saat lupa PIN.
