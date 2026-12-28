# ADR-0036: Login Terbatas Kasir Nonaktif dengan Shift Terbuka (Untuk PR 4b)

- **Tanggal:** 2026-12-28
- **Status:** Diterima (implementasi dijadwalkan di **PR 4b**, **bukan** di PR 4a / PR #53)
- **Disetujui oleh:** Pemilik proyek
- **Melengkapi:** `docs/adr/ADR-0035-guard-resync-kosong-dan-tutup-kasir-nonaktif.md` (`ADR-0035` tidak diubah)
- **Terkait:**
  - `docs/rfc/RFC-0017-penanda-restore-unduh-ulang.md`
  - `docs/BUG.md` (`BUG-0061`)
  - `crates/ata-core/src/sesi.rs` (`login_pin`, `verifikasi_login_tx`, `buka_kunci_pengguna`, `tutup_kasir`)
  - `crates/ata-core/src/penjualan.rs` (`bayar_tunai`)

## Konteks

Pada `ADR-0035` (keputusan **b**, Pilihan 1), kasir yang akunnya berubah menjadi nonaktif (`active == 0`) masih boleh memanggil `tutup_kasir` untuk shift terbuka miliknya sendiri, tetapi ditolak untuk penjualan (termasuk keranjang berjalan), kas masuk/keluar, membuka shift baru, dan menutup shift orang lain.

Namun pada kode saat ini (`crates/ata-core/src/sesi.rs`, fungsi `verifikasi_login_tx`), `login_pin` langsung menolak semua pengguna dengan `active == 0` (`ErrorSesi::AkunNonaktif`). Akibatnya, jika aplikasi sempat tertutup, HP *restart*, atau kasir sempat *logout* sebelum menutup shift, kasir tersebut tidak dapat masuk kembali untuk menutup shift-nya sendiri.

## Keputusan

1. **Pilih Pilihan A — login terbatas untuk menutup shift milik sendiri:**
   - Izinkan `login_pin` khusus bagi pengguna `active == 0` **hanya jika** pengguna tersebut adalah pemilik (`cash_session.cashier_id`) dari shift yang masih terbuka (`closed_at IS NULL`).
   - Mode login terbatas ini **hanya** mengizinkan: `tutup_kasir` (untuk shift miliknya sendiri) dan `Logout`.
2. **Dikerjakan di PR 4b, bukan PR #53:**
   - PR 4a (PR #53) tetap tanpa perubahan kode `login_pin` maupun tanda tangan publik `PenggunaAktif` / `ata-ffi`.

## Syarat Pengaman Wajib untuk PR 4b

1. **Pisahkan jalur `verifikasi_login_tx`:**
   - Saat ini `verifikasi_login_tx` dipakai bersama oleh `login_pin` dan `buka_kunci_pengguna`.
   - Pada PR 4b, jalurnya **wajib dipisahkan**: `buka_kunci_pengguna` (dan aksi persetujuan atasan lain) **wajib tetap menolak** semua pengguna `active == 0`, walau pengguna tersebut memiliki shift terbuka.
2. **Periksa nilai `app_user.role` setelah *atomic swap*:**
   - Bila peran pengguna ikut terhapus saat *atomic swap*, pastikan kasir nonaktif pemilik shift tidak gagal masuk hanya karena `Peran::dari_str_baku`.
3. **Pembatasan ketat di `ata-core`:**
   - Dalam mode login terbatas, **semua aksi selain `tutup_kasir` (shift miliknya sendiri) dan `Logout` wajib ditolak di `ata-core`**.
   - Batas salah PIN (`failed_tries` / `locked_until`) tetap aktif.
   - Begitu shift ditutup, sesi langsung berakhir sehingga login ulang ditolak.
4. **Pencatatan keterbatasan pembedaan akun:**
   - Belum ada pembeda antara akun nonaktif biasa vs akun dicabut paksa (kasus curang / HP hilang). Hal ini dicatat di `docs/BUG.md` (`BUG-0061`) dan ditunda untuk dikerjakan nanti.

## Alasan

- Mencegah shift terkunci di warung dengan satu kasir apabila aplikasi sempat tertutup atau HP *restart* setelah akun dinonaktifkan.
- Pemisahan jalur dari `buka_kunci_pengguna` dan penegakan aturan di `ata-core` menjaga agar akses terbatas tidak dapat disalahgunakan untuk transaksi, kas, maupun persetujuan atasan.

## Akibat

- PR 4a (PR #53) tidak berubah secara perilaku maupun tanda tangan publik.
- Implementasi dan pengujian lengkap dilakukan pada PR 4b.
