# RFC-0018: Memecah Berkas Besar menjadi Modul per Urusan

- **Status:** Usulan (belum disetujui; **jangan dikodekan**)
- **Tanggal:** 2026-12-29
- **Terkait:** `.agents/rules/kontrak-kerja.md`, `docs/ROADMAP.md` (sebelum tugas `4B.1`)

## Masalah
`crates/ata-server/src/store.rs` (sekitar 3.500 baris) dan `crates/ata-core/src/ui.rs` (sekitar 3.300 baris) memuat banyak urusan sekaligus. Fitur berikutnya (pembukuan, retur, pembelian) akan membuatnya makin besar, makin sulit ditinjau, dan makin mudah merusak bagian lain.

## Pilihan

| Pilihan | Untung | Rugi |
|---|---|---|
| A. Biarkan | Tidak ada pekerjaan tambahan | Berkas terus membesar |
| B. Pecah jadi folder modul di crate yang sama | Lebih rapi, perilaku tetap | Perlu hati-hati soal akses antar-modul; riwayat `git blame` terpotong |
| C. Crate baru per fitur atau sistem plugin | Batas paling tegas | Rumit, belum dibutuhkan |

## Saran: Pilihan B

### Susunan usulan
Nama dan pembagian boleh disesuaikan saat rencana tugas, dengan persetujuan pemilik.

`crates/ata-server/src/store/`

| Berkas | Isi |
|---|---|
| `mod.rs` | `StorePg`, tipe error, ekspor ulang |
| `perintah.rs` | `terima_perintah`, karantina otomatis |
| `daftar.rs` | kode daftar dan penukarannya, status perangkat |
| `sesi.rs` | buka/tutup sesi, kas masuk/keluar, checkpoint, tanda periksa sesi |
| `penjualan.rs` | validasi uang dan penjualan |
| `impor.rs` | impor CSV ke database |
| `unduh.rs` | katalog, catatan perubahan, paket unduh |
| `error_pg.rs` | klasifikasi error PostgreSQL |
| `partisi.rs` | pemeriksaan partisi dan tanggal |

`crates/ata-core/src/ui/`

| Berkas | Isi |
|---|---|
| `mod.rs` | `MesinKasir` (bagian dasar), ekspor ulang |
| `tipe.rs` | `Action`, `ViewState`, dan tipe tampilan |
| `error.rs` | `UiError` dan pemetaan error |
| `notif.rs` | pengamat dan pemberitahuan |
| `pekerja_sinkron.rs` | pekerja kirim |
| `pekerja_unduh.rs` | pekerja unduh |
| `aksi.rs` | `jalankan_aksi` |
| `tampilan.rs` | menyusun `ViewState` |
| `baca.rs` | pembacaan database |
| `contoh_dev.rs` | data contoh mode pengembangan |

### Aturan saat memindah
1. **Hanya memindah kode.** Tidak mengubah logika, teks error, SQL, format kiriman, skema database, atau tanda tangan FFI.
2. Jalur publik tetap (`ata_server::store::...`, `ata_core::ui::...`).
3. Akses antar-berkas memakai `pub(super)` seperlunya, bukan `pub`.
4. Tes ikut pindah bersama kodenya. Tidak ada tes yang dihapus atau dilemahkan.
5. Fungsi panjang (misalnya `terima_perintah`, `impor_produk_csv`, `jalankan_aksi`) **tidak** dipecah dalam tugas ini.
6. Tidak menambah library.

### Aturan baru untuk kontrak kerja
- Fitur baru dibuat di berkas atau folder modul sendiri.
- Berkas baru atau hasil pemecahan ditargetkan paling banyak 500 baris. Jika lebih, alasannya disebut di laporan.

### Urutan (satu nomor, satu pull request)
- **4.5** Pecah `store.rs`.
- **4.6** Pecah `ui.rs`.
- Sesudahnya `4B.1`, dibuat di modul sendiri.

`ata-ffi/src/lib.rs` dan berkas layar Android tidak termasuk; dibahas terpisah.

## Bukti yang diminta per tugas
- Jumlah tes sebelum dan sesudah sama, dan semuanya lolos.
- `./gate.sh penuh` hijau dengan keluaran asli, termasuk tes PostgreSQL.
- Aplikasi Android tetap bisa dibangun dan tesnya lolos (untuk `4.6`).
- Daftar fungsi sebelum dan sesudah sama (hanya lokasinya berubah).
- Penilaian adversarial sesuai kontrak kerja.

## Risiko
- Perubahan urutan penguncian atau transaksi karena salah pindah. Risiko ke uang dan data; wajib ditinjau lewat `git diff --color-moved`.
- Nomor baris yang disebut di `docs/BUG.md` menjadi usang. Catatan lama tidak diubah.
- Uji di HP asli belum dilakukan dan tidak tercakup.

## Keputusan yang diminta dari pemilik
1. Setuju Pilihan B?
2. Setuju batas 500 baris?
3. Setuju tugas `4.5` dan `4.6` dikerjakan sebelum `4B.1`?

Jika disetujui, keputusan dicatat di ADR, lalu `docs/ROADMAP.md` dan kontrak kerja diperbarui.
