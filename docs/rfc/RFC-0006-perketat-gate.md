# RFC-0006: Pengetatan Pemeriksaan Otomatis di `gate.sh` dan CI

- **Tanggal:** 2026-12-26
- **Status:** Disetujui (menjadi `ADR-0015`)
- **Terkait:** `.agents/rules/kontrak-kerja.md`, `gate.sh`, `.github/workflows/ci.yml`, `docs/Rancangan_Ata_revisi.md` bagian 17.1–17.2

## Masalah
`gate.sh` saat ini sudah memeriksa `cargo fmt`, `cargo clippy` (termasuk larangan `unwrap`/`expect`/`panic`/`todo`/`unimplemented`/`unsafe`), semua tes Rust, `cargo deny`, `gitleaks`, cek larangan `Co-Authored-By`, dan uji skema PostgreSQL 19 di CI (`./gate.sh pg`).

Namun, ada **3 aturan penting di `kontrak-kerja.md`** yang saat ini belum dijaga otomatis oleh mesin (baru dijaga lewat tinjauan manual):
1. Larangan mematikan peringatan (`#[allow(...)]`), melewati tes (`#[ignore]`, `@Ignore`), dan memakai `float` (`f32`/`f64`) di `ata-core` untuk uang atau jumlah barang.
2. Larangan mengedit atau menghapus file migrasi database lama (`server/migrations/*.sql`) setelah masuk ke `main`.
3. Tidak adanya pemeriksaan statis (`shellcheck`) untuk skrip shell proyek (`gate.sh`, `server/terapkan_migrasi.sh`, `server/tests/uji_skema_pg.sh`, `scripts/*.sh`).

Hasil pengecekan awal repo per 26 Desember 2026:
- Tidak ditemukan `#[allow(...)]`, `#[ignore]`, `@Ignore`, maupun `f32`/`f64` di `crates/ata-core`, `crates/ata-ffi`, dan `android/app/src`.

## Pilihan
1. **Cek otomatis aturan kode terlarang (`scripts/cek-aturan-kode.sh`):**
   - **A1:** Tetap manual lewat review.
   - **A2:** Tambah skrip ringan berbasis `rg`/`grep` di `./gate.sh penuh` yang menolak:
     - `#[allow(` dan `#[ignore]` pada `crates/ata-core` dan `crates/ata-ffi`.
     - `@Ignore` pada `android/app/src`.
     - `\bf(32|64)\b` pada `crates/ata-core/src` (uang/jumlah wajib `int64`).
2. **Penjaga migrasi database lama (`scripts/cek-migrasi-lama.sh`):**
   - **B1:** Tetap manual lewat review.
   - **B2:** Tambah pemeriksaan di `./gate.sh penuh` (bila ada branch acuan `origin/main` atau di event `pull_request` GitHub Actions) yang menolak perubahan (`M`) atau penghapusan (`D`) pada file `server/migrations/*.sql` yang sudah ada di basis branch. File baru (`A`) tetap diperbolehkan.
3. **Pemeriksaan statis skrip shell (`shellcheck`):**
   - **C1:** Tidak memakai `shellcheck`.
   - **C2:** Pasang `shellcheck` versi terkunci di GitHub Actions CI dan jalankan di `./gate.sh penuh` untuk `gate.sh`, `server/terapkan_migrasi.sh`, `server/tests/uji_skema_pg.sh`, dan `scripts/*.sh`.

## Untung rugi
- **A2** sangat cepat (< 1 detik), tanpa dependensi tambahan, dan langsung mencegah pelanggaran aturan kontrak masuk ke repo. Risikonya: jika suatu saat benar-benar ada pengecualian yang disetujui pemilik (misalnya `#[allow(...)]` untuk kode buatan pihak ketiga), pengecualian harus dicatat eksplisit dengan alasan dan persetujuan pemilik (ADR).
- **B2** menjaga riwayat migrasi produksi tetap utuh dan tidak pernah diedit diam-diam. Hanya aktif saat ada referensi basis (`origin/main` atau base SHA PR).
- **C2** menangkap bug kutip, variabel kosong, atau kesalahan shell lain lebih awal.

## Saran
Setujui **A2, B2, dan C2**. Pemilik proyek menyetujui **A2, B2, dan C2** dengan syarat semua pengecekan baru hanya dijalankan di **GitHub Actions CI (`./gate.sh penuh`)**, tidak ditambahkan ke `./gate.sh cepat` (lokal/laptop) agar perangkat lokal tetap ringan.
