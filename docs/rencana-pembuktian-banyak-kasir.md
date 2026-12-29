# Rencana Pembuktian Banyak Kasir (Lokal Dulu: LAN + Bluetooth + Estafet)

- **Status:** **Disetujui** (2026-12-29, lihat `docs/adr/ADR-0039-banyak-kasir-lokal-dulu-tanpa-nats-raft.md`; urutan: **model TLA+ dulu**, lalu **lapor rencana purwarupa buangan** sebelum menulis kode purwarupa)
- **Tanggal:** 2026-12-29
- **Terkait:** `docs/rfc/RFC-0023-banyak-kasir-lan-dan-server.md` (Disetujui), `docs/ROADMAP.md`
- **Target arah pemilik:** lebih dari 5 HP kasir aktif bersamaan (**rancang untuk 10 HP, uji 5–8 HP asli**)

> **Gerbang wajib:** percobaan fisik **5–8 HP asli** (termasuk **router mati**, **tanpa sinyal**, dan **layar mati**) **wajib lulus sebelum skema stok, kasbon, dan retur dikunci.**

---

## Bagian 1: Model TLA+ (Pembuktian Logika MVP Tanpa Raft)

Berkas model baru (misalnya `tla/BanyakKasir.tla` dan `tla/BanyakKasir.cfg`) dibuat **setelah rencana ini disetujui**. Model lama `tla/Sinkronisasi.tla` tetap disimpan utuh.

### 1.1 Skenario wajib yang dimodelkan
1. **Estafet multi-jalur (Bluetooth + LAN + internet):** HP A tanpa sinyal mengirim catatan ke HP B lewat Bluetooth/LAN; HP B mendapat sinyal dan meneruskannya ke server; lalu catatan yang sama tiba lagi dari HP A secara langsung.
2. **Putus dan sambung jaringan (*partition & heal*):** router mati, sinyal putus-sambung, urutan pesan acak, duplikasi pengiriman.
3. **Kasbon, saldo agen, dan retur dobel saat offline:** dua HP offline memproses transaksi berbatas dengan PIN pemilik pada pelanggan/struk yang sama, lalu keduanya akhirnya sampai di server.
4. **HP hilang / dicabut:** satu HP dicabut di server (`roster_version` baru), satu HP lain menerima roster baru dan menyebarkannya ke rekan lewat LAN/Bluetooth.
5. **Keamanan buang antrean (`durable_seq`):** HP A tidak boleh membuang catatan hanya karena sudah diterima HP B atau HP C; hanya boleh dibuang setelah `durable_seq` dari server untuk `device_id` HP A sendiri.

### 1.2 Sifat keselamatan (*invariants*) yang wajib lolos TLC
| Nama sifat | Arti dalam bahasa awam |
|---|---|
| `NoDuplicateCommand` | Tidak ada perintah yang tercatat dua kali di server maupun di state gabungan HP, walau datang lewat banyak jalur |
| `NoLossBeforeServerDurable` | Catatan di HP tidak pernah dibuang sebelum server menjamin `device_seq <= durable_seq` untuk perangkat asalnya |
| `RelayCannotForgeOrTamper` | HP perantara yang mencoba mengubah isi catatan atau memalsukan pengirim selalu ditolak (tanda tangan Ed25519 + hash) |
| `ConflictAlwaysFlagged` | Jika kasbon lewat batas, saldo agen minus, atau retur dobel terjadi akibat offline + PIN pemilik, server tetap mencatat fakta uang nyata dan **wajib** menandai bentrok |
| `RevokedDeviceBlockedAfterRoster` | Setelah HP lain menerima `roster_version` baru bertanda tangan server, pesan baru dari HP yang dicabut ditolak |
| `EventuallyConverged` | Saat konektivitas pulih (langsung atau lewat estafet), semua HP aktif memiliki himpunan catatan yang sama |

*Catatan:* skenario **Raft/koordinator dan jatah offline** tidak dimodelkan di MVP karena dipindah ke tahap **Pengembangan**.

---

## Bagian 2: Percobaan Fisik 5–8 HP Asli (Wajib Sebelum Skema Dikunci)

> **Aturan isolasi `4M.1`:** percobaan wajib memakai **purwarupa buangan di luar repo utama** (folder/proyek terpisah yang tidak di-merge ke `ata`), seluruhnya dengan **data palsu** (bukan data toko asli), termasuk **server tiruan penerima titipan** untuk menguji penerimaan estafet dan balasan `durable_seq`. **Jangan** mengubah kode utama atau menambah library Bluetooth/Wi-Fi ke repo utama sebelum `RFC-0023` dan hasil uji ini disetujui pemilik.

### 2.1 Alat uji yang disiapkan
- **5–8 HP Android asli** (campuran HP murah dan menengah, versi Android berbeda).
- **1 router Wi-Fi toko biasa** (uji dengan internet, tanpa internet, dan **dimatikan/dicabut listrik**).
- **1 HP cadangan sebagai hotspot portabel.**
- **1 kartu seluler / sumber sinyal** hanya pada 1 HP untuk menguji peran **estafet ke server tiruan**.
- **1 laptop/komputer lokal atau server uji sementara** yang menjalankan **server tiruan penerima titipan**.
- **Catatan waktu dan persentase baterai** di tiap HP.

### 2.2 Skenario uji fisik wajib
| No | Skenario | Langkah singkat | Yang diukur / dibuktikan |
|---|---|---|---|
| **U1** | **Saling menemukan otomatis (LAN + Bluetooth)** | Nyalakan 5–8 HP tanpa setelan IP atau memilih HP induk | Waktu saling menemukan lewat LAN dan lewat Bluetooth; uji juga cadangan QR |
| **U2** | **Router mati / mati listrik singkat** | Cabut listrik router selama 10 menit saat 5–8 HP tetap melakukan penjualan tunai | Apakah HP otomatis bertukar catatan lewat **Bluetooth** meski tanpa router dan tanpa internet |
| **U3** | **Tanpa sinyal + 1 HP jadi kurir ke server tiruan** | Semua HP matikan data seluler kecuali 1 HP; buat transaksi data palsu di HP tanpa sinyal (termasuk bidang sensitif *ciphertext*) | Apakah catatan otomatis dititipkan ke HP bersinyal, diterima **server tiruan** dengan tanda tangan valid, *ciphertext* tidak terbaca di HP kurir, dan `durable_seq` kembali ke HP asal |
| **U4** | **Layar mati (Doze Android)** | Matikan layar sebagian atau seluruh HP selama 10–30 menit | Apakah catatan tetap tersambung ulang tanpa macet saat layar menyala lagi; catat apakah butuh *foreground service* ringan atau cukup *foreground* |
| **U5** | **Mode hotspot HP** | Hubungkan 5–8 HP ke 1 hotspot Android (tanpa router) | Apakah pertukaran catatan otomatis berjalan lewat hotspot (dan cek apakah ada *client isolation*) |
| **U6** | **Uji isolasi klien (negatif)** | Nyalakan *AP/client isolation* di router | Apakah aplikasi mendeteksi dengan jujur tanpa macet dan otomatis memanfaatkan jalur Bluetooth |
| **U7** | **Uji perbandingan kandidat library Android** | Bandingkan kandidat dari `RFC-0023` bagian 4 (bawaan OS `NSD + Bluetooth Classic/BLE` vs `Google Nearby Connections` di proyek purwarupa buangan terpisah) | Keberhasilan sambung, kecepatan, konsumsi baterai, perilaku lintas merek HP murah, dan tanpa syarat Play Services bila diperlukan |
| **U8** | **Target performa simpan tetap cepat** | Simpan transaksi tunai palsu sambil sinkron LAN/Bluetooth berjalan di latar belakang | `simpan p99 < 20 ms`, `cari barcode p99 < 5 ms`, **0 gagal bayar** |
| **U9** | **Listrik padam beberapa jam** | Matikan router dan internet selama **2–4 jam** sambil mencatat transaksi berkala di 5–8 HP (mode Bluetooth), lalu nyalakan kembali | Apakah pertukaran Bluetooth tetap stabil selama berjam-jam, dan seluruh catatan menyatu utuh saat router/internet kembali |
| **U10** | **Konsumsi baterai** | Catat persentase baterai semua HP di awal dan akhir sesi uji **2–4 jam** (layar campuran aktif/mati, LAN + Bluetooth aktif) | Persentase baterai terpakai per jam per HP (termasuk HP termurah) dibandingkan penggunaan normal |
| **U11** | **HP mati mendadak saat sinkron** | Paksa tutup aplikasi (`force stop`), mode pesawat mendadak, atau *restart* pada HP pengirim **dan** HP penerima tepat saat sedang mengirim/menerima catatan estafet | Tidak ada database rusak, tidak ada catatan setengah jadi/hilang/ganda, antrean tetap utuh sampai `durable_seq`, dan sinkron otomatis lanjut saat aplikasi dibuka lagi |
| **U12** | **Sambung Bluetooth tanpa *pairing* satu per satu** | Mulai dari HP yang **belum pernah dipasangkan** di Setelan Bluetooth Android; nyalakan purwarupa di 5–8 HP | Apakah HP saling menemukan dan bertukar catatan otomatis tanpa pengguna harus masuk Setelan Bluetooth untuk memasangkan (*pairing*) satu per satu |

---

## Bagian 3: Kriteria Lulus (Go / No-Go Sebelum Mengunci Skema)

Percobaan `4M.1` dinyatakan **LULUS** hanya jika **semua** syarat ini terpenuhi:
1. **TLA+:** seluruh 6 sifat keselamatan pada Bagian 1.2 lolos TLC tanpa pelanggaran.
2. **Penemuan otomatis (U1):** 5–8 HP saling menemukan otomatis tanpa setelan pengguna (**≤ 15 detik** lewat LAN normal; atau **≤ 30 detik** lewat Bluetooth saat router mati); cadangan QR berhasil **≤ 10 detik** per HP.
3. **Router mati singkat & listrik padam beberapa jam (U2, U9):** penjualan tunai tetap **0 kegagalan**, catatan menyebar antar-HP lewat Bluetooth selama **2–4 jam** tanpa macet, dan seluruh HP menyatu identik (**jumlah dan total rupiah sama persis**) dalam **≤ 60 detik** setelah router/internet kembali menyala.
4. **Estafet tanpa sinyal (U3):** catatan dari HP tanpa sinyal berhasil tiba di **server tiruan** lewat HP bersinyal tanpa data hilang, ganda, berubah, atau bocor (*ciphertext* utuh). Antrean HP asal hanya dibuang setelah menerima `durable_seq` dari server tiruan.
5. **Layar mati & pemulihan (U4, U5, U6):** tidak ada macet/hang; setelah layar menyala atau jaringan pulih, seluruh HP menyatu identik dalam **≤ 60 detik**.
6. **Konsumsi baterai (U10):** pemakaian baterai tambahan akibat LAN/Bluetooth latar **≤ 5% per jam** saat layar mati (dan terukur jujur per merek HP; jika melebihi batas pada HP termurah, mode hemat daya/interval wajib disesuaikan sebelum lulus).
7. **HP mati mendadak saat sinkron (U11):** **0 database rusak**, **0 catatan hilang/ganda**, dan pengiriman otomatis pulih dalam **≤ 30 detik** setelah aplikasi dibuka kembali dan terhubung.
8. **Bluetooth tanpa *pairing* manual (U12):** **minimal 5 HP asli** (target 8) berhasil saling menemukan dan bertukar catatan **tanpa memasangkan satu per satu di Setelan Bluetooth** (cukup memberi izin aplikasi sekali saat pertama kali dibuka).
9. **Performa kasir (U8):** waktu simpan penjualan tunai tetap **p99 < 20 ms**.
10. **Keputusan library (U7):** satu pilihan API/library Bluetooth & Wi-Fi Android dipilih berdasarkan bukti uji asli dan dicatat di **ADR baru**.

---

## Bagian 4: Rencana Mundur (*Fallback*) ke Hub Bila Gagal

Jika uji 5–8 HP asli menunjukkan Bluetooth/LAN antar-HP terlalu tidak stabil pada mayoritas merek HP murah toko (atau gagal U9–U12):
1. **Hentikan sementara** jalur P2P penuh sebelum menghabiskan waktu memperbaiki perilaku acak lintas merek HP.
2. **Catat hasil ukur jujur** (merek HP, versi Android, router, baterai, angka gagal) di ADR keputusan.
3. **Aktifkan jalur mundur — Hub Lokal Opsional:**
   - Satu perangkat tetap di toko (mini-PC/STB Linux ringan atau HP khusus yang selalu terpasang di charger) menjadi titik temu LAN.
   - Format perintah (`command_id`, `device_seq`, hash, tanda tangan Ed25519, *ciphertext*) **tidak perlu dibongkar**.
   - Konfirmasi dari hub tetap **tidak** dihitung `durable_seq`; antrean HP hanya dibuang setelah `durable_seq` dari server.
4. Jalur **banyak kasir lewat server** tetap jalan penuh untuk toko yang punya sinyal internet.
