# ADR-0025: Validasi Input dan Peran Database `ata-bootstrap-toko`

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (review PR #28)
- **Terkait:** `docs/adr/ADR-0024-sambungan-android-ke-server.md`, `crates/ata-server/src/bootstrap.rs`, `crates/ata-server/src/bin/ata-bootstrap-toko.rs`, `crates/ata-server/tests/bootstrap_toko_pg.rs`, `docs/BUG.md` (`BUG-0029`)

## Konteks
Saat review PR #28 (`4.2b.0`), pemilik meminta pengetatan validasi input dan perlindungan peran database pada CLI internal `ata-bootstrap-toko` sebelum merge.

## Keputusan
1. **PIN bootstrap:** wajib hanya angka ASCII `0`–`9` dengan panjang `6..=12` digit (tidak mengubah `ata_core::sesi::buat_hash_pin` agar tes lama tetap utuh).
2. **Batas panjang dan format teks** (setelah `trim()`, dihitung per karakter):
   - `store_code`: `1..=32` karakter, hanya boleh `A-Z`, `a-z`, `0-9`, dan `-`.
   - `tenant_name`: `1..=120` karakter, tanpa karakter kontrol.
   - `user_name`: `1..=120` karakter, tanpa karakter kontrol.
   - `timezone`: `1..=64` karakter, tanpa karakter kontrol.
3. **Pemeriksaan `timezone` (Pilihan A, 0 library baru):**
   - Diperiksa di dalam transaksi PostgreSQL melalui `SELECT 1 FROM pg_timezone_names WHERE name = $1`.
   - Jika tidak ditemukan, transaksi langsung dibatalkan sehingga tidak ada baris tersimpan di tabel mana pun.
4. **Penolakan peran database istimewa:**
   - Baik CLI `ata-bootstrap-toko` maupun `StorePg::bootstrap_toko` memeriksa `SELECT rolsuper, rolbypassrls FROM pg_roles WHERE rolname = current_user`.
   - Jika `rolsuper` atau `rolbypassrls` bernilai `true`, operasi langsung ditolak sebelum menulis data.
5. **Pengulangan bootstrap (`BUG-0029`):**
   - Perilaku saat bootstrap diulang (membuat tenant ganda) dicatat di `docs/BUG.md` sebagai `BUG-0029` dan ditunda.

## Alasan
- Menghindari salah ketik zona waktu, kode toko aneh, dan PIN lemah sejak awal pembuatan toko.
- Menjaga RLS *fail-closed* dengan memastikan alat operator tidak dijalankan memakai peran superuser atau `BYPASSRLS`.
- Tanpa dependensi baru sehingga `Cargo.lock` tidak berubah.
