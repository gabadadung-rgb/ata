# ADR-0013: Layar Tutup Kasir dan Ringkasan Hasil Tutup Kasir (Android)

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek

## Konteks
Tugas `2.5` di `docs/ROADMAP.md` meminta layar **Tutup kasir** di Android Jetpack Compose tanpa perhitungan uang atau selisih di UI. Seluruh aturan penutupan sesi (`Action::CloseSession`, `LastCloseView`, `Navigate(Screen::TutupKasir)`) sudah tersedia dan teruji di `ata-core`.

## Keputusan
1. **Tanpa perubahan `ata-core`, tanpa migrasi DB, dan tanpa library baru.**
2. **Perluasan kontrak `ata-ffi`:**
   - Menambahkan `FfiAction::CloseSession { counted_cash, deposited_cash }`.
   - Menambahkan `FfiLastCloseView { session_id, expected_cash, counted_cash, difference, deposited_cash }`.
   - Menambahkan `last_close: Option<FfiLastCloseView>` pada `FfiViewState`.
   - Seluruh pemetaan tetap bebas dari `unwrap`, `expect`, `panic`, dan `unsafe`.
3. **Layar baru `LayarTutupKasir.kt`:**
   - Mengikuti sistem preset tema di `AtaTheme.kt` (**Forest & Batu**, **Midnight Slate**, **Espresso & Krim**) dan angka tabular (`fontFeatureSettings = "tnum"`).
   - `LayarTutupKasir`: menampilkan ringkasan sesi dari `ata-core` (kasir aktif, peran, tanggal bisnis, modal awal, kas seharusnya, peringatan bila ada perintah belum tersinkron), input **Uang dihitung (Rp)** dan **Uang disetor (Rp)**, tombol bantu **Setor Semua** (menyalin teks input uang dihitung ke kolom uang disetor), dialog konfirmasi singkat sebelum menutup sesi, serta tombol **Kembali ke Jual** dan **Tema**.
   - `LayarHasilTutupKasir`: ditampilkan tepat setelah `CloseSession` berhasil (saat `state.screen == FfiScreen.BUKA_KASIR` dan `state.lastClose != null`), menampilkan kas seharusnya, uang dihitung, uang disetor, dan **selisih** dari `ata-core` (penanda visual *Pas* / *Lebih* / *Kurang*), serta tombol **Buka sesi baru** dan **Keluar (Logout)**.
4. **Akses dari alur kasir (`LayarJual.kt`):**
   - Menambahkan tombol ringkas **Tutup** pada `HeaderJualRingkas` di samping **Tema** dan **Keluar**.
5. **Aturan UI tipis:**
   - UI tidak menghitung `expected_cash` maupun `difference`. Validasi di `KasirViewModel` hanya memastikan input berupa angka bulat non-negatif sebelum diteruskan ke `ata-core`.

## Alasan
- Memanfaatkan langsung `Action::CloseSession` dan `LastCloseView` yang sudah teruji di `ata-core` menjaga kontrak tetap kecil dan konsisten.
- Dialog konfirmasi mencegah kasir menutup sesi secara tidak sengaja karena salah ketuk.

## Akibat
- Verifikasi visual, mode pesawat, *force close*, dan alur fisik di HP Android dilakukan oleh pemilik proyek pada artifact APK debug dari GitHub Actions.
- Rekonsiliasi non-tunai (EDC/QRIS) tetap menunggu tahap pilot sesuai rancangan bagian 17.
