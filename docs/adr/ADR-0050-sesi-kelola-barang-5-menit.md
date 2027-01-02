# ADR-0050: Sesi Kelola Barang 5 Menit Berbasis Jam Monotonik di `ata-core`

- **Tanggal:** 2027-01-02
- **Status:** Disetujui pemilik (PR #144 / PR 1a)
- **Terkait:** `docs/BATAS-KEPERCAYAAN.md`, `ADR-0046-standar-pin-6-digit.md`, `ADR-0049-jam-dan-id-internal-rust.md`

## Konteks

Pada awalnya, setiap kali pemilik menambah barang baru, pemilik harus mengetik ulang PIN 6 digit. Ketika pemilik memasukkan puluhan barang sekaligus (misalnya saat awal membuka toko atau belanja kulakan), mengetik PIN berulang-ulang terasa berat. Namun, membiarkan menu Kelola Barang terbuka tanpa batas waktu juga berisiko bila HP ditinggal di meja kasir.

## Keputusan

1. **Sesi Kelola Barang disimpan sepenuhnya di `ata-core` (`SesiKelolaBarang`)**, bukan di Kotlin Android.
2. Pemilik cukup memasukkan PIN 6 digit **sekali** untuk membuka sesi Kelola Barang.
3. Sesi otomatis **terkunci** apabila salah satu kondisi berikut terjadi:
   - **5 menit diam** (`300_000` ms) dihitung dengan **jam monotonik** (`boot_ms`).
   - **Jam monotonik mundur** (`sekarang_boot_ms < terakhir_aktif_boot_ms`) — dianggap tidak tepercaya (*fail-closed*).
   - **Keluar dari menu `Barang`** (pindah ke layar lain).
   - **Aplikasi masuk ke latar belakang** (`Lifecycle.Event.ON_STOP` diteruskan Kotlin ke Rust).
   - **Pengguna logout**.
4. **Kotlin tidak menjalankan timer sendiri.** Kotlin hanya meneruskan peristiwa (`ON_STOP`, navigasi, ketikan/aksi) ke Rust dan merender status sesi yang dikembalikan oleh Rust.
5. Setiap aksi simpan barang yang berhasil memperbarui `terakhir_aktif_boot_ms` (selama sesi masih sah).
6. Pengguna non-Owner (Kasir, Supervisor, Manager) atau akun `hanya_tutup_shift` **selalu ditolak** saat membuka maupun memakai sesi Kelola Barang.

## Alasan

- Memakai **jam monotonik** mencegah serangan memundurkan jam dinding HP untuk memperpanjang sesi.
- Penguncian di `ata-core` memastikan meski UI dimodifikasi, Rust tetap menolak penyimpanan barang tanpa sesi yang aktif dan sah.
- Menjaga pengalaman pemilik tetap nyaman saat input banyak barang dengan **Simpan & Tambah Lagi**.

## Akibat

- Pemilik yang diam > 5 menit, berpindah menu, meminimalkan aplikasi, atau logout wajib memasukkan PIN 6 digit lagi sebelum menyimpan barang berikutnya.
- Server tetap memeriksa ulang izin, peran, tanda tangan, dan aturan bisnis saat sinkronisasi.
