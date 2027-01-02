# ADR-0051: Format SKU Pendek Acak (`BRG-XXXXXX`)

- **Tanggal:** 2027-01-02
- **Status:** Disetujui pemilik (PR #144 / PR 1a)
- **Terkait:** `crates/ata-core/src/barang_katalog.rs`, `ADR-0049-jam-dan-id-internal-rust.md`

## Konteks

Pada draf sebelumnya, SKU otomatis dibuat dari seluruh 16 byte UUIDv7 dalam format heksadesimal (`BRG-<32 karakter>`). Format itu memang hampir pasti unik, tetapi **terlalu panjang dan sulit diketik kasir** saat mencari barang secara manual atau membaca label rak.

Ada dua pilihan utama untuk SKU otomatis yang pendek dan bekerja **offline di banyak HP**:
1. **Kode HP + nomor urut** (contoh: `HP1-000123`).
2. **Kode acak pendek** (contoh: `BRG-K7M4P9`, 6 karakter alfabet aman).

## Keputusan

Memakai **kode acak pendek** dengan format **`BRG-XXXXXX`** (6 karakter dari 31 simbol mudah baca: `23456789ABCDEFGHJKMNPQRSTUVWXYZ`, tanpa `0`, `O`, `1`, `I`, `L`), dibuat sepenuhnya di `ata-core` menggunakan sumber acak kriptografi OS (`rand` / `aws-lc-rs` RNG) — dengan pemeriksaan benturan lokal (`product.sku`).

## Alasan (Mengapa Bukan Kode HP + Nomor Urut)

| Pertimbangan | Kode HP + Nomor Urut | Kode Acak Pendek (`BRG-XXXXXX`) |
|---|---|---|
| **Kemudahan ketik kasir** | Panjang bertambah seiring waktu & perlu ingat kode perangkat | Selalu pendek & seragam (6 karakter inti tanpa huruf membingungkan) |
| **Offline multi-perangkat** | Butuh kode perangkat unik terlebih dulu sebelum bisa tambah barang offline | Langsung bisa dibuat kapan saja tanpa koordinasi nomor urut |
| **Pemulihan / ganti HP** | Berisiko lanjut dari nomor urut lama bila cadangan tertinggal atau tidak sinkron | Tidak bergantung pada penghitung perangkat yang bisa ter-reset |
| **Privasi jumlah katalog** | Membocorkan jumlah total barang yang pernah dibuat dan urutan inputnya | Tidak membocorkan ukuran/urutan katalog |
| **Risiko tabrakan** | Nol selama kode perangkat & penghitung terjaga | Sangat kecil (`31^6 ≈ 887 juta` kombinasi; pada 10.000 barang peluang tabrakan ≈ 5,6% secara teori ulang tahun *bila tanpa cek*, namun setiap penyimpanan dicek unik lokal dan server serta bisa dicoba ulang otomatis beberapa kali saat bentrok lokal) |

## Akibat

- Setiap barang yang dibuat tanpa SKU manual mendapat SKU pendek yang mudah dibaca, diucapkan, dan diketik kasir.
- Bila suatu saat terjadi benturan di server saat sinkronisasi dua HP yang sama-sama offline, server menolak SKU duplikat (tidak menimpa diam-diam) agar pemilik dapat menggantinya.
- Panjang maksimum SKU manual tetap dibatasi aman (`<= 64` karakter) dan pemeriksaan duplikat SKU tetap tegas menolak.
