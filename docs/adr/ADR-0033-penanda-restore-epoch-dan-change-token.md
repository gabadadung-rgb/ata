# ADR-0033: Penanda `restore_epoch`, `change_token`, dan Unduh Ulang Aman (`RFC-0017`)

- **Tanggal:** 2026-12-28
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:**
  - `docs/rfc/RFC-0017-penanda-restore-unduh-ulang.md`
  - `docs/BUG.md` (`BUG-0057`, `BUG-0059`)
  - `docs/Rancangan_Ata_teknis.md` (bagian 2.5)
  - `docs/adr/ADR-0020-unduh-data-kasir.md`
  - `docs/adr/ADR-0027-status-unduh-dan-backoff-otomatis.md`
  - `docs/adr/ADR-0031-istilah-bahasa-awam-layar-pengguna.md`
  - `tla/UnduhRestore.tla`, `tla/UnduhRestore.cfg`, `tla/UnduhRestoreTanpaToken.cfg`
  - `docs/runbook/restore-server.md`

## Konteks

Pada `BUG-0057` (tingkat risiko **Tinggi**), ketika server dipulihkan dari backup lama sehingga nomor urut perubahan (`sync_tenant_cursor.last_seq`) ikut mundur (misalnya dari `10` ke `5`), perubahan baru pasca-restore mendapat nomor `6, 7, ...`. Saat HP kasir meminta pembaruan dengan `cursor = 10`, server hanya mencari baris `change_seq > 10` sehingga menjawab "tidak ada perubahan". Akibatnya perubahan harga, barang baru, pengguna baru, atau pencabutan izin pada nomor `6..10` terlewat diam-diam.

Selain itu, `BUG-0059` (antrean tertahan yang tidak pernah dicoba ulang otomatis setelah tombol "Kirim sekarang" dihapus di Android) sudah diperbaiki dan di-merge lebih dulu lewat PR #44 sebagai prasyarat sebelum PR 2 tugas `4.3`.

## Keputusan

Seluruh pilihan pada `RFC-0017` dikunci sebagai berikut:

1. **1A — Kasir tetap boleh berjualan saat unduh ulang (jika sudah selesai unduh awal):**
   - Pada HP dengan `initial_sync_done == 1`, saat unduh ulang berlangsung kasir tetap boleh berjualan memakai katalog terakhir sambil layar menampilkan peringatan bahasa awam (*"Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."*).
   - Pada HP baru yang belum pernah selesai unduh awal (`initial_sync_done == 0`), penjualan tetap ditahan sesuai `ADR-0024` dan `ADR-0027`.
2. **2A — Respons HTTP `409 Conflict` terstruktur:**
   - Server membalas HTTP `409 Conflict` dengan JSON terstruktur (`RESYNC_REQUIRED` atau `UPDATE_REQUIRED`) saat HP perlu mengunduh ulang dari awal atau memperbarui aplikasi.
   - Format parameter rusak dibalas `400 Bad Request`.
3. **3A — Model formal TLA+ terpisah sebelum ubah kode:**
   - Dibuat `tla/UnduhRestore.tla` (tidak memperbesar `tla/Sinkronisasi.tla`) pada PR 1 sebelum mengubah kode `ata-server` dan `ata-core`.
   - Model dijalankan otomatis di CI dengan TLC (versi terkunci `v1.8.0` dengan pemeriksaan SHA-256), termasuk uji negatif `tla/UnduhRestoreTanpaToken.cfg` yang membuktikan TLC menemukan pelanggaran `NoSilentMiss` bila pengecekan `change_token` dimatikan.
4. **4B — Produk lama hanya dinonaktifkan, tidak pernah dihapus:**
   - Saat *atomic swap* unduh ulang (`BEGIN IMMEDIATE`), produk lama yang tidak ada di hasil unduh ulang hanya disetel `active = 0`, **tidak pernah `DELETE FROM product`**.
   - Pengguna lama yang tidak ada di hasil unduh ulang juga disetel `active = 0`, sambil mempertahankan `failed_tries` dan `locked_until` lokal (`ADR-0020`).
   - Tabel transaksi dan antrean lokal (`command`, `sale`, `sale_line`, `cash_session`, `cash_movement`, `print_job`, `bug_report`, serta kolom identitas/rantai hash di `device_state`) tidak pernah disentuh.
5. **5A — `ATA_RESTORE_EPOCH` di luar backup + cek `system_identifier`:**
   - Server membaca `ATA_RESTORE_EPOCH` (UUID v4 acak 16 byte) dari variabel lingkungan di luar backup PostgreSQL. Bila kosong atau bukan UUID valid, server menolak menyala (*fail-closed*).
   - Saat startup, server juga memeriksa `system_identifier` cluster PostgreSQL bila diizinkan oleh hak akses PostgreSQL sebagai pengaman tambahan jika database dipulihkan ke cluster baru.
   - Sebagai Lapisan 2, setiap baris baru di `sync_change_log` diberi `change_token` acak (UUID v4 16 byte); HP menyimpan `sync_cursor_token` dan mengirimkannya setiap meminta pembaruan. Ketidakcocokan memicu `409 RESYNC_REQUIRED` walau operator lupa mengganti `ATA_RESTORE_EPOCH`.
6. **a1 — Penanganan `FK_PRODUCT_NOT_FOUND` pasca-restore:**
   - Server tetap menolak memasukkan `sale_line` yatim; perintah ditahan di `quarantined_command` tanpa memajukan `durable_seq` HP sehingga penjualan lokal tidak hilang.
   - Pemulihan dilakukan dengan menambahkan/memulihkan kembali `product_id` yang hilang (sebagai `active = 0` bila sudah tidak dijual) lewat alat pemulihan tim Ata agar jurnal akuntansi dan Foreign Key tetap murni.
   - Untuk perangkat hilang (`DEVICE_REJECTED`), tim Ata memulihkan baris `device_id` lama agar antrean lama terkirim tanpa mengganti `device_id`.
7. **Tanpa dukungan aplikasi versi lama (poin c):**
   - Pada `GET /v1/sync/downlink`, parameter `epoch` wajib dikirim dan `cursor_token` wajib dikirim bila `cursor > 0`. Tanpa itu server membalas `409 UPDATE_REQUIRED`. Jalur kirim naik (`POST /v1/commands`) tidak ditolak sehingga tidak ada data HP yang hilang.

## Alasan

- `ATA_RESTORE_EPOCH` di luar backup mencegah penanda ikut mundur saat PostgreSQL dipulihkan dari snapshot lama.
- `change_token` per baris `sync_change_log` menutup risiko operator lupa memutar `ATA_RESTORE_EPOCH`, bahkan ketika nomor urut perubahan server sudah kembali melewati `cursor` HP.
- *Staging + atomic swap* dengan `active = 0` menjaga katalog aktif tetap utuh bila koneksi putus di tengah atau server dipulihkan lagi, serta menjaga Foreign Key lokal (`cart_line`, `cash_session`) dan histori transaksi tetap aman.
- Model formal `tla/UnduhRestore.tla` membuktikan aturan ini pada skenario operator lupa, server dipulihkan dua kali, dan unduh ulang terputus di tengah sebelum kode aplikasi diubah.

## Batas Jujur yang Diketahui

1. `change_token` tidak berubah bila ada perubahan manual langsung ke tabel `product`/`price`/`app_user` tanpa lewat helper pencatat `sync_change_log`.
2. Model TLA+ `UnduhRestore.tla` memodelkan satu HP kasir dan sifat keselamatan (*safety*), belum memodelkan beberapa HP sekaligus maupun sifat *liveness* (`EventuallyAll`).
3. Alat pemulihan produk/perangkat hilang untuk antrean `Quarantined`/`DeviceRejected` serta latihan restore PostgreSQL produksi dikerjakan dan diuji pada tugas `5.5`.

## Akibat

- PR 1 ini tidak mengubah kode aplikasi maupun file migrasi database.
- Implementasi berlanjut secara bertahap sesuai `RFC-0017` bagian 7: PR 2 (proto, skema server/lokal, *startup guard*), PR 3 (`GET /v1/sync/downlink`), PR 4 (`ata-core` staging & *atomic swap* + banner UI + adaptor Android), dan PR 5 (penilaian adversarial & penutupan `BUG-0057`).
