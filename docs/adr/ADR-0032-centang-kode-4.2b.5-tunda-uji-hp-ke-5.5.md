# ADR-0032: Centang `4.2b.5` Secara Kode dan Tunda Uji Pendaftaran HP/HTTPS ke `5.5`

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/ROADMAP.md` (`4.2`, `4.2b`, `4.2b.5`, `5.5`), `docs/adr/ADR-0029-pendaftaran-qr-dan-pemisahan-db.md`, `docs/BUG.md` (`BUG-0051`, `BUG-0053`, `BUG-0055`, `BUG-0056`)

## Konteks
Seluruh kode tugas `4.2b.5` (`4.2b.5a`–`4.2b.5d`) serta perbaikan lanjutan `BUG-0055` dan `BUG-0056` sudah selesai dan lolos CI di `main`. Pemilik juga sudah menguji sebagian layar di HP asli (keluar Mode Latihan lewat tombol Pilihan Awal maupun tombol Kembali HP setelah aplikasi dibuka ulang, serta bahasa sehari-hari di layar).

Namun, uji pendaftaran *end-to-end* di HP asli dengan server HTTPS asli (pindai QR fisik, penyimpanan kunci Keystore asli, proses daftar ke server HTTPS, dan unduhan awal penuh) **belum dilakukan** karena server HTTPS produksi belum tersedia sampai tugas `5.5`.

## Keputusan
1. **`4.2b.5` dicentang sebagai selesai secara kode**, dengan catatan tegas di `docs/ROADMAP.md` bahwa **uji pendaftaran BELUM dilakukan**.
2. **Uji pendaftaran di HP asli dengan server HTTPS asli** (pindai QR, penyimpanan kunci, daftar, unduhan awal) **ditunda ke tugas `5.5`**.
3. **`BUG-0051`** (pemulihan alamat pusat Ata ketika sudah terdaftar dan `initialSyncDone == true`) dan **`BUG-0053`** (penjaga `sedangMendaftar` di tingkat ViewModel saat kembali ke Pilihan Awal / ganti mode) **wajib ditutup sebelum `5.5`**.
4. **`4.2` dan `4.2b` tetap belum dicentang** sampai seluruh uji integrasi/lapangan yang tersisa benar-benar selesai dan terbukti.
5. ADR lama (`ADR-0029` dan lainnya) tidak diubah.

## Akibat
- Progres kode `4.2b.5` tercatat jelas di `docs/ROADMAP.md` tanpa mengklaim uji pendaftaran HP/HTTPS sudah lolos.
- Daftar uji pendaftaran dan dua bug wajib (`BUG-0051`, `BUG-0053`) terkunci di tugas `5.5`.
