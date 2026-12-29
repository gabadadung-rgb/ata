# RFC-0019: Kebutuhan Grosir Sembako dan Warung untuk MVP

- **Status:** **Disetujui** (2026-12-29 oleh pemilik proyek; jangan mulai kode fitur di PR dokumen ini)
- **Tanggal:** 2026-12-29
- **Terkait:** `docs/Rancangan_Ata_revisi.md` (bagian 5, 7, 8, 9, 10), `docs/Rancangan_Ata_akuntansi.md` (bagian 2 dan 4), tugas `4B`, `docs/rfc/RFC-0020-spek-coa-dan-jurnal-4b.md`, `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md`, `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md`

> **Pembaruan keputusan pemilik (2026-12-29):**
> 1. **Pembelian/terima barang dan batal transaksi (*void*) resmi masuk MVP** (menggeser sebagian item pilot pada rancangan awal; usulan perubahan `docs/ROADMAP.md` dirinci di `RFC-0021`).
> 2. **Harga beli boleh diinput offline di HP kasir**, dienkripsi ke kunci publik server sebelum disimpan. Kasir tidak boleh melihat harga beli maupun HPP, dan **server tidak pernah mengirim harga beli atau HPP ke HP** (batas perlindungan dijelaskan jujur di `RFC-0022`).
> 3. **Harga beli terlambat:** jurnal lama tidak pernah diubah; koreksi dilakukan lewat jurnal baru (*append-only*) untuk kasus stok masih ada, stok minus, modal belum pernah diisi, dan periode sudah ditutup (contoh angka di `RFC-0020`).
> 4. **Batal transaksi (*void* penjualan dan agen):** cukup dengan **persetujuan supervisor** (termasuk untuk *void* lintas shift, dengan **sumber kas pengembalian wajib dicatat**), dibuat sebagai transaksi baru (*reversal*), dan memakai **`SALE_VOID = 9`** (atau **`AGENT_VOID = 21`** untuk transaksi agen). Teks lama di bawah yang bertentangan telah diselaraskan ke keputusan ini; rincian offline-nya dijelaskan di `RFC-0022`.
> 5. **Usulan perubahan `docs/ROADMAP.md` dan daftar ADR yang dibutuhkan** ditulis di `RFC-0021`.
> 6. **Pembulatan:** mengikuti `crates/ata-core/src/uang.rs` (*setengah menjauhi nol*). **Antrean offline:** tidak dihapus sebelum `durable_seq`; pembatalan lewat perintah baru. **`device_seq`:** memakai A1 (satu rantai per perangkat). **Library enkripsi:** diputuskan cukup **`aws-lc-rs 1.20.0`** tanpa pustaka AEAD baru, sudah lolos uji bangun Android `aarch64-linux-android` di luar repo (lihat `ADR-0042`).
> 7. **Revisi keputusan pemilik 2026-12-29 (Disetujui 2026-12-29):** beberapa ukuran dus per barang; jual per biji/berat/nominal; harga grosir via popup (tidak pernah otomatis) + grup varian buatan pemilik; fitur **"Ubah Bentuk"** masuk MVP (sortir multi-hasil: modal dibagi menurut jumlah, pemilik boleh atur manual; batas susut bawaan toko, bisa diubah per barang); jatuh tempo & tahanan kasbon menunggak (PIN pemilik; supervisor tidak bisa membuka); pengingat kedaluwarsa (bawaan 30 hari per barang); opname dua tahap (karyawan hitung *blind count* per rak, pemilik setuju, tanggal buku = tanggal rak dihitung / `ADR-0038`); retur lengkap (`4130 Retur Penjualan`, ganti uang/tukar barang/potong kasbon, layak jual/rusak, titipan rusak penanggung rugi dipilih saat persetujuan, potong utang dulu); jadwal setoran titipan per penitip; tabel tarif agen & status `tertunda` (`2130 Kliring Transaksi Agen Tertunda`)/`berhasil` (akui `4220`)/`gagal + uang kembali` (daftar tertunda muncul sebelum tutup kasir); pengaturan cetak struk bawaan **`tanya`**, printer awal **58 mm Bluetooth**.

## Masalah
MVP ditujukan untuk grosir sembako dan warung eceran agar benar-benar siap dipakai penuh di operasional harian. Rancangan awal belum mencakup satuan bertingkat dan barang curah, harga per golongan pelanggan, kasbon, barang titip jual (konsinyasi), layanan agen (tarik tunai/e-wallet/pulsa-token), lokasi rak barang, pembatalan salah input, serta pemisahan yang tegas antara operasional warung, gaji/kasbon karyawan, pengeluaran sosial/non-operasional, pengambilan barang/uang pribadi pemilik (*prive*), dan pindah kas laci. Terima barang baru direncanakan di pilot dan pembayaran MVP baru tunai. Semua kebutuhan ini memengaruhi struktur data dan pembukuan, sehingga seluruh keputusannya dikunci sebelum `4B`.

## Keputusan yang disetujui

### A. Keputusan operasional & produk
1. Harga grosir hanya boleh diberikan oleh pemilik, atau staf yang diberi wewenang oleh pemilik lewat hak akses per peran (RBAC).
2. Pengaturan PIN kasbon mendukung dua mode: bawaan awal **Mode Ketat** (setiap kasbon memakai PIN pemilik) dan opsi **Mode Batas** (kasir berizin boleh memproses kasbon selama di dalam batas utang; PIN pemilik wajib bila melewati batas). Pemilik dapat mengganti mode kapan saja.
3. Cicilan melunasi utang kasbon paling lama dulu (FIFO).
4. Satu penjualan dapat dibayar dengan beberapa cara sekaligus (multipembayaran).
5. Metode QRIS, transfer, dan EDC disiapkan agar siap untuk integrasi penuh di tahap berikutnya, tetapi di MVP dicatat manual (`belum diverifikasi`) dengan kolom opsional biaya admin/MDR saat verifikasi bank. Pemilik memilih tiap metode dipakai atau tidak; bila dimatikan, menunya disembunyikan.
6. Ada batas utang per pelanggan.
7. Barang masuk dan harga beli diisi lewat layar khusus pemilik di HP, dan tetap bisa dicatat saat offline.
8. Pemilik dapat memakai satu HP untuk kasir sekaligus HP utamanya; pemisahan ada di tampilan menurut login dan RBAC, bukan menurut perangkat.
9. Kuantitas stok dan transaksi mendukung pecahan (*fixed-point*) untuk barang curah/timbangan serta pembelian berdasarkan nominal uang.
10. Penjualan tetap diperbolehkan saat stok nol atau minus (dengan peringatan) agar kasir tidak macet ketika barang sudah datang tetapi nota masuk belum diinput.
11. Terima barang mendukung status `Lunas — Kas Laci`, `Lunas — Kas Toko / Bank`, dan `Tempo (Belum Bayar)` sederhana (`Tandai Lunas` satu kali tanpa cicilan bertahap), serta mengizinkan harga beli `Rp 0` untuk barang bonus agen.
12. Barang titip jual (konsinyasi ringan) masuk MVP dengan stok terpisah dari aset persediaan toko, pencatatan `Utang Titipan` dan komisi saat terjual, pengembalian sisa tanpa kerugian toko, dan pembayaran setoran ke penitip.
13. Layanan agen (tarik tunai BRILink/e-wallet, transfer, top-up e-wallet, pulsa/token) masuk MVP dengan kantong `Saldo Agen / E-Wallet` terpisah agar dana pokok tidak mengotori omzet sembako dan saldo laci tetap akurat. Menu dapat dinyalakan atau dimatikan oleh pemilik.
14. Pencatatan `Beban Gaji & Upah` (gaji harian/uang makan) dan `Piutang Karyawan` (kasbon karyawan) terpisah dari beban operasional umum.
15. Arus kas dan pengambilan pemilik dipisah tegas menjadi `Beban Operasional`, `Beban Non-Operasional / Sosial` (misalnya sumbangan Agustusan), `Prive Barang`, `Prive Uang`, `Setor / Pindah Kas`, dan `Modal / Setoran Pemilik`.
16. Potongan/pembulatan nota, ubah harga per baris untuk tawar-menawar grosir (dengan izin RBAC), dan batal transaksi salah input (*void* dengan persetujuan supervisor) masuk MVP.
17. Ringkasan **nota penjualan** dan **kasbon** dapat dibagikan dalam format teks/gambar (misalnya ke WhatsApp) sebagai pendamping **cetak struk kertas** (printer termal masuk MVP sesuai pembaruan 2026-12-29), serta tersedia kolom opsional **lokasi penyimpanan barang (rak/gudang)** pada master barang.

### B. Keputusan teknis yang dikunci (prasyarat sebelum kode)
1. **Identitas sesi & antrean terenkripsi:** Permintaan sensitif pemilik ke server wajib membawa identitas perangkat sekaligus token sesi pemilik berumur pendek; antrean offline berisi `harga_beli` dan `harga_setor` dibungkus *envelope encryption* ke kunci publik server agar dapat dikirim oleh sinkronisasi latar belakang tanpa bisa dibaca sesi kasir (detail pada bagian 8.4).
2. **Representasi angka & pembulatan:** Kuantitas memakai integer `i64` berskala $10^{-3}$, uang dalam `i64` Rupiah penuh, HPP rata-rata berskala $10^{-4}$ Rupiah, dengan aturan pembulatan **setengah menjauhi nol (*half away from zero*)** yang identik dengan `crates/ata-core/src/uang.rs` dan server (detail pada bagian 8.1).
3. **Aturan *void* & transaksi campuran:** *Void* lintas shift tidak mengubah laporan laci shift lama; kasbon yang sudah teralokasi cicilan tidak boleh di-*void* langsung sebelum cicilannya dibatalkan; potongan nota pada transaksi campuran ditanggung penuh oleh toko tanpa mengurangi `Utang Titipan` (detail pada bagian 8.2).
4. **Tanggal jurnal penyesuaian menyusul:** Jurnal penyesuaian HPP atau *prive* barang yang tertunda diterbitkan pada tanggal kelengkapan harga beli (*append-only*, tidak mengubah buku periode terdahulu) dengan referensi ke transaksi asal (detail pada bagian 8.3).

## Spesifikasi kebutuhan

### 1. Satuan bertingkat, barang curah, dan fitur "Ubah Bentuk"
- Tiap barang punya satu satuan dasar (misalnya biji, gram, atau mililiter) dan satuan lain dengan isi tetap. **Isi per dus berbeda tiap barang** (`6`, `12`, `24`, `48`, atau lebih; mis. `1 dus = 40 biji`, `1 karung = 50.000 gram`), dan **satu barang boleh punya beberapa ukuran dus** sekaligus (mis. `dus kecil = 12 biji` dan `dus besar = 48 biji`).
- Kasir bisa menjual **per biji** (mis. sosis), **per berat** (curah/pecahan, mis. `0,25 kg`, `0,5 kg`, `1,5 kg`), maupun **per nominal uang** (mis. *"beli gula Rp 5.000"* -> sistem menghitung kuantitas dari harga satuan dan mengunci total baris tepat Rp 5.000).
- Kuantitas disimpan dalam format *fixed-point* (bagian 8.1) agar bebas galat pembulatan *floating-point*.
- Barcode dan harga jual bisa berbeda per satuan (termasuk tiap ukuran dus).
- Stok dan HPP selalu dihitung dalam satuan dasar.
- Struk menyimpan satuan, isi konversi, dan harga saat transaksi, sehingga perubahan isi atau harga di kemudian hari tidak mengubah riwayat.
- Barang wadah berulang (gas LPG, galon air) di MVP ditangani sebagai SKU terpisah (misalnya `Isi Gas 3kg` dan `Tabung Gas 3kg`).
- **Fitur "Ubah Bentuk" (masuk MVP):** untuk mengubah satu barang menjadi bentuk lain yang presisi — misalnya **pecah karung** (1 karung beras 50 kg → kemasan 1 kg / 5 kg) atau **sortir telur** (telur curah/kg → butir per kualitas).
  - Perhitungan memakai integer *fixed-point* (`i64`/`i128`, pembulatan setengah menjauhi nol, bagian 8.1).
  - **Modal (HPP) ikut pindah** dari barang asal ke barang hasil. Untuk **sortir multi-hasil** (>1 kualitas/SKU), modal dibagi **menurut jumlah**, dan **pemilik boleh mengatur manual**.
  - **Susut dicatat terpisah** sebagai kerugian (`Beban Susut / Kerugian Stok`, `5230`).
  - **Susut di atas batas wajar perlu persetujuan pemilik** (disetujui). **Batas susut:** memakai **bawaan toko**, dan **bisa diubah per barang**.

### 2. Harga eceran, grosir (popup + grup varian), tawar-menawar, dan potongan nota
- Pelanggan member punya golongan harga (bawaan MVP: `eceran` dan `grosir`). Struktur tabel golongan dibuat terbuka agar mudah ditambah (misalnya `semi-grosir`) tanpa mengubah skema utama.
- Tanpa member dan di bawah patokan jumlah, berlaku harga `eceran`.
- **Harga grosir** berlaku karena **patokan jumlah** (*min qty*) **atau** **member grosir**:
  - **Tidak pernah diterapkan otomatis:** saat memenuhi syarat, layar kasir wajib menampilkan popup konfirmasi **`"Terapkan harga grosir? Ya / Tidak"`**.
  - **Harga grosir yang sudah ditetapkan pemilik tidak perlu izin** (kasir cukup memilih Ya pada popup).
  - **Harga hasil nego** (mengubah harga di luar harga eceran/grosir yang ditetapkan pemilik) **tetap perlu izin khusus (RBAC)**.
- **Grup varian buatan pemilik:** beberapa varian/SKU boleh digabung ke satu grup untuk mencapai patokan jumlah grosir (mis. beberapa rasa mi instan dalam satu grup). Jumlah seluruh varian dalam grup di keranjang dihitung bersama terhadap patokan.
- Bila **jumlah di keranjang turun di bawah patokan** setelah harga grosir diterapkan, harga otomatis **kembali ke eceran disertai pemberitahuan** di layar kasir (disetujui).
- Pencatatan audit: siapa yang memberi izin/mengubah, kapan, untuk penjualan mana, serta harga awal vs harga akhir.
- Transaksi mendukung potongan/pembulatan nota (misalnya pembulatan recehan Rp 300) yang dicatat eksplisit sebagai komponen potongan, dengan batas nilai atau izin khusus agar tidak menimbulkan selisih laci.

### 3. Kasbon, jatuh tempo, tahanan menunggak, cicilan, dan saldo awal piutang
- Kasbon hanya untuk pelanggan terdaftar.
- **Jatuh tempo diatur per pelanggan** dengan 3 pilihan:
  1. **Tidak ada** (`none`),
  2. **Rutin** (`recurring`, mis. tanggal tetap atau tiap N hari),
  3. **Diisi tiap ngutang** (`per_debt`, ditentukan per transaksi kasbon).
- **Tahanan kasbon menunggak:** bila pelanggan punya utang yang **sudah lewat jatuh tempo (menunggak)**, **kasbon baru ditahan sampai dibuka dengan PIN pemilik**.
  - **PIN supervisor tidak bisa membuka tahanan kasbon menunggak** (disetujui; wajib PIN pemilik; bila HP sedang offline dan data tunggakan mungkin belum terbaru, layar menampilkan peringatan jujur).
- Pengaturan PIN kasbon umum dapat dikonfigurasi oleh pemilik:
  - **Mode ketat (bawaan awal):** setiap kasbon meminta PIN pemilik.
  - **Mode batas (opsi antrean):** kasir berizin dapat memproses kasbon selama masih di dalam batas utang pelanggan dan **tidak menunggak**; PIN pemilik tetap diminta jika melewati batas, pelanggan belum punya batas utang, atau pelanggan menunggak.
- Sisa utang dihitung dari catatan yang hanya bertambah (*append-only*: utang, saldo awal, cicilan, retur potong kasbon, dan pembatalan), tidak ditimpa.
- Cicilan memotong utang paling lama dulu (FIFO).
- Tiap pelanggan punya batas utang yang diatur pemilik. Kasbon yang melewati batas ditolak sampai pemilik menaikkan batasnya (atau menyetujui dengan PIN bila diizinkan).
- Cicilan tidak dicatat sebagai penjualan baru.
- Migrasi catatan utang lama saat mulai memakai aplikasi dicatat lewat fitur **saldo awal piutang** (bukan penjualan baru).
- Batasan UX MVP: pelanggan yang belanja sekaligus membayar kasbon dengan satu lembar uang dicatat lewat dua transaksi berurutan (penjualan lalu cicilan).
- Data pribadi pelanggan disimpan terpisah; isi transaksi hanya memuat ID pelanggan.

### 4. Multipembayaran, verifikasi MDR, arus kas laci, gaji karyawan, nota digital, dan batal (*void*)
- Satu penjualan boleh campuran: tunai, transfer, QRIS, EDC, dan kasbon. Jumlah seluruh bagian harus sama dengan total bersih transaksi.
- Kembalian hanya dihitung dari bagian tunai.
- Pemilik bisa menyalakan atau mematikan tiap cara bayar. Yang mati tidak tampil di layar kasir.
- MVP mencatat QRIS, transfer, dan EDC secara manual dengan tanda `"belum diverifikasi"` (disetujui pemilik). Ini menyimpang dari `docs/Rancangan_Ata_revisi.md` bagian 7.
- Saat pemilik mencocokkan transaksi non-tunai dengan mutasi bank dan menandainya `"terverifikasi"`, tersedia kolom opsional **biaya admin/MDR** (misalnya potongan QRIS 0,7%) agar saldo rekening bank di pembukuan tetap cocok.
- Integrasi otomatis menyusul lewat RFC terpisah setelah penyedia dipilih, dan tidak boleh ditiru dengan hasil palsu.
- **Nota, bukti ringkas digital, dan pengaturan cetak struk kertas:** Mendampingi cetak struk kertas (printer termal masuk MVP; **printer awal 58 mm Bluetooth**, disetujui), pemilik mengatur perilaku cetak struk: **`otomatis`**, **`tanya` (bawaan awal)**, atau **`bila diminta`**. Sistem juga dapat membagikan ringkasan **nota penjualan** (penting bagi pembeli grosir untuk cek barang dan hitung harga jual ulang) serta ringkasan **kasbon/cicilan dan sisa utang** dalam format teks/gambar (misalnya ke WhatsApp).
- **Arus kas laci, gaji karyawan, dan kejelasan pengeluaran:**
  - Setiap uang masuk/keluar laci di luar penjualan wajib memilih kategori yang tegas dan mengisi catatan/alasan, serta tunduk pada izin RBAC (pengeluaran non-operasional, gaji/kasbon karyawan, dan *prive* uang memakai izin/PIN pemilik):
    1. **Modal Awal Laci (*Opening Float*):** uang recehan yang ditaruh dari `Kas Toko / Bank` ke laci saat buka shift.
    2. **Beban Operasional Warung:** biaya untuk menjalankan warung (beli plastik kresek, kuli bongkar lepas, token listrik warung, bensin kirim). Mengurangi **Laba Operasional**.
    3. **Gaji Harian & Uang Makan Karyawan (`Beban Gaji & Upah`):** pembayaran upah harian/mingguan atau uang makan dengan mencantumkan nama karyawan. Terpisah dari beban operasional umum agar biaya tenaga kerja terlihat jelas.
    4. **Kasbon Karyawan (`Piutang Karyawan`):** pinjaman/ambil gaji di muka oleh karyawan. Saat uang keluar, **belum menjadi beban** melainkan dicatat sebagai piutang karyawan (*append-only*). Saat hari gajian, pembayaran gaji dapat langsung memotong saldo `Piutang Karyawan` (atau karyawan mengembalikan tunai ke laci/kas toko).
    5. **Beban Non-Operasional / Sosial:** pengeluaran di luar operasional warung (proposal sumbangan Agustusan, iuran warga/RT, santunan, sumbangan lingkungan). Dicatat terpisah di bawah Laba Operasional agar tidak mengaburkan performa jualan warung, namun tetap mengurangi **Laba Bersih** dan saldo laci.
    6. **Prive Uang (Ambil Pribadi Pemilik):** pemilik mengambil uang dari laci untuk kebutuhan pribadi/rumah tangga. Mengurangi saldo laci dan ekuitas pemilik, **tidak mengurangi laba warung**.
    7. **Setor / Pindah Kas Laci:** pemilik mengamankan sebagian uang tunai dari laci ke brankas/`Kas Toko / Bank`. Murni perpindahan kantong kas internal usaha, **bukan prive dan bukan beban**.
    8. **Tambah Kas / Suntik Modal Pemilik:** bila pemilik memasukkan uang pribadi ke laci/kas usaha.
  - Rumus hitungan uang laci saat tutup kasir:
    `Modal Awal + Penjualan Tunai + Cicilan Tunai + Setor/Top-Up Agen Tunai + Pengembalian Kasbon Karyawan Tunai + Tarik Saldo Agen ke Laci + Suntik Modal ke Laci - Pengembalian Tunai Void di Shift Aktif - Pembelian/Pelunasan Pemasok dari Laci - Setoran Titipan dari Laci - Tarik Tunai Agen dari Laci - Isi Ulang Saldo Agen dari Laci - Beban Operasional dari Laci - Gaji & Kasbon Karyawan dari Laci - Beban Non-Operasional/Sosial dari Laci - Prive Uang dari Laci - Setor/Pindah Kas ke Kas Toko/Bank`.
  - Pengeluaran, gaji, dan kasbon karyawan yang dibayar dari `Kas Toko / Bank` (di luar laci, misalnya lewat transfer) juga dapat dicatat dari layar pemilik dengan kategori yang sama.
- **Batal transaksi (*void*) salah input:**
  - Transaksi penjualan maupun transaksi agen yang salah input (salah kuantitas, salah nominal, salah metode bayar, atau pembeli batal di tempat) dapat dibatalkan dengan persetujuan supervisor dan alasan wajib, mengikuti aturan *edge case* pada bagian 8.2.
  - Pembatalan dibuat sebagai catatan balik (*reversal*, tidak menghapus transaksi asli) yang otomatis mengembalikan stok (milik sendiri maupun titipan), piutang, utang titipan, saldo agen, dan perhitungan kas.
  - **Retur barang sebagian dan beda hari (`SALE_RETURN = 8`, masuk MVP — lihat juga `RFC-0023` bagian 3.4 dan `ROADMAP.md` tugas `4D.4`):**
    - Pilihan penyelesaian: **ganti uang**, **tukar barang**, atau **potong kasbon**.
    - Kasir wajib memilih kondisi barang retur: **`layak jual`** (kembali ke stok jual) atau **`rusak`** (dicatat sebagai kerugian/susut, bukan kembali ke stok jual). Untuk **barang titipan yang diretur rusak**, **penanggung rugi (`toko` atau `penitip`) dipilih saat persetujuan retur**.
    - **Jika transaksi asal dibayar dengan kasbon dan belum lunas:** nilai retur **wajib memotong sisa utang kasbon dulu**; baru selisih lebihnya (jika ada) boleh menjadi ganti uang atau tukar barang.

### 5. Terima barang, tempo sederhana, dan sumber dana
- Catat barang masuk (milik toko): jumlah, satuan, harga beli, dan status/sumber pembayaran:
  - `Lunas — Kas Laci` (memotong saldo uang laci shift aktif).
  - `Lunas — Kas Toko / Bank` (tidak memengaruhi laci kasir).
  - `Tempo (Belum Bayar)` (mencatat `Utang Pemasok` dengan tanggal jatuh tempo opsional agar stok bisa langsung masuk tanpa merusak saldo kas; saat dibayar, pemilik cukup memakai satu aksi `Tandai Lunas` dan memilih sumber dana `Kas Laci` atau `Kas Toko / Bank`).
- Input harga mendukung dua cara: isi harga per satuan, atau isi total harga per baris (sistem menghitung harga satuan otomatis untuk memudahkan salin dari nota agen).
- Harga beli `Rp 0` diizinkan pada baris terima barang untuk mencatat **barang bonus dari agen** (misalnya beli 10 dus gratis 1 renceng), sehingga stok masuk dan HPP rata-rata turun secara akurat tanpa fitur promo pemasok khusus.
- Bila harga beli naik mendekati atau melebihi harga jual saat ini, aplikasi menampilkan peringatan dan pintasan untuk memperbarui harga jual.
- Jumlah barang masuk **dan harga beli** bisa dicatat saat offline.
- Harga beli hanya bisa diisi oleh pemilik atau yang berizin, disimpan terenkripsi di HP dengan *envelope encryption* (bagian 8.4), tidak ditampilkan kepada kasir, lalu dikirim saat online. Ini menyimpang dari rancangan yang tidak menyimpan harga pokok di perangkat kasir.
- Harga beli tetap ada di antrean kirim sampai boleh dibuang (`device_seq <= durable_seq`).
- Bila harga belum diisi, barang ditandai `"modal belum diisi"` (`docs/Rancangan_Ata_akuntansi.md` bagian 4). Bila barang tersebut sudah terlanjur terjual atau diambil *prive* sebelum harga beli dilengkapi, server menerbitkan jurnal penyesuaian HPP/*prive* saat harga beli masuk (bagian 8.3).

### 5b. Inventori, stok minus, saldo awal, dan pengambilan pribadi (*prive* barang)
- Tambah, ubah, dan nonaktifkan barang, satuan, barcode, harga jual, dan **lokasi penyimpanan (rak/tempat simpan)** dari HP oleh yang berizin.
- **Stok boleh minus (penjualan tidak diblokir):** Jika stok lokal 0 atau kurang (misalnya barang baru datang dari sales tetapi nota masuk baru sempat diinput malam hari), transaksi tetap diperbolehkan dengan peringatan visual agar antrean tidak macet.
  - **Aturan HPP stok minus (barang milik sendiri):** memakai modal rata-rata terakhir bila sudah tersedia; bila barang belum pernah punya modal, transaksi ditandai `"modal belum diisi"` dan server menerbitkan penyesuaian HPP saat terima barang diinput (bagian 8.3).
- Mendukung input **saldo awal stok** (untuk migrasi stok rak saat pertama kali memakai aplikasi) dengan modal per satuan atau tanda `"modal belum diisi"`.
- Lihat sisa stok, daftar stok menipis, dan **daftar stok minus** (sebagai pengingat nota masuk/opname yang belum dilengkapi).
- **Stok opname (hitung fisik) dua tahap:**
  1. **Karyawan menghitung opname:** hasil hitungan fisik dicatat sebagai draf/pengajuan dan **belum mengubah angka stok**.
  2. **Persetujuan pemilik:** stok dan jurnal penyesuaian **baru berubah setelah pemilik menyetujui** hasil hitungan tersebut.
  - **Opname tanpa menampilkan angka sistem (*blind count*), bisa dilakukan per rak, dan selisih dihitung terhadap stok sistem saat rak itu dihitung** (disetujui).
  - **Tanggal pembukuan:** dibukukan pada **tanggal rak dihitung**; bila periode bulan tersebut sudah ditutup, mengikuti aturan **`ADR-0038`** (dibukukan pada periode bulan berjalan yang terbuka dengan tetap menyimpan `source_date` asli).
- Catat mutasi keluar non-penjualan dengan alasan terpisah:
  - `Rusak / Kedaluwarsa / Susut`: untuk barang milik sendiri masuk `Beban Susut / Kerugian Stok`.
  - **`Ambil Sendiri / Prive Barang`** (misalnya pemilik mengambil telur, beras, atau minyak dari warung untuk konsumsi rumah tangga):
    - Tersedia alur input cepat (bisa pilih/pindai beberapa barang sekaligus) khusus pemilik atau staf berizin dengan PIN pemilik agar pemilik tidak malas mencatat.
    - Untuk barang milik sendiri, dinilai sebesar **harga modal rata-rata (HPP)** (bukan harga jual), mengurangi `Persediaan`, dan masuk ke akun `Prive Pemilik` sehingga **tidak mengotori omzet maupun laporan untung-rugi warung**. Bila barang masih berstatus `"modal belum diisi"`, server menyesuaikan nilainya saat harga beli masuk (bagian 8.3).
    - Untuk barang titipan, dinilai sebesar `harga_setor` dan menambah `Utang Titipan` ke penitip.
  - Semua perubahan stok dicatat lewat mutasi baru (*append-only*), tidak menimpa saldo langsung.
- Stok dari server diunduh ke HP. Saat offline, angka di HP adalah perkiraan.
- Kondisi kode sekarang: barang hanya masuk lewat impor CSV di server, HP hanya mengurangi stok lokal, stok server tidak diunduh, dan belum ada layar stok.

### 5c. Kedaluwarsa, lokasi rak, kecepatan kasir, dan kelengkapan inventori
- Tanggal kedaluwarsa dicatat **saat barang masuk**, hanya untuk barang tertentu yang ditandai memilikinya (`track_expiry`).
- Pengingat dan daftar barang akan kedaluwarsa serta yang sudah lewat: **bawaan `30 hari`, bisa diubah per barang** (disetujui).
- Stok dianggap keluar dari yang paling cepat kedaluwarsa (FEFO). Ini perkiraan, karena kasir tidak memilih batch; opname dipakai untuk mencocokkan.
- Cari barang dengan SKU, nama, atau pindai barcode. Satu barang boleh punya beberapa barcode.
- **Lokasi barang (rak/tempat simpan):**
  - Tiap barang memiliki informasi opsional **lokasi utama** (misalnya `Rak A2`, `Etalase Depan`, `Kulkas`) dan **lokasi cadangan/gudang** (misalnya `Gudang Belakang`).
  - Hasil pencarian barang di layar kasir (termasuk saat offline) langsung menampilkan lokasi rak barang agar kasir—terutama staf baru—cepat menemukan barang yang ditanyakan pembeli.
  - Kasir dan staf dapat memfilter atau melihat daftar barang berdasarkan lokasi rak (berguna untuk membantu pembeli, menata ulang rak, dan stok opname per rak).
  - Batasan MVP: lokasi rak hanya berfungsi sebagai penunjuk letak pada data barang, bukan pemisahan jumlah stok per rak/gudang (*multi-bin*). Pengisian dan pengubahan lokasi diatur lewat RBAC.
- **Kecepatan kasir sembako:**
  - **Tahan transaksi (*Hold/Park*):** menyimpan sementara keranjang pelanggan yang belum selesai di sesi lokal kasir (belum membentuk transaksi atau mengurangi stok) agar antrean di belakang tetap jalan.
  - **Daftar barang cepat (favorit/PLU):** pintasan layar kasir untuk barang sembako tanpa barcode (beras, telur, gas, galon, plastik, es batu).
- Stok minimum per barang dan daftar belanja yang perlu dibeli lagi.
- Kartu stok: riwayat masuk, keluar, dan koreksi per barang, beserta siapa dan kapan.
- Cetak label barcode untuk barang tanpa barcode dibahas sesudah printer didukung.

### 5d. Barang titip jual (konsinyasi ringan)
- Barang dapat ditandai sebagai **barang titipan** dengan informasi penitip dan `harga_setor` tetap per satuan dasar (hanya dapat dilihat/diatur oleh pemilik atau staf berizin, tidak ditampilkan ke kasir, disimpan dengan aturan keamanan yang sama seperti harga beli pada bagian 8.4).
- **Terima titipan:** mencatat jumlah barang yang dititipkan ke stok titipan. Karena bukan milik toko, penerimaan ini tidak menambah aset `Persediaan` dan belum menimbulkan utang.
- **Penjualan di kasir:** alur kasir sama seperti barang biasa dan dapat digabung dalam satu keranjang dengan barang milik sendiri serta multipembayaran.
  - Saat terjual, transaksi menimbulkan `Utang Titipan` sebesar `harga_setor` dan `Pendapatan Komisi Titipan` sebesar selisih (`harga_jual - harga_setor`).
  - Jika ada potongan/pembulatan nota, kewajiban `Utang Titipan` ke penitip tetap 100% sebesar `harga_setor` (bagian 8.2).
- **Tarik sisa, jadwal setoran per penitip, & setor ke penitip:**
  - Barang yang tidak laku atau basi dicatat sebagai **pengembalian sisa titipan** (mengurangi stok titipan tanpa menjadi beban kerugian toko).
  - Barang titipan yang **hilang/selisih kurang saat opname** dicatat sebagai `Beban Kerugian Stok` sekaligus menambah `Utang Titipan` (karena toko tetap wajib mengganti ke penitip).
  - **Setoran titipan diatur per penitip** (kapan saja / tanpa jadwal, atau **berjadwal** mis. mingguan/bulanan/tanggal tetap).
  - Layar pemilik menampilkan rekap barang terjual dan **jumlah terutang (`Utang Titipan`) per penitip yang bisa dilihat kapan saja**, disertai **pengingat untuk penitip yang berjadwal**.
  - Pembayaran setoran dicatat dengan memilih sumber dana `Kas Laci` atau `Kas Toko / Bank` (mendukung pembayaran penuh maupun sebagian sesuai uang yang disetor).

### 5e. Layanan agen (tarik tunai, transfer, e-wallet, dan pulsa/token)
- Pemilik dapat menyalakan atau mematikan modul layanan agen; bila dimatikan, menunya disembunyikan dari layar kasir.
- Menyediakan satu atau lebih kantong dana **`Saldo Agen / E-Wallet`** (misalnya BRILink, DANA, OVO, server pulsa/PPOB) yang terpisah dari `Kas Laci` dan `Kas Toko / Bank`, dengan dukungan input **saldo awal** saat migrasi.
- **Tabel tarif agen pemilik:** tarif/biaya admin layanan agen diambil otomatis dari **tabel tarif buatan pemilik**. **Kasir boleh mengubah tarif hanya dengan izin khusus (RBAC)** dan perubahan dicatat dalam jejak audit (nilai awal vs akhir, siapa pemberi izin).
- **Status transaksi agen (*append-only*):** setiap transaksi layanan agen mencatat status melalui kejadian baru (tidak menimpa baris lama):
  1. **`tertunda` (`pending`)** — sedang diproses/menunggu konfirmasi dari bank/e-wallet/server PPOB; uang dicatat ke **akun kliring sementara** (`2130 Kliring Transaksi Agen Tertunda`, lihat `RFC-0020`),
  2. **`berhasil` (`succeeded`)** — selesai, dana berpindah sesuai transaksi, dan **`Pendapatan Jasa Agen` (`4220`) diakui saat berhasil**,
  3. **`gagal + uang kembali` (`failed_refunded`)** — transaksi gagal, saldo kliring dibalik, dan uang pelanggan dikembalikan penuh.
  - **Daftar transaksi agen yang masih `tertunda` otomatis muncul sebelum tutup kasir** (disetujui) agar kasir/pemilik menuntaskan statusnya.
- Prinsip pembukuan: **dana pokok transaksi bukan omzet dan bukan beban**; hanya margin/biaya admin bersih yang dicatat sebagai **`Pendapatan Jasa Agen`**.
- Tiga alur pencatatan manual cepat (tetap dapat dicatat saat offline dan mendukung catatan nomor referensi/tujuan opsional):
  1. **Tarik Tunai (BRILink / e-wallet):** kasir menginput `Dana masuk ke Saldo Agen` (misalnya Rp 505.000) dan `Uang tunai keluar dari Kas Laci` (misalnya Rp 500.000). Selisihnya (Rp 5.000) otomatis dicatat sebagai `Pendapatan Jasa Agen`. Skema ini bekerja baik saat admin ikut ditransfer maupun saat admin dipotong dari uang tunai yang diserahkan.
  2. **Transfer / Top-Up E-Wallet / Pulsa & Token:** kasir menginput `Uang diterima dari pelanggan` (tunai, non-tunai, atau kasbon pelanggan terdaftar; misalnya Rp 103.000) dan `Saldo Agen yang terpotong` (termasuk biaya bank/server bila ada; misalnya Rp 101.000). Selisih bersihnya (Rp 2.000) dicatat sebagai `Pendapatan Jasa Agen`.
  3. **Isi Ulang / Tarik Saldo Agen:** perpindahan dana internal antara `Kas Laci` atau `Kas Toko / Bank` ↔ `Saldo Agen / E-Wallet` (bukan omzet dan bukan beban).
- Transaksi agen yang salah input dapat dibatalkan (*void*) dengan persetujuan supervisor dan alasan wajib.
- Di MVP seluruh pencatatan dilakukan manual tanpa integrasi API bank/PPOB otomatis.

### 6. Satu HP, tampilan menurut peran
- Tidak ada "HP kasir" dan "HP pemilik" yang dipisah paksa. Menu yang tampil ditentukan oleh siapa yang login dan izinnya.
- Satu orang boleh punya beberapa peran (misalnya pemilik yang juga menjaga kasir).
- Izin diperiksa di `ata-core` dan server, bukan hanya dengan menyembunyikan tombol.
- Pemilik bisa masuk ke menunya tanpa harus menutup kasir yang sedang terbuka.
- Layar pemilik terkunci otomatis bila ditinggal (*idle timeout*).
- Laporan modal, harga setor, saldo agen, dan untung (termasuk pemisahan Laba Dagang, Komisi Titipan, Jasa Agen, Beban Operasional, Beban Gaji, Beban Non-Operasional/Sosial, Laba Bersih, dan total `Prive Pemilik`) hanya diambil saat pemilik login dan online, lalu tidak disimpan di HP. Pengecualian: harga beli atau harga setor yang baru diketik menunggu di antrean terenkripsi (bagian 5, 5d, dan 8.4).
- Mekanisme pembuktian identitas pemilik ke server dan perlindungan antrean offline dikunci pada bagian 8.4.

### 7. Matriks jurnal pembukuan (dasar tugas `4B`)

| Kejadian | Debit | Kredit | Catatan |
|---|---|---|---|
| Penjualan barang milik sendiri (tunai / non-tunai / kasbon / campuran) | Kas Laci / Piutang Non-Tunai (Belum Diverifikasi) / Piutang Pelanggan (+ Potongan Penjualan bila ada) | Penjualan | Non-tunai menunggu verifikasi bank |
| Pengakuan HPP saat penjualan barang milik sendiri | Beban HPP | Persediaan | Ditunda jika status `"modal belum diisi"` (termasuk stok minus tanpa modal) |
| Penyesuaian modal menyusul (barang sudah terjual / diambil *prive*) | Beban HPP atau Prive Pemilik | Persediaan | Diterbitkan server pada tanggal kelengkapan harga beli (bagian 8.3) |
| Penjualan barang titipan (konsinyasi) | Kas Laci / Piutang Non-Tunai / Piutang Pelanggan (+ Potongan Penjualan bila ada) | Utang Titipan (sebesar harga setor) & Pendapatan Komisi Titipan (sebesar margin) | Tidak memakai `Persediaan` / `Beban HPP`; potongan tidak memotong `Utang Titipan` |
| Verifikasi non-tunai (dengan/tanpa MDR) | Kas Toko / Bank (dana bersih) + Beban Admin/MDR (bila ada) | Piutang Non-Tunai (Belum Diverifikasi) | Dilakukan pemilik saat cocokkan mutasi |
| Terima cicilan kasbon | Kas Laci atau Piutang Non-Tunai / Kas Toko / Bank | Piutang Pelanggan | Bukan penjualan baru |
| Batal transaksi (*void*) barang milik sendiri | Penjualan & Persediaan | Kas Laci / Kas Toko / Piutang Non-Tunai / Piutang Pelanggan (+ Potongan) & Beban HPP | Jurnal balik (*reversal*) penuh; kas mengikuti shift aktif atau Kas Toko (bagian 8.2) |
| Batal transaksi (*void*) barang titipan | Utang Titipan & Pendapatan Komisi Titipan | Kas Laci / Kas Toko / Piutang Non-Tunai / Piutang Pelanggan (+ Potongan) | Jurnal balik penuh + qty stok titipan kembali |
| Terima barang milik sendiri (lunas) | Persediaan | Kas Laci atau Kas Toko / Bank | Barang bonus `Rp 0` menambah qty stok tanpa nominal jurnal |
| Terima barang milik sendiri (tempo / belum bayar) | Persediaan | Utang Pemasok | Stok langsung aktif tanpa mengubah kas |
| Pelunasan tempo pemasok (`Tandai Lunas`) | Utang Pemasok | Kas Laci atau Kas Toko / Bank | Pelunasan penuh satu kali di MVP |
| Terima barang titipan | — | — | Hanya mutasi qty stok titipan (bukan aset toko) |
| Kembalikan sisa barang titipan ke penitip | — | — | Hanya kurangi qty stok titipan, bukan rugi toko |
| Opname kurang / hilang barang titipan | Beban Kerugian Stok | Utang Titipan | Toko tetap wajib mengganti ke penitip |
| Ambil sendiri (*prive* barang — titipan) | Prive Pemilik | Utang Titipan | Dinilai sebesar `harga_setor`, tetap wajib dibayar ke penitip, tidak masuk Laba Rugi |
| Bayar setoran ke penitip | Utang Titipan | Kas Laci atau Kas Toko / Bank | Jika dari laci, memotong hitungan tutup kasir |
| Tarik tunai agen (BRILink / e-wallet) | Saldo Agen / E-Wallet | Kas Laci & Pendapatan Jasa Agen | Dana pokok bukan omzet; `Kas Laci` berkurang |
| Transfer / top-up e-wallet / pulsa-token | Kas Laci / Piutang Non-Tunai / Piutang Pelanggan | Saldo Agen / E-Wallet & Pendapatan Jasa Agen | Dana pokok memotong saldo agen; hanya margin jadi pendapatan |
| Isi ulang saldo agen | Saldo Agen / E-Wallet | Kas Laci atau Kas Toko / Bank | Pindah kantong internal, bukan beban |
| Tarik saldo agen ke kas toko / laci | Kas Toko / Bank atau Kas Laci | Saldo Agen / E-Wallet | Pindah kantong internal, bukan omzet |
| Batal (*void*) transaksi agen | Jurnal balik penuh sesuai jenis transaksi | Jurnal balik penuh sesuai jenis transaksi | Wajib persetujuan supervisor + alasan |
| Saldo awal stok (milik sendiri) | Persediaan | Ekuitas Saldo Awal | Migrasi awal |
| Saldo awal piutang (pelanggan / karyawan) | Piutang Pelanggan atau Piutang Karyawan | Ekuitas Saldo Awal | Migrasi awal, bukan penjualan |
| Saldo awal kas toko / saldo agen | Kas Toko / Bank atau Saldo Agen / E-Wallet | Ekuitas Saldo Awal | Migrasi awal |
| Modal awal laci (*opening float*) | Kas Laci | Kas Toko / Bank | Awal shift |
| Pengeluaran operasional warung (plastik, kuli, listrik) | Beban Operasional | Kas Laci atau Kas Toko / Bank | Wajib isi alasan; mengurangi **Laba Operasional** |
| Bayar gaji harian / uang makan karyawan | Beban Gaji & Upah | Kas Laci atau Kas Toko / Bank | Wajib pilih karyawan; mengurangi **Laba Operasional** |
| Kasbon / pinjaman karyawan | Piutang Karyawan | Kas Laci atau Kas Toko / Bank | Belum jadi beban saat uang keluar |
| Bayar gaji sekaligus potong kasbon karyawan | Beban Gaji & Upah | Kas Laci / Kas Toko / Bank & Piutang Karyawan | Melunasi sebagian/seluruh piutang karyawan |
| Pengembalian kasbon karyawan (tunai/transfer) | Kas Laci atau Kas Toko / Bank | Piutang Karyawan | Bukan omzet |
| Pengeluaran non-operasional / sosial (sumbangan Agustusan, iuran warga) | Beban Non-Operasional / Sosial | Kas Laci atau Kas Toko / Bank | Wajib isi alasan; terpisah dari Laba Operasional, mengurangi **Laba Bersih** |
| Pemilik ambil uang pribadi (*prive* uang) | Prive Pemilik | Kas Laci atau Kas Toko / Bank | Wajib isi alasan; mengurangi kas & ekuitas, **tidak mengurangi Laba** |
| Setor / pindah kas laci ke brankas atau bank toko | Kas Toko / Bank | Kas Laci | Pindah kantong internal usaha; **bukan prive dan bukan beban** |
| Pemilik menambah modal / suntik uang pribadi | Kas Laci atau Kas Toko / Bank | Modal / Setoran Pemilik | Menambah kas & ekuitas, bukan omzet |
| Opname kurang / rusak / kedaluwarsa (milik sendiri) | Beban Susut / Kerugian Stok | Persediaan | Wajib isi alasan |
| Opname lebih (milik sendiri) | Persediaan | Penyesuaian Opname | Wajib isi alasan |
| Ambil barang sendiri (*prive* barang — milik sendiri) | Prive Pemilik | Persediaan | Dinilai sebesar **HPP/modal**, tidak masuk omzet maupun Laba Rugi |
| Ubah Bentuk (pecah karung, sortir telur) | Persediaan (SKU hasil) + Beban Susut / Kerugian Stok (bila susut) | Persediaan (SKU asal) | Presisi *fixed-point*; modal ikut pindah; susut dicatat terpisah |
| Retur penjualan (`SALE_RETURN = 8`) — layak jual | `4130 Retur Penjualan` + Persediaan | Kas Laci / Kas Toko / Piutang Pelanggan (potong kasbon dulu) + Beban HPP | Pilih ganti uang, tukar barang, atau potong kasbon |
| Retur penjualan (`SALE_RETURN = 8`) — rusak | `4130 Retur Penjualan` + Beban Susut / Kerugian Stok | Kas Laci / Kas Toko / Piutang Pelanggan (potong kasbon dulu) + Beban HPP | Untuk barang titipan rusak, penanggung rugi (`toko` / `penitip`) dipilih saat persetujuan retur |
| Transaksi agen `tertunda` → `berhasil` / `gagal + uang kembali` | Saat `tertunda`: Kas/Piutang → `2130 Kliring Transaksi Agen Tertunda` | Saat `berhasil`: `2130` → `1130` + `4220`; saat `gagal`: balik `2130` → Kas/Piutang | Pendapatan `4220` hanya diakui saat `berhasil` |

**Struktur ringkas Laporan Laba Rugi (dasar `4B`):**
- `Laba Kotor = (Penjualan + Pendapatan Komisi Titipan + Pendapatan Jasa Agen - Potongan Penjualan) - Beban HPP`
  *(Rincian margin dagang sembako, komisi titipan, dan pendapatan jasa agen ditampilkan terpisah agar margin dagang tidak bias.)*
- `Laba Operasional = Laba Kotor - Beban Operasional - Beban Gaji & Upah - Beban Susut/Kerugian Stok - Beban Admin/MDR (+ Penyesuaian Opname Lebih)`
- `Laba Bersih = Laba Operasional - Beban Non-Operasional / Sosial`
- *Catatan:* `Prive Pemilik` (barang maupun uang), `Setor / Pindah Kas`, `Isi/Tarik Saldo Agen`, `Piutang Karyawan`, dan `Modal / Setoran Pemilik` tidak masuk Laba Rugi; seluruhnya tampil di ringkasan posisi kas, aset/liabilitas, dan ekuitas pemilik.

### 8. Aturan deterministik, keamanan sesi, dan *edge case* (dikunci)

#### 8.1 Presisi *fixed-point* dan aturan pembulatan
- **Kuantitas:** seluruh stok, keranjang, struk, dan mutasi disimpan sebagai integer bertanda `i64` dengan skala tetap **3 angka desimal ($10^{-3}$)** dalam satuan dasar (contoh: `1` satuan dasar = `1_000`; `0,25` = `250`). *Floating-point* (`f32`/`f64`) dilarang di seluruh perhitungan stok, harga, dan pembukuan.
- **Nominal uang:** seluruh transaksi, pembayaran, saldo kas, piutang, utang, dan jurnal disimpan sebagai integer `i64` dalam **Rupiah penuh** (tanpa sen).
- **HPP rata-rata bergerak (*moving average*):** disimpan pada server dengan skala **4 angka desimal ($10^{-4}$ Rupiah)** per satuan dasar (perhitungan antara menggunakan integer 128-bit `i128` agar bebas *overflow* dan terhindar dari erosi pembulatan pada satuan gram/mililiter).
- **Pembulatan baku (setengah menjauhi nol / *half away from zero*):** seluruh konversi ke Rupiah penuh (subtotal baris, HPP transaksi, biaya MDR) menggunakan pembulatan **setengah menjauhi nol** (`4,5` → `5`, `-4,5` → `-5`) yang identik dengan `crates/ata-core/src/uang.rs` (`bagi_bulat_setengah_jauh_dari_nol`) dan server.
- **Beli curah berdasarkan nominal uang:** saat kasir menginput nominal (misalnya *"gula Rp 5.000"* pada harga Rp 17.500/kg), kuantitas dihitung ke 3 desimal terdekat (setengah menjauhi nol), sedangkan **subtotal baris dikunci tepat sebesar nominal input pelanggan (Rp 5.000)**—tidak dihitung ulang dari `qty_terbulatkan × harga`—agar total belanja dan kembalian selalu pas.
- **Determinisme sinkronisasi:** setiap baris struk mengirimkan kuantitas *fixed-point*, harga satuan, dan subtotal Rupiah final yang sudah dikunci saat transaksi sehingga tidak pernah terjadi selisih Rp 1 antara HP dan server.

#### 8.2 Aturan *void* lintas shift, kasbon terlanjur dicicil, dan keranjang campuran
- ***Void* dalam shift aktif:** pengembalian tunai memotong `Kas Laci` shift aktif secara langsung; stok, piutang, utang titipan, dan saldo agen dikembalikan secara atomik.
- ***Void* lintas shift (transaksi dari shift yang sudah ditutup):** cukup dengan **persetujuan supervisor** selama periode pembukuan belum ditutup, namun **tidak mengubah laporan tutup kasir shift lama**. Pengembalian tunai **wajib** mencatat sumber kas keluar pada **shift aktif saat ini** atau dari **`Kas Toko / Bank`**, dan jurnal baliknya bertanggal saat *void* dibuat.
- ***Void* kasbon yang sudah dicicil sebagian/penuh:** ditolak secara langsung oleh `ata-core` dan server agar rantai alokasi FIFO cicilan tetap utuh dan tidak menyisakan cicilan tanpa utang induk. Untuk membatalkannya, cicilan terkait harus di-*void* lebih dulu (atau diselesaikan lewat penyesuaian piutang pemilik).
- **Potongan nota pada keranjang campuran (milik sendiri + titipan):** kewajiban `Utang Titipan` ke penitip **selalu 100% sebesar `harga_setor`**; seluruh potongan/pembulatan nota dicatat penuh pada `Potongan Penjualan` dan ditanggung toko. Saat transaksi campuran di-*void*, seluruh komponen dibalik penuh secara atomik.

#### 8.3 Tanggal jurnal penyesuaian HPP / *prive* menyusul
- Jika barang berstatus `"modal belum diisi"` (termasuk stok minus tanpa riwayat modal) sudah terlanjur terjual atau diambil *prive* pada hari sebelumnya lalu harga belinya baru dilengkapi kemudian, server menerbitkan jurnal penyesuaian HPP/*prive* pada **tanggal saat harga beli dilengkapi (*posting date*)** sambil menyimpan referensi `source_transaction_id` dan tanggal kejadian asal.
- Buku dan laporan periode terdahulu tetap *append-only* (tidak berubah diam-diam); laporan laba rugi memberi penanda ringkas bila terdapat penyesuaian modal dari periode sebelumnya.

#### 8.4 Pembuktian identitas pemilik pada satu HP & enkripsi antrean offline
- **Pemisahan identitas perangkat vs pengguna:** identitas perangkat hanya membuktikan HP yang terdaftar. Setiap aksi sensitif pemilik ke server (laporan modal/laba, ubah RBAC, verifikasi non-tunai, terima barang dengan harga beli, setoran titipan, tutup/koreksi buku) wajib menyertakan **token sesi pemilik berumur pendek** yang diterbitkan server setelah autentikasi pemilik (login/PIN pemilik), dilengkapi *idle timeout* (otomatis mengunci layar pemilik bila ditinggal dan menghapus token sesi dari memori).
- **Perlindungan antrean offline (*envelope encryption*):** saat pemilik menginput `harga_beli` atau `harga_setor` dalam kondisi offline, `ata-core` mengenkripsi bidang sensitif tersebut menggunakan kunci simetris acak per catatan yang dibungkus **kunci publik server**, mencatat `actor_user_id` beserta bukti otorisasi pelaku, lalu segera membersihkan teks terbuka dari memori saat layar pemilik terkunci.
- **Sinkronisasi latar belakang yang aman:** karena data antrean sudah berbentuk *ciphertext* menuju server, proses sinkronisasi dapat mengirim antrean tersebut segera setelah HP online meskipun sesi yang aktif di layar adalah kasir—tanpa kasir pernah bisa membaca harga beli/`harga_setor` dan tanpa menunggu pemilik login ulang. Bila pemilik salah ketik saat offline, catatan antrean lama **tidak dihapus** sebelum `durable_seq`; koreksi dilakukan dengan mengirim **perintah baru** (`QUEUE_ITEM_CANCEL = 22` untuk membatalkan catatan sebelumnya, atau `COST_CORRECT = 17` untuk mengoreksi harga beli).

## Dampak teknis
- **Representasi kuantitas & uang:** Kunci tipe *fixed-point* `i64` ($10^{-3}$), Rupiah `i64`, dan HPP `i64` ($10^{-4}$) dengan aritmetika `i128` dan pembulatan **setengah menjauhi nol** (`uang.rs`) di `ata-core` dan server sebelum skema stok dibuat.
- **Migrasi server dan HP:** Tambahan tabel/kolom untuk satuan bertingkat, golongan harga, daftar barang cepat, lokasi rak (lokasi utama & cadangan pada master barang), pelanggan, piutang pelanggan & karyawan (*append-only*), potongan nota, ubah harga per baris (audit), *void/reversal* (termasuk sumber kas lintas shift), kategori arus kas (`opening_float`, `beban_operasional`, `beban_gaji`, `kasbon_karyawan`, `kembali_kasbon_karyawan`, `beban_non_operasional`, `prive_uang`, `pindah_kas`, `suntik_modal`), akun `saldo_agen` & transaksi layanan agen (`tarik_tunai_agen`, `transfer_topup_agen`, `isi_saldo_agen`, `tarik_saldo_agen`), alasan mutasi stok (`opname`, `rusak`, `kedaluwarsa`, `prive_barang`, `saldo_awal`, `terima_titipan`, `retur_titipan`, `hilang_titipan`), status kepemilikan barang (`milik_sendiri` vs `titipan`), data penitip & *ciphertext* `harga_setor`, `utang_titipan` (*append-only*), status pembayaran terima barang (`lunas_laci`, `lunas_kas_toko`, `tempo`) beserta `utang_pemasok` sederhana, status verifikasi non-tunai beserta biaya MDR, serta metode `transfer`, `QRIS`, `EDC`, dan `kasbon`.
- **Autentikasi & enkripsi:** Alur token sesi pemilik berumur pendek pada server/HP serta *envelope encryption* kunci publik server untuk `harga_beli` dan `harga_setor` di antrean offline.
- **Protokol kiriman (*wire format*):** Hanya menambah nomor kolom/field baru. Server harus diperbarui lebih dulu daripada aplikasi.
- **Data unduhan ke HP bertambah:** Satuan, harga per golongan, daftar barang cepat, lokasi rak barang, penanda kepemilikan barang (tanpa membocorkan `harga_setor` ke kasir), daftar kantong saldo agen & pengaturan aktif/nonaktif modul agen, daftar karyawan (untuk catat gaji/kasbon), kunci publik server untuk enkripsi antrean, stok server, pelanggan, sisa utang, pengaturan mode PIN kasbon, dan izin peran.
- **Jurnal otomatis (`4B`):** Mengimplementasikan seluruh kejadian, penyesuaian HPP/*prive* menyusul, *void* penuh, dan struktur Laba Rugi pada bagian 7 dan 8.

## Urutan pengerjaan
0. **Spesifikasi teknis pendamping (wajib selesai sebelum kode):** daftar kode akun baku (COA) untuk `4B`, rancangan migrasi tabel server & HP, kontrak token sesi pemilik & *envelope encryption*, serta alokasi nomor field *wire format*.
1. `4.5` dan `4.6` (rapikan modul + kunci tipe *fixed-point* `i64`/`i128` dan fungsi pembulatan **setengah menjauhi nol** di `ata-core` & server).
2. Autentikasi sesi pemilik, *idle lock*, dan *envelope encryption* antrean offline.
3. Barang (termasuk penanda barang milik sendiri vs titipan dan lokasi rak), satuan bertingkat/curah, harga per golongan, dan daftar barang cepat.
4. Inventori (termasuk stok boleh minus), saldo awal stok, terima barang (lunas/tempo, bonus `Rp 0`), alur konsinyasi ringan (terima, tarik sisa, setor penitip), opname, *prive* barang, dan kedaluwarsa.
5. Pelanggan, saldo awal piutang, kasbon/cicilan, multipembayaran + verifikasi MDR, potongan nota & ubah harga baris, arus kas laci (operasional, gaji/kasbon karyawan, non-operasional/sosial, *prive* uang, pindah kas), layanan agen (tarik tunai, transfer/top-up, isi/tarik saldo), *hold bill*, nota digital WA, dan *void*.
6. `4B` (jurnal otomatis dan struktur Laba Rugi sesuai bagian 7 dan 8).

Setiap tahap dipecah menjadi tugas kecil yang teruji tuntas (*unit test* pembulatan, *void*, FIFO kasbon, dan keseimbangan debit/kredit jurnal) sebelum lanjut ke tahap berikutnya.

## Risiko
- Cakupan fitur yang lengkap menuntut disiplin pemecahan tugas dan pengujian agar kualitas tiap bagian tetap terjaga dan tidak memunculkan *bug* pembukuan.
- Pada mode PIN ketat, PIN pemilik yang sering diketik di HP kasir bisa terlihat orang lain dan berisiko dibocorkan ke kasir demi mempercepat antrean.
- Stok minus yang dibiarkan berlarut tanpa input nota masuk/opname membuat angka stok dan HPP sementara terus meleset.
- Pada barang titipan, kelalaian menandai barang sebagai `titipan` atau lupa mencatat pengembalian sisa ke penitip akan membuat omzet, stok, dan utang titipan meleset.
- Pada layanan agen, salah ketik antara nominal saldo agen dan uang tunai laci dapat langsung menggeser saldo laci dan saldo agen bila tidak segera dikoreksi lewat *void*.
- Data lokasi rak menjadi tidak akurat bila penataan fisik barang dipindah tanpa memperbarui catatan lokasi di aplikasi.
- Pemilik lupa mencatat konsumsi pribadi (*prive* barang) atau salah memilih kategori antara `Pindah Kas`, `Prive Uang`, `Beban Gaji`, `Kasbon Karyawan`, dan `Beban Non-Operasional` sehingga saldo kas/ekuitas atau Laba Bersih menjadi tidak akurat.
- Bila kasir lebih dari satu dan sedang offline atau tanpa sinyal, sisa utang, stok, dan saldo agen bisa belum mutakhir. *(Pembaruan arah pemilik 2026-12-29: **banyak kasir masuk MVP** — rancang 10 HP, uji 5–8 HP, lokal dulu lewat LAN + Bluetooth + estafet HP bersinyal — mengikuti draf usulan `docs/rfc/RFC-0023-banyak-kasir-lan-dan-server.md`.)*
- Pembayaran non-tunai manual bisa dipalsukan (misalnya bukti transfer palsu) sebelum diverifikasi pemilik.
- Salah pilih sumber dana terima barang/setoran (`Kas Laci` vs `Kas Toko / Bank` vs `Tempo`) menyebabkan selisih saat tutup kasir.
- Penyalahgunaan ubah harga per baris, potongan nota, atau *void* bila tidak diawasi lewat batas nilai, RBAC, persetujuan supervisor/PIN pemilik, dan jejak audit.

## Catatan ketepatan data
- Saat offline, angka stok, modal, untung, saldo laci, saldo agen, utang titipan, dan sisa utang pelanggan/karyawan di HP bersifat sementara. Angka resmi adalah hasil di server sesudah sinkron.
- Data yang belum terkirim hilang bila HP rusak atau hilang. Cadangan lokal (tugas `5.1`) perlu dipertimbangkan sebelum pilot.

## Pembaruan cakupan MVP (2026-12-29 — Usulan)
Sesuai keputusan arah pemilik terbaru, butir berikut **keluar dari daftar ditunda dan masuk MVP**:
- **Retur barang sebagian sesudah transaksi lama / beda hari** (`SALE_RETURN = 8`: ganti uang, tukar barang, atau potong kasbon; layak jual atau rusak; potong kasbon asal dulu; lihat `RFC-0023` bagian 3.4 dan `ROADMAP.md` tugas `4D.4`).
- **Cetak struk kertas** dengan printer termal yang diuji di alat asli (`ROADMAP.md` tugas `4D.5`; pengaturan `otomatis` / `tanya` [bawaan] / `bila diminta`; printer awal **58 mm Bluetooth**). Nota digital (teks/gambar WA) tetap tersedia sebagai pendamping.
- **Banyak kasir aktif bersamaan** (>5 HP, rancang 10, uji 5–8; lokal dulu: LAN + Bluetooth + estafet HP bersinyal; lihat `RFC-0023` dan `ROADMAP.md` Fase `4M`).
- **Harga grosir berdasarkan patokan jumlah (tidak pernah otomatis, selalu lewat popup `"Terapkan harga grosir? Ya/Tidak"`) + grup varian buatan pemilik.**
- **Fitur "Ubah Bentuk" (pecah karung, sortir telur)** yang presisi, modal ikut pindah, susut dicatat terpisah sebagai kerugian.

## Belum dibahas (ditunda ke Pengembangan / pasca-MVP)
- Cicilan bertahap ke pemasok dan skema konsinyasi lanjutan (misalnya bagi hasil berbasis persentase bertingkat).
- Pelacakan jumlah stok terpisah per rak/gudang (*multi-bin* / WMS penuh).
- Harga grosir **otomatis** tanpa konfirmasi kasir (*tier pricing* bertingkat otomatis). *(Yang masuk MVP adalah patokan jumlah dengan popup `"Terapkan harga grosir? Ya/Tidak"`.)*
- Pencatatan pinjam-meminjam wadah (tabung gas, galon air, krat botol).
- Poin pelanggan, promo bertahap, dan bonus barang untuk pembeli (misalnya beli 10 gratis 1).
- Integrasi otomatis QRIS, transfer, EDC, dan API agen/PPOB (RFC terpisah).
- Cetak label barcode (cetak struk kertas sudah dipindah ke MVP).
- Daftar ini perlu dicek ulang dengan mengamati operasional toko sungguhan saat pilot.