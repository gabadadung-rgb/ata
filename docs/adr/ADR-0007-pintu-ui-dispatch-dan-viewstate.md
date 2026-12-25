# ADR-0007: Pintu UI `dispatch(action)`, `ViewState`, `UiError`, dan `subscribe(observer)`

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek

## Konteks
Tugas `1.7` di `docs/ROADMAP.md` meminta pembuatan pintu tunggal antara antarmuka pengguna (UI) dan `ata-core` berupa `dispatch(action)`, `ViewState`, `UiError`, serta `subscribe(observer)` sesuai `docs/Rancangan_Ata_teknis.md` bagian 4. Cek wajib: satu tes menjalankan alur buka kasir sampai tutup kasir.

Pemilik proyek menyetujui seluruh usulan (**A1, B1, C1, D1, E1, F1**) tanpa penambahan library baru dan tanpa migrasi database baru.

## Keputusan
1. **Tanpa library baru dan tanpa migrasi baru.** Seluruh fungsi cukup memakai library standar Rust dan modul `db`, `uang`, `perintah`, `sesi`, serta `penjualan` yang sudah ada. Fitur `Reprint` menambahkan baris `print_job` baru berstatus `'waiting'` karena `print_job.sale_id` tidak bersifat unik.
2. **A1 (Perintah aktif vs belum tersedia):**
   - Aktif di MVP: `Login`, `Logout`, `OpenSession`, `Scan`, `Search`, `AddItem`, `SetQty`, `RemoveLine`, `SetDiscount` (diskon baris & keranjang), `HoldCart`, `ResumeCart`, `DropCart`, `PayCash`, `CashMove`, `CloseSession`, `Reprint`, `PrintResult`, dan `Navigate(Screen)` tervalidasi.
   - Belum tersedia di Fase 1 (ditolak dengan `UiErrorCode::FeatureNotAvailable`): `Approve` (retur/batal/diskon di atas batas) dan `SyncNow` (menunggu Fase 4).
3. **B1 (`ViewState`, `UiError`, `screen`, `alerts`):**
   - `ViewState` memuat `versi_kontrak = 1`, `screen` (`Masuk`, `BukaKasir`, `Jual`, `Bayar`, `TutupKasir`, `StatusSinkron`), `cashier`, `session`, `cart`, `held_carts`, `payment`, `search`, `sync`, `alerts`, dan `print_queue`.
   - `UiError` dan `AlertItem` hanya membawa kode tetap tanpa kalimat bahasa UI; terjemahan bahasa berada di UI.
   - Layar `Retur` tidak disertakan di MVP karena dijadwalkan sesudah MVP.
4. **C1 (Konteks sesi aktif & pemulihan setelah mati mendadak):**
   - `MesinKasir` menyimpan kasir yang sedang login, `active_cart_id`, hasil pencarian terakhir, status pembayaran terakhir, dan `catalog_version`.
   - Saat dibuka ulang (`MesinKasir::buka`), `ata-core` langsung membaca database SQLCipher untuk memulihkan sesi kasir terbuka (`closed_at IS NULL`), keranjang `'open'`, antrean cetak `'waiting'`, dan jumlah perintah yang belum tersinkron (`unsent_count`). Kasir tetap wajib login PIN lagi demi keamanan.
5. **D1 (`Scan` & `Search`):**
   - `Scan(barcode)` melakukan pencarian tepat pada primary key `barcode`, memeriksa produk dan harga aktif, membuat keranjang baru otomatis bila belum ada keranjang aktif, lalu menambahkan barang dengan `qty_milli = 1_000`.
   - `Search { query, page }` mencari produk aktif berdasarkan nama (tidak peka huruf besar/kecil memakai indeks `product_name`) atau SKU, berhalaman `20` item per halaman (`has_next` dihitung dengan mengambil `page_size + 1` baris).
   - Target performa cari barcode p99 `< 5 ms` (`docs/Rancangan_Ata_revisi.md` bagian 3) diukur lewat tes khusus.
6. **E1 (`subscribe(observer)` aman tanpa `unsafe`):**
   - Memakai trait `PengamatState: Send + Sync` dengan `Mutex<Vec<(u64, Arc<dyn PengamatState>)>>` serta `subscribe` / `unsubscribe`.
   - Pengamat dipanggil **setelah** kunci `Mutex` state/database dilepas agar tidak terjadi deadlock.
   - Tetap mematuhi `#![forbid(unsafe_code)]` di `ata-core` dan siap dipetakan ke callback interface UniFFI pada Fase 2.
7. **F1 (Sumber jam dan ID unik dari platform):**
   - `MesinKasir` menerima `Arc<dyn SumberJam>` (`sekarang_ms`, `tanggal_bisnis`) dan `Arc<dyn PembuatId>` (`id_baru -> [u8; 16]`).
   - `ata-core::ui` tidak bergantung langsung pada jam sistem operasi atau generator acak OS sehingga tes deterministik dan mudah diulang.

## Alasan
- Kontrak yang kecil, bertipe kuat, dan berversi menjaga UI native (Android/iOS/Windows/Linux) tetap tipis dan tidak pernah menghitung uang atau membaca database langsung.
- Tidak adanya `unsafe`, `unwrap()`, `expect()`, `panic!`, `todo!()`, maupun `unimplemented!()` menjaga ketahanan jalur kritis kasir.
- Menyuntikkan jam dan pembuat ID memudahkan pengujian kasus penguncian PIN, pergantian tanggal bisnis, dan idempotensi `PayCash`.

## Akibat
- Semua antarmuka platform nanti wajib memasok implementasi `SumberJam` dan `PembuatId` (mis. UUIDv7).
- `ata-core::ui` tetap bebas dari `unsafe`, `unwrap()`, `expect()`, `panic!`, `todo!()`, dan `unimplemented!()`.
