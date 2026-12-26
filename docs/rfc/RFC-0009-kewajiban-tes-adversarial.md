# RFC-0009: Kewajiban Tes dan Penilaian Adversarial di Akhir Setiap Irisan Pekerjaan

- **Status:** Diterima (dicatat di `ADR-0018`)
- **Tanggal:** 2026-12-26
- **Terkait:** `.agents/rules/kontrak-kerja.md`, `docs/ROADMAP.md`, `docs/BUG.md`

## Masalah
Saat ini `.agents/rules/kontrak-kerja.md` sudah mewajibkan tes kasus salah (masukan rusak, ketuk ganda, listrik mati, data tenant lain) di bagian "Urutan kerja wajib", tetapi belum mewajibkan **penilaian adversarial terstruktur** di setiap akhir satu nomor tugas ROADMAP, termasuk kewajiban melaporkan tingkat risiko, jadwal wajib tutup, dan mencatat temuan yang ditunda ke `docs/BUG.md`.

Akibatnya, risiko seperti tidak adanya *rate limit*, kondisi balap/paralel, celah isolasi tenant, batas memori/beban, dan hal yang belum teruji bisa terlewat atau tidak terdokumentasi secara konsisten.

## Pilihan
1. **A (Saran):** Tambahkan satu bagian khusus **"Tes dan Penilaian Adversarial Wajib (Akhir Tiap Irisan)"** di `.agents/rules/kontrak-kerja.md` yang berlaku untuk setiap akhir satu nomor tugas `docs/ROADMAP.md`:
   - Sebelum tugas dianggap selesai, wajib melakukan tes dan penilaian adversarial yang mencari:
     1. Celah keamanan (autentikasi, otorisasi, injeksi, kebocoran data sensitif).
     2. Kondisi balap / paralel (*race condition*, ganda/serentak, *deadlock*).
     3. Masukan rusak atau ekstrem (format salah, karakter kontrol, nilai negatif/overflow, data kosong).
     4. Celah isolasi tenant (RLS *fail-closed*, lintas `tenant_id`, bocor lewat cache/pool/outbox).
     5. Batas memori dan beban (file/baris sangat besar, *unbounded loop*, *flood* permintaan).
     6. Hal yang belum teruji (skenario yang belum punya tes otomatis atau belum diuji di perangkat/lingkungan asli).
   - Setiap temuan wajib dilaporkan dengan jujur kepada pemilik berisi:
     - Deskripsi temuan dan bukti/lokasi.
     - **Tingkat risiko** (`Kritis`, `Tinggi`, `Sedang`, atau `Rendah`).
     - **Kapan wajib ditutup** (misalnya: sekarang sebelum merge, sebelum tugas tertentu, sebelum pilot toko, atau sesudah MVP).
   - Temuan yang keputusannya **ditunda** wajib dicatat di `docs/BUG.md` sesuai format yang sudah ada.
   - Temuan berisiko `Kritis` pada uang, stok, data, atau keamanan tetap mengikuti aturan berhenti dan lapor segera.
2. **B:** Biarkan `.agents/rules/kontrak-kerja.md` seperti sekarang dan lakukan tinjauan keamanan hanya saat mendekati pilot (tugas `5.5`).

## Untung Rugi
- **Pilihan A** menangkap celah sejak awal ketika perbaikannya masih murah dan menjaga riwayat risiko proyek tetap transparan di `docs/BUG.md`. Sedikit menambah waktu laporan di akhir tiap nomor tugas, tetapi tidak memberatkan laptop pemilik.
- **Pilihan B** lebih singkat per tugas, tetapi risiko menumpuk di akhir dan berpotensi menimbulkan perombakan besar sebelum pilot.

## Saran
Setujui **Pilihan A**. Setelah disetujui pemilik:
1. Status RFC ini diubah menjadi `Diterima`.
2. Dibuat `docs/adr/ADR-0018-kewajiban-tes-adversarial.md`.
3. `.agents/rules/kontrak-kerja.md` diperbarui sesuai rincian di atas.
