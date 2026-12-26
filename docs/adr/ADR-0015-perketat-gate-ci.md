# ADR-0015: Pengetatan Pemeriksaan Otomatis di GitHub Actions CI (`gate.sh penuh`)

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/rfc/RFC-0006-perketat-gate.md`, `.agents/rules/kontrak-kerja.md`, `gate.sh`, `.github/workflows/ci.yml`

## Konteks
Beberapa aturan penting di `kontrak-kerja.md` belum diperiksa secara otomatis oleh mesin. Pemilik menyetujui penambahan pemeriksaan **A2, B2, dan C2** dengan syarat semua pengecekan baru hanya dijalankan di **GitHub Actions CI** (tidak memberatkan laptop/lokal).

## Keputusan
1. **Tidak mengubah `./gate.sh cepat` (lokal/pre-commit):** laptop tetap hanya menjalankan pemeriksaan ringan yang sudah ada.
2. **Cek aturan kode (`scripts/cek-aturan-kode.sh`):**
   - Menolak `#[allow(` dan `#[ignore]` pada `crates/ata-core` dan `crates/ata-ffi`.
   - Menolak `@Ignore` pada `android/app/src`.
   - Menolak `\bf(32|64)\b` pada `crates/ata-core/src`.
3. **Penjaga migrasi database lama (`scripts/cek-migrasi-lama.sh`):**
   - Membandingkan terhadap `ATA_MIGRATION_BASE` (di CI: `github.event.pull_request.base.sha` untuk PR, atau `origin/main` bila tersedia).
   - Menolak perubahan (`M`), penghapusan (`D`), atau penggantian nama/salin pada file `server/migrations/*.sql` yang sudah ada. Hanya penambahan file migrasi baru (`A`) yang diizinkan.
4. **Pemeriksaan statis shell (`shellcheck`):**
   - Dipasang di runner GitHub Actions CI (dan dijalankan oleh `./gate.sh penuh`).
   - Memeriksa `gate.sh`, `server/terapkan_migrasi.sh`, `server/tests/uji_skema_pg.sh`, dan semua `scripts/*.sh`.
5. **Integrasi di `gate.sh penuh`:**
   - Menambah langkah pemeriksaan aturan kode, penjaga migrasi lama, dan `shellcheck` di `jalankan_penuh()`.

## Alasan
- Menjaga aturan kontrak ditegakkan secara otomatis di setiap PR tanpa membebani komputer lokal pemilik proyek.
- Mencegah bug skrip shell, perubahan diam-diam pada migrasi lama, dan masuknya `#[allow]`, `#[ignore]`, atau `float` ke kode inti.

## Akibat
- Seluruh PR ke `main` otomatis diperiksa oleh aturan tambahan ini di GitHub Actions.
- Bila suatu saat ada pengecualian yang disetujui pemilik (misalnya `#[allow(...)]`), pengecualian wajib dicatat lewat ADR baru.
