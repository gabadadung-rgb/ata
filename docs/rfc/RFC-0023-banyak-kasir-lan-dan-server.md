# RFC-0023: Arsitektur Banyak Kasir (Lokal Dulu: LAN + Bluetooth, Lalu Cloud)

- **Status:** **Disetujui** (2026-12-29, lihat `docs/adr/ADR-0039-banyak-kasir-lokal-dulu-tanpa-nats-raft.md`; `RFC-0019` s/d `RFC-0022` tetap **Usulan**)
- **Tanggal:** 2026-12-29
- **Acuan:** `docs/Rancangan_Ata_revisi.md` bagian 4, 5, 6, 7, 10, 13; `docs/Rancangan_Ata_teknis.md` bagian 1–2; `docs/rfc/RFC-0019-kebutuhan-sembako.md` (draf PR #61); `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md` (draf PR #61); `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md` (draf PR #61)
- **Pendamping:** `docs/rencana-pembuktian-banyak-kasir.md` (Disetujui — model TLA+ dan uji wajib 5–8 HP asli)

> **Perubahan arah dari rancangan lama dan draf awal RFC-0023:**
> - **Lokal dulu, baru cloud:** toko sasaran sering mati listrik dan hilang sinyal.
> - **Tanpa NATS di MVP** (diubah lewat ADR baru). Hub opsional menyusul bila uji lapangan membuktikan perlu.
> - **Tanpa Raft / koordinator LAN dan tanpa jatah offline di MVP** (dipindah ke **Pengembangan**).
> - **Bluetooth + LAN otomatis masuk MVP:** HP yang kebetulan mendapat sinyal meneruskan catatan HP lain ke server.

## 1. Masalah dan Arah Pemilik

MVP Ata ditargetkan siap dipakai operasional toko sungguhan yang **sering mati listrik dan hilang sinyal**. Toko sembako/grosir yang ramai bisa memiliki **lebih dari 5 HP kasir aktif bersamaan** (dirancang untuk **10 HP**, diuji **5–8 HP asli**).

Keputusan arah pemilik:
1. **Lokal dulu, baru cloud.** Kasir harus tetap bisa berjualan saat listrik padam, router mati, dan internet putus.
2. **Banyak kasir, retur (sebagian & beda hari), dan struk kertas masuk MVP.**
3. **Pengguna tidak memilih atau menyetel HP induk** maupun pengaturan sinkronisasi.
4. **HP bertukar catatan otomatis lewat LAN (router/hotspot) dan Bluetooth.**
5. **HP yang mendapat sinyal internet meneruskan catatan HP lain** ke server (tanda tangan dan enkripsi wajib).
6. **Tanpa Raft/koordinator LAN dan tanpa jatah offline di MVP** (keduanya dipindah ke tahap Pengembangan).
7. **Server menjadi wasit bila online.** Bila tidak tersambung ke server, aksi berbatas (**kasbon, retur, dan saldo agen**) memakai **PIN pemilik**, dan setiap bentrok ditandai secara jujur.
8. **Percobaan 5–8 HP asli** (router mati, tanpa sinyal, layar mati) **wajib lulus sebelum skema stok, kasbon, dan retur dikunci.**

## 2. Arsitektur MVP (Sederhana, Lokal Dulu)

### 2.1 Prinsip dasar
- **Semua HP setara.** Tidak ada HP induk permanen dan tidak ada koordinator Raft di MVP.
- **Catatan hanya bertambah (*append-only*).** Setiap transaksi/kejadian dibuat sekali oleh `ata-core` sebagai perintah bernomor `device_seq` (satu rantai per perangkat, opsi A1 di `RFC-0022`) dengan:
  - ID unik (`command_id`, UUIDv7),
  - nomor urut per perangkat (`device_seq`, mulai 1),
  - rantai hash BLAKE3 (`prev_hash`, `hash`),
  - tanda tangan perangkat (**Ed25519** atas hash perintah — wajib untuk estafet antar-HP).
- **Isi sensitif tetap terenkripsi.** Bidang `harga_beli` dan `harga_setor` dibungkus *envelope encryption* menuju kunci publik server (`RFC-0022`). HP lain hanya bertindak sebagai **kurir buta (*blind relay*)** — tidak pernah bisa membaca isinya.
- **Penggabungan idempoten dan bebas urutan.** Catatan yang sama boleh datang berkali-kali atau lewat jalur berbeda (Bluetooth, lalu LAN, lalu langsung ke server); hasilnya tetap satu dan sama.
- **Stok dihitung dari mutasi**, bukan dengan menimpa angka stok akhir.

### 2.2 Cara kerja tiga jalur (Bluetooth, LAN, dan Server)

| Jalur | Peran di MVP | Jaminan data |
|---|---|---|
| **HP masing-masing** | Menyimpan transaksi sendiri di SQLite lokal terenkripsi. Penjualan tunai biasa **tidak menunggu** HP lain maupun server | Aman sementara di HP itu (bisa hilang bila HP rusak sebelum sampai ke server) |
| **Bluetooth & LAN (router/hotspot)** | Otomatis saling menemukan dan menukar catatan terbaru antar-HP, termasuk saat **router mati** (via Bluetooth). Juga menjadi jalur estafet menuju HP yang sedang mendapat sinyal | Mempercepat visibilitas antar-kasir. **Salinan di HP lain belum dihitung aman** |
| **Server pusat (lewat HP yang dapat sinyal)** | Menerima catatan langsung maupun **titipan dari HP lain** (verifikasi tanda tangan Ed25519), menjadi wasit resmi, membuat jurnal akuntansi (`4B`), laporan, dan memberi `durable_seq` | Antrean di HP **hanya boleh dibuang** jika `device_seq <= durable_seq` dari server |

### 2.3 Aturan aksi berbatas tanpa Raft dan tanpa jatah offline
- **Penjualan tunai biasa:** selalu jalan bebas, kapan saja, tanpa menunggu internet maupun HP lain.
- **Server online (HP tersambung ke server):** server menjadi **wasit tunggal** yang memeriksa batas kasbon, sisa jumlah retur, dan saldo agen sebelum disetujui otomatis (sesuai mode di `RFC-0019`: Mode Ketat tetap bawaan awal).
- **Offline / tidak tersambung ke server:**
  - **Kasbon, retur, dan saldo agen** tidak dijalankan bebas tanpa izin. Dua tingkat persetujuan offline (disetujui `ADR-0039`):
    1. **PIN pemilik** (tanpa batas tambahan dari sistem, tetap tercatat di log audit dan ditandai bila nanti bentrok di server).
    2. **PIN supervisor dengan batas nominal yang diatur pemilik** *(disetujui `ADR-0039`: **aktif sebagai fitur, bawaan `Rp 0`** / mati sampai pemilik menaikkannya; berlaku per transaksi dan/atau per shift)*. Bila nominal **di atas batas**, aplikasi tetap **wajib meminta PIN pemilik**.
  - Layar selalu menampilkan peringatan jelas: *"Tidak terhubung ke server. Data sisa utang/retur/saldo mungkin belum terbaru."*
  - Tidak ada jatah offline otomatis di MVP.
  - Jika nanti saat data masuk ke server ternyata terjadi **bentrok** (misalnya kasbon menembus batas, saldo agen minus, atau retur dobel), server **tidak menghapus transaksi uang nyata** — server mencatat faktanya secara jujur dan membuat **peringatan/tugas periksa** bagi pemilik.
  - **Risiko jujur PIN supervisor offline:**
    - *Akumulasi lintas HP:* saat offline, dua HP berbeda bisa sama-sama memakai batas supervisor pada pelanggan/struk yang sama sehingga totalnya menembus batas nominal yang diinginkan pemilik.
    - *Pencabutan terlambat:* jika pemilik mencabut hak supervisor atau menurunkan batas di server, perubahan baru berlaku setelah HP itu menerima pembaruan (langsung atau lewat estafet HP lain).
    - *Kebocoran/tebak PIN:* PIN pendek yang sering diketik di layar kasir mudah dilihat orang lain; batas percobaan dan enkripsi database lokal tetap wajib (`Rancangan_Ata_revisi.md` bagian 8).
    - *Mitigasi:* batas nominal supervisor disimpan terpisah dan hanya dapat diubah pemilik saat online; semua persetujuan supervisor offline wajib tercatat (`approved_by`) dan masuk daftar tinjauan pemilik setelah sinkron.

## 3. Jawaban 7 Pertanyaan Wajib (Disesuaikan dengan MVP Tanpa Raft)

### 3.1 Dua wewenang (server vs LAN)
- **Di MVP:** masalah dua wewenang **dihindari sepenuhnya** karena **tidak ada koordinator LAN dan tidak ada jatah offline**. Satu-satunya wewenang otomatis adalah **server saat online**. Saat offline, semua aksi berbatas lewat **PIN pemilik** (dan bentrok ditandai di server).
- **Di Pengembangan (bila jatah offline/Raft kelak diaktifkan):** pencegahan dua wewenang memakai *quota lease* dengan nomor generasi monotonik (`lease_epoch`) dari server.

### 3.2 HP hilang atau rusak, pencabutan, dan risiko jam HP salah
- **Pencabutan:** pemilik menandai perangkat sebagai `lost`/`revoked` di server (`ADR-0017`). Server menaikkan `roster_version` pada `store_device_roster` bertanda tangan server.
- **Penyebaran pencabutan lewat estafet:** begitu **satu saja** HP di toko mendapat `store_device_roster` terbaru dari server, ia otomatis menyebarkannya ke HP lain lewat **LAN dan Bluetooth**. HP yang dicabut langsung ditolak oleh HP lain.
- **Data belum terkirim:** transaksi yang belum pernah sampai ke server (baik langsung maupun lewat estafet HP lain) bisa hilang jika HP rusak/hilang. Karena itu, layar Jual selalu jujur menampilkan jumlah catatan yang belum aman (`> durable_seq`).
- **Risiko jam HP salah:** MVP tidak memakai jatah offline berbasis waktu lokal. Server tetap memakai waktu kedatangan (`recorded_at`) dan `business_date` shift, bukan mempercayai jam HP.

### 3.3 Anggota kuorum (HP dibawa pulang atau mati)
- **Di MVP:** **tidak ada kuorum dan tidak ada pemilihan koordinator Raft**, sehingga HP yang dibawa pulang, mati daya, atau keluar jangkauan **tidak pernah** membuat toko kehilangan fungsi.
- **Di Pengembangan:** jika kelak koordinator otomatis ditambahkan, mekanisme pemisahan *registered devices* vs *active voters* wajib dimodelkan di TLA+ terlebih dulu.

### 3.4 Aturan retur dari HP lain dan mencegah retur dobel
1. Retur memakai perintah *append-only* **`SALE_RETURN = 8`** yang merujuk `(original_sale_id, original_line_no)`, `qty_return_milli`, nominal, `refund_cash_source` (shift aktif atau `Kas Toko / Bank` untuk beda hari), alasan, dan `approved_by`. Struk asal **tidak pernah diubah**.
2. Batas jumlah: `sum(qty_return_milli) <= qty_beli_milli`; jendela retur mengikuti `Rancangan_Ata_revisi.md` bagian 7 (usulan 30 hari, maks 90 hari).
3. **Saat tersambung ke server:** server memeriksa apakah struk/baris itu sudah pernah diretur (oleh HP mana pun) sebelum menyetujui.
4. **Saat offline / tidak tersambung ke server:** retur dari HP lain **wajib memakai PIN pemilik** disertai peringatan besar: *"Tidak terhubung ke server. Pastikan struk ini belum pernah diretur di HP lain."*
5. **Jika tetap terjadi retur dobel** (akibat override PIN saat offline): server tetap menyimpan fakta uang keluar agar laci cocok, lalu membuat **peringatan/tugas periksa Kritis** untuk pemilik.

### 3.5 Autentikasi antar-HP, enkripsi LAN/Bluetooth, dan pencabutan
1. Setiap HP memiliki kunci **Ed25519** yang terdaftar di server (`ADR-0017`).
2. Server menerbitkan **`store_device_roster`** bertanda tangan server (`device_id`, `device_code`, `public_key`, `status`, `roster_version`). HP hanya bertukar catatan dengan perangkat di roster untuk `tenant_id` dan `store_id` yang sama dan berstatus `active`.
3. **Enkripsi saluran:** koneksi antar-HP di LAN/Bluetooth dienkripsi ujung-ke-ujung dengan otentikasi kunci publik Ed25519. **Setiap perintah** juga membawa tanda tangan Ed25519 pengirim asli, sehingga **HP perantara (yang meneruskan ke server)** tidak bisa mengubah isi maupun memalsukan identitas HP pengirim.
4. **Enkripsi data sensitif:** `harga_beli` dan `harga_setor` tetap berbentuk *ciphertext* ke kunci publik server (`RFC-0022`). HP perantara maupun HP kasir lain tidak pernah bisa mendekripsinya.
5. **Estafet ke server:** endpoint terima perintah server menerima catatan milik `device_id` asal yang dikirim oleh `device_id` perantara (validasi tanda tangan perangkat asal + rantai hash `device_seq` tetap utuh). **`durable_seq` dikembalikan khusus untuk masing-masing `device_id` asal.**

### 3.6 Jaringan: isolasi klien, Wi-Fi tanpa internet, router mati, layar mati, penemuan otomatis & QR
- **Router mati / mati listrik:** HP otomatis beralih bertukar catatan lewat **Bluetooth** (atau hotspot HP cadangan bila dinyalakan).
- **Isolasi klien (*AP/client isolation*):** jika Wi-Fi router/hotspot memblokir koneksi antar-HP, aplikasi mendeteksi dengan jujur tanpa macet, tetap bisa bertukar lewat **Bluetooth**, dan tetap jualan tunai normal.
- **Wi-Fi tanpa internet:** klien LAN di Android mengikat socket ke jaringan Wi-Fi lokal (`Network`) agar Android tidak mengabaikan Wi-Fi tanpa internet.
- **Layar mati (Doze Android):** proses latar belakang bisa ditidurkan oleh Android. Aplikasi memprioritaskan sinkron saat layar aktif (`foreground`) dan mengevaluasi *foreground service* ringan (hanya bila lolos uji baterai/stabilitas di 5–8 HP asli).
- **Penemuan otomatis & cadangan QR:** penemuan otomatis lewat mDNS/NSD (LAN) dan iklan/pindai Bluetooth tanpa setelan IP. Cadangan **"Sambung via QR"** disediakan jika router/HP memblokir penemuan otomatis.

### 3.7 Version vector `device_seq` dibanding Merkle bucket
- **MVP memakai Version Vector `device_seq`** (`map<device_id, contiguous_seq>`): ukuran < 500 byte untuk 10 HP, sangat sederhana, cocok langsung dengan rantai satu urutan per perangkat (opsi A1 `RFC-0022`), dan langsung menemukan celah nomor (`GAP`).
- **Merkle bucket** ditunda ke **Pengembangan** untuk skala sangat besar atau audit arsip lintas bulan/cabang.

## 4. Perbandingan Pilihan Library / API Bluetooth & Wi-Fi Android (**Jangan Tambah Dulu**)

Seluruh pilihan di bawah ini dibandingkan untuk kebutuhan MVP (**LAN router/hotspot + Bluetooth otomatis, 5–8 HP asli**). **Belum ada library yang ditambahkan ke repo** — pilihan akhir diputuskan lewat **ADR** setelah uji lapangan `4M.1`.

| Opsi | Jalur yang didukung | Butuh Google Play Services? | Library baru? | Kelebihan | Kekurangan / Risiko |
|---|---|---|---|---|---|
| **Android NSD (mDNS) + Socket LAN** *(bawaan OS)* | Wi-Fi LAN (router/hotspot) | Tidak | **Tidak (0 library)** | Cepat, lintas merek, kontrol penuh enkripsi & roster kita sendiri | Tidak jalan saat router mati; rawan terblokir *client isolation* & multicast di router murah |
| **Android Bluetooth Classic (RFCOMM)** *(bawaan OS)* | Bluetooth antar-HP (tanpa router) | Tidak | **Tidak (0 library)** | Jalan saat **router/listrik mati**; cocok untuk *stream* paket catatan | Izin runtime Bluetooth Android 12+; perilaku *pairing*/batas koneksi serentak berbeda antar-merek HP |
| **Android Bluetooth LE (BLE)** *(bawaan OS)* | Penemuan & pesan kecil antar-HP | Tidak | **Tidak (0 library)** | Sangat hemat daya; jalan saat router mati; ramah iOS masa depan | Kecepatan kecil & batas MTU/fragmentasi; lebih rumit untuk transfer ratusan catatan |
| **Android Wi-Fi Direct (`WifiP2pManager`)** *(bawaan OS)* | Wi-Fi P2P tanpa router | Tidak | **Tidak (0 library)** | Kecepatan tinggi tanpa router | Hanya Android; negosiasi grup sering rewel/butuh dialog pengguna di banyak merek; boros baterai |
| **Google Nearby Connections** (`play-services-nearby`) | Gabungan Bluetooth + BLE + Wi-Fi otomatis | **Ya** (tidak jalan di HP tanpa GMS) | **Ya** (dependensi Google Play Services) | Menyembunyikan kerumitan pindah Bluetooth/Wi-Fi di banyak HP | Bergantung pada layanan Google; dukungan iOS terbatas hanya Wi-Fi LAN; estafet *multi-hop* tetap harus kita bangun sendiri |

*Saran awal untuk diuji di `4M.1` (bukan keputusan akhir):* bandingkan langsung **gabungan bawaan OS (`NSD/Socket LAN` + `Bluetooth Classic/BLE`)** vs **`Google Nearby Connections`** pada 5–8 HP asli (termasuk HP murah dan kondisi router mati/layar mati). Pilih yang paling stabil di toko nyata lewat ADR.

## 5. Gerbang Wajib Sebelum Skema Dikunci & ADR yang Dibutuhkan

1. **Gerbang wajib:** sesuai arah pemilik, **`RFC-0023` disetujui + percobaan fisik 5–8 HP asli** (memakai **purwarupa buangan di luar repo utama**, **data palsu**, dan **server tiruan penerima titipan**) **wajib lulus terlebih dahulu sebelum skema stok, kasbon, dan retur dikunci.**
2. **ADR yang dibutuhkan setelah disetujui & uji `4M.1` lulus:**
   - ADR: **Keluarkan NATS, Raft/koordinator LAN, dan jatah offline dari MVP** (lokal dulu: LAN + Bluetooth + estafet).
   - ADR: **Format tanda tangan Ed25519 per perintah, estafet antar-HP di server, dan `store_device_roster`.**
   - ADR: **Pilihan API/library Bluetooth & Wi-Fi Android** (hasil perbandingan uji `4M.1`).
   - ADR: **Aturan retur lintas HP, bentrok kasbon/saldo agen saat offline, dan batas nominal PIN supervisor offline.**

## 6. Keputusan Pemilik (Disetujui 2026-12-29, `ADR-0039`)

1. **PIN supervisor offline:** **aktif sebagai fitur** dengan nilai **bawaan `Rp 0`** (mati sampai pemilik menaikkannya); di atas batas wajib PIN pemilik.
2. **Kandidat Bluetooth/Wi-Fi untuk uji `4M.1`:** bandingkan **bawaan Android** (`NSD/Socket LAN` + `Bluetooth Classic/BLE`) dengan **`Google Nearby Connections`** pada purwarupa buangan di luar repo utama.
3. **NATS, Raft, dan jatah offline:** **keluar dari MVP**, dipindah ke **Pengembangan**.
