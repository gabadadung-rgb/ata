# Roadmap Ata untuk Antigravity

## Cara memakai
1. Kerjakan berurutan, satu nomor per percakapan baru.
2. Pakai **Planning mode**. Baca rencananya, baru setujui.
3. Tempel: `Baca .agents/rules/kontrak-kerja.md dan docs/. Kerjakan tugas <nomor> di docs/ROADMAP.md saja. <isi Perintah>`
4. Lakukan **Cek**. Jika gagal, salin seluruh pesan error ke agen.
5. Jika lolos, commit, centang, lanjut. Jangan lanjut selama gate masih merah.

## Fase 0: Persiapan
- [ ] **0.1 Alat.** Perintah: "Cek apakah git, Rust, Docker, Java, dan Android SDK terpasang. Pandu pemasangan yang kurang di Ubuntu, satu per satu." Cek: tiap alat menampilkan versinya. *(Catatan cloud: `git`, `rustc`, `cargo`, `rustfmt`, `clippy`, `cargo-deny`, dan `gitleaks` sudah terpasang; `Docker`, `Java`, dan `Android SDK` menunggu fase terkait.)*
- [x] **0.2 Repo.** Buat folder proyek, letakkan `kontrak-kerja.md` di `.agents/rules/`, dokumen lain di `docs/`, model TLA+ di `tla/`:
```bash
mkdir -p ~/ata/docs ~/ata/tla ~/ata/.agents/rules
cd ~/ata
# salin file unduhan ke sini (sesuaikan lokasinya)
cp ~/Downloads/kontrak-kerja.md .agents/rules/
cp ~/Downloads/Rancangan_Ata_*.md ~/Downloads/ROADMAP.md docs/
cp ~/Downloads/Sinkronisasi.* tla/
git init
git add .agents/rules/kontrak-kerja.md
git add docs/
git add tla/
git commit -m "dokumen rancangan"
```
  Cek: `git status` bersih.
- [x] **0.3 Gate.** Perintah: "Buat Rust workspace berisi crate ata-core kosong, gate.sh (cepat dan penuh), .gitignore, dan GitHub Actions sesuai rancangan 17.1–17.2. Gate penuh wajib menjalankan cargo fmt --check, cargo clippy --all-targets -- -D warnings, semua tes, cargo deny, dan gitleaks. Lint menolak unwrap, expect, panic, todo, dan unimplemented di luar tes, serta unsafe di ata-core (kode sambungan buatan UniFFI dipisah di crate sendiri). Pasang juga git hook pre-commit yang menjalankan gate cepat. Tambahkan hook commit-msg dan pemeriksaan CI yang menolak pesan commit berisi Co-Authored-By, Generated with, atau Claude-Session." Cek: `./gate.sh penuh` hijau, Actions hijau setelah push, dan menambahkan `unwrap()` percobaan membuat gate **merah** (lalu hapus lagi).

## Fase 1: Otak kasir (tanpa layar)
- [x] **1.1 Uang.** Perintah: "Buat tipe uang dan jumlah, pembulatan setengah ke atas, diskon, total, kembalian, dengan tes proptest." Cek: tes hijau; 1,5 x 3.333 = 5.000.
- [x] **1.2 Format perintah.** Perintah: "Buat perintah Protobuf dan rantai hash BLAKE3 sesuai teknis bagian 2, dengan contoh byte tetap sebagai tes." Cek: mengubah satu byte membuat verifikasi gagal.
- [x] **1.3 Database lokal.** Perintah: "Terapkan skema teknis bagian 3 memakai SQLCipher dan migrasi berversi." Cek: file database tidak terbaca tanpa kunci.
- [x] **1.4 Login dan sesi.** Perintah: "PIN dengan Argon2id dan batas percobaan, buka kasir, kas masuk/keluar, tutup kasir." Cek: PIN salah berulang terkunci; hanya satu sesi terbuka.
- [x] **1.5 Bayar tunai.** Perintah: "Keranjang dan PayCash dalam satu transaksi database." Cek: ketuk dua kali = satu struk.
- [x] **1.6 Mati mendadak.** Perintah: "Buat tes yang mematikan paksa proses saat menyimpan, 1.000 kali." Cek: tidak ada struk setengah jadi atau ganda; catat juga waktu buka ulang (target rancangan bagian 3: `< 2 detik`).
- [x] **1.7 Pintu UI.** Perintah: "Buat dispatch(action) dan ViewState sesuai teknis bagian 4." Cek: satu tes menjalankan buka kasir sampai tutup kasir.

## Fase 2: Aplikasi Android
- [x] **2.1 Sambungan.** Perintah: "Buat proyek Android (Kotlin, Compose) yang memanggil ata-core lewat UniFFI, tampilkan versinya." Cek: muncul di emulator atau HP.
- [x] **2.2 Masuk dan Buka kasir** (data contoh).
- [x] **2.3 Jual:** cari, pindai, keranjang.
- [x] **2.4 Bayar** dan struk di layar.
- [x] **2.5 Tutup kasir.**

Perintah 2.2–2.5: "Buat layar ini saja. UI tidak boleh menghitung apa pun." Cek: coba sendiri di HP dengan mode pesawat; tutup paksa aplikasi, keranjang tetap ada.

## Fase 3: Server
- [x] **3.1 Skema.** Perintah: "Jalankan PostgreSQL 19 di Docker (menggantikan PostgreSQL 18 pada rancangan; lihat `ADR-0014`), terapkan skema rancangan bagian 10, buat peran aplikasi dan partisi (10.1)." Cek: tes membuktikan tenant A tidak bisa membaca data tenant B.
- [x] **3.2 Terima perintah.** Perintah: "API Rust HTTPS sesuai 10.2 dan teknis 2.4." Cek: kirim ganda tercatat sekali; nomor melompat dibalas GAP; hash salah ditahan.
- [x] **3.3 Daftar perangkat** *(lihat `Rancangan_Ata_revisi.md` bagian 4.3 dan `ADR-0017`)*. Cek: kode daftar tidak bisa dipakai dua kali.
- [x] **3.4 Impor CSV** *(lihat `Rancangan_Ata_revisi.md` bagian 4.4, `Rancangan_Ata_akuntansi.md` bagian 7, dan `ADR-0019`; harga beli tidak dikirim ke HP kasir)*. Cek: baris rusak ditolak dengan nomor barisnya.

## Fase 4: Sinkronisasi
- [x] **4.1 Unduh data** ke kasir (teknis 2.5, `RFC-0011`, `ADR-0020`).
- [ ] **4.2 Kirim antrean**, ulang otomatis, tanya status. Layar Status sinkron *(inti `ata-core`, endpoint `GET /v1/devices/status`, dan layar jujur tanpa pengirim Android dikerjakan di PR tugas `4.2`; belum dicentang penuh sampai `4.2b` selesai)*.
- [ ] **4.2b Sambungan Android ke server** (`RFC-0014`, `ADR-0024`; dipecah jadi tugas kecil di bawah):
  - [x] **4.2b.0 Server bootstrap data induk:** CLI internal `ata-bootstrap-toko` untuk membuat `tenant`, `store`, `app_user` (PIN Argon2id via `ata_core::sesi::buat_hash_pin`), dan `role_assignment` beserta catatan `sync_change_log` (+ tes PG 19).
  - [x] **4.2b.1 Server pendaftaran:** tambah `store_code` pada `BalasanDaftarPerangkat`, aturan `device_code` (`1..=16`, hanya `A-Z`, `a-z`, `0-9`, `-`, `ADR-0026`), CLI internal `ata-buat-kode-daftar` (tolak `superuser`/`BYPASSRLS`, cetak `tenant_id` bersama kode daftar), dan tes PG 19 (+ eksekusi binary CLI langsung).
  - [x] **4.2b.2 Core & FFI:** migrasi lokal `0007_initial_sync_done.sql` (`DEFAULT 1`), `simpan_identitas_perangkat` (menulis `initial_sync_done = 0` eksplisit), tes DB lama tetap bisa login & jual sesudah migrasi, penahanan penjualan saat `initial_sync_done == 0`, pekerja unduh latar non-blocking (tanpa kunci DB saat jaringan, *single-flight*, retry otomatis *backoff*, status unduh ke UI), crate `ed25519-dalek` (dikunci & diaudit `cargo-deny`) di `ata-ffi`, serta ekspos sinkron naik/turun ke UniFFI.
  - [x] **4.2b.3 Android jaringan dasar:** izin `INTERNET` + `KlienSinkronHttps.kt` (`HttpsURLConnection`, timeout 5 dtk / 10 dtk, 0 library Android baru) + unit test Kotlin (timeout, 503, JSON rusak).
  - [x] **4.2b.4 Android reaktif, unduh otomatis, & berkala:** `subscribe`/`unsubscribe` di `KasirViewModel`, pemicu `SaatAplikasiDibuka` (`onStart`), pemicu `Berkala` tiap 30 dtk (`onStart`–`onStop`, naik + turun tanpa tombol unduh), tampilkan status/error unduh di `LayarStatusSinkron.kt`, dan tombol **"Kirim sekarang"** hanya aktif saat `sync.connected == true`.
  - [x] **4.2b.5 Android pendaftaran, pemisahan DB, & unduhan awal** *(selesai secara kode; `ADR-0029`, `ADR-0032` — **uji pendaftaran di HP asli dengan server HTTPS asli BELUM dilakukan**, ditunda ke tugas `5.5`)*: biarkan `ata.db` lama utuh untuk mode latihan, pakai `ata_toko.db` untuk mode terdaftar, pilihan awal di APK debug, seed Ed25519 terbungkus Android Keystore + pemulihan `"mendaftar"`, serta layar **"Menyiapkan data toko..."** (otomatis coba lagi tanpa tombol) sampai `has_more == false`. Pendaftaran HP **tidak boleh** meminta user mengetik `tenant_id` atau kode daftar: cara utama **pindai 1 QR** (alamat server + `tenant_id` + kode daftar), cadangan **tempel 1 teks** berisi data yang sama; kode tetap 128-bit sekali pakai hangus 15 menit. *(Wajib buat RFC dulu sebelum dikerjakan: format isi QR, cek alamat server wajib HTTPS, kemampuan pemindai yang ada membaca QR, cara CLI menampilkan QR, dan persetujuan library baru.)*
- [x] **4.3 Uji gangguan.** Perintah: "Tes internet putus, balasan hilang, kiriman acak, dan server dipulihkan dari backup." Cek: jumlah dan total rupiah di kasir sama dengan server. *(Dibuktikan lewat `crates/ata-server/tests/uji_gangguan_pg.rs` dan `crates/ata-server/tests/unduh_restore_e2e_pg.rs`, termasuk `e2e_pg_dump_dan_pg_restore_19_penuh_rekonsiliasi` dengan `pg_dump`/`pg_restore` 19 asli. **Batas jujur:** belum menguji backup produksi [WAL/PITR/replikasi], belum diuji di HP asli, dan hanya berlaku selama `durable_seq = 0` — `BUG-0062` tetap terbuka sampai tugas `5.5`.)*
- [x] **4.4 Karantina.** Alat operator CLI `ata-karantina` (`lihat`, `lewati` dengan pratinjau wajib sebelum `--ya`, `tindak-lanjut`, `review-sesi`) dengan migrasi `0011_karantina_dan_penyelesaian_review.sql`, persetujuan ganda (`executed_by_operator` + `approved_by` + `approval_note`), tabel *append-only* `quarantine_financial_followup` & `session_review_resolution`, penolakan bawaan `FK_PRODUCT_NOT_FOUND`, `SESSION_OPEN`, dan byte rusak, serta perbaikan `docs/runbook/restore-server.md`. Cek: perintah sesudahnya jalan lagi di antrean HP asli `ata-core` dan `total_HP == total_server + total_dilewati` (dibuktikan lewat `crates/ata-server/tests/karantina_operator_pg.rs` di PG 19 asli, termasuk tes binary CLI `ata-karantina` pratinjau vs `--ya`). *(**Batas jujur / belum selesai sebelum pilot `5.5`:** alat operator `sale_amount_review_flag` / `BUG-0015` belum dibuat, dan alat CLI `cabut-akses` / `BUG-0063` dikerjakan di PR terpisah wajib sebelum pilot `5.5`.)*
- [x] **4.5 Pecah `store.rs`.** Pecah `crates/ata-server/src/store.rs` menjadi folder modul `crates/ata-server/src/store/` sesuai `RFC-0018` dan `ADR-0037`. Hanya memindah kode (logika, teks error, SQL, format kiriman, skema, dan jalur publik `ata_server::store::...` tetap; pakai `pub(super)` seperlunya; tes ikut pindah; fungsi panjang tidak dipecah; tanpa library baru). Catatan rencana: berkas boleh sedikit di atas 500 baris dengan alasan tertulis di laporan; pakai nama `store/cek_partisi.rs` (bukan `store/partisi.rs`); `validasi_tanggal_iso` di `store/impor.rs`, sedangkan `tanggal_kalender_valid` dan `dalam_batas_business_date` di `store/cek_partisi.rs`. Cek: jumlah tes sebelum dan sesudah sama dan lolos, `./gate.sh penuh` hijau termasuk tes PostgreSQL, daftar fungsi sama, dan penilaian adversarial sesuai kontrak kerja. *(Selesai di PR #62, merge `47f8125`: 41 fungsi sama, 175 tes workspace sama, 101 daftar `pg-tests` sama, 64/64 `pg-tests` PG 19 lolos, dan seluruh 8/8 check CI hijau.)*
- [x] **4.6 Pecah `ui.rs`.** Pecah `crates/ata-core/src/ui.rs` menjadi folder modul `crates/ata-core/src/ui/` sesuai `RFC-0018` dan `ADR-0037`. Hanya memindah kode (logika, teks error, SQL, format kiriman, tanda tangan FFI, dan jalur publik `ata_core::ui::...` tetap; pakai `pub(super)` seperlunya; fungsi panjang tidak dipecah; tanpa library baru). Cek: jumlah tes sebelum dan sesudah sama dan lolos, `./gate.sh penuh` hijau termasuk tes PostgreSQL, aplikasi Android tetap bisa dibangun dan tesnya lolos, daftar fungsi sama, dan penilaian adversarial sesuai kontrak kerja. *(Selesai di PR #64, merge `f210ff0`: 79 fungsi/metode identik, 175 tes workspace sama, 129 tes `ata-core --features dev-seed` lolos, 14 tes `ata-ffi --features dev-seed` lolos [1x flaky paralel `BUG-0058` saat run pertama], `git diff crates/ata-ffi/` kosong, dan seluruh 8/8 check CI hijau termasuk `Build Android debug`.)*

## Fase 4B: Otak akuntansi
- [x] **4B.1 Buku besar.** Perintah: "Terapkan skema akuntansi bagian 6 sebagai migrasi, dengan bagan akun awal dan pembuatan periode." Cek: jurnal timpang, ganda, atau ke periode tertutup ditolak. *(Dibuat di modul sendiri sesuai `ADR-0037`. Selesai di PR #68, merge `214d45c`: `ADR-0038`, migrasi `0012_buku_besar.sql`, modul `crates/ata-server/src/akuntansi/`, 13 akun awal + 2 periode bulanan terbuka otomatis di `ata-bootstrap-toko`, trigger `period_update_guard` + `GRANT UPDATE (closed_at)`, tes `buku_besar_pg` / `buku_besar_periode_pg` / `buku_besar_bootstrap_pg` lolos, dan 8/8 CI hijau. **Catatan:** toko lama perlu menjalankan perintah operator `ata-siapkan-buku-besar --tenant-id <uuid>` dengan peran non-admin `ata_app`.)*
- [ ] **4B.2 Jurnal otomatis** (bagian 2, tahap MVP). Perintah: "Buat pekerja yang membaca outbox dan membuat jurnal." Cek: diulang dua kali, jurnal tetap satu.
- [ ] **4B.3 Harga pokok** (bagian 4). Cek: contoh hitungan termasuk stok minus, sisa pembulatan, dan modal kosong.
- [ ] **4B.4 Laporan dan tutup bulan.** Perintah: "Laba rugi, posisi keuangan, neraca saldo, ekspor CSV, dan tutup periode lewat alat server." Cek: aset = utang + modal + laba berjalan.
- [ ] **4B.5 Pemeriksaan malam** (bagian 5). Cek: selisih buatan terdeteksi.
- [ ] **4B.6 Tinjauan akuntan** atas jurnal dan contoh laporan.

## Fase 5: Siap dipakai
- [ ] **5.1 Cadangan dan pemulihan** dengan `device_id` baru. Antrean lama tetap terkirim (`draining`). Modelkan dulu di TLA+.
- [ ] **5.2 Laporan bug** tanpa data pribadi (14.2).
- [ ] **5.3 Checkpoint bertanda tangan** (13.2).
- [ ] **5.4 Kani** untuk uang, pembaca kiriman, dan nomor urut.
- [ ] **5.4b Fuzzing (`cargo fuzz`)** *(wajib sebelum `5.5`; rencana saja — menunggu persetujuan alat `cargo-fuzz` dan Rust `nightly` khusus fuzzing)*: uji masukan rusak untuk pembaca format kiriman (`perintah.rs`) dan paket unduh (`sinkron_turun.rs`), dijalankan terjadwal tiap malam tanpa mengubah toolchain utama.
- [ ] **5.5 Server sungguhan:** hosting, TLS, backup otomatis, latihan pemulihan. *(Wajib ditutup sebelum `5.5`: `BUG-0051`, `BUG-0053`, dan tugas `5.4b` fuzzing. Uji pendaftaran dari `4.2b.5` yang ditunda ke sini: pindai QR fisik di HP asli, penyimpanan kunci Android Keystore asli, daftar ke server HTTPS asli, dan unduhan awal sampai `initial_sync_done == true`; lihat `ADR-0032`.)*
- [ ] **5.6 Uji lapangan:** cabut daya, mode pesawat, HP termurah, ukur target performa rancangan bagian 3 (`simpan p99 < 20 ms`, `cari barcode p99 < 5 ms`, `buka setelah mati mendadak < 2 detik`), 1 minggu berdampingan dengan catatan lama.

**Syarat lanjut ke pilot:** tidak ada transaksi hilang atau ganda, dan pemulihan backup pernah berhasil. Minta juga seorang programmer berpengalaman meninjau bagian keamanan dan sinkronisasi.

## Sesudah MVP (dirinci nanti)
6. **Pilot 1–3 toko:** printer, retur/batal, pembelian, web pemilik, lalu QRIS dan EDC. Pajak dikonfirmasi akuntan.
7. **Multi-kasir:** hub NATS, kuota stok (model TLA+ dulu).
8. **Platform lain:** Windows/Linux, lalu iOS/macOS (butuh Mac).
9. **Perluasan:** banyak sel, arsip, pemantauan, uji beban.
10. **Analitik dan AI:** setelah ada minimal 3 bulan data.
