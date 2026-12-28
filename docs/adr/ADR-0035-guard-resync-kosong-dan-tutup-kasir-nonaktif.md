# ADR-0035: Guard Unduh Ulang Kosong, Izin Tutup Kasir Pengguna Nonaktif, dan Epoch Wajib (`RFC-0017`)

- **Tanggal:** 2026-12-28
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (saat persetujuan rencana PR 4 `RFC-0017`)
- **Melengkapi:** `docs/adr/ADR-0033-penanda-restore-epoch-dan-change-token.md` dan `docs/adr/ADR-0034-epoch-opsional-saat-cursor-nol.md` (ADR lama tidak diubah)
- **Terkait:**
  - `docs/rfc/RFC-0017-penanda-restore-unduh-ulang.md`
  - `docs/adr/ADR-0027-status-unduh-dan-backoff-otomatis.md`
  - `docs/adr/ADR-0031-istilah-bahasa-awam-layar-pengguna.md`
  - `docs/BUG.md` (`BUG-0057`)
  - `crates/ata-core/src/sinkron_turun.rs`
  - `crates/ata-core/src/sesi.rs`
  - `crates/ata-core/src/penjualan.rs`

## Konteks

Saat meninjau rencana PR 4 `RFC-0017`, pemilik mengunci tiga pengaman tambahan yang sebelumnya belum dirinci di `RFC-0017` bagian 3 dan 4:

1. Apa yang terjadi bila hasil unduh ulang dari pusat Ata ternyata kosong (tidak ada barang aktif atau tidak ada pengguna aktif dengan peran sah).
2. Bagaimana perlakuan terhadap pengguna yang sedang login atau memiliki shift terbuka ketika akunnya berubah menjadi nonaktif (`active = 0`) lewat unduh ulang **maupun** unduh biasa.
3. Apakah paket dengan `restore_epoch` kosong masih diizinkan pada jalur `SumberPaket::Online` atau `SumberPaket::Usb`.

## Keputusan

### 1. Guard hasil unduh ulang kosong (keputusan **a**)
- Sebelum *atomic swap* (`BEGIN IMMEDIATE`) pada halaman terakhir (`has_more = false`), `ata-core` wajib memeriksa isi tabel sementara (`sync_staging_*`):
  - Minimal ada **1 barang aktif** (`sync_staging_product.active = 1`), **dan**
  - Minimal ada **1 pengguna aktif** (`sync_staging_user.active = 1`) yang memiliki **peran sah untuk toko ini** di `sync_staging_role` (`store_id = X''` atau `store_id = store_lokal`).
- Bila salah satu tidak terpenuhi:
  - **Jangan tukar data.** Tabel aktif (`product`, `barcode`, `price`, `app_user`, `role_assignment`) tidak disentuh.
  - Kosongkan seluruh 5 tabel `sync_staging_*`, setel `resync_cursor = 0` dan `resync_cursor_token = NULL`, namun **pertahankan `resync_target_epoch`** agar percobaan ulang tetap masuk mode unduh ulang dari awal.
  - `server_restore_epoch` dan `sync_cursor` lama tidak berubah.
  - Catat kode error **`EMPTY_RESYNC_DATA`** melalui `catat_error_unduh` sehingga masuk **jeda coba ulang eksponensial ber-jitter** (2 detik sampai batas atas 5 menit + jitter 0%–25%, sesuai `ADR-0027`).
  - Pekerja unduh berhenti pada siklus tersebut (tidak mengulang tanpa henti) dan baru mencoba lagi setelah `downlink_next_retry_at_ms` lewat atau saat aplikasi dibuka kembali.
- **Catatan wajib untuk PR 4b (UI Android):** bila unduh ulang ditolak karena data kosong (`EMPTY_RESYNC_DATA`), layar menampilkan pesan bahasa awam yang memuat arahan **`"hubungi tim Ata"`**.

### 2. Pengguna nonaktif hanya boleh menutup shift miliknya sendiri (keputusan **b**, Pilihan 1)
- Berlaku sama baik bila pengguna dinonaktifkan (`active = 0`) lewat **unduh ulang** maupun **unduh biasa**:
  - **Ditolak:** membuka shift baru (`buka_kasir`), mencatat kas masuk/keluar (`catat_arus_kas`), membayar keranjang (`bayar_tunai`, **termasuk keranjang yang sudah berjalan / belum dibayar** — ini pengecualian tegas dari keputusan `1A`), serta menutup shift milik pengguna lain.
  - **Diizinkan:** **hanya `tutup_kasir`** untuk shift terbuka yang `cash_session.cashier_id == actor_user_id` miliknya sendiri, agar laci uang tetap bisa ditutup dan dicatat rapi.
- Pengguna aktif lain tetap dapat menutup shift terbuka seperti biasa sesuai aturan sebelumnya.
- Untuk **pengguna aktif** pada keranjang yang sedang berjalan saat *atomic swap* selesai (`1A` Pilihan A): transaksi tetap memakai harga yang sudah masuk ke keranjang; barang baru yang di-scan sesudah *atomic swap* memakai harga baru dan barang nonaktif tidak bisa di-scan lagi.

### 3. `restore_epoch` wajib di kedua jalur (keputusan **d**)
- Paket unduh dengan `restore_epoch` kosong (0 byte), panjang bukan 16 byte, atau UUID nol **ditolak** baik pada jalur `SumberPaket::Online` maupun `SumberPaket::Usb` (*fail-closed*).
- `last_change_token` kosong (0 byte) **hanya diizinkan** bila `next_cursor == 0` dan daftar `changes` kosong (sesuai balasan server PR 3 untuk toko baru yang belum memiliki perubahan). Bila `next_cursor > 0` atau ada perubahan, `last_change_token` wajib 16 byte UUID bukan nol.

## Alasan

- Guard data kosong mencegah HP menimpa katalog aktif dengan data rusak/kosong akibat salah konfigurasi di pusat Ata, sementara *backoff* mencegah *loop* tanpa jeda.
- Mengizinkan `tutup_kasir` hanya untuk pemilik shift terbuka mencegah shift terkunci di warung dengan satu kasir tanpa melemahkan pencabutan akses untuk penjualan, kas masuk/keluar, dan pembukaan shift baru.
- Menolak `restore_epoch` kosong di kedua jalur menjaga aturan validasi tetap seragam dan mencegah celah `BUG-0057` kembali terbuka.

## Akibat

- PR 4a (`ata-core` saja) menerapkan seluruh aturan ini beserta tes otomatisnya tanpa mengubah tanda tangan publik yang dipakai `ata-ffi` maupun Android.
- PR 4b wajib menampilkan pesan bahasa awam `"hubungi tim Ata"` untuk `EMPTY_RESYNC_DATA`, di samping banner `"Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."` saat unduh ulang berlangsung.
- `tla/UnduhRestore.tla` tidak diubah karena tidak memodelkan jenis data (barang vs pengguna/peran) maupun sesi login/shift kasir.
