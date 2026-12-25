# ADR-0006: Tes Mati Mendadak (SIGKILL) dan Pengukuran Waktu Buka Ulang

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek

## Konteks
Tugas `1.6` di `docs/ROADMAP.md` meminta tes yang mematikan paksa proses saat menyimpan transaksi sebanyak **1.000 kali**, dengan bukti tidak ada struk setengah jadi atau ganda, serta pencatatan waktu buka ulang terhadap target `< 2 detik` (`docs/Rancangan_Ata_revisi.md` bagian 3).

`docs/Rancangan_Ata_revisi.md` bagian 17.1–17.2 memisahkan tes mati paksa menjadi versi singkat pada tiap PR dan ribuan kali pada jadwal malam/manual, sementara `.agents/rules/kontrak-kerja.md` melarang penggunaan `#[ignore]` dan mewajibkan tes berat ditulis di `gate.sh`.

Pemilik proyek telah menyetujui tanpa penambahan library baru, dengan keputusan:
1. **A1 (pemisahan iterasi cepat vs 1.000 kali):** memakai variabel lingkungan `ATA_CRASH_ITER` (bawaan **30 kali** untuk `./gate.sh penuh` di PR), dan menambahkan mode `./gate.sh malam` (`ATA_CRASH_ITER=1000`) yang dijalankan oleh workflow GitHub Actions `.github/workflows/malam.yml` secara terjadwal harian maupun manual (`workflow_dispatch`).
2. **B1 (cara mematikan paksa proses anak):** tes induk menjalankan ulang berkas tes itu sendiri (`std::env::current_exe()`) dengan penanda `ATA_CRASH_WORKER=1`. Pekerja terus menyimpan transaksi `PayCash` (2 baris barang per struk) ke file SQLCipher yang sama. Setelah pekerja mengirim penanda `SIAP`, induk menunggu jeda acak deterministik (xorshift64, 0–20 ms) lalu memanggil `child.kill()` (`SIGKILL` dari pustaka standar Rust, tanpa `unsafe`).
3. **C1 (pemeriksaan integritas tiap iterasi):** setelah `buka_db` ulang pada setiap iterasi, seluruh pemeriksaan dijalankan:
   - `PRAGMA quick_check` bernilai `"ok"`,
   - `PRAGMA foreign_key_check` kosong,
   - jumlah baris `sale` == `print_job` == `cart` berstatus `'paid'` == perintah `SALE_COMPLETE`,
   - setiap `sale` memiliki 2 `sale_line` lengkap dan memenuhi `paid - change_due == total`,
   - `receipt_no` dan `device_seq` unik dan berurutan tanpa celah,
   - `device_state.next_seq` dan `device_state.head_hash` cocok dengan ujung tabel `command`,
   - seluruh rantai hash BLAKE3 lolos `verifikasi_rantai`,
   - `stock_local.qty_milli` cocok dengan stok awal dikurangi total seluruh `sale_line.qty_milli`,
   - ketuk ganda (`bayar_tunai` ulang pada keranjang terakhir yang sudah `paid`) tetap mengembalikan struk lama (`sudah_dibayar == true`) tanpa menambah baris baru.
4. **D1 (batas waktu buka ulang):** ukur `buka_db` + `PRAGMA quick_check` pada setiap iterasi, cetak ringkasan `min`, `p50`, `p95`, `p99`, `maks` beserta info CPU/sistem, dan gagalkan tes bila `maks >= 2.000 ms`.

## Keputusan
1. Tidak menambahkan library baru ke `Cargo.toml` maupun `Cargo.lock`.
2. Menambahkan tes integrasi `crates/ata-core/tests/mati_mendadak.rs` yang mencakup:
   - simulasi proses anak dimatikan paksa `SIGKILL` berulang (`ATA_CRASH_ITER`, bawaan 30, bisa 1.000),
   - verifikasi integritas lengkap tiap iterasi dan ketuk ganda pasca-pemulihan,
   - pengukuran dan penegakan batas waktu buka ulang `< 2 detik`,
   - tes kasus salah bahwa byte rusak pada file database terdeteksi dan ditolak saat dibuka ulang / `PRAGMA quick_check`.
3. Menambahkan mode `malam` pada `gate.sh` yang menjalankan `ATA_CRASH_ITER=1000`.
4. Menambahkan workflow `.github/workflows/malam.yml` yang menjalankan `./gate.sh malam` terjadwal tiap malam dan manual.

## Alasan
- Menggunakan `std::process::Child::kill()` menghindari `unsafe` buatan sendiri dan menjaga workspace tetap mematuhi `unsafe_code = "forbid"`.
- Tidak memakai `#[ignore]` sehingga `./gate.sh penuh` selalu menjalankan seluruh fungsi tes, sementara mode `malam` menampung beban 1.000 iterasi secara terbuka sesuai kontrak kerja.
- Pemeriksaan penuh di setiap iterasi langsung menangkap inkonsistensi di iterasi tepat saat kerusakan muncul.

## Akibat
- Uji `SIGKILL` di Linux/GitHub Actions hanya menguji kematian proses secara mendadak, bukan cabut listrik fisik pada SSD/eMMC kasir. Pengujian cabut listrik di perangkat fisik tetap wajib pada tugas `5.6`.
- Pada runner yang sedang sangat sibuk, satu lonjakan `maks >= 2.000 ms` akan membuat tes merah sesuai keputusan D1; penyebabnya harus diperiksa dan tidak boleh dilonggarkan diam-diam.
