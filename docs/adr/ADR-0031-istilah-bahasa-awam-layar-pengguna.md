# ADR-0031: Aturan Istilah Bahasa Sehari-hari pada Layar Pengguna Android

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/BUG.md` (`BUG-0056`), `docs/adr/ADR-0022-kirim-antrean-dan-status-sinkron.md`, `docs/adr/ADR-0029-pendaftaran-qr-dan-pemisahan-db.md`, `docs/adr/ADR-0030-hapus-tombol-kirim-sekarang.md`

## Konteks
Pengguna aplikasi kasir Ata adalah pemilik dan kasir warung/toko nonteknis. Pada pengujian awal PR #38/#39 ditemukan banyak istilah teknis yang tampil di layar (`Ata Core`, `ata-core`, `database`, `server`, `server toko`, `sinkron`/`tersinkron`, `perintah`, `QR lama`, `Versi inti`, `JSON`, `UUID`/`ID Toko`, `build debug`, dan pesan error dari `Keystore`). Selain itu, kata **"toko"** sebelumnya dipakai rancu baik untuk warung pengguna maupun untuk pengelola/pusat sistem.

## Keputusan
Seluruh teks yang dilihat pengguna di layar Android wajib mengikuti aturan istilah berikut:
1. **"toko"** **hanya** berarti warung/toko milik pengguna aplikasi.
2. Pembuat dan pengelola sistem disebut **"Ata"**.
3. **"server"** → **"pusat Ata"**.
4. **"alamat toko"** / **"alamat server"** yang berisi URL → **"alamat pusat Ata"**.
5. **"admin toko"** sebagai pemberi kode pendaftaran → **"tim Ata"**.
6. Frasa **"server toko"** tidak boleh dipakai.
7. **"sinkron"** / **"tersinkron"** → **"kirim data"** / **"terkirim"**.
8. Judul layar **"Status sinkron"** berubah menjadi **"Status kirim data"**.
9. Istilah teknis berikut tidak boleh muncul di layar pengguna: `Ata Core`, `ata-core`, `database`, `perintah`, `QR`, `QR lama`, `Versi inti`, `JSON`, `tenant_id`, `UUID`, `build debug`, `Keystore`, `ata.db`, `ata_toko.db`.
10. Pesan error internal yang tidak pernah ditampilkan ke layar pengguna boleh tetap menggunakan istilah teknis untuk kebutuhan debugging/log.
11. Format data di dalam QR pendaftaran **tidak berubah**.

## Akibat
- ADR lama (`ADR-0022`, `ADR-0024`, `ADR-0028`, `ADR-0029`, `ADR-0030`) tidak diubah; istilah baru berlaku untuk tampilan layar dan dokumen baru ke depan.
- Nama kelas/fungsi/enum internal di kode Kotlin/Rust tetap dipertahankan agar perubahan minimal dan aman.
