# ADR-0017: Pendaftaran Perangkat dengan Kode Sekali Pakai dan Kunci Ed25519

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/rfc/RFC-0008-daftar-perangkat.md`, `docs/ROADMAP.md` tugas `3.3`, `docs/Rancangan_Ata_revisi.md` bagian 4.3, 6, 8, 10, 10.1, 12, 13.1–13.3, `docs/adr/ADR-0014-postgresql-19-dan-skema-server.md`, `docs/adr/ADR-0016-api-terima-perintah-server.md`

## Konteks
Tugas `3.3` memerlukan mekanisme pendaftaran perangkat kasir baru dengan syarat kode daftar tidak bisa dipakai dua kali, menggunakan peran database `ata_app` dengan RLS *fail-closed* (`set_config('app.tenant_id', $1, true)`), tanpa mengubah migrasi `0001–0003`.

## Keputusan
1. **Rincian rancangan bagian 4.3:** ditambahkan langsung ke `docs/Rancangan_Ata_revisi.md`.
2. **Migrasi baru `server/migrations/0004_device_enrollment.sql`:**
   - Tabel `device_enrollment_code` ber-tenant dengan `ENABLE` dan `FORCE ROW LEVEL SECURITY` (`tenant_id = current_setting('app.tenant_id')::uuid`, Pilihan A *fail-closed*).
   - Kode daftar asli **tidak disimpan**; hanya `code_hash` (32 byte, `BLAKE3_derive_key("ata.enroll.code.v1", kode_raw)`).
   - Hak peran `ata_app`: `SELECT`, `INSERT`, dan `UPDATE` terbatas hanya pada kolom `(used_at, used_by_device_id, revoked_at, revoked_by)` — tanpa `DELETE`.
   - Tidak mengubah migrasi `0001–0003`.
3. **Dependensi langsung di `crates/ata-server/Cargo.toml` (tanpa crate baru di `Cargo.lock`):**
   - `blake3 = "=1.8.9"` (sudah dipakai `ata-core`) untuk hash kode daftar berdomain.
   - `aws-lc-rs = "=1.20.0"` (sudah ada di `Cargo.lock` lewat `rustls`) untuk CSPRNG pembuat kode daftar dan verifikasi tanda tangan Ed25519 (*proof of possession*).
4. **Pilihan 2B (keamanan *fail-closed*):**
   - Endpoint HTTP yang dibuka di tugas `3.3` hanya `POST /v1/devices/enroll`.
   - Pembuatan kode daftar disediakan lewat fungsi internal `StorePg::buat_kode_daftar` (siap dipanggil CLI admin atau layanan autentikasi pemilik nanti) sehingga tidak ada endpoint HTTP pencetak kode tanpa autentikasi.
5. **Pilihan 3A (sesuai urutan TLA+):**
   - Di `POST /v1/commands`, status `draining` tetap ditolak dengan `DEVICE_REJECTED` sampai tugas `5.1` (model TLA+ `draining` dan pemulihan perangkat selesai).
6. **Jaminan sekali pakai atomik:**
   - Dalam satu transaksi database dengan `FOR UPDATE` pada baris `(tenant_id, code_hash)`, server memverifikasi kode belum dipakai, belum dicabut, belum kedaluwarsa (`expires_at > now()`), memverifikasi tanda tangan Ed25519 *proof of possession*, membuat baris `device` baru berstatus `active`, lalu menandai `used_at = now()` dan `used_by_device_id`.

## Alasan
- Mencegah penggunaan ulang kode daftar baik secara berurutan maupun serentak/paralel.
- Memastikan perangkat benar-benar memegang kunci privat Ed25519 pasangannya saat mendaftar.
- Menjaga permukaan serangan kecil (tanpa endpoint cetak kode tanpa login) dan mematuhi urutan TLA+ di ROADMAP.

## Akibat
- Endpoint HTTP pembuatan kode daftar untuk pemilik/manajer baru dibuka setelah layanan autentikasi admin/passkey tersedia.
- Perilaku penerimaan antrean `draining` baru diaktifkan setelah tugas `5.1`.
