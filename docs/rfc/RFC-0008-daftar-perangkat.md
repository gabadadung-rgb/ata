# RFC-0008: Pendaftaran Perangkat (Bagian 4.3)

- **Status:** Diterima (dicatat di `ADR-0017`)
- **Tanggal:** 2026-12-26
- **Terkait:** `docs/ROADMAP.md` tugas `3.3`, `docs/Rancangan_Ata_revisi.md` bagian 4.3, 6, 8, 10, 10.1, 12, 13.1–13.3

## Masalah
Tugas `3.3` ("Daftar perangkat") merujuk `rancangan 4.3` yang sebelumnya belum dirinci di `docs/Rancangan_Ata_revisi.md`. Diperlukan spesifikasi jelas untuk:
1. Cara membuat dan menukar kode daftar sekali pakai agar tidak bisa dipakai dua kali (termasuk saat request datang bersamaan).
2. Masa berlaku kode daftar.
3. Format dan pembuktian kepemilikan kunci publik perangkat (Ed25519).
4. Aturan status perangkat `active` / `draining` / `revoked` / `lost` serta hubungannya dengan `POST /v1/commands` (tugas `3.2`).

## Pilihan
1. **Endpoint pembuatan kode daftar (`enrollment-code`):**
   - **A:** Buka endpoint HTTP `POST /v1/devices/enrollment-codes` dengan cek peran `owner`/`manager` di DB tanpa autentikasi sesi/passkey penuh dulu.
   - **B:** Hanya buka `POST /v1/devices/enroll` di API HTTP; pembuatan kode dilakukan lewat fungsi internal `StorePg` (siap dipakai CLI admin atau layanan autentikasi pemilik nanti).
2. **Status `draining` di `POST /v1/commands`:**
   - **A:** Tetap tolak `draining` dengan `DEVICE_REJECTED` sampai tugas `5.1` (model TLA+ `draining` selesai).
   - **B:** Langsung izinkan `draining` sampai `drain_until` pada tugas `3.3`.

## Untung Rugi
- **1B** jauh lebih aman (*fail-closed*) karena tidak membuka endpoint pencetak kode daftar ke jaringan sebelum login pemilik/passkey tersedia.
- **2A** menjaga urutan kerja proyek: `draining` wajib dimodelkan di TLA+ pada tugas `5.1` sebelum dipakai di produksi.

## Keputusan / Saran
Pemilik menyetujui **1B**, **2A**, migrasi baru `0004_device_enrollment.sql`, dan pemakaian langsung `blake3 = "=1.8.9"` serta `aws-lc-rs = "=1.20.0"` (keduanya sudah ada di `Cargo.lock`).
