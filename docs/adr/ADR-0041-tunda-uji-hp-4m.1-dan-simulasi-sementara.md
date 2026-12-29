# ADR-0041: Penundaan Sementara Uji HP Fisik `4M.1` dan Syarat Simulasi Komputer

- **Tanggal:** 2026-12-29
- **Status:** Disetujui pemilik
- **Disetujui oleh:** Pemilik proyek (2026-12-29)
- **Mengubah sebagian:** `ADR-0039` dan gerbang `4M.1` di `docs/ROADMAP.md` (hanya soal urutan buka kunci pekerjaan; rancangan arsitektur `RFC-0023` tidak berubah)
- **Acuan:** `docs/rfc/RFC-0023-banyak-kasir-lan-dan-server.md`, `docs/rencana-pembuktian-banyak-kasir.md`, `tla/BanyakKasir.tla`

## Konteks

Pada `ADR-0039` dan `docs/ROADMAP.md`, seluruh tugas skema stok (`4C.1`, `4E.1`), kasbon (`4D.1`), retur (`4D.4`), dan banyak kasir lewat server (`4M.2`) ditahan sampai percobaan fisik **5–8 HP asli** pada `4M.1` lulus.

Saat ini pemilik belum memiliki cukup perangkat/sumber daya untuk menjalankan uji fisik 5–8 HP asli sekaligus. Di sisi lain:
- Model TLA+ `tla/BanyakKasir.tla` (termasuk uji liveness dan 4 uji negatif) sudah lolos di CI GitHub Actions (job `cek-tla` pada PR #71).
- `RFC-0019` s/d `RFC-0022` masih berstatus **Usulan** dan tetap wajib disetujui pemilik sebelum kode terkait dimulai.

## Keputusan

1. **Uji HP fisik `4M.1` ditunda sementara karena sumber daya, bukan dibatalkan.** Tugas `4M.1` di `docs/ROADMAP.md` **tetap belum dicentang (`[ ]`)**.
2. **Pekerjaan yang boleh dibuka lebih dulu** (dengan syarat `RFC` terkait sudah disetujui pemilik, **TLA+ `BanyakKasir` lulus di CI**, **dan simulasi banyak HP memakai purwarupa + server tiruan di luar repo lulus**):
   - Skema dan kode stok (`4C.1`, `4E.1`)
   - Skema dan kode kasbon (`4D.1`)
   - Skema dan kode retur (`4D.4`)
   - Banyak kasir **lewat server** (`4M.2`) — **pengujian ke `ata-server` asli + PostgreSQL 19 adalah syarat selesai `4M.2`, bukan syarat memulainya.**
3. **Pekerjaan yang tetap terkunci sampai uji fisik 5–8 HP asli pada `4M.1` lulus:**
   - Pertukaran langsung antar-HP lewat **LAN** (`4M.3`)
   - Pertukaran langsung lewat **Bluetooth** (`4M.3`)
   - Estafet / **titipan** antar-HP di dunia nyata (`4M.3`)
   - **Pilot / uji lapangan toko** (`5.6` dan seterusnya)
4. **`RFC-0019` s/d `RFC-0022` tetap berstatus `Usulan`.** Keputusan ini tidak menyetujui keempat RFC tersebut.

## Rencana Simulasi Banyak HP di Komputer

Simulasi **pembuka kunci** dijalankan sebelum membuka `4C.1`, `4D.1`, `4D.4`, dan `4M.2`, memakai **purwarupa buangan dan server tiruan di luar repo utama** dengan **data palsu**:

1. **Topologi simulasi:** 8 proses/instance perangkat simulasi (`d1`–`d8`) dengan identitas dan kunci Ed25519 masing-masing, berkomunikasi ke **server tiruan** di luar repo (seperti purwarupa `4M.1`). **Pengujian paralel ke `ata-server` asli + PostgreSQL 19 menjadi syarat selesai `4M.2`, bukan syarat memulai.**
2. **Skenario gangguan jaringan buatan:**
   - Putus sambung acak (*packet loss*), kirim ulang (*duplicate*), dan urutan datang acak (*reordering*).
   - Satu HP simulasi tetap online (*kurir*) sementara 7 HP lain offline dan menitipkan catatan terenkripsi berantai.
3. **Skenario bisnis dan keamanan:**
   - Kasbon, retur dobel, dan saldo agen yang dibuat serentak atau offline oleh beberapa HP (termasuk penggunaan PIN pemilik dan PIN supervisor sesuai batas `Rp 0` bawaan).
   - Pencabutan 1 perangkat saat masih ada transaksi offline di antrean (pastikan transaksi lama masuk karantina untuk diperiksa pemilik, bukan hilang).
   - Pemalsuan tanda tangan / perubahan 1 byte *ciphertext* di jalur estafet (harus ditolak dan tidak ikut `durable_seq`).
   - Pengosongan antrean lokal hanya terjadi bila `device_seq <= durable_seq` dari server.
4. **Kriteria lulus simulasi komputer:**
   - Tidak ada transaksi hilang atau ganda setelah seluruh perangkat tersambung ulang.
   - Seluruh bentrok offline (kasbon, retur dobel, saldo agen) terdeteksi dan ditandai jujur di server tiruan.
   - Isi sensitif terenkripsi tidak terbaca oleh perangkat kurir maupun server tiruan.
   - Seluruh uji negatif (tanda tangan palsu, perangkat dicabut, buang antrean sebelum `durable_seq`) terbukti ditolak.

## Hal yang TIDAK Bisa Dibuktikan oleh Simulasi Komputer

Simulasi komputer **tidak menggantikan** uji fisik 5–8 HP asli di `4M.1`. Hal-hal berikut tetap **belum terbukti** sampai uji HP asli dijalankan:

1. **Radio & sambung Bluetooth asli:** apakah 5–8 HP Android berbagai merek dapat saling menemukan dan bertukar data Bluetooth tanpa *pairing* manual satu per satu.
2. **Perilaku router/hotspot toko nyata:** isolasi klien (*AP isolation*), Wi-Fi tanpa internet (Android memindahkan trafik ke data seluler), dan pindah jalur otomatis router → hotspot → Bluetooth.
3. **Layar mati & hemat daya Android (*Doze mode*):** apakah layanan latar belakang dibunuh sistem operasi merek HP tertentu (mis. Xiaomi, Oppo, Vivo, Samsung).
4. **Konsumsi baterai & panas:** dampak pemindaian/siaran LAN dan Bluetooth selama jam kerja toko penuh atau saat listrik padam beberapa jam.
5. **Mati mendadak pada penyimpanan HP asli:** ketahanan SQLCipher/WAL saat daya dicabut di tengah sinkronisasi pada chip eMMC/UFS asli.
6. **Perbandingan nyata API Bluetooth/Wi-Fi bawaan Android vs `Google Nearby Connections`.**

## Akibat

- Tim tidak terhambat menunggu 5–8 HP fisik untuk mulai mengunci dan membangun skema stok, kasbon, retur, serta sinkronisasi banyak kasir lewat server.
- Risiko kegagalan fisik (LAN, Bluetooth, Doze, baterai, isolasi klien) tetap ditahan dengan tegas sebelum `4M.3` dan pilot toko dibuka.
- Jika saat uji HP asli nanti ditemukan masalah fatal pada skema `4C–4G` / `4M.2`, perubahan skema tetap dimungkinkan lewat migrasi baru (migrasi lama tidak diedit).
