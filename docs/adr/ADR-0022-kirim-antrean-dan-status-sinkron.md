# ADR-0022: Kirim Antrean, Ulang Otomatis, Tanya Status, dan Layar Status Sinkron

- **Tanggal:** 2026-12-26
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (`1A, 2A, 3A` dengan 5 perbaikan)
- **Terkait:** `docs/rfc/RFC-0012-kirim-antrean-dan-status-sinkron.md`, `docs/ROADMAP.md` tugas `4.2` dan `4.2b`, `docs/BUG.md` (`BUG-0026`), `docs/Rancangan_Ata_teknis.md` bagian 2 dan 4, `docs/Rancangan_Ata_revisi.md` bagian 10.2 dan 14.1, `docs/adr/ADR-0016-api-terima-perintah-server.md`, `docs/adr/ADR-0017-daftar-perangkat.md`, `tla/Sinkronisasi.tla`

## Konteks
Tugas `4.2` membangun mesin pengiriman antrean perintah kasir ke server, ulang otomatis, jalur tanya status perangkat, dan layar **Status sinkron** dengan kondisi laptop pemilik rusak sehingga seluruh tes berjalan di CI GitHub dan pemeriksaan tampilan dilakukan di HP.

## Keputusan
1. **Endpoint tanya status (Pilihan 1A):**
   - Tambah `GET /v1/devices/status?tenant_id=...&device_id=...` di `ata-server` (baca-saja, peran `ata_app` dengan `set_config('app.tenant_id', $1, true)` *fail-closed*).
   - Mengembalikan `device_id`, `status`, `last_seq`, dan `durable_seq` (`0` sampai backup pusat aktif di tugas `5.5`).
   - Kekurangan autentikasi dicatat sebagai `BUG-0026` (wajib ditutup bersama `BUG-0002` dan `BUG-0011` sebelum dibuka ke internet).
2. **Migrasi lokal `0006_status_sinkron.sql` (Pilihan 2A, perbaikan nomor):**
   - Menggunakan nomor `0006` karena `0005_jenis_diskon_keranjang.sql` sudah dipakai.
   - Menambah kolom status sinkron pada `device_state` (waktu sinkron terakhir, status/error terakhir, penanda antrean tertahan, jumlah gagal beruntun, dan waktu coba berikutnya) agar bertahan saat aplikasi ditutup atau HP dimulai ulang.
   - Migrasi lama `0001–0005` tidak diubah.
3. **Mesin kirim antrean tanpa library baru (Pilihan 3A):**
   - Tambah modul `crates/ata-core/src/sinkron_naik.rs` dengan trait `PengirimSinkron` (pola sama seperti `PemverifikasiTandaTangan` di tugas `4.1`).
   - `Cargo.lock` tidak berubah (0 dependency baru).
   - Aturan `NoLoss`: baris `command` hanya boleh dibuang bila `device_seq <= durable_seq`. Selama `durable_seq = 0`, tidak ada baris yang dihapus.
   - Status balasan sesuai `teknis 2.4`:
     - `ACCEPTED` / `DUPLICATE`: majukan `sent_seq`, perbarui `durable_seq` bila naik (tolak jika `durable_seq > last_seq` dari server rusak).
     - `GAP` atau `last_seq` turun (simulasi server dipulihkan dari backup): sesuaikan titik kirim agar mengulang dari `last_seq + 1`.
     - `HASH_MISMATCH` / `QUARANTINED`: tahan antrean, catat peringatan, penjualan tetap berjalan.
     - `DEVICE_REJECTED`: tahan antrean, minta daftar ulang, data lokal tetap disimpan.
     - `UNSUPPORTED_VERSION`: tahan antrean sampai server diperbarui.
   - Ulang otomatis memakai jeda *exponential backoff + jitter* deterministik (berdasarkan sumber acak/seed yang bisa diuji).
4. **Pemisahan "terkirim" dan "aman tersalin":**
   - `ViewState.sync` memuat `sent_seq`, `durable_seq`, `unsent_count` (`command.device_seq > sent_seq`), `undurable_count` (`command.device_seq > durable_seq`), `last_sync_at_ms`, `connected`, `held_status`, dan `last_error_code`.
5. **Pemicu kirim otomatis di `ata-core`:**
   - Tiga pemicu: `SaatAplikasiDibuka`, `SetelahTransaksi`, dan `Berkala`.
   - Tidak memicu dua pengiriman bersamaan (*single-flight* / mutex atomik).
   - Mengikuti jadwal `next_retry_at_ms` saat gagal beruntun (kecuali `Action::SyncNow` yang boleh melewati jeda saat pengguna mengetuk secara sadar).
6. **Cakupan Android jujur (perbaikan #3 dan #4):**
   - Tidak membuat `KlienSinkronHttps.kt` di tugas `4.2`.
   - Layar `LayarStatusSinkron.kt` hanya menampilkan keadaan dari `ViewState`, secara jujur menulis **"Belum terhubung ke server"** selama `connected = false`, dan **tidak** menampilkan tombol kirim aktif yang pura-pura mengirim.
   - Sisa pekerjaan (pendaftaran HP, pengirim Android HTTPS, izin internet) dicatat sebagai tugas **4.2b** di `docs/ROADMAP.md`; tugas **4.2** tidak dicentang penuh sampai `4.2b` selesai.

## Alasan
- Menjaga integritas data (`NoLoss`), kejujuran status kepada pemilik toko, dan stabilitas build silang Android tanpa menambah library baru.

## Akibat
- Pengujian ujung-ke-ujung dengan server HTTPS dan PostgreSQL 19 dijalankan di CI GitHub.
- Autentikasi endpoint status (`BUG-0026`) wajib ditutup sebelum server dibuka ke internet (`5.5`).
