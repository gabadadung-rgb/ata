# RFC-0013: Perbaikan Sinkronisasi Non-Blocking (`BUG-0027`)

- **Tanggal:** 2026-12-27
- **Status:** Usulan revisi 2 (diff tes lama disetujui; menunggu persetujuan RFC sebelum ADR-0023 dan kode)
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

### 2. Koordinasi tunggal `KoordSinkron` (`picu_sinkron` & pekerja latar belakang)
Tidak ada `AtomicBool` terpisah. **Baik thread pekerja latar belakang maupun pemanggilan langsung `picu_sinkron` (termasuk `Action::SyncNow`) memakai `Mutex<KoordSinkron> + Condvar` yang sama persis:**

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
- **Aturan tidak hilang sinyal:** `perlu_jalan` **tidak pernah di-reset sebelum `berjalan = true` berhasil didapat** dalam satu penguncian `Mutex<KoordSinkron>`.
- **Menunggu tanpa busy loop:** loop pekerja menjalankan:
  `while !koord.berhenti && (!koord.perlu_jalan || koord.berjalan) { koord = cv.wait(koord); }`
- Saat `!koord.berjalan && koord.perlu_jalan`:
  1. Ambil `pemicu = koord.pemicu_tertunda.take()`, set `koord.perlu_jalan = false`, set `koord.berjalan = true`.
  2. Buat RAII guard `PenjagaKoord` yang pada `Drop` mengunci `KoordSinkron`, menyetel `berjalan = false`, dan memanggil `cv.notify_all()` (pasti jalan walau terjadi panic).
  3. Lepas `KoordSinkron`, jalankan 3 langkah pendek (kunci `self.dalam` dilepas selama setiap panggilan jaringan).
- `dispatch(Action::PayCash)` hanya mengunci `KoordSinkron` sebentar, menyetel `perlu_jalan = true`, menaikkan prioritas `pemicu_tertunda`, memanggil `cv.notify_all()`, lalu langsung mengembalikan struk ke UI tanpa menunggu jaringan.
- `picu_sinkron` juga mengambil guard `berjalan = true` dari `KoordSinkron` yang sama; jika `berjalan == true`, ia tidak memblokir dan tidak memakai flag lain (lihat bagian 6).

### 3. Pengamat (`PengamatState`) bebas state mundur & bebas deadlock
Untuk mencegah kondisi balap saat `seq 5` selesai dipanggil **setelah** `seq 6`, dipakai **satu pengirim notifikasi aktif pada satu waktu** disertai slot **state tertunda terbaru**, **tanpa memegang satu pun kunci saat memanggil callback**:

```rust
struct KeadaanNotif {
    sedang_kirim: bool,
    terakhir_seq: u64,
    tertunda: Option<(u64, ViewState)>,
}
```

- Tambahkan `state_seq: u64` monotonik di `KonteksDalam`: naik `+1` setiap `dispatch` mengubah state **dan** setiap langkah tulis DB sinkronisasi mengubah `device_state`.
- Snapshot `(seq, ViewState)` selalu diambil **bersama** dalam satu penguncian singkat `self.dalam`.
- Alur `kirim_ke_pengamat(seq, state)`:
  1. Kunci `KeadaanNotif` sebentar:
     - Jika `seq <= terakhir_seq`, langsung kembali (kedaluwarsa).
     - Jika `sedang_kirim == true`: simpan `tertunda = Some((seq, state))` **hanya bila** lebih baru dari `tertunda` yang ada, lepas kunci, lalu **langsung kembali**.
     - Jika `sedang_kirim == false`: set `sedang_kirim = true`, `terakhir_seq = seq`, `let mut kini = (seq, state);`, buat RAII guard `PenjagaNotif` (yang mereset `sedang_kirim = false` saat `Drop`, bahkan bila callback panic), lalu **lepas `KeadaanNotif`**.
  2. Loop pengiriman:
     - Salin `Vec<Arc<dyn PengamatState>>` dari `self.pengamat`, lalu **lepas `self.pengamat`**.
     - Panggil `obs.saat_berubah(kini.1.clone())` dengan **seluruh kunci dilepas** (`self.dalam`, `KeadaanNotif`, dan `self.pengamat` tidak dipegang).
     - Kunci `KeadaanNotif` lagi: jika ada `next = tertunda.take()` dengan `next.0 > terakhir_seq`, set `terakhir_seq = next.0`, `kini = next`, lepas kunci, ulangi loop. Jika tidak ada, set `sedang_kirim = false`, lepas kunci, selesai.
- Dengan demikian:
  - `seq 5` **mustahil** sampai setelah `seq 6` (karena hanya 1 thread yang pernah mengeksekusi loop pengiriman dalam satu waktu).
  - Callback pengamat yang memanggil `mesin.dispatch(...)` atau `mesin.state_saat_ini()` **mustahil** deadlock (state baru cukup dititipkan ke `tertunda` lalu langsung kembali).

### 4. Pekerja tetap hidup setelah `pengirim` panic
- Di dalam loop pekerja latar belakang, satu siklus sinkronisasi dibungkus `std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ...))`.
- Jika `pengirim.tanya_status` atau `pengirim.kirim_perintah` panic:
  1. `PenjagaKoord` tetap melepas `berjalan = false` dan memanggil `notify_all()`.
  2. `catch_unwind` menangkap panic, mencatat kode gangguan sementara `"SENDER_PANIC"` dengan jadwal backoff di `device_state`, menaikkan `state_seq`, dan memberi tahu pengamat.
  3. Thread pekerja **tetap hidup** dan kembali menunggu sinyal berikutnya (tidak mati diam-diam).

### 5. Penutupan thread pekerja saat jaringan menggantung
- Di Rust, thread OS yang tertahan di syscall jaringan blocking tidak bisa dihentikan paksa secara aman dari luar.
- Pada `impl Drop for MesinKasir`: set `berhenti = true` di `KoordSinkron`, panggil `cv.notify_all()`, dan **jangan** memanggil `join()` agar penutupan aplikasi tidak ikut macet saat jaringan menggantung.
- Pekerja memeriksa `berhenti` sebelum setiap panggilan jaringan dan sebelum mengunci ulang DB; bila `true`, pekerja langsung keluar tanpa menulis DB maupun memanggil pengamat.
- **Kewajiban tugas `4.2b`:**
  1. Timeout connect dan read HTTP di `KlienSinkronHttps.kt` wajib dipasang tegas (mis. connect 5 detik, read 10 detik).
  2. Tugas `4.2b` **wajib memasang pemicu berkala** (`PemicuSinkron::Berkala`, mis. tiap 30 detik selama aplikasi hidup) agar kiriman yang tertunda akibat backoff sementara atau `"SENDER_PANIC"` benar-benar otomatis dicoba ulang.

### 6. Perilaku `Action::SyncNow`
- Bila belum ada pengirim terpasang: tetap mengembalikan `UiErrorCode::FeatureNotAvailable` (sesuai kontrak `alur_kasir_lengkap.rs:477`).
- Bila pengirim sudah terpasang (memakai `KoordSinkron` yang sama):
  - Jika `koord.berjalan == false`: ambil guard `berjalan = true`, jalankan 3 langkah pendek secara sinkron pada thread pemanggil (tanpa menahan `self.dalam` saat menunggu jaringan), lalu kembalikan `ViewState` terbaru.
  - Jika `koord.berjalan == true`: set `perlu_jalan = true` dengan prioritas `Manual`, panggil `cv.notify_all()`, lalu langsung kembalikan `ViewState` saat ini (non-blocking).

## Rencana Pengujian (Tanpa Melemahkan Tes Lama)

### Tes baru
1. `pay_cash_saat_sync_now_berjalan_tidak_kehilangan_sinyal` — tahan `SyncNow` di jaringan, lakukan `PayCash` (`< 150 ms`), lepas `SyncNow`, tunggu pekerja selesai (`!berjalan && !perlu_jalan`), pastikan transaksi `PayCash` ikut terkirim sampai `unsent_count == 0`.
2. `pengamat_memanggil_dispatch_tidak_deadlock` — pengamat memanggil `mesin.dispatch(...)` dari dalam `saat_berubah` dan terbukti selesai tanpa deadlock serta state baru tetap diterima pengamat.
3. `pengamat_tidak_menerima_state_lama_setelah_baru` — **memaksa urutan balapan**: thread A (`seq` lebih kecil) tertahan di dalam callback pengamat, thread B memicu state baru (`seq` lebih besar) saat thread A masih di dalam callback, lalu thread A dilepas; buktikan pengamat menerima urutan menaik ketat (`seq 5` lalu `seq 6`, tidak pernah mundur).
4. `pekerja_tetap_hidup_setelah_pengirim_panic` — pengirim panic pada siklus pertama (mencatat `"SENDER_PANIC"` + jadwal backoff), lalu **tes memajukan jam tiruan melewati jadwal backoff** sebelum memicu siklus kedua, dan membuktikan pekerja tetap hidup serta berhasil mengirim transaksi.
5. `sinkron_berjalan_lepas_jika_pengirim_panic` — pada panggilan langsung `picu_sinkron` (dibungkus `catch_unwind` di tes), guard `KoordSinkron.berjalan` tetap lepas sehingga panggilan berikutnya tidak mengembalikan `DilewatiSedangBerjalan`.
6. Kedua tes di `crates/ata-core/tests/bug_0027_sinkron_blokir_ui.rs` berubah dari gagal menjadi **hijau**.

### Diff tes lama (sudah disetujui pemilik, `crates/ata-core/tests/sinkron_naik.rs:526-540`)
`tunggu_sampai_terkirim` **wajib menunggu pekerja benar-benar selesai** (`!koord.berjalan && !koord.perlu_jalan` lewat `Condvar::wait_timeout`), bukan hanya mengecek `unsent_count`:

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
- **Untung:** Tombol Bayar & Scan tidak pernah menunggu jaringan, tidak ada sinyal `PayCash` hilang, tidak ada state lama menyalip state baru di pengamat, tidak ada deadlock pengamat, pekerja tahan panic, tanpa duplikasi logika, dan 0 library baru.
- **Rugi:** Thread pekerja yang kebetulan tertahan di syscall jaringan saat `MesinKasir` di-drop hanya berhenti setelah syscall selesai/timeout (karena itu timeout HTTP wajib dipasang di `4.2b`).
