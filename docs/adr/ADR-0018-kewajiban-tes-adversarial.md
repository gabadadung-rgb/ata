# ADR-0018: Kewajiban Tes dan Penilaian Adversarial di Akhir Tiap Irisan Pekerjaan

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/rfc/RFC-0009-kewajiban-tes-adversarial.md`, `.agents/rules/kontrak-kerja.md`, `docs/ROADMAP.md`, `docs/BUG.md`

## Konteks
Kontrak kerja sudah mewajibkan tes kasus salah, tetapi belum mewajibkan penilaian adversarial terstruktur di setiap akhir satu nomor tugas `ROADMAP.md` beserta kewajiban melaporkan tingkat risiko, kapan wajib ditutup, dan mencatat temuan yang ditunda ke `docs/BUG.md`.

## Keputusan
Menambahkan bagian **"Tes dan penilaian adversarial wajib (akhir tiap irisan)"** di `.agents/rules/kontrak-kerja.md`:
1. Berlaku di setiap akhir satu nomor tugas `docs/ROADMAP.md`.
2. Wajib mencari celah pada 6 area: keamanan, kondisi balap/paralel, masukan rusak/ekstrem, isolasi tenant, batas memori/beban, dan hal yang belum teruji.
3. Setiap temuan wajib dilaporkan jujur dengan tingkat risiko (`Kritis`, `Tinggi`, `Sedang`, atau `Rendah`) dan kapan wajib ditutup.
4. Temuan yang ditunda wajib dicatat di `docs/BUG.md`.

## Alasan
- Menangkap celah keamanan, konsistensi, dan skalabilitas sejak dini saat perbaikannya masih murah.
- Menjaga daftar risiko proyek tetap terlihat jelas dan tidak hilang di riwayat percakapan.

## Akibat
- Setiap laporan akhir tugas ROADMAP wajib menyertakan hasil tes & penilaian adversarial ini.
- Tugas `3.4` (Impor CSV) langsung menjadi tugas pertama yang menerapkannya.
