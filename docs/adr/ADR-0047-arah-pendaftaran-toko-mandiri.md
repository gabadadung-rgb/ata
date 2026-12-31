# ADR-0047: Arah Pendaftaran Toko Mandiri di Aplikasi (Opsi A)

- **Tanggal:** 2026-12-31
- **Status:** Diterima sebagai arah produk (belum diimplementasikan)
- **Disetujui oleh:** Pemilik proyek
- **Melengkapi:** `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/adr/ADR-0025-validasi-bootstrap-toko.md`, `docs/adr/ADR-0029-pendaftaran-qr-dan-pemisahan-db.md`, `docs/adr/ADR-0046-standar-pin-6-digit.md` (ADR lama tidak diubah)

## Konteks

Saat ini pendaftaran toko dan perangkat pertama masih memakai CLI admin (`ata-bootstrap-toko` lalu `ata-buat-kode-daftar` yang menghasilkan QR sekali pakai sesuai `ADR-0029`). Pemilik proyek memutuskan arah produk agar pengguna bisa **mendaftar toko secara mandiri** langsung dari aplikasi (Opsi A) supaya admin/developer tidak repot, sementara jalur QR tetap dipertahankan untuk perangkat berikutnya.

Catatan: rincian teknis mendalam (skema kolom email, proteksi anti-spam, dan endpoint API) tetap menunggu tahap implementasi.

## Keputusan

1. **Pendaftaran perangkat pertama memakai Opsi A (daftar mandiri di aplikasi):**
   - Pengguna mengisi Nama Toko, Nama Lengkap pemilik, Email (opsional untuk pemulihan akun & notifikasi), dan PIN 6 digit (`ADR-0046`).
   - Server membuat toko + akun pemilik + mendaftarkan perangkat pertama dalam satu transaksi database.
   - Pengguna tidak perlu memindai QR untuk HP pertama.
2. **Jalur QR (`ADR-0029`) tetap dipakai:**
   - Untuk menambah HP kasir ke-2, ke-3, dan seterusnya dari perangkat pemilik atau web pemilik.
   - Untuk kebutuhan pilot/pengujian awal sebelum endpoint daftar mandiri selesai dibangun.
3. **Belum dikerjakan sekarang:**
   - Fokus saat ini tetap pada kode yang sudah ada. Implementasi endpoint daftar mandiri, migrasi database email, dan layar Daftar baru akan dikerjakan terpisah setelah server cloud & layar kasir inti siap.

## Alasan

- Pengalaman pengguna lebih mandiri dan profesional dibanding harus menunggu admin membuatkan QR.
- Mengurangi beban operasional admin/developer saat jumlah toko bertambah.
- Tidak mengganggu jalur pilot/QR yang sudah selesai dan teruji di kode saat ini.

## Akibat

- Sebelum implementasi daftar mandiri dimulai, tetap wajib ditentukan:
  1. Penyimpanan & verifikasi kolom `email` (lewat file migrasi baru; migrasi lama tidak diubah).
  2. Mekanisme pembatas spam pembuatan toko palsu (*rate limiting* / anti-bot) dan idempotensi permintaan.
  3. Pembuatan `store_code` otomatis oleh server (mis. `T01`).
- Seluruh validasi dan pembuatan kunci perangkat tetap harus melalui `ata-core` / `ata-ffi` / `KlienSinkronHttps.kt` (`ADR-0045`).
