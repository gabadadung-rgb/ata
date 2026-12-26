# Daftar Temuan dan Bug Proyek Ata

Format mengikuti `.agents/rules/kontrak-kerja.md`: nomor, gejala, lokasi, dampak, pilihan perbaikan, keputusan pemilik, dan status.

---

## BUG-0001: Belum ada rate limit di `POST /v1/devices/enroll`
- **Gejala:** Endpoint pendaftaran perangkat publik belum membatasi jumlah permintaan per IP/tenant.
- **Lokasi:** `crates/ata-server/src/handler.rs` (`daftar_perangkat`).
- **Dampak:** Kode acak 128-bit tetap sangat sulit ditebak, tetapi permintaan massal dapat membebani CPU (verifikasi tanda tangan Ed25519) dan pool koneksi PostgreSQL saat server dibuka ke internet.
- **Pilihan perbaikan:** (A) Pasang rate limit di reverse proxy / middleware Axum saat deployment server sungguhan (tugas `5.5`). (B) Tambah middleware rate limit sekarang di tugas `3.3`.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.5` (sebelum dibuka ke internet / pilot toko).
- **Status:** Terbuka (ditunda ke `5.5`).

## BUG-0002: `POST /v1/commands` belum mengautentikasi request memakai kunci publik perangkat / mTLS
- **Gejala:** Kunci publik Ed25519 perangkat sudah tersimpan di tabel `device` hasil tugas `3.3`, tetapi endpoint penerima perintah masih membaca `tenant_id` dari header Protobuf tanpa memverifikasi mTLS atau tanda tangan HTTP per perintah.
- **Lokasi:** `crates/ata-server/src/handler.rs` (`terima_perintah`) dan `crates/ata-server/src/store.rs` (`terima_perintah`).
- **Dampak:** Aman selama belum dibuka ke jaringan publik; berisiko tinggi jika dipakai di server sungguhan sebelum autentikasi perangkat dipasang.
- **Pilihan perbaikan:** (A) Aktifkan mTLS/verifikasi tanda tangan Ed25519 per perintah pada tugas `5.5` sesuai `ADR-0016`. (B) Kerjakan lebih awal sebelum `5.5`.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.5` (dan wajib lolos tinjauan keamanan sebelum pilot).
- **Status:** Terbuka (ditunda ke `5.5`).

## BUG-0003: Belum ada fungsi admin pencabutan kode daftar (`revoke`) dan transisi status perangkat (`draining`/`revoked`/`lost`)
- **Gejala:** `StorePg` baru menyediakan `buat_kode_daftar`, `tukar_kode_daftar`, dan helper `StatusPerangkat::boleh_pindah_ke`. Belum ada fungsi DB/CLI untuk mencabut kode daftar belum terpakai atau mengubah status perangkat menjadi `draining`, `revoked`, atau `lost`.
- **Lokasi:** `crates/ata-server/src/store.rs` dan `crates/ata-server/src/enroll.rs`.
- **Dampak:** Operator belum punya jalur aplikasi untuk menandai perangkat hilang atau mencabut kode daftar yang salah buat tanpa akses SQL admin.
- **Pilihan perbaikan:** (A) Tambahkan bersama pemodelan TLA+ `draining` dan pemulihan perangkat pada tugas `5.1`. (B) Buat PR terpisah sebelum `5.1`.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.1`.
- **Status:** Terbuka (ditunda ke `5.1`).

## BUG-0004: Belum ada tes integrasi eksplisit untuk kode `revoked` dan konflik `device_code`/`public_key` ganda
- **Gejala:** Penolakan kode yang sudah dicabut (`revoked_at IS NOT NULL`) dan konflik unik `23505` (`device_code` ganda atau `public_key` ganda) sudah ditangani di kode dan constraint database (`0004_device_enrollment.sql`), tetapi belum memiliki test case terpisah di `daftar_perangkat_pg.rs`.
- **Lokasi:** `crates/ata-server/tests/daftar_perangkat_pg.rs`.
- **Dampak:** Rendah; jaminan sudah ada di kode dan constraint PostgreSQL, tetapi belum dibuktikan lewat skenario uji integrasi tersendiri.
- **Pilihan perbaikan:** (A) Tambahkan sekalian pada tugas `5.1` saat fungsi `revoke`/transisi status dibuat. (B) Tambah PR tes terpisah sekarang.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.1`.
- **Status:** Terbuka (ditunda ke `5.1`).

## BUG-0005: Belum ada log audit terpisah untuk pendaftaran perangkat berhasil/gagal berulang
- **Gejala:** Pendaftaran perangkat baru hanya memperbarui tabel `device` dan `device_enrollment_code`; belum ada catatan log audit khusus yang tidak bisa diubah untuk melacak percobaan gagal berulang atau siapa yang menyetujui.
- **Lokasi:** `crates/ata-server/src/store.rs` (`buat_kode_daftar`, `tukar_kode_daftar`).
- **Dampak:** Rendah selama pengembangan; menyulitkan investigasi keamanan saat sistem sudah beroperasi di toko.
- **Pilihan perbaikan:** (A) Tambahkan pada tugas `5.5` (sebelum pilot, sesuai rancangan bagian 13). (B) Buat tabel audit sekarang.
- **Keputusan pemilik:** Dikerjakan nanti pada tugas `5.5`.
- **Status:** Terbuka (ditunda ke `5.5`).

---

## Catatan keputusan lain (dibiarkan)
- **Perbedaan status HTTP `404` vs `409` vs `410` pada `POST /v1/devices/enroll`:** Dibiarkan karena risiko enumerasi pada kode acak 128-bit sangat kecil, sementara pesan error yang jelas membantu pengguna/kasir saat salah ketik atau kode kedaluwarsa.
