# Rencana Pembuktian Banyak Kasir (TLA+ dan Uji 5–8 HP Asli)

- **Status:** Usulan (**jangan menulis kode percobaan sebelum disetujui pemilik**)
- **Tanggal:** 2026-12-29
- **Terkait:** `docs/rfc/RFC-0023-banyak-kasir-lan-dan-server.md` (Usulan), `docs/ROADMAP.md`
- **Target arah pemilik:** lebih dari 5 HP kasir aktif bersamaan (**rancang untuk 10 HP, uji minimal 5 HP asli dan target 8 HP**)

Dokumen ini menjelaskan cara membuktikan rancangan banyak kasir **sebelum** kode fitur penuh ditulis, agar cacat besar (kehilangan data, jatah ganda, retur dobel, atau kehilangan koordinator) ketahuan di atas kertas dan di alat uji.

---

## Bagian 1: Model TLA+ (Pembuktian Logika)

Berkas model baru (misalnya `tla/BanyakKasir.tla` dan `tla/BanyakKasir.cfg`) akan dibuat **setelah rencana ini disetujui**. Model lama `tla/Sinkronisasi.tla` tetap disimpan utuh.

### 1.1 Skenario wajib yang dimodelkan
1. **Putus dan sambung jaringan (*partition & heal*):** LAN terbelah menjadi dua kelompok sementara sebagian HP bisa atau tidak bisa menjangkau server.
2. **Ganti koordinator (*leader election*):** koordinator LAN mati mendadak atau layar mati, lalu HP lain mengambil alih dengan nomor `lease_epoch` baru.
3. **Kasbon bersamaan (Mode Batas):** dua HP mencoba memakai sisa batas utang pelanggan yang sama secara bersamaan — baik dalam satu kelompok LAN maupun saat jaringan terbelah.
4. **Retur dobel:** dua kasir di dua HP berbeda mencoba meretur baris struk yang sama dalam waktu bersamaan (dengan dan tanpa koneksi ke koordinator).
5. **HP hilang/rusak:** satu HP memegang jatah offline aktif lalu hilang (tidak pernah tersambung lagi) dan pemilik mencabut perangkat tersebut di server (`revoked`/`lost`).
6. **Prune antrean tetap aman:** tidak ada catatan yang dihapus dari HP sebelum `device_seq <= durable_seq` dari server, walau sudah tersalin di HP lain.

### 1.2 Sifat keselamatan (*invariants*) yang wajib lolos TLC
| Nama sifat | Arti dalam bahasa awam |
|---|---|
| `AtMostOneLeaderPerEpoch` | Tidak pernah ada dua koordinator LAN yang sah dalam nomor generasi (`lease_epoch`) yang sama |
| `NoDuplicateCommand` | Tidak ada perintah yang tercatat dua kali di server maupun di state gabungan HP |
| `SafePruneOnlyFromServer` | Catatan di HP hanya pernah dibuang jika sudah dijamin `durable_seq` oleh server, bukan sekadar disalin ke HP lain |
| `NoDoubleQuotaGrant` | Total jatah yang diberikan server + koordinator LAN tidak pernah melebihi sisa batas pelanggan/stok/saldo yang tersedia (kecuali jalur override PIN pemilik yang ditandai eksplisit) |
| `NoSilentDoubleReturn` | Tanpa override PIN pemilik, total retur atas satu baris penjualan tidak pernah melebihi jumlah yang dibeli |
| `LostDeviceQuotaLocked` | Jatah milik HP yang hilang tidak pernah dibagikan ulang sebelum masa berlakunya habis atau ada aksi buka kunci manual |
| `EventuallyConverged` | Ketika jaringan kembali pulih dan pesan akhirnya terkirim, seluruh HP yang aktif mencapai daftar catatan yang sama |

*Batas jujur model TLA+:* model hanya memeriksa skala kecil (misalnya 3–5 node dan sedikit perintah per skenario) agar *state space* selesai dalam waktu masuk akal. Karena itu, **uji fisik di HP asli tetap wajib**.

---

## Bagian 2: Rencana Percobaan HP Asli (Minimal 5 HP, Target 8 HP)

> **Peringatan:** sesuai perintah kerja, **jangan menulis kode percobaan sebelum rencana ini dan `RFC-0023` disetujui pemilik**.

### 2.1 Alat yang disiapkan
- **Minimal 5 HP Android asli** (usahakan campuran HP murah dan menengah yang benar-benar mewakili kasir toko; target **8 HP** pada tahap uji penuh).
- **1 router Wi-Fi toko biasa** (bukan router kelas korporat mahal), dicoba dalam dua mode: dengan internet dan **tanpa internet** (kabel WAN dicabut).
- **1 HP cadangan sebagai hotspot portabel** (uji skenario toko tanpa router).
- **1 stopwatch / catatan log timestamp** pada tiap HP.

### 2.2 Skenario uji fisik
| No | Skenario | Langkah singkat | Yang diukur |
|---|---|---|---|
| **U1** | **Saling menemukan otomatis** | Nyalakan 5–8 HP di satu Wi-Fi tanpa menyetel IP atau memilih HP induk | Waktu sampai semua HP saling melihat dan menyepakati roster; cek juga cadangan QR jika mDNS lambat |
| **U2** | **Memilih koordinator otomatis** | Setelah semua saling melihat, amati HP mana yang otomatis jadi koordinator | Apakah tepat 1 koordinator terpilih, dan berapa lama proses pemilihan |
| **U3** | **Mematikan koordinator mendadak** | Matikan layar / paksa tutup / aktifkan mode pesawat pada HP yang sedang menjadi koordinator | Apakah koordinator pindah otomatis ke HP lain, dan apakah penjualan tunai di HP lain tetap jalan tanpa jeda |
| **U4** | **Mencabut router / Wi-Fi putus** | Cabut listrik router selama 5 menit saat kasir melakukan penjualan tunai, lalu colok kembali | Apakah semua HP tetap bisa jualan tunai, dan apakah catatan otomatis menyatu lagi saat router hidup |
| **U5** | **Layar mati (Doze Android)** | Biarkan beberapa HP (termasuk koordinator) mati layar selama 10–30 menit | Apakah peran koordinator pindah dengan bersih, dan berapa lama sinkron kembali saat layar dibuka |
| **U6** | **Mode hotspot HP** | Matikan router, hubungkan 5–8 HP ke satu hotspot Android | Apakah penemuan otomatis dan pertukaran data bekerja di hotspot; apakah terjadi *client isolation* |
| **U7** | **Uji isolasi klien (negatif)** | Nyalakan fitur *AP/client isolation* di router | Apakah aplikasi mendeteksi dengan jujur, tidak macet, dan tetap mengizinkan penjualan tunai |
| **U8** | **Simpan transaksi tetap cepat** | Jalankan simpan transaksi tunai saat sinkron LAN aktif di latar belakang | Pastikan target rancangan bagian 3 tetap terjaga (`simpan p99 < 20 ms`, `cari barcode p99 < 5 ms`) |

---

## Bagian 3: Kriteria Lulus (Go / No-Go)

Rancangan **LAN tanpa hub (`RFC-0023`)** dinyatakan **LULUS** untuk dilanjutkan ke implementasi penuh hanya jika **semua** syarat berikut terpenuhi:

1. **TLA+:** seluruh 7 sifat keselamatan pada Bagian 1.2 lolos TLC tanpa pelanggaran.
2. **Penemuan otomatis (U1):** minimal 5 HP asli (target 8 HP pada uji penuh) saling menemukan dalam **≤ 15 detik** di router normal tanpa setelan IP manual. Jika mDNS terblokir, cadangan QR berhasil menyambung dalam **≤ 10 detik** per HP.
3. **Pemilihan & pindah koordinator (U2, U3):** tepat 1 koordinator terpilih otomatis; saat koordinator dimatikan mendadak, koordinator baru terpilih dalam **≤ 15 detik** tanpa ada perintah hilang atau tercatat ganda.
4. **Penjualan tunai tidak terblokir (U3, U4, U7, U8):** waktu simpan penjualan tunai tetap **p99 < 20 ms** dan **0 kegagalan** akibat koordinator mati, router dicabut, atau isolasi klien aktif.
5. **Pemulihan otomatis (U4):** setelah router hidup kembali, seluruh catatan dari semua HP menyatu identik (jumlah dan total rupiah sama persis) dalam **≤ 60 detik** untuk beban uji ratusan transaksi.
6. **Layar mati (U5):** tidak ada koordinator "hantu" yang membuat aksi berbatas macet selamanya; perpindahan atau pelepasan peran berjalan bersih.
7. **Hotspot (U6):** berjalan untuk minimal 5 HP, **atau** jika hotspot Android membatasi/mengisolasi klien, aplikasi mendeteksinya dengan pesan awam yang jelas tanpa macet.

---

## Bagian 4: Rencana Mundur (*Fallback*) ke Hub Bila Gagal

Jika setelah percobaan nyata di 5–8 HP asli **ada kriteria lulus penting yang gagal** (misalnya mayoritas router/hotspot toko murah memblokir mDNS + isolasi klien, atau Doze Android terlalu sering menjatuhkan koordinator sehingga aksi berbatas sering gagal):

1. **Berhenti sementara** dari jalur LAN peer-to-peer murni sebelum menghabiskan waktu memperbaiki quirk tak berujung di puluhan merek HP.
2. **Catat hasil ukur jujur** (merek HP, versi Android, tipe router, angka gagal) di dokumen ADR keputusan.
3. **Aktifkan jalur mundur — Hub Lokal Opsional:**
   - Satu perangkat tetap di toko (mini-PC / STB Linux ringan dengan SSD berpelindung mati listrik, atau satu perangkat khusus tetap menyala di charger) menjadi **hub lokal**.
   - Semua HP tetap menggunakan **format perintah yang sama persis** (`command_id`, `device_seq`, hash, tanda tangan Ed25519, enkripsi `harga_beli`/`harga_setor`), sehingga **kode `ata-core` dan server tidak perlu dibongkar**.
   - Hub **hanya** menjadi titik temu LAN dan antrean terpusat lokal (pilihan teknologi hub — server Rust kecil atau NATS sesuai rancangan lama — diputuskan lewat **RFC + ADR baru** saat itu).
   - **Aturan keamanan tidak berubah:** konfirmasi dari hub tetap **tidak** dianggap `durable_seq`; antrean HP hanya dibuang setelah `durable_seq` dari server.
4. **Jika LAN hanya gagal di sebagian toko** (misalnya toko pakai hotspot bermasalah): jalur **banyak kasir lewat server** tetap jalan penuh sehingga toko berinternet tetap bisa memakai banyak HP bersamaan.
