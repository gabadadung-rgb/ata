# ADR-0055: Margin Owner dengan Amplop Kedua (X25519 + AES-256-GCM)

- **Status:** Diterima (persetujuan pemilik proyek pada rangkaian PR 1c–5)
- **Tanggal:** 2027-01-02
- **Terkait:** PR 5 (`feat/pr-5-margin-owner`), `ADR-0053`, `crates/ata-core/src/margin_owner.rs`

## Konteks

Aturan proyek menetapkan bahwa `harga_beli` / HPP bersifat **write-only** di perangkat kasir:
tidak pernah disimpan polos di database, tidak dikirim balik oleh server ke kasir/karyawan,
dan tidak boleh bocor lewat pesan error atau ekspor CSV.

Namun owner tetap membutuhkan cara untuk memeriksa `harga_beli` dan **margin** setelah
memverifikasi PIN owner di HP miliknya. Karena:

```text
margin = harga_jual - harga_beli
```

mengirim angka `margin` secara otomatis membocorkan `harga_beli`. Oleh karena itu,
**baik `harga_beli` maupun `margin` tidak pernah dihitung atau dikirim untuk karyawan atau kasir**.

## Keputusan

1. **Amplop kedua untuk kunci publik owner:**
   - Selain amplop pertama menuju server (`harga_beli_amplop_wo`, `aws-lc-rs`), aplikasi menyimpan
     amplop kedua (`harga_beli_amplop_owner`) yang dienkripsi ke `owner_pubkey_x25519` memakai
     **X25519 + `blake3::derive_key` + `AES-256-GCM`** dari `aws-lc-rs`.
   - Karyawan yang mendapat izin `isi_harga_beli` hanya mengakses kunci publik owner untuk
     mengisi amplop baru (**write-only**). Mereka tidak pernah bisa membuka amplop lama maupun baru.
2. **Harga beli lama tanpa amplop kedua:**
   - Produk yang hanya punya catatan lama sebelum amplop kedua dibuat ditandai jujur sebagai
     `"belum bisa dibaca"`. Tidak ada angka tebakan atau nilai `0` palsu.
3. **Penyimpanan kunci privat owner (tidak pernah polos di disk):**
   - Kunci privat `X25519` milik owner dibungkus dengan kunci gabungan:
     `blake3::derive_key("ata-owner-margin-wrap-v1", kek_keystore || argon2id(pin_owner, salt_pin))`
     dan dienkripsi dengan `AES-256-GCM`.
   - Pembukaan kunci privat membutuhkan **Android Keystore KEK DAN PIN owner yang benar**.
4. **Ganti PIN owner = bungkus ulang atomik:**
   - Saat owner mengganti PIN, `bungkus_ulang_kunci_margin_ganti_pin` membuka kunci privat dengan
     PIN lama lalu langsung membungkus ulang dengan salt, nonce, dan kunci turunan PIN baru dalam
     satu transaksi database (`BEGIN IMMEDIATE ... COMMIT`).
   - Jika PIN lama salah, transaksi dibatalkan tanpa mengubah database.
5. **Salinan pemulihan kunci margin & integrasi cadangan (`ADR-0053`):**
   - Tabel `owner_margin_key_state` (migrasi `0021`) menyimpan salinan kunci privat yang dienkripsi
     ke kunci publik pemulihan (`recovery_eph_pub`, `recovery_wrap_nonce`, `recovery_wrapped_privkey`)
     memakai **X25519 + `blake3::derive_key("ata-owner-margin-recovery-v1", ...)` + `AES-256-GCM`**.
   - Saat **lupa PIN** atau **pulih di HP baru (Keystore KEK baru)**, `pulihkan_kunci_margin_dengan_kode`
     membuka salinan tersebut dengan Kode Pemulihan lalu membungkus ulang secara atomik memakai
     **Keystore KEK baru + PIN baru** sehingga data margin tetap terbaca.
   - Seluruh tabel `owner_margin_key_state` dan `harga_beli_amplop_owner` ikut tercakup dalam
     cadangan penuh `ATABKP02`.

## Risiko Tersisa (Jujur)

- **HP di-root / kompromi OS:** Jika perangkat Android owner sudah di-root atau dikendalikan
  penyerang pada saat owner memasukkan PIN dan membuka layar margin, penyerang dapat membaca
  kunci privat atau angka `harga_beli` langsung dari memori RAM proses aplikasi. Kriptografi
  lapisan aplikasi tidak dapat meniadakan sepenuhnya risiko dari perangkat yang OS-nya sudah
  tidak dipercaya.

## Akibat

- Karyawan dan kasir tidak pernah menerima angka `harga_beli`, angka `margin`, maupun petunjuknya.
- Kehilangan kombinasi perangkat (Android Keystore) + file cadangan + Kode Pemulihan/PIN membuat
  amplop kedua tidak dapat dibuka kembali.
- Pembukaan `margin` di sisi server tetap dilarang untuk endpoint perangkat kasir; dekripsi
  dilakukan secara lokal hanya setelah tiket owner terverifikasi.
