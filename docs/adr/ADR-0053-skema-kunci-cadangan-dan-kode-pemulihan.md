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

### 3. Format File Cadangan (`ATABKP01`)
Header berversi terikat AAD (semua byte header masuk AAD AES-256-GCM):
- `magic`: `b"ATABKP01"` (8 byte)
- `version`: `u32` little-endian (`1`)
- `eph_pub`: 32 byte kunci publik ephemeral X25519
- `nonce`: 12 byte nonce acak AES-256-GCM (`aws_lc_rs::rand::fill`)
- `ciphertext_and_tag`: muatan terenkripsi (katalog, satuan, stok, riwayat harga, dan slot kunci margin owner untuk PR 5) + tag 16 byte GCM.

### 4. Lupa PIN & Pembatasan Percobaan
- Verifikasi Kode Pemulihan memakai **Argon2id** terhadap `recovery_code_hash` di tabel `recovery_key_state`.
- Percobaan gagal dibatasi (maks. **5 kali**, lalu terkunci sementara) dan dicatat di `recovery_audit_log` (*append-only*, rantai hash `blake3`).
- Setelah Kode Pemulihan dipakai (lupa PIN atau pulih), aplikasi meminta pemilik menerbitkan **kode baru** dan membuat **cadangan baru**, serta menegaskan bahwa **file cadangan lama masih dapat dibuka dengan kode lama**.
- Owner yang masih bisa masuk boleh menerbitkan kode baru kapan saja.
- Jika **PIN dan Kode Pemulihan sama-sama hilang**, data **tidak dapat dipulihkan** (jujur tanpa pintu belakang).

### 5. Pengingat Cadangan
- `ata-core` mencatat `last_backup_at_ms` dan mengembalikan pesan pengingat bila belum pernah mencadangkan atau sudah melewati 7 hari.

## Akibat
- Nol library kripto baru: seluruhnya memakai `aws-lc-rs`, `blake3`, `argon2`, dan `zeroize` yang sudah ada.
- Pencurian file cadangan saja tidak cukup tanpa Kode Pemulihan.
- Pembuatan cadangan semudah satu ketukan tanpa meminta sandi.
