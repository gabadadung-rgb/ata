# RFC-0023: Arsitektur Banyak Kasir (LAN Tanpa Hub + Server)

- **Status:** Usulan (belum disetujui pemilik; **jangan menulis kode** sebelum disetujui)
- **Tanggal:** 2026-12-29
- **Acuan:** `docs/Rancangan_Ata_revisi.md` bagian 4, 5, 6, 7, 10, 13; `docs/Rancangan_Ata_teknis.md` bagian 1–2; `docs/rfc/RFC-0019-kebutuhan-sembako.md` (draf PR #61); `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md` (draf PR #61); `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md` (draf PR #61)
- **Pendamping:** `docs/rencana-pembuktian-banyak-kasir.md` (model TLA+ dan rencana percobaan 5–8 HP asli)

> **Catatan penting:** Dokumen ini **mengusulkan perubahan arah** terhadap `docs/Rancangan_Ata_revisi.md` bagian 4 dan 6 yang sebelumnya menaruh **NATS di hub toko** untuk multi-kasir. Jika pemilik menyetujui, perubahan NATS dan hub opsional wajib dicatat dalam **ADR baru**.

## 1. Masalah dan Arah Pemilik

MVP Ata ditargetkan siap dipakai operasional toko sungguhan, bukan sekadar contoh. Toko sembako dan grosir yang ramai bisa memiliki **lebih dari 5 HP kasir aktif bersamaan** (dirancang untuk **10 HP**, diuji dengan **8 HP**).

Keputusan arah pemilik:
1. **Banyak kasir masuk MVP**, bersama retur (sebagian dan beda hari) dan cetak struk kertas.
2. **Pengguna tidak memilih atau menyetel HP induk** maupun pengaturan sinkronisasi.
3. HP terhubung lewat **jaringan lokal yang sama** (router toko, hotspot HP, atau LAN).
4. **NATS tidak dipakai di MVP.** Hub opsional baru menyusul bila hasil uji lapangan membuktikan perlu.
5. **DTN / titip kirim lewat Bluetooth** masuk tahap **Pengembangan**, tetapi format data disiapkan sejak sekarang agar tidak perlu dibongkar.

## 2. Arsitektur yang Diusulkan

### 2.1 Prinsip dasar
- **Semua HP setara (tidak ada HP induk permanen).** Tiap HP menyimpan seluruh transaksinya sendiri di SQLite lokal terenkripsi dan tetap bisa berjualan sendirian saat putus jaringan.
- **Catatan hanya bertambah (*append-only*).** Setiap kejadian dibuat sekali oleh `ata-core` sebagai perintah bernomor `device_seq` (satu rantai per perangkat, opsi A1 di `RFC-0022`), dengan:
  - ID unik (`command_id`, UUIDv7),
  - nomor urut per perangkat (`device_seq`, mulai 1),
  - rantai hash BLAKE3 (`prev_hash`, `hash`),
  - tanda tangan perangkat (**Ed25519** atas hash perintah, **tambahan format** untuk pertukaran antar-HP/DTN di masa depan).
- **Isi sensitif tetap terenkripsi.** Bidang `harga_beli` dan `harga_setor` dibungkus *envelope encryption* menuju kunci publik server (`RFC-0022`). HP lain hanya meneruskan *ciphertext* tanpa pernah bisa membacanya.
- **Penggabungan idempoten dan bebas urutan.** Menerima catatan yang sama berkali-kali atau dari jalur berbeda (LAN lalu server, atau lewat dua HP perantara) selalu menghasilkan keadaan yang sama.
- **Stok dihitung dari mutasi**, bukan dengan menimpa angka stok akhir. Mutasi penjualan, penerimaan, retur, opname, dan *void* selalu berupa catatan tambah-baru.

### 2.2 Tiga lapis peran: HP kasir, LAN, dan Server

| Lapisan | Peran | Jaminan data |
|---|---|---|
| **HP masing-masing** | Mencatat transaksi lokal; penjualan tunai biasa **tidak menunggu** koordinator LAN maupun server | Aman sementara di HP itu sendiri (bisa hilang jika HP rusak sebelum terkirim ke server) |
| **LAN (antar-HP satu jaringan)** | Saling bertukar catatan terbaru secara otomatis; **satu HP otomatis dipilih menjadi koordinator** memakai algoritma konsensus teruji (misalnya **Raft**) khusus untuk **aksi berbatas**: kasbon, stok langka, saldo agen, dan retur | Mempercepat sinkron lokal dan menjaga aksi berbatas saat internet mati. **Salinan di HP lain belum dihitung aman** |
| **Server pusat** | Menyimpan catatan resmi, membuat jurnal akuntansi (`4B`), laporan, dan memberi nilai `durable_seq` | Antrean kirim di HP **hanya boleh dibuang** jika `device_seq <= durable_seq` dari server |

> **Persiapan DTN / Bluetooth (Pengembangan):** karena setiap perintah sudah membawa `tenant_id`, `store_id`, `device_id`, `device_seq`, `command_id`, `hash`, tanda tangan Ed25519, dan isi sensitif yang sudah terenkripsi, paket perintah dapat langsung dititipkan lewat Bluetooth atau USB di tahap Pengembangan tanpa membongkar format perintah.

## 3. Aturan Jatah Offline (*Offline Quota*)

- **Mode Ketat (`RFC-0019`) tetap menjadi bawaan awal** (misalnya setiap kasbon meminta PIN pemilik).
- **Jatah offline berlaku pada Mode Batas.**
- **Satu sumber wewenang:** jatah dipesan dari **satu sumber wewenang** saat HP masih tersambung (server saat online, atau koordinator LAN dari blok jatah yang sudah disewa dari server), **bukan** dihitung sendiri oleh tiap HP.
- **HP tanpa jatah (atau jatah habis/kedaluwarsa):** aksi berbatas tetap dapat dilanjutkan **hanya dengan PIN pemilik**, disertai peringatan jelas di layar: *"Data mungkin belum terbaru. Sisa utang/stok/saldo bisa berubah setelah tersambung."*
- **Penjualan tunai biasa** tidak pernah memakai jatah dan tidak pernah menunggu koordinator.

## 4. Jawaban 7 Pertanyaan Wajib

### 4.1 Dua wewenang: mencegah server dan koordinator LAN (atau dua kelompok LAN) memberi jatah dari sisa yang sama

**Masalah:** Jika server dan koordinator LAN sama-sama merasa punya sisa utang/stok/saldo penuh (misalnya sisa kasbon pelanggan Rp 100.000), keduanya bisa memberi izin Rp 80.000 di tempat berbeda sehingga totalnya tembus Rp 160.000. Hal sama terjadi jika jaringan LAN terbelah menjadi dua kelompok.

**Solusi yang diusulkan — Sewa blok jatah (*quota lease*) dengan nomor generasi (`lease_epoch`):**
1. **Server adalah wewenang tertinggi.** Hanya server yang memiliki sisa global penuh.
2. **Blok jatah toko (sub-pool):** saat terhubung ke server, koordinator LAN memesan blok jatah dengan masa berlaku (`expires_at`) dan nomor generasi monotonik (`lease_epoch`).
   - Server **mengurangi sisa bebas** yang bisa dibagikan ke tempat lain sebesar blok yang disewa koordinator LAN.
   - Server hanya menerima/memperbarui jatah dengan `lease_epoch` yang lebih baru.
3. **Koordinator LAN membagi jatah ke HP** hanya dari blok yang masih berlaku dan sesuai `lease_epoch`-nya. Tiap HP mencatat `quota_lease_id`, `quota_epoch`, `amount_limit`, dan `expires_at`.
4. **Jika LAN terbelah menjadi dua kelompok:**
   - Hanya kelompok yang memenuhi **kuorum mayoritas** (lihat 4.3) yang boleh mempertahankan/memilih koordinator dan menerbitkan pembagian jatah **baru** dari sisa blok yang belum dibagikan.
   - Kelompok minoritas **tidak boleh** memilih koordinator baru dan tidak boleh membagikan jatah baru. HP di kelompok minoritas hanya boleh memakai jatah yang **sudah dipegangnya** sebelum putus, atau memakai PIN pemilik.
5. **Jika salah satu HP di kelompok minoritas sempat punya internet langsung ke server** (misalnya paket data seluler): server tetap **tidak boleh** membagikan ulang blok jatah yang masih terkunci pada `lease_epoch` aktif milik kelompok LAN sampai masa sewa berakhir atau pemilik membuka kunci manual (dengan peringatan risiko lewat batas).

*Aturan keselamatan:* lebih baik satu HP meminta PIN pemilik saat jaringan aneh daripada dua wewenang diam-diam meloloskan jatah ganda.

### 4.2 HP hilang atau rusak yang masih memegang jatah: masa berlaku, pencabutan, dan risiko jam HP salah

1. **Masa berlaku pendek (*TTL*):** setiap jatah offline wajib punya batas waktu pakai (usulan awal: **akhir shift berjalan atau maksimal 12 jam** sejak diterbitkan; nilai pasti dikunci sesudah uji lapangan). Jatah tidak boleh berlaku selamanya.
2. **Pencabutan oleh pemilik:** saat HP hilang/rusak, pemilik menandai perangkat itu sebagai `lost`/`revoked` di server (`ADR-0017`).
   - Jatah yang dipegang HP hilang **tidak otomatis dibagikan ulang** ke HP lain sebelum masa berlakunya habis — selaras dengan `docs/Rancangan_Ata_revisi.md` bagian 5.1 (*"Kuota milik perangkat yang belum tersambung tidak boleh dibagikan ulang"*).
   - Jika toko sangat mendesak, pemilik dapat melakukan **pemulihan jatah manual** (dengan konfirmasi peringatan eksplisit bahwa transaksi dari HP hilang bisa menembus batas jika HP itu ternyata masih aktif offline).
3. **Risiko jam HP yang salah atau dimundurkan:**
   - HP kasir bisa memiliki jam yang melenceng atau diubah pengguna. Karena itu, **jam HP (`System.currentTimeMillis`) tidak boleh dipakai sendirian** untuk memutuskan apakah jatah masih berlaku.
   - Setiap kali HP menerima jatah dari server atau koordinator LAN, HP menyimpan:
     - `issued_at_ref` (waktu dari pemberi wewenang),
     - `monotonic_at_issue` (jam monotonik perangkat seperti `SystemClock.elapsedRealtime()` yang tidak ikut berubah saat pengguna menggeser jam layar).
   - Pengecekan kedaluwarsa memakai `monotonic_now - monotonic_at_issue`. Jika HP **restart** (jam monotonik reset ke 0) atau terdeteksi jam sistem **mundur** dibanding waktu referensi terakhir: jatah dianggap **tidak pasti / perlu konfirmasi** (wajib tersambung ulang ke server/koordinator, atau memakai PIN pemilik).
   - Server tetap memvalidasi seluruh perintah berdasarkan waktu kedatangan (`recorded_at`) dan `lease_epoch`, bukan mempercayai jam HP.

### 4.3 Anggota kuorum: HP yang dibawa pulang atau mati tidak boleh membuat toko kehilangan koordinator

**Masalah:** Dalam Raft klasik, jika 8 HP terdaftar dan 4 HP dibawa pulang/mati, 4 HP yang tersisa **gagal mencapai mayoritas (5 dari 8)** sehingga toko kehilangan koordinator.

**Solusi yang diusulkan — Pisahkan daftar perangkat terdaftar dan anggota kuorum aktif:**
1. **Perangkat terdaftar (`store_device_roster`):** seluruh HP yang sah di toko (bisa 10 HP, termasuk HP cadangan atau HP pemilik yang sering dibawa keluar).
2. **Anggota kuorum aktif (*voting group*):** hanya HP yang **tergabung di kelompok LAN saat ini** dan berstatus `active` di roster.
   - Saat **tutup kasir / keluar sopan**, HP mengirim pesan *leave* agar kelompok segera mengecilkan kuorum secara bersih.
   - **Saat ada HP mati mendadak atau dibawa pulang tanpa *leave*:**
     - Kelompok tetap bertahan selama masih ada mayoritas dari anggota yang terakhir disepakati (`floor(N/2) + 1`).
     - Untuk kasus ekstrem (misalnya 6 dari 8 HP dibawa pulang/mati sehingga tersisa 2 HP di toko), **tidak boleh** ada perubahan kuorum diam-diam dari kelompok kecil (karena itu bisa memicu dua koordinator saat router bermasalah).
     - **Jalan keluar yang aman dan tanpa setelan pengguna:**
       1. Jika salah satu HP yang tersisa punya **internet ke server**, server menerbitkan **`lease_epoch` baru** untuk kelompok baru yang hanya berisi HP-HP yang sedang aktif terlihat oleh server (HP lama yang tidak merespons dibiarkan memakai aturan jatah kedaluwarsa 4.2).
       2. Jika **internet juga mati total** dan kuorum hilang, toko **tetap bisa jualan tunai normal**. Aksi berbatas tetap jalan memakai jatah yang sudah dipegang masing-masing HP, atau PIN pemilik bila jatah habis.
3. **Catatan batas:** angka minimum/maksimum ukuran kelompok kuorum (misalnya selalu 3–5 *voter* saat banyak HP hadir, sisanya *learner/non-voter* agar lalu lintas Raft ringan untuk 10 HP) akan dibuktikan di model TLA+ dan uji 8 HP asli (`docs/rencana-pembuktian-banyak-kasir.md`).

### 4.4 Aturan retur dari HP lain, termasuk mencegah retur dobel

**Keputusan pemilik:** retur sebagian dan beda hari masuk **MVP**.

1. **Bentuk data (selalu *append-only*):**
   - Retur memakai perintah baru (`SALE_RETURN = 8`, sudah dicadangkan di `perintah.proto`).
   - Wajib merujuk transaksi asal: `(original_sale_id, original_line_no)`, `qty_return_milli`, nominal pengembalian, `refund_cash_source` (shift aktif atau `Kas Toko / Bank` untuk beda hari/lintas shift), alasan, dan `approved_by` (supervisor/pemilik sesuai RBAC).
   - Transaksi penjualan asal **tidak pernah diubah**.
2. **Aturan batas jumlah:**
   - Total retur untuk satu baris asal tidak boleh melebihi jumlah yang dibeli: `sum(qty_return_milli) <= qty_beli_milli`.
   - Jendela retur mengikuti `docs/Rancangan_Ata_revisi.md` bagian 7 (usulan 30 hari, paling lama 90 hari; di luar itu perlu proses manual pemilik).
3. **Retur dari HP lain & mencegah retur dobel:**
   - **Kasus A — Tersambung ke server atau koordinator LAN berkuorum:** sebelum uang pengembalian keluar, HP memeriksa dan mendaftarkan **klaim retur** (`return_claim_key = (original_sale_id, original_line_no, return_id)`) pada wewenang aktif. Jika dua kasir di HP berbeda memproses struk yang sama bersamaan, hanya satu klaim yang lolos sesuai sisa `qty_beli_milli - qty_sudah_diretur_milli`.
   - **Kasus B — Offline sendirian / tidak terhubung ke koordinator:** HP lain **tidak bisa memastikan** apakah struk itu baru saja diretur di HP lain. Oleh karena itu:
     - Retur lintas-HP tanpa konfirmasi wewenang **diblokir dari jalur otomatis**.
     - Hanya boleh dilanjutkan dengan **PIN pemilik** disertai peringatan besar: *"HP tidak terhubung. Pastikan struk ini belum pernah diretur di HP lain."*
   - **Kasus C — Terjadi retur dobel akibat override PIN offline:** server **tidak membuang** catatan retur kedua (karena uang fisik sudah keluar dari laci). Server tetap mencatatnya secara jujur untuk kecocokan laci, lalu membuat **peringatan/tugas periksa Kritis** untuk pemilik agar tidak ada kerugian tersembunyi.
4. **Dampak akuntansi:** jurnal `sale_return` membalik penjualan, kas/piutang, serta persediaan/HPP secara proporsional sesuai `RFC-0020` dan `Rancangan_Ata_akuntansi.md` bagian 2 (dirinci sebelum `4B.2b`).

### 4.5 Autentikasi antar-HP, enkripsi di LAN, dan pencabutan perangkat

1. **Identitas perangkat:** setiap HP sudah memiliki kunci **Ed25519** yang terdaftar di server (`ADR-0017`).
2. **Daftar perangkat toko bertanda tangan server (`store_device_roster`):**
   - Server mengirim daftar perangkat aktif satu toko (`device_id`, `device_code`, `public_key`, `status`, `roster_version`) yang ditandatangani server (data turun `unduh.proto`).
   - HP hanya mau berbicara di LAN dengan HP yang ada di `store_device_roster` **untuk `tenant_id` dan `store_id` yang sama** dan berstatus `active`.
3. **Autentikasi & enkripsi jalur LAN:**
   - Komunikasi antar-HP wajib terenkripsi dan saling membuktikan kunci publik Ed25519 (misalnya **TLS 1.3 dua arah / mTLS** atau protokol *Noise*). Pemilihan library spesifik **belum diputuskan** — wajib melalui verifikasi Android dan ADR terpisah sebelum kode ditulis.
   - Setiap paket perintah tetap membawa tanda tangan Ed25519 pengirim asli, sehingga perangkat perantara di LAN tidak dapat mengubah isi maupun memalsukan identitas pengirim.
   - `harga_beli` dan `harga_setor` tetap berupa *ciphertext* menuju kunci publik server (`RFC-0022`). HP kasir lain tidak pernah bisa mendekripsinya.
4. **Pencabutan perangkat di LAN:**
   - Ketika pemilik mencabut perangkat (`revoked` / `lost`), server menaikkan `roster_version`.
   - Begitu **satu saja** HP di toko mendapat `store_device_roster` terbaru dari server, ia otomatis menyebarkan daftar bertanda tangan server tersebut ke seluruh rekan LAN-nya.
   - Semua HP yang melihat `roster_version` lebih baru langsung memutus koneksi dari perangkat yang dicabut dan menolak pesan barunya (sebelum semua HP sempat online ke server).
   - Catatan jujur: jika **seluruh** toko sedang offline total, pencabutan baru berlaku setelah minimal satu HP tersambung ke server.

### 4.6 Jaringan: isolasi klien, Wi-Fi tanpa internet, layar mati, penemuan otomatis & cadangan QR

| Kondisi jaringan | Risiko nyata di toko | Rancangan penanganan |
|---|---|---|
| **Isolasi klien (*AP/client isolation*)** | Router murah atau hotspot publik memblokir komunikasi langsung antar-HP walau satu Wi-Fi | Aplikasi mendeteksi kegagalan koneksi peer dengan batas waktu singkat, menampilkan peringatan bahasa awam (*"Jaringan Wi-Fi ini tidak mengizinkan HP saling terhubung"*), **tidak macet**, penjualan tunai tetap jalan, dan sinkron lewat server tetap berjalan jika ada internet |
| **Wi-Fi tanpa internet** | Android sering tidak merutekan lalu lintas ke Wi-Fi yang dianggap tidak punya internet | Lapisan jaringan LAN di Android mengikat socket secara eksplisit ke objek `Network` Wi-Fi lokal (bukan mengandalkan rute default internet) |
| **Layar mati / Doze mode Android** | Android menidurkan proses, memutus multicast, dan menjatuhkan socket | HP yang layarnya mati/masuk latar belakang **melepas peran koordinator** secara anggun (atau memicu pemilihan ulang cepat). Pertukaran LAN diutamakan saat layar aktif; opsi *foreground service* singkat selama shift buka akan diuji pada HP asli |
| **Penemuan otomatis** | Pengguna dilarang menyetel IP atau memilih HP induk | Memakai **mDNS / NSD (DNS-SD)** di LAN (`_ata-pos._tcp`) dengan identitas `store_id` yang disamarkan/hash agar tidak membocorkan nama toko, diikuti jabat tangan kriptografi `store_device_roster` |
| **Cadangan QR (bila multicast diblokir)** | Sebagian router/hotspot Android memblokir siaran mDNS | Sediakan tombol **"Sambung via QR"** yang menampilkan QR berisi alamat IP lokal, port, `device_id`, dan kode sesi sekali pakai; HP lain tinggal memindai tanpa mengetik IP |

### 4.7 Version vector `device_seq` dibanding Merkle bucket: mana yang dipakai dan kapan

| Aspek | Version Vector (`device_seq`) | Merkle Bucket (pohon hash rentang) |
|---|---|---|
| **Cara kerja** | Tiap HP mengirim peta `{device_id -> contiguous_seq}` terakhir yang sudah ia punya | Perintah dikelompokkan per rentang waktu/ID menjadi pohon hash; hanya cabang yang berbeda yang dibandingkan |
| **Ukuran pesan (10 HP)** | Sangat kecil (< 500 byte untuk 10 perangkat) | Lebih besar untuk data kecil dan lebih rumit |
| **Kompleksitas kode & bukti** | Sederhana, cocok langsung dengan rantai `device_seq` satu per perangkat (opsi A1 di `RFC-0022`) | Lebih rumit, rentan bug batas rentang/*bucket* |
| **Deteksi celah nomor (`GAP`)** | Langsung terlihat (`seq_penerima < seq_pengirim`) | Tidak langsung menunjukkan urutan nomor per perangkat |
| **Kapan lebih unggul** | Toko kecil–menengah (1–50 HP) | Ribuan perangkat, arsip sangat besar, atau sinkronisasi DTN lintas banyak hari tanpa koneksi |

**Keputusan yang diusulkan:**
- **MVP:** gunakan **Version Vector `device_seq`** untuk pertukaran LAN antar-HP (target 10 HP, uji 8 HP) dan pelacakan `GAP`.
- **Pengembangan / skala besar:** **Merkle bucket** ditunda dan baru dipertimbangkan bila dibutuhkan untuk DTN lintas cabang atau audit integritas arsip besar.

## 5. Ringkasan Dampak & Hal yang Harus Dikunci

1. **Perubahan terhadap rancangan lama:** `docs/Rancangan_Ata_revisi.md` bagian 4 dan 6 masih menyebut **NATS di hub toko** untuk multi-kasir. Usulan ini menggantinya dengan **LAN peer-to-peer + koordinator otomatis (tanpa NATS di MVP)**. Hub opsional baru ditambah bila uji lapangan gagal memenuhi kriteria (`docs/rencana-pembuktian-banyak-kasir.md`).
2. **Syarat sebelum mengunci skema:** sesuai arah pemilik, **RFC-0023 wajib disetujui pemilik sebelum skema stok, kasbon, dan retur dikunci** (dan sebelum kode multi-kasir ditulis).
3. **ADR yang dibutuhkan setelah disetujui:**
   - ADR: **Menghapus NATS dari MVP** (menggantikan sementara bagian 4 & 6 rancangan revisi).
   - ADR: **Format tanda tangan Ed25519 per perintah & `store_device_roster`**.
   - ADR: **Pemilihan library konsensus (Raft), transport LAN terenkripsi (TLS 1.3/Noise), dan penemuan mDNS/NSD** (setelah uji kelayakan Android & audit `cargo-deny`).
   - ADR: **Aturan TTL jatah offline & *grace period* HP hilang** (setelah hasil pembuktian).

## 6. Pertanyaan Terbuka untuk Pemilik

1. Apakah **batas waktu jatah offline (TTL)** awal **akhir shift / maksimal 12 jam** sudah cocok untuk operasional toko?
2. Untuk **retur lintas HP saat offline total**, apakah wajib **PIN pemilik** (usulan RFC ini) atau boleh supervisor?
3. Apakah daftar peran *voter* kuorum (misalnya maksimal 5 *voter* saat ada 8–10 HP agar lalu lintas ringan) cocok untuk dijadikan dasar model TLA+?
4. Apakah pemilik menyetujui **NATS dikeluarkan dari MVP** dan dicatat lewat ADR baru setelah tinjauan ini selesai?
