# ADR-0023: Perbaikan Sinkronisasi Non-Blocking (`BUG-0027`)

- **Tanggal:** 2026-12-27
- **Status:** Diterima (menggantikan mekanisme *single-flight* `AtomicBool` pada `ADR-0022` poin 5)
- **Disetujui oleh:** Pemilik proyek (dengan 5 syarat di bawah)
- **Terkait:** `docs/rfc/RFC-0013-sinkron-non-blocking-bug-0027.md`, `docs/BUG.md` (`BUG-0027`), `docs/adr/ADR-0022-kirim-antrean-dan-status-sinkron.md`, `docs/ROADMAP.md` tugas `4.2b`, `crates/ata-core/src/sinkron_naik.rs`, `crates/ata-core/src/ui.rs`, `crates/ata-core/tests/bug_0027_sinkron_blokir_ui.rs`, `crates/ata-core/tests/sinkron_naik.rs`

## Konteks
`BUG-0027` terbukti lewat `crates/ata-core/tests/bug_0027_sinkron_blokir_ui.rs`:
- `MesinKasir::picu_sinkron` menahan kunci `self.dalam` selama menunggu jaringan (`cari_barcode_tepat` timeout `> 150 ms`).
- `MesinKasir::dispatch(Action::PayCash)` memanggil `picu_sinkron` secara sinkron (`PayCash` butuh `1.502 ms` saat server tiruan lambat 500 ms per panggilan).

## Keputusan
Menggunakan **Pilihan A** dari `RFC-0013` dengan 5 syarat pemilik:

1. **Tiga langkah pendek tanpa duplikasi (`sinkron_naik.rs`):**
   - `siapkan_tanya_status`, `terapkan_status_server_dan_ambil_batch`, dan `terapkan_balasan_perintah`.
   - `jalankan_sinkron` menjadi pembungkus tipis di atas ketiga fungsi tersebut.
   - Kunci `self.dalam` selalu dilepas sebelum `pengirim.tanya_status(...)` dan `pengirim.kirim_perintah(...)`.
2. **Menggantikan *single-flight* `AtomicBool` di `ADR-0022` poin 5:**
   - Baik pekerja latar belakang maupun `picu_sinkron` (termasuk `Action::SyncNow`) memakai satu **`Mutex<KoordSinkron> + Condvar`** (`berjalan`, `perlu_jalan`, `pemicu_tertunda`, `berhenti`).
   - `perlu_jalan` hanya di-reset saat `berjalan = true` berhasil diambil.
   - `PayCash` hanya menyetel `perlu_jalan = true`, menaikkan prioritas `pemicu_tertunda`, memanggil `notify_all()`, lalu langsung mengembalikan struk.
3. **Satu pengirim notifikasi aktif (`KeadaanNotif`) & syarat #1 (`PenjagaNotif`):**
   - `state_seq` naik setiap `dispatch` mengubah state maupun setiap langkah tulis DB sinkron.
   - Snapshot `(state_seq, ViewState)` diambil bersama dalam satu penguncian singkat `self.dalam`.
   - Seluruh kunci (`self.dalam`, `KeadaanNotif`, `self.pengamat`) dilepas saat memanggil `obs.saat_berubah(...)`.
   - **Syarat #1:** `PenjagaNotif` **dinonaktifkan** (`nonaktifkan()`) pada jalur selesai normal setelah `sedang_kirim = false` disetel dengan benar; `Drop` hanya bekerja saat panic/unwind.
4. **Syarat #2 (fungsi bantu tes):**
   - `MesinKasir::tunggu_sinkron_selesai(&self, batas: Duration) -> bool` disediakan sebagai API publik untuk menunggu sampai `!koord.berjalan && !koord.perlu_jalan` lewat `Condvar::wait_timeout` (mengembalikan `false` bila timeout).
5. **Syarat #4 (pekerja tahan panic & urutan lepas `PenjagaKoord`):**
   - Di dalam loop pekerja, siklus sinkronisasi dibungkus `std::panic::catch_unwind(AssertUnwindSafe(|| ...))`.
   - `PenjagaKoord` baru **dilepas setelah** kode gangguan `"SENDER_PANIC"` dan jadwal backoff selesai tercatat di `device_state` (dan notifikasi dikirim). Dengan demikian, penunggu `tunggu_sinkron_selesai` pasti sudah melihat status `"SENDER_PANIC"` yang tercatat.
   - Thread pekerja tetap hidup dan kembali menunggu sinyal berikutnya.
6. **Penutupan thread:**
   - Pada `impl Drop for MesinKasir`: set `berhenti = true`, panggil `cv.notify_all()`, tanpa memanggil `join()` agar aplikasi tidak macet bila jaringan menggantung.
   - Pekerja memeriksa `berhenti` sebelum setiap panggilan jaringan dan sebelum mengunci ulang DB.
7. **Syarat #5 (kewajiban tugas `4.2b`):**
   - `docs/ROADMAP.md` tugas `4.2b` mencatat kewajiban timeout connect/read HTTP dan pemicu berkala (`PemicuSinkron::Berkala`).

## Alasan
- Menjaga target performa kasir (`PayCash < 20 ms`, `cari barcode < 5 ms`) tanpa menambah dependensi baru (`Cargo.lock` tidak berubah).
- Menghilangkan risiko sinyal `PayCash` hilang, state lama menyalip state baru di pengamat, deadlock callback, serta matinya pekerja akibat panic pengirim.

## Akibat
- Bagian *single-flight* `AtomicBool` pada `ADR-0022` poin 5 digantikan oleh `KoordSinkron` pada ADR ini.
- `KlienSinkronHttps.kt` pada tugas `4.2b` wajib menerapkan timeout HTTP dan pemicu berkala.
