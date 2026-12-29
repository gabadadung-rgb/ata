# ADR-0037: Pemecahan Berkas Besar menjadi Modul per Urusan dan Batas Ukuran Berkas

- **Tanggal:** 2026-12-29
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek
- **Terkait:** `docs/rfc/RFC-0018-rapikan-modul.md`, `.agents/rules/kontrak-kerja.md`, `docs/ROADMAP.md`, PR #59

## Konteks
`crates/ata-server/src/store.rs` (3.574 baris) dan `crates/ata-core/src/ui.rs` (3.295 baris) memuat banyak urusan sekaligus. Fitur berikutnya (pembukuan di Fase 4B, retur, pembelian) akan membuat berkas tersebut makin besar, makin sulit ditinjau, dan makin mudah memicu kerusakan tak sengaja pada bagian lain.

## Keputusan
Menyetujui `RFC-0018`:
1. **Pilihan B:** memecah `crates/ata-server/src/store.rs` dan `crates/ata-core/src/ui.rs` menjadi folder modul per urusan di dalam crate yang sama (`crates/ata-server/src/store/` dan `crates/ata-core/src/ui/`).
2. **Aturan ukuran dan fitur baru di kontrak kerja:**
   - Fitur baru dibuat di berkas atau folder modul sendiri.
   - Berkas baru atau hasil pemecahan ditargetkan paling banyak 500 baris. Jika sedikit lebih dari 500 baris, alasannya wajib ditulis di laporan.
3. **Urutan kerja:**
   - **4.5** Pecah `store.rs`.
   - **4.6** Pecah `ui.rs`.
   - Keduanya dikerjakan sebelum **4B.1** (`Buku besar`), dan **4B.1** dibuat di modul sendiri.
4. **Aturan saat memindah kode:**
   - Hanya memindah kode; logika, teks error, SQL, format kiriman, skema database, dan tanda tangan FFI tidak diubah.
   - Jalur publik tetap (`ata_server::store::...`, `ata_core::ui::...`).
   - Akses antar-berkas memakai `pub(super)` seperlunya, bukan `pub`.
   - Tes ikut pindah bersama kodenya; tidak ada tes yang dihapus atau dilemahkan.
   - Fungsi panjang (`terima_perintah`, `impor_produk_csv`, `jalankan_aksi`) tidak dipecah dalam tugas `4.5` dan `4.6`.
   - Tidak menambah library baru.
5. **Catatan rencana tugas `4.5` (dari PR #59):**
   - Berkas hasil pemecahan boleh sedikit di atas 500 baris dengan alasan tertulis di laporan (misalnya `perintah.rs`, `impor.rs`, atau `unduh.rs` bila fungsi panjangnya tidak dipecah).
   - Gunakan nama `store/cek_partisi.rs` (bukan `store/partisi.rs`, agar tidak sama dengan `crates/ata-server/src/partisi.rs`).
   - `validasi_tanggal_iso` tetap ditempatkan di `store/impor.rs`; `tanggal_kalender_valid` dan `dalam_batas_business_date` ditempatkan di `store/cek_partisi.rs`.

## Alasan
- Lebih rapi dan lebih mudah ditinjau tanpa menambah kerumitan crate baru atau sistem plugin.
- Perilaku kode tetap sama karena pemecahan dipisahkan dari perubahan fitur.
- Menghindari kebingungan nama berkas antara `crates/ata-server/src/partisi.rs` dan modul pemeriksa partisi di dalam `store/`.

## Akibat
- `.agents/rules/kontrak-kerja.md` diperbarui dengan aturan fitur baru di modul sendiri dan target batas 500 baris.
- `docs/ROADMAP.md` menambahkan tugas `4.5` dan `4.6` (belum dicentang) sebelum Fase `4B`.
- Setiap tugas pemecahan (`4.5` dan `4.6`) wajib membuktikan: jumlah tes sama dan lolos, `./gate.sh penuh` hijau termasuk tes PostgreSQL, Android tetap dapat dibangun dan lolos tes (untuk `4.6`), daftar fungsi sama, serta penilaian adversarial sesuai kontrak kerja.
- Catatan nomor baris lama di `docs/BUG.md` mungkin menjadi usang sesudah `4.5` dan `4.6`; catatan lama tidak diubah.
- `crates/ata-ffi/src/lib.rs` (1.701 baris) dan berkas layar Android tidak termasuk dalam keputusan ini dan dibahas terpisah.
