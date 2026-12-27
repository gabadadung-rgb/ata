# ADR-0027: Status Unduh Arah Turun, Backoff Ber-Jitter, dan Kode `CURSOR_STALLED`

- **Tanggal:** 2026-12-27
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (review PR #31 / tugas `4.2b.2`)
- **Terkait:** `docs/adr/ADR-0024-sambungan-android-ke-server.md`, `crates/ata-core/migrations/0007_initial_sync_done.sql`, `crates/ata-core/src/sinkron_turun.rs`, `crates/ata-core/src/ui.rs`, `crates/ata-core/tests/unduh_otomatis_42b2.rs`, `docs/BUG.md` (`BUG-0038`–`BUG-0046`)

## Konteks
Saat review PR #31 (`4.2b.2`), pemilik meminta pendokumentasian 4 kolom status unduh pada `device_state` dan kode error `CURSOR_STALLED`, sekaligus pengetatan perilaku coba ulang otomatis pekerja unduh latar.

## Keputusan
1. **Empat kolom status unduh di `device_state` (migrasi `0007`):**
   - `downlink_last_at_ms`: waktu (epoch ms) unduhan online terakhir berhasil diterapkan.
   - `downlink_last_error_code`: kode error unduh terakhir (disimpan persisten agar bertahan saat aplikasi ditutup/dibuka ulang; ditampilkan jujur di layar Status sinkron).
   - `downlink_retry_count`: jumlah percobaan unduh gagal berturut-turut (direset ke `0` saat sukses).
   - `downlink_next_retry_at_ms`: jadwal waktu (epoch ms) percobaan ulang otomatis berikutnya.
2. **Kode gangguan unduh:**
   - `CURSOR_STALLED`: dikembalikan ketika server mengirim `has_more = true` tetapi `next_cursor` tidak maju (`<= sync_cursor_lokal`), agar pekerja tidak berputar tanpa batas.
   - `STALE_PACKET`: dikembalikan ketika pekerja menerima `SudahDiterapkan` sementara `initial_sync_done == 0`, agar pekerja tidak berhenti diam-diam dan mencoba ulang dengan backoff.
   - `DOWNLOADER_PANIC`: dicatat bila callback pengunduh mengalami panic/exception; pekerja tetap hidup dan kembali menunggu.
   - `NETWORK_ERROR`, `INVALID_PACKET`, `DB_ERROR`: kode gangguan sementara/data untuk ditampilkan ke layar Status sinkron.
3. **Pilihan B untuk `initial_sync_done = 1`:**
   - Hanya disetel pada jalur `TidakAdaPerubahan` (`next_cursor == sync_cursor_lokal && changes.is_empty() && !has_more`) dan `Diterapkan` (`!has_more`).
   - Kedua jalur `SudahDiterapkan` (paket usang maupun replay) **tidak** menyetel `initial_sync_done = 1`.
4. **Backoff otomatis & jitter per perangkat:**
   - Memakai ulang `ata_core::sinkron_naik::hitung_jeda_ulang_ms` (2 detik eksponensial sampai 5 menit + jitter deterministik 0%–25%, tanpa float).
   - Seed jitter dicampur `device_id` agar antar HP tidak mencoba ulang serentak.
   - Pekerja memakai `Condvar::wait_timeout` ke `jadwal_bangun_ms` sehingga coba ulang jalan sendiri selama aplikasi terbuka tanpa perlu `picu_unduh` baru, dan tetap bisa ditutup seketika saat `Drop`.
   - Pemicu `PemicuUnduh::AplikasiDibuka` (`picu_unduh_aplikasi_dibuka`) boleh melewati jeda backoff yang masih aktif.
   - Jika jam HP mundur jauh (`sisa_ms > 375_000 ms`), pekerja tidak menahan unduhan dan langsung mencoba ulang sekarang.
5. **Lanjut otomatis melampaui batas gelombang:**
   - Setiap gelombang mengunduh maksimum `MAKS_HALAMAN_PER_GELOMBANG_UNDUH` (`50`) halaman, lalu bila `has_more == true` langsung menyetel `perlu_jalan = true` agar otomatis berlanjut ke gelombang berikutnya sampai `has_more == false`.

## Alasan
- Menjaga unduhan awal dan berkala tetap tangguh saat internet putus, jam HP melenceng, atau server bermasalah tanpa memblokir transaksi kasir.
- Tidak menambah dependensi baru (`Cargo.lock` tidak berubah).
