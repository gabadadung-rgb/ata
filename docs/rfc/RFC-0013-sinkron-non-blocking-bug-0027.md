# RFC-0013: Perbaikan Sinkronisasi Non-Blocking (`BUG-0027`)

- **Tanggal:** 2026-12-27
- **Status:** Usulan (menunggu persetujuan pemilik; belum ada ADR dan belum ada kode perbaikan)
- **Terkait:** `docs/BUG.md` (`BUG-0027`), `docs/adr/ADR-0022-kirim-antrean-dan-status-sinkron.md`, `crates/ata-core/src/ui.rs`, `crates/ata-core/src/sinkron_naik.rs`, `crates/ata-core/tests/bug_0027_sinkron_blokir_ui.rs`, `crates/ata-core/tests/sinkron_naik.rs`

## Masalah
Tes pembuktian `crates/ata-core/tests/bug_0027_sinkron_blokir_ui.rs` membuktikan dua masalah pada implementasi tugas `4.2`:
1. `MesinKasir::picu_sinkron` menahan kunci `self.dalam` (state UI + koneksi SQLCipher) selama seluruh `jalankan_sinkron(...)`, termasuk saat menunggu balasan jaringan. Dengan pengirim tertahan, `cari_barcode_tepat` timeout `> 150 ms`.
2. `MesinKasir::dispatch(Action::PayCash)` memanggil `picu_sinkron(PemicuSinkron::SetelahTransaksi)` secara langsung pada thread pemanggil. Dengan pengirim lambat 500 ms per panggilan, `PayCash` butuh **1.502 ms**.

Saat pengirim jaringan Android (`4.2b`) dipasang, hal ini melanggar target performa (`simpan transaksi p99 < 20 ms`, `cari barcode p99 < 5 ms`) dan dapat membuat layar kasir macet/ANR.

## Pilihan
- **Pilihan A (disarankan):** Pecah langkah DB dan langkah jaringan menjadi 3 langkah pendek (kunci `self.dalam` selalu dilepas sebelum memanggil jaringan) + 1 thread pekerja latar belakang dengan koordinasi `Mutex<KoordSinkron> + Condvar`. Tetap 1 koneksi SQLCipher, **0 library baru** (`Cargo.lock` tidak berubah).
- **Pilihan B:** Membuka koneksi SQLite kedua khusus pekerja latar belakang. Lebih kompleks karena butuh koordinasi kunci WAL dan pengujian konkurensi tambahan.

## Rincian Desain (Pilihan A)

### 1. Pemecahan langkah tanpa duplikasi (`crates/ata-core/src/sinkron_naik.rs`)
Seluruh logika validasi, penanganan status balasan (`teknis 2.4`), `last_seq` turun, aturan `NoLoss` (`device_seq <= durable_seq`), backoff + jitter, dan status tahan hanya ditulis **sekali** dalam 3 fungsi langkah pendek:
1. `siapkan_tanya_status(conn, pemicu, sekarang_ms)` — baca `device_state`, cek status tahan / jadwal ulang / interval berkala, kembalikan `(tenant_id, device_id, sent_seq, durable_seq)`.
2. `terapkan_status_server_dan_ambil_batch(conn, ...)` — validasi `durable_seq <= last_seq` & kecocokan `device_id`, tangani `last_seq` turun, buang hanya `<= durable_seq`, simpan gagal sementara/tahan, lalu ambil batch perintah (maks `BATAS_BATCH_KIRIM = 50`).
3. `terapkan_balasan_perintah(conn, ...)` — validasi balasan, perbarui `sent_seq` & `durable_seq`, buang hanya `<= durable_seq`, tangani `GAP` / status tahan / gagal sementara.

`jalankan_sinkron` yang sudah ada diubah menjadi pembungkus tipis yang memanggil ketiga fungsi di atas secara berurutan tanpa menyalin ulang logika.

### 2. Koordinasi pekerja & `perlu_jalan` (tanpa hilang sinyal, tanpa busy loop)
Kunci koordinasi tunggal di `MesinKasir`:

```rust
struct KoordSinkron {
    berjalan: bool,
    perlu_jalan: bool,
    pemicu_tertunda: Option<PemicuSinkron>,
    berhenti: bool,
}
// Dipasangkan dengan sinkron_cv: Condvar
```

- **Aturan prioritas pemicu tertunda:** `Manual > SetelahTransaksi > SaatAplikasiDibuka > Berkala`.
- **Aturan tidak hilang sinyal:** `perlu_jalan` **tidak pernah di-reset sebelum `berjalan = true` berhasil diambil** dalam satu penguncian `Mutex<KoordSinkron>`.
- **Menunggu tanpa busy loop:** loop pekerja menjalankan:
  `while !koord.berhenti && (!koord.perlu_jalan || koord.berjalan) { koord = cv.wait(koord); }`
- Saat `!koord.berjalan && koord.perlu_jalan`:
  1. Ambil `pemicu = koord.pemicu_tertunda.take()`, set `koord.perlu_jalan = false`, set `koord.berjalan = true`.
  2. Buat RAII guard `PenjagaKoord` yang pada `Drop` mengunci `KoordSinkron`, menyetel `berjalan = false`, dan memanggil `cv.notify_all()` (pasti jalan walau terjadi panic).
  3. Lepas `KoordSinkron`, jalankan 3 langkah pendek (kunci `self.dalam` dilepas selama setiap panggilan jaringan).
- `dispatch(Action::PayCash)` hanya mengunci `KoordSinkron` sebentar, menyetel `perlu_jalan = true`, menaikkan prioritas `pemicu_tertunda`, memanggil `cv.notify_all()`, lalu langsung mengembalikan struk ke UI tanpa menunggu jaringan.

### 3. Pengamat (`PengamatState`) bebas state mundur & bebas deadlock
- Tambahkan `state_seq: u64` monotonik di `KonteksDalam`: naik `+1` setiap `dispatch` mengubah state **dan** setiap langkah tulis DB sinkronisasi mengubah `device_state`.
- Snapshot `(seq, ViewState)` selalu diambil **bersama** dalam satu penguncian singkat `self.dalam`.
- Tambahkan `terakhir_dikirim_seq: Mutex<u64>` terpisah dari `self.dalam` dan `self.pengamat`.
- Di `kirim_ke_pengamat(seq, state)`:
  1. Kunci `terakhir_dikirim_seq` **hanya** untuk membandingkan & memperbarui angka: jika `seq <= terakhir`, langsung kembali; jika `seq > terakhir`, simpan `terakhir = seq`, lalu **segera lepas `terakhir_dikirim_seq`**.
  2. Salin `Vec<Arc<dyn PengamatState>>` dari `self.pengamat` lalu **segera lepas `self.pengamat`**.
  3. Panggil `obs.saat_berubah(state.clone())` **tanpa memegang satu pun kunci** (`self.dalam`, `terakhir_dikirim_seq`, maupun `self.pengamat`).
- Dengan demikian, pengamat yang memanggil `mesin.dispatch(...)` atau `mesin.state_saat_ini()` di dalam `saat_berubah` **tidak pernah deadlock**.

### 4. Pekerja tetap hidup setelah `pengirim` panic
- Di dalam loop pekerja latar belakang, satu siklus sinkronisasi dibungkus `std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ...))`.
- Jika `pengirim.tanya_status` atau `pengirim.kirim_perintah` panic:
  1. `PenjagaKoord` tetap melepas `berjalan = false` dan memanggil `notify_all()`.
  2. `catch_unwind` menangkap panic, mencatat kode gangguan sementara `"SENDER_PANIC"` dengan jadwal backoff di `device_state`, menaikkan `state_seq`, dan memberi tahu pengamat.
  3. Thread pekerja **tetap hidup** dan kembali menunggu sinyal berikutnya (tidak mati diam-diam).

### 5. Penutupan thread pekerja saat jaringan menggantung
- Di Rust, thread OS yang tertahan di syscall jaringan blocking tidak bisa dihentikan paksa secara aman dari luar.
- Pada `impl Drop for MesinKasir`: set `berhenti = true`, panggil `cv.notify_all()`, dan **jangan** memanggil `join()` agar penutupan aplikasi tidak ikut macet saat jaringan menggantung.
- Pekerja memeriksa `berhenti` sebelum setiap panggilan jaringan dan sebelum mengunci ulang DB; bila `true`, pekerja langsung keluar tanpa menulis DB maupun memanggil pengamat.
- Di tugas `4.2b` (`KlienSinkronHttps.kt`), timeout connect dan read HTTP wajib dipasang tegas (mis. connect 5 detik, read 10 detik).

### 6. Perilaku `Action::SyncNow`
- Bila belum ada pengirim terpasang: tetap mengembalikan `UiErrorCode::FeatureNotAvailable` (sesuai kontrak `alur_kasir_lengkap.rs:477`).
- Bila pengirim sudah terpasang:
  - Jika `koord.berjalan == false`: ambil guard `berjalan = true`, jalankan 3 langkah pendek secara sinkron pada thread pemanggil (tanpa menahan `self.dalam` saat menunggu jaringan), lalu kembalikan `ViewState` terbaru.
  - Jika `koord.berjalan == true`: set `perlu_jalan = true` dengan prioritas `Manual`, panggil `cv.notify_all()`, lalu langsung kembalikan `ViewState` saat ini (non-blocking).

## Rencana Pengujian (Tanpa Melemahkan Tes Lama)

### Tes baru
1. `pay_cash_saat_sync_now_berjalan_tidak_kehilangan_sinyal` — tahan `SyncNow` di jaringan, lakukan `PayCash` (`< 150 ms`), lepas `SyncNow`, pastikan pekerja otomatis mengirim transaksi `PayCash` sampai `unsent_count == 0`.
2. `pengamat_memanggil_dispatch_tidak_deadlock` — pengamat memanggil `mesin.dispatch(...)` dari dalam `saat_berubah` dan terbukti selesai tanpa deadlock.
3. `pengamat_tidak_menerima_state_lama_setelah_baru` — urutan `state_seq` yang diterima pengamat selalu naik monotonik.
4. `pekerja_tetap_hidup_setelah_pengirim_panic` — pengirim panic pada siklus pertama, lalu siklus kedua setelah sinyal baru tetap berjalan dan berhasil mengirim.
5. `sinkron_berjalan_lepas_jika_pengirim_panic` — pada panggilan langsung `picu_sinkron` (dibungkus `catch_unwind` di tes), guard tetap lepas sehingga panggilan berikutnya tidak mengembalikan `DilewatiSedangBerjalan`.
6. Kedua tes di `crates/ata-core/tests/bug_0027_sinkron_blokir_ui.rs` berubah dari gagal menjadi **hijau**.

### Usulan diff pada tes lama (`crates/ata-core/tests/sinkron_naik.rs:526-540`)
Seluruh asersi tetap sama persis; hanya ditambah langkah menunggu pekerja latar belakang selesai untuk `sent_seq`, `unsent_count`, dan `daftar_kirim`:

```diff
     let s_bayar = mesin
         .dispatch(Action::PayCash {
             cart_id: cart.cart_id,
             revision: cart.revision,
             paid: 10_000,
         })
         .unwrap();
     assert!(s_bayar.sync.connected);
-    assert_eq!(s_bayar.sync.sent_seq, 2);
     assert_eq!(s_bayar.sync.durable_seq, 0);
-    assert_eq!(s_bayar.sync.unsent_count, 0);
     assert_eq!(s_bayar.sync.undurable_count, 2);
+    let s_setelah_sinkron = tunggu_sampai_terkirim(&mesin, 2);
+    assert_eq!(s_setelah_sinkron.sync.sent_seq, 2);
+    assert_eq!(s_setelah_sinkron.sync.durable_seq, 0);
+    assert_eq!(s_setelah_sinkron.sync.unsent_count, 0);
+    assert_eq!(s_setelah_sinkron.sync.undurable_count, 2);
     assert_eq!(pengirim.daftar_kirim(), vec![1, 2]);
```

## Untung Rugi
- **Untung:** Tombol Bayar & Scan tidak pernah menunggu jaringan, tidak ada sinyal `PayCash` hilang, tidak ada deadlock pengamat, pekerja tahan panic, tanpa duplikasi logika, dan 0 library baru.
- **Rugi:** Thread pekerja yang kebetulan tertahan di syscall jaringan saat `MesinKasir` di-drop hanya berhenti setelah syscall selesai/timeout (karena itu timeout HTTP wajib dipasang di `4.2b`).
