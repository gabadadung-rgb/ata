# RFC-0001: Sinkronisasi Rujukan di `kontrak-kerja.md`

- **Tanggal:** 2026-12-25
- **Status:** Diterima (Pilihan A) — disetujui pemilik proyek
- **Terkait:** `.agents/rules/kontrak-kerja.md`

## Masalah
Setelah pemeriksaan dokumen repo, ditemukan dua rujukan di `.agents/rules/kontrak-kerja.md` yang belum sesuai dengan isi `docs/`:
1. Baris 8 menyebut `docs/Rancangan_Ata_akuntansi.md` sebagai acuan utama, padahal file tersebut sebelumnya belum ada di repo (kini sudah diunggah pemilik ke `docs/Rancangan_Ata_akuntansi.md`).
2. Baris 26 menulis *"Jangan menambah hal yang ditunda (lihat rancangan 1.1)"*, padahal `docs/Rancangan_Ata_revisi.md` tidak memiliki sub-bagian `1.1`; daftar "Ditunda sampai terbukti perlu" berada di **bagian 4**.

## Pilihan
1. **Pilihan A (disarankan):** Perbarui baris 8 untuk memberi catatan bahwa `docs/Rancangan_Ata_akuntansi.md` akan ditambahkan sebelum Fase 4B, dan perbarui baris 26 dari `rancangan 1.1` menjadi `rancangan bagian 4`.
2. **Pilihan B:** Biarkan `kontrak-kerja.md` apa adanya dan unggah `docs/Rancangan_Ata_akuntansi.md` terlebih dahulu sebelum mengubah rujukan.

## Untung Rugi
- **Pilihan A:** Kontrak kerja langsung akurat dan tidak menyesatkan agen maupun pembaca baru soal letak bagian yang ditunda.
- **Pilihan B:** Tidak mengubah kontrak sekarang, tetapi rujukan `rancangan 1.1` tetap keliru.

## Saran
Gunakan **Pilihan A**.
