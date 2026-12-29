# Draf Panduan Pemulihan (Restore) Pusat Ata

> **Status:** Draf (PR 1 `RFC-0017`). Akan diperbarui dan dilatih langsung pada database PostgreSQL produksi saat tugas `5.5`.
> **Acuan:** `docs/rfc/RFC-0017-penanda-restore-unduh-ulang.md`, `docs/adr/ADR-0033-penanda-restore-epoch-dan-change-token.md`, `docs/BUG.md` (`BUG-0057`, `BUG-0059`).

Panduan ini ditulis untuk **tim Ata** saat database pusat Ata rusak dan harus dikembalikan dari cadangan (backup) lama.

---

## Ringkasan Singkat (Yang Paling Penting)

Setiap kali pusat Ata dipulihkan dari backup:
1. **Jangan langsung menyalakan server** dengan nilai `ATA_RESTORE_EPOCH` yang lama.
2. **Buat kode acak baru (`UUID v4`)** untuk `ATA_RESTORE_EPOCH` **di luar database**, lalu pasang sebagai variabel lingkungan server sebelum dinyalakan.
3. Setelah server menyala, HP kasir akan otomatis menyadari bahwa pusat Ata baru dipulihkan dan **mengunduh ulang data barang secara diam-diam di latar belakang**.
4. **Kasir tetap boleh berjualan** (untuk HP yang sudah pernah selesai unduh awal) dan **tidak ada data penjualan di HP yang hilang**.

---

## Langkah-langkah Pemulihan Server

### 1. Pastikan Server Berhenti
Hentikan layanan `ata-server` terlebih dahulu agar tidak ada transaksi masuk setengah jalan selama pemulihan.

### 2. Pulihkan Database PostgreSQL dari Backup
Pulihkan backup PostgreSQL ke cluster yang dipilih sesuai prosedur backup server.
- Catatan: jika dipulihkan ke cluster PostgreSQL **baru** (hasil `initdb` baru), penanda bawaan database (`system_identifier`) akan ikut berubah. Pengecekan startup server akan mengingatkan operator untuk mengganti `ATA_RESTORE_EPOCH`.

### 3. Buat `ATA_RESTORE_EPOCH` Baru (WAJIB)
Buat satu UUID v4 acak baru, misalnya di terminal Ubuntu:

```bash
cat /proc/sys/kernel/random/uuid
```

Simpan nilai baru ini pada variabel lingkungan `ATA_RESTORE_EPOCH` di konfigurasi layanan server (di luar backup PostgreSQL).
- **Jangan** menyimpan `ATA_RESTORE_EPOCH` di dalam database.
- **Jangan** memakai ulang nilai lama.
- Nilai wajib **UUID v4** (versi 4). UUID versi lain (misalnya v1/v7) maupun UUID nol (`00000000-...`) ditolak saat startup.
- Jika nilai ini kosong, bukan UUID v4, atau database berasal dari backup sebelum migrasi `0010` (tabel `sync_restore_epoch` belum ada), `ata-server` sengaja **menolak menyala** (*fail-closed*) agar tidak terjadi kesalahan diam-diam.

### 4. Terapkan Ulang Pencabutan Akses SEBELUM HP Boleh Tersambung (WAJIB)
Pertahankan akses HP dari luar tetap tertutup (*maintenance mode* / diblokir di proxy atau firewall). Karena database kembali ke kondisi saat backup diambil, akun kasir/staf atau perangkat yang **dicabut sesudah waktu backup** bisa kembali aktif.

> **PERINGATAN PENTING:** Mengubah tabel `app_user` atau `role_assignment` lewat SQL saja **TIDAK sampai ke HP kasir**. HP hanya menerima perubahan melalui tabel `sync_change_log` (diurutkan oleh `sync_tenant_cursor`). Karena itu, pencabutan akses **wajib** mengubah tabel data induk **DAN** menulis baris perubahan yang sesuai ke `sync_change_log` (serta menaikkan `sync_tenant_cursor`) **dalam satu transaksi database**.
>
> **Status alat:** Alat CLI khusus **`cabut-akses`** **belum tersedia** di repo saat ini (dicatat sebagai `BUG-0063` di `docs/BUG.md`, diusulkan sebagai PR terpisah dan **wajib selesai sebelum pilot `5.5`**). Selama alat belum tersedia, tim Ata wajib menjalankan perubahan dalam satu transaksi terkontrol yang mencakup `app_user`/`role_assignment` + `sync_tenant_cursor` + `sync_change_log`, lalu mencatatnya di log insiden.

Untuk perangkat (`device`) yang dicabut atau hilang, setel statusnya kembali ke `'revoked'` atau `'lost'` sebelum membuka koneksi HP.

### 5. Nyalakan Server, Buka Akses HP, dan Pastikan Sehat
Setelah pencabutan akses dipastikan selesai, nyalakan `ata-server` dan buka kembali akses HP, lalu periksa:
- Log startup menunjukkan epoch baru aktif (tidak ada error `ATA_RESTORE_EPOCH` atau `system_identifier`).
- Pemeriksaan kesehatan server berjalan normal.

> **Bagaimana kalau operator lupa mengganti `ATA_RESTORE_EPOCH`?**
> Pusat Ata tetap punya pengaman lapis kedua (`change_token` acak di setiap baris log perubahan). Begitu ada perubahan baru dan HP kasir mengecek pembaruan, ketidakcocokan token tetap akan memaksa HP mengunduh ulang. Meski begitu, **mengganti `ATA_RESTORE_EPOCH` tetap wajib** agar HP langsung tahu sejak permintaan pertama.

### 6. Periksa dan Masukkan Ulang Perubahan Lain Sesudah Waktu Backup (WAJIB)
Setelah server menyala, **pemilik wajib memeriksa harga, barang, pengguna baru, dan perubahan peran lain yang terjadi sesudah waktu backup**, lalu memasukkannya ulang di server (dengan mekanisme yang ikut menulis `sync_change_log`) sebelum menganggap data kembali benar sepenuhnya.
- Harga barang yang sempat naik/turun sesudah waktu backup harus dimasukkan ulang agar HP kasir kembali memakai harga terbaru.
- Barang baru atau penonaktifan barang sesudah waktu backup harus diperiksa dan disesuaikan kembali.

---

## Apa yang Terjadi di HP Kasir Setelah Restore?

- HP kasir menerima balasan `409 RESYNC_REQUIRED` dari pusat Ata.
- HP **tidak menghapus** barang, penjualan, atau antrean kirim yang belum terkirim.
- HP mengunduh ulang seluruh data barang, harga, barcode, pengguna, dan peran ke tabel sementara (*staging*).
- Kalau internet HP putus di tengah jalan, proses akan **lanjut otomatis** saat internet pulih.
- Kalau pusat Ata ternyata **dipulihkan dua kali** di tengah proses, unduhan sementara lama dibuang dan dimulai ulang dari awal untuk data terbaru.
- Saat semua halaman selesai, HP menukar katalog aktif dalam satu langkah aman:
  - Barang yang sudah tidak ada di server hanya **dinonaktifkan (`active = 0`)**, **tidak pernah dihapus**.
  - Pengguna yang sudah tidak ada di server atau sudah `active = false` juga **dinonaktifkan (`active = 0`)** (tidak bisa login lagi).
  - Untuk perangkat yang dicabut (`revoked`/`lost`), server langsung menolak dengan `DEVICE_REJECTED`.
  - Selama proses ini, HP yang sudah pernah selesai unduh awal tetap bisa dipakai berjualan dengan banner peringatan: *"Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."*

---

## Penanganan Masalah Transaksi yang Tertahan Pasca-Restore

Jika ada penjualan dari HP yang terjadi **setelah** tanggal backup, penjualan tersebut **tidak hilang** di HP (antrean lokal tidak pernah dihapus selama belum aman di server). Namun, beberapa kasus membuat antrean kirim tertahan sementara:

| Kasus | Tanda di Server | Apa yang Harus Dilakukan Tim Ata |
|---|---|---|
| **Barang hilang pasca-restore** | `FK_PRODUCT_NOT_FOUND` (masuk `quarantined_command`) | Jangan hapus atau lewati perintah di karantina (alat `ata-karantina lewati` juga menolak secara bawaan). Pulihkan/tambahkan kembali `product_id` yang hilang (setel `active = 0` jika sudah tidak dijual lagi) lewat alat pemulihan tim Ata. Setelah barang ada kembali, HP akan mencoba kirim ulang otomatis (berkat perbaikan `BUG-0059`). |
| **Perangkat hilang pasca-restore** | `DEVICE_REJECTED` | Pulihkan kembali data `device_id` lama dari catatan/audit pendaftaran agar antrean lama dari HP bisa terkirim **tanpa mengganti `device_id`**. Setelah pulih, HP akan mencoba kirim ulang otomatis. |
| **Kasir / penyetuju tidak dikenal** | `cashier_id` / `approved_by` tidak ada di master `app_user` | Penjualan tetap masuk dan **tidak macet**. Pulihkan nama pengguna tersebut di data induk agar laporan tampil rapi. |

---

## Daftar Periksa Setelah Pemulihan (Checklist)

- [ ] Akses HP tetap diblokir (*maintenance mode*) selama langkah 1–4.
- [ ] `ATA_RESTORE_EPOCH` sudah diganti dengan UUID v4 baru di luar database.
- [ ] **SEBELUM HP boleh tersambung:** pencabutan akses perangkat dan kasir/staf sesudah waktu backup sudah diterapkan ulang **beserta penulisan `sync_change_log` + `sync_tenant_cursor` dalam satu transaksi** (alat CLI `cabut-akses` wajib selesai sebelum pilot `5.5`).
- [ ] `ata-server` menyala bersih tanpa error startup, lalu akses HP dibuka kembali.
- [ ] Pemilik sudah memeriksa dan memasukkan ulang harga, barang, pengguna baru, dan peran lain yang diubah sesudah waktu backup.
- [ ] Cek apakah ada perintah masuk `quarantined_command` baru dengan alasan `FK_PRODUCT_NOT_FOUND`.
- [ ] Cek apakah ada perangkat yang menerima `DEVICE_REJECTED`.
- [ ] Pastikan minimal satu HP kasir selesai mengunduh ulang katalog (banner peringatan hilang).
- [ ] **Verifikasi di HP kasir:** akun yang dicabut benar-benar **ditolak saat coba login** setelah unduh ulang selesai, dan perangkat yang dicabut ditolak dengan `DEVICE_REJECTED`.
- [ ] Catat tanggal, penyebab, backup yang dipakai, epoch baru, dan daftar akses yang dicabut di catatan insiden tim Ata.

---

## Yang Belum Tersedia / Belum Diuji

- **Alat CLI `cabut-akses`** (untuk mencabut `app_user`/`role_assignment`/`device` sekaligus menulis `sync_change_log` secara atomik) belum tersedia — dicatat di `BUG-0063` dan diusulkan sebagai PR terpisah, **wajib selesai sebelum pilot `5.5`**.
- Alat pemulihan khusus untuk `FK_PRODUCT_NOT_FOUND` dan `DEVICE_REJECTED` dijadwalkan pada tugas `5.5`.
- Latihan restore PostgreSQL sungguhan di server produksi dan uji HP Android asli di jaringan putus-nyambung dijadwalkan pada tugas `5.5`.
