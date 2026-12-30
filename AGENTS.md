# AGENTS.md — Aturan Keras Proyek Ata

Aturan ini wajib dipatuhi oleh **semua agen AI dan kontributor** tanpa pengecualian.
Rujukan utama lain: `.agents/rules/kontrak-kerja.md` dan `docs/adr/ADR-0045-penghalang-ketat-thin-ui.md`.

## 1. Rust Core, Thin UI
- **Seluruh logika bisnis berada di `ata-core` (Rust)** dan diakses dari Android lewat **UniFFI** (`ata-ffi`), tanpa *zero-copy* dan tanpa `unsafe`.
- **Kotlin Android (`android/app/src/main/java/id/ata/kasir/`) HANYA boleh:**
  1. Merender *state* yang sudah dihitung dan dikirim dari Rust.
  2. Menerima ketikan, ketukan, dan navigasi layar.
  3. Mengakses perangkat keras Android (kamera, pemindai ML Kit mentah, Keystore).
  4. Mengirim/menerima HTTPS di berkas jaringan yang diizinkan (`KlienSinkronHttps.kt`).
- **Dilarang di Kotlin:** hitungan uang/stok, pembulatan, konversi satuan/skala `milli`, *float*, validasi aturan bisnis/harga/modal (`harga_beli`/`harga_setor`), aturan izin/peran, akses database langsung, parsing JSON protokol di luar daftar izin, dan pemotongan nama/ukuran barang dengan `.take(...)`.

## 2. Penghalang Otomatis (Wajib Hijau)
- `scripts/cek-thin-ui.sh` dan `scripts/uji-cek-thin-ui.sh` wajib lolos di `./gate.sh penuh` dan CI GitHub Actions.
- **Dilarang** menambah pengecualian baru ke `scripts/thin-ui-utang.txt`, melemahkan pola di `scripts/cek-thin-ui.sh`, atau mematikan cek di `gate.sh`/CI **tanpa persetujuan tertulis pemilik proyek**.
- Berkas `scripts/thin-ui-utang.txt` **hanya boleh menyusut** sampai kosong (`0` baris aturan) pada Tahap 2.

## 3. Disiplin Perubahan
- Kerjakan satu tugas per PR, tetap draf sampai pemilik menyetujui merge.
- Dilarang `git commit --no-verify`, `git push --force`, `Co-Authored-By`, atau mengubah file migrasi lama.
- Jangan membuat data contoh/login palsu di build rilis.
