# ADR-0012: Layar Bayar, Struk di Layar, dan Tata Letak Split Layar Jual (Android)

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (Pilihan A)

## Konteks
Tugas `2.4` di `docs/ROADMAP.md` meminta layar **Bayar** dan **struk di layar** di Android Jetpack Compose tanpa perhitungan uang di UI, sekaligus merapikan UI/UX layar **Jual** agar area pindai/cari ringkas dan area keranjang dominan dengan tombol **Bayar** yang mudah dijangkau.

## Keputusan
1. **Memperkaya `ata_core::ui::PaymentView` (tanpa migrasi DB dan tanpa library baru):**
   - Menambahkan `ReceiptLineView` (`line_no`, `product_id`, `name`, `qty_milli`, `unit_price`, `discount`, `tax`, `line_total`).
   - Menambahkan `created_at_ms: i64` dan `lines: Vec<ReceiptLineView>` pada `PaymentView`.
   - Seluruh nilai baris dibaca langsung dari tabel `sale` dan `sale_line` serta dihitung memakai `ata_core::uang::hitung_nilai_baris` (bukan di UI).
   - Saat ketuk ganda `PayCash` untuk `cart_id` yang sama, `ata-core` mengembalikan `sale_id`, `receipt_no`, `created_at_ms`, dan `lines` yang sama dengan `already_paid = true`.
2. **Perluasan kontrak `ata-ffi`:**
   - Menambahkan `FfiAction::PayCash { cart_id, revision, paid }`.
   - Menambahkan `FfiReceiptLineView`, `FfiPaymentView`, `FfiStatusCetak`, dan `FfiPrintJobView`.
   - Menambahkan `payment: Option<FfiPaymentView>` dan `print_queue: Vec<FfiPrintJobView>` pada `FfiViewState`.
   - Seluruh pemetaan tetap bebas dari `unwrap`, `expect`, `panic`, dan `unsafe`.
3. **Tata letak terbagi (split) pada `LayarJual.kt`:**
   - Layar lebar (`>= 600.dp`): dua kolom berdampingan — sisi kiri ringkas (pindai barcode, kamera, cari barang, keranjang ditahan); sisi kanan dominan (daftar keranjang, total, dan tombol utama **Bayar**).
   - Layar HP (`< 600.dp`): susunan atas-bawah terbagi — area pindai/cari ringkas di atas, area keranjang dominan dengan ruang gulir mandiri di tengah, dan ringkasan total + tombol **Bayar** tetap di bagian bawah.
4. **Layar baru `LayarBayar.kt`:**
   - Mode input tunai (`state.payment == null`): menampilkan total dari `state.cart.total`, input uang diterima (bilangan bulat rupiah), tombol cepat **Uang Pas** (menyalin nilai `state.cart.total`), tombol **Bayar Tunai**, dan **Kembali ke Jual**.
   - Mode struk di layar (`state.payment != null`): menampilkan identitas toko/perangkat, kasir, nomor struk, waktu transaksi, daftar barang dari `payment.lines`, total, uang diterima, kembalian dari `ata-core`, status antrean cetak, penanda informasi bila `alreadyPaid == true`, dan tombol **Transaksi Baru** (kembali ke `Screen::Jual`).
5. **Aturan UI tipis:**
   - UI tidak menghitung kembalian, subtotal, diskon, pajak, atau total. Semua angka hanya diformat untuk tampilan.
6. **Penyempurnaan UI/UX berdasarkan umpan balik pemilik (tanpa library baru & tanpa migrasi DB):**
   - `LayarJual.kt` disederhanakan menjadi **satu kotak terpadu** (*"Scan barcode atau cari barang..."*) + tombol **Kamera**. Mengetik langsung memanggil `Search`, menekan **Enter/Search** mencoba `Scan` dan otomatis jatuh ke `Search` bila `PRODUCT_NOT_FOUND`.
   - `AtaTheme.kt` menyediakan 3 preset tema warna profesional (**Forest & Batu** sebagai bawaan, **Midnight Slate**, dan **Espresso & Krim**) yang dapat diganti langsung lewat tombol **Tema** (`DialogPilihTema`) dan disimpan di `SharedPreferences` (`ata_ui_prefs`).
   - Angka rupiah memakai `fontFeatureSettings = "tnum"` agar kolom nominal selalu lurus rapi.

## Alasan
- Membaca rincian struk langsung dari tabel `sale` dan `sale_line` memastikan struk tetap akurat dan konsisten pada kasus ketuk ganda tanpa UI menyimpan salinan keranjang lama.
- Tidak menambah library baru maupun migrasi skema database baru.

## Akibat
- Verifikasi visual, ketuk ganda fisik, *force close*, dan mode pesawat di HP Android tetap dilakukan oleh pemilik proyek pada APK debug.
- Layar Tutup kasir (tugas `2.5`), cetak printer fisik, QRIS/EDC, dan diskon di UI tetap berada di luar lingkup tugas ini.
