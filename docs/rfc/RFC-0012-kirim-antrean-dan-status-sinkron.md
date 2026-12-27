# RFC-0012: Kirim Antrean, Ulang Otomatis, Tanya Status, dan Layar Status Sinkron

- **Tanggal:** 2026-12-26
- **Status:** Disetujui dengan perbaikan (lihat `docs/adr/ADR-0022-kirim-antrean-dan-status-sinkron.md`)
- **Terkait:** `docs/ROADMAP.md` tugas `4.2`, `docs/Rancangan_Ata_teknis.md` bagian 2 dan 4, `docs/Rancangan_Ata_revisi.md` bagian 10.2 dan 14.1, `docs/adr/ADR-0016-api-terima-perintah-server.md`, `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/rfc/RFC-0007-api-terima-perintah-server.md`, `tla/Sinkronisasi.tla`

## Masalah
Tugas `4.2` membutuhkan mesin kirim antrean dari kasir (`ata-core`) ke server (`ata-server`), ulang otomatis dengan jeda makin panjang dan acak, jalur tanya status perangkat, serta layar **Status sinkron**. Beberapa hal belum dirinci:
1. Jalur HTTP untuk "tanya status" perangkat.
2. Penyimpanan `last_sync_at_ms` dan status/error sinkron terakhir di database lokal agar bertahan saat aplikasi ditutup/HP restart.
3. Cara pemisahan transport HTTPS agar tidak menambah crate jaringan berat di `ata-core` yang berisiko merusak build Android (`cargo-ndk`).
4. Pemicu kirim otomatis (saat aplikasi dibuka, sesudah transaksi, berkala selama aplikasi hidup).
5. Cakupan pekerjaan Android sebelum server uji dan alur pairing HP tersedia.

## Pilihan
1. **Jalur tanya status:**
   - **A:** Tambah endpoint baca-saja `GET /v1/devices/status?tenant_id=...&device_id=...` di `ata-server`.
   - **B:** Tanpa endpoint baru; kirim ulang perintah pertama ke `POST /v1/commands` untuk memancing balasan `DUPLICATE`/`GAP`.
2. **Penyimpanan status sinkron lokal:**
   - **A:** Tambah migrasi lokal baru `crates/ata-core/migrations/0006_status_sinkron.sql` (`0005` sudah dipakai oleh `0005_jenis_diskon_keranjang.sql`).
   - **B:** Simpan di memori saja.
3. **Transport jaringan dan cakupan Android:**
   - **A:** 0 library baru (`trait PengirimSinkron` di `ata-core`, tanpa `KlienSinkronHttps.kt` pada tugas ini). Layar **Status sinkron** di HP jujur menulis `"Belum terhubung ke server"`, tanpa tombol yang pura-pura mengirim. Sisa pekerjaan (pendaftaran HP, pengirim Android HTTPS, izin internet) dipisahkan menjadi tugas `4.2b`.
   - **B:** Tambah crate HTTP client Rust di `ata-core` dan buat `KlienSinkronHttps.kt` serta form pairing sekaligus.

## Untung Rugi
- Pilihan **1A, 2A, 3A** menjaga `NoLoss` (`durable_seq = 0` tidak pernah menghapus baris `command`), memisahkan angka `belum terkirim` (`sent_seq`) dan `belum aman tersalin` (`durable_seq`), tidak mengubah `Cargo.lock`, dan tidak menampilkan UI palsu di HP.
- Kekurangan: HP fisik belum bisa mengirim langsung ke server sampai tugas `4.2b` dan `5.5` selesai.

## Saran
Gunakan **1A, 2A, 3A** dengan migrasi lokal `0006_status_sinkron.sql`, pemicu kirim otomatis yang teruji di `ata-core`, dan pencatatan `BUG-0026` untuk autentikasi endpoint status.
