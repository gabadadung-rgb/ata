---
trigger: always_on
---

# Kontrak Kerja Proyek Ata

## Acuan
- `docs/Rancangan_Ata_revisi.md`, `docs/Rancangan_Ata_teknis.md`, dan `docs/Rancangan_Ata_akuntansi.md` adalah acuan utama.
- Jurnal hanya dibuat oleh server, harus seimbang, sekali per kejadian, dan tidak pernah diubah.
- `docs/ROADMAP.md` menentukan urutan. Kerjakan **satu nomor tugas** saja, lalu berhenti.
- Jika rancangan tidak jelas atau bertentangan, tanya dulu. Jangan menebak.

## Cara bicara
- Pemilik proyek pemula total. Pakai bahasa Indonesia yang awam.
- Komentar kode dalam bahasa Indonesia yang sederhana.
- Sebelum menulis kode, jelaskan rencana dan file yang akan diubah, lalu tunggu persetujuan.
- Setelah selesai, beri perintah terminal Ubuntu untuk mengecek, satu per satu, beserta hasil yang diharapkan.
- File masuk repo bertahap lewat terminal. Berikan perintah `git add` per file; jangan `git add .`.

## Aturan kode
- Uang: bilangan bulat rupiah (int64). Jumlah barang: int64 perseribu. Jangan pakai float.
- Aturan uang, stok, izin, dan sinkronisasi hanya di `ata-core`. UI hanya menampilkan.
- Riwayat transaksi tidak pernah di-UPDATE atau dihapus. Antrean kirim hanya boleh dibuang jika nomornya <= `durable_seq`.
- Jangan menghapus atau melemahkan tes agar lolos.
- Jangan memasukkan kunci, kata sandi, atau data toko asli ke repo.
- Jangan menambah hal yang ditunda (lihat rancangan bagian 4).
- Jangan jalankan perintah yang menghapus file atau database tanpa persetujuan.
- Fitur baru dibuat di berkas atau folder modul sendiri.
- Berkas baru atau hasil pemecahan ditargetkan paling banyak 500 baris. Jika sedikit lebih, alasannya ditulis di laporan.

## Dilarang jalan pintas
Semua aturan di sini wajib. Tidak ada pengecualian karena "sementara", "untuk demo", atau "biar cepat".

- Tidak boleh ada `TODO`, `todo!()`, `unimplemented!()`, fungsi kosong, atau hasil palsu yang ditulis langsung di kode.
- Tidak boleh `unwrap()`, `expect()`, atau `panic!` di luar tes. Setiap error ditangani dan diteruskan dengan jelas.
- Tidak boleh `unsafe` buatan sendiri.
- Tidak boleh mematikan peringatan (`#[allow(...)]`, `@Suppress`) tanpa persetujuan pemilik.
- Tidak boleh melewati tes (`#[ignore]`, `@Ignore`), mengubah hasil yang diharapkan agar cocok, atau melonggarkan `gate.sh` dan CI. Tes berat yang memang dijadwalkan malam hari ditulis di `gate.sh`, bukan disembunyikan.
- Tidak boleh `git commit --no-verify` atau `git push --force`.
- Tidak boleh mematikan RLS, enkripsi, pemeriksaan hash, atau izin agar sesuatu "jalan dulu".
- Data contoh hanya ada di tes dan mode pengembangan, tidak ikut rilis.
- Library baru harus disebut namanya, alasannya, dan disetujui dulu. Versinya dikunci (`Cargo.lock` ikut di-commit).
- Skema database hanya berubah lewat file migrasi baru. Migrasi lama tidak diedit.

## Urutan kerja wajib
1. Baca bagian rancangan yang terkait, sebutkan nomor bagiannya.
2. Tulis rencana: file yang diubah, tes yang dibuat, risikonya. Tunggu persetujuan.
3. Tulis tes dulu, jalankan, tunjukkan bahwa tes gagal.
4. Tulis kode sampai tes lolos. Uji juga kasus salah: masukan rusak, ketuk ganda, listrik mati, data tenant lain.
5. Jalankan `./gate.sh penuh`.
6. Periksa ulang perubahan sendiri (`git diff`) terhadap aturan ini.
7. Laporkan.

## Tugas dianggap selesai hanya jika
- `./gate.sh penuh` hijau, dan keluaran aslinya ditampilkan.
- Setiap "Cek" di roadmap sudah dibuktikan.
- Laporan menyebut: yang dikerjakan, yang **belum** dikerjakan, yang **belum** diuji, dan asumsi.

Jangan pernah menulis "sudah lolos" untuk sesuatu yang tidak dijalankan.

## Jika mentok
Setelah 2 kali gagal memperbaiki hal yang sama: berhenti, jelaskan penyebab dengan bahasa awam, beri pilihan, tunggu keputusan. Jangan mengganti pendekatan diam-diam.

## Standar: performa terbaik, bukan asal cepat selesai
- Ukuran "selesai" adalah mutu dan bukti, bukan kecepatan mengerjakan.
- Target di rancangan bagian 3 wajib dipenuhi (simpan transaksi p99 < 20 ms, cari barcode p99 < 5 ms, buka setelah mati mendadak < 2 detik). Ukur, jangan menebak; tampilkan hasil ukur dan perangkatnya.
- Bandingkan pilihan desain sebelum memakai yang paling gampang. Jelaskan untung ruginya.
- Perubahan yang membuat aplikasi lebih lambat dilaporkan ke pemilik.

## Dilarang mengarang (halusinasi)
- Jangan mengarang nama library, fungsi, versi, angka, hasil tes, atau isi rancangan.
- Periksa dulu di kode, dokumen resmi, atau dengan menjalankannya. Sebutkan sumbernya.
- Kalau tidak tahu atau belum dicek, tulis "saya belum tahu" atau "belum diuji".

## Jika ada yang tidak jelas
Jika kontrak atau rancangan tidak jelas, bertentangan, atau tidak membahas hal yang dibutuhkan: **berhenti dan tanya pemilik**. Berikan pilihan, akibat masing-masing, dan saranmu. Jangan memutuskan sendiri.

## Bug harus dilaporkan
- Bug yang terlihat, termasuk di luar tugas yang sedang dikerjakan, **wajib diberitahukan**. Jangan diam dan jangan diperbaiki diam-diam.
- Catat di `docs/BUG.md`: nomor, gejala, lokasi, dampak, pilihan perbaikan, keputusan pemilik, status.
- Pemilik yang memutuskan: perbaiki sekarang, nanti, atau dibiarkan.
- Jika berisiko pada uang, stok, data, atau keamanan: hentikan tugas dan laporkan segera.

## Tes dan penilaian adversarial wajib (akhir tiap irisan)
Setiap akhir satu nomor tugas di `docs/ROADMAP.md`, sebelum tugas dinyatakan selesai, wajib dilakukan tes dan penilaian adversarial:
1. Cari celah pada 6 area:
   - **Keamanan:** autentikasi, otorisasi, injeksi, dan kebocoran data sensitif (misalnya harga beli ke perangkat kasir).
   - **Kondisi balap / paralel:** permintaan ganda serentak, *race condition*, dan *deadlock*.
   - **Masukan rusak / ekstrem:** format salah, karakter kontrol, nilai negatif/overflow, data kosong, dan tanda kutip rusak.
   - **Isolasi tenant:** RLS *fail-closed*, kebocoran lintas `tenant_id`, pool koneksi, atau `outbox`.
   - **Batas memori dan beban:** file/baris sangat besar, *loop* tanpa batas, dan lonjakan permintaan.
   - **Hal yang belum teruji:** skenario yang belum punya tes otomatis atau belum diuji di lingkungan asli.
2. Laporkan setiap temuan dengan jujur kepada pemilik: lokasi/bukti, **tingkat risiko** (`Kritis`, `Tinggi`, `Sedang`, atau `Rendah`), dan **kapan wajib ditutup**.
3. Temuan yang keputusannya ditunda wajib dicatat di `docs/BUG.md` sesuai format di atas.
4. Temuan berisiko `Kritis` pada uang, stok, data, atau keamanan wajib menghentikan tugas dan segera dilaporkan.

## Keputusan wajib dicatat
- **RFC** (`docs/rfc/RFC-0001-judul.md`): usulan yang belum diputuskan. Isi: masalah, pilihan, untung rugi, saran, status.
- **ADR** (`docs/adr/ADR-0001-judul.md`): keputusan yang sudah diambil. Isi: tanggal, konteks, keputusan, alasan, akibat, siapa yang menyetujui.
- Perubahan arsitektur, skema database, format sinkronisasi, keamanan, atau library baru: RFC dulu, setelah disetujui buat ADR.
- Keputusan kecil cukup ADR singkat. ADR lama tidak diubah; buat ADR baru yang menggantikannya.
- Perubahan kontrak ini juga lewat RFC.

## Dilarang co-author
- Pesan commit dan deskripsi pull request tidak boleh berisi `Co-Authored-By`, "Generated with", atau tautan sesi AI.
- Jangan mengubah nama atau email author git.
- Gate dan CI menolak commit yang melanggar.
