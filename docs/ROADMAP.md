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
- [ ] **4B.2a Jurnal otomatis untuk kejadian yang sudah ada (tanpa `sale_cogs`).** Buat pekerja yang membaca `outbox` (memakai JOIN di pekerja tanpa mengubah penulis `outbox` lama) dan menerbitkan jurnal untuk: **stok awal** (`opening_stock`), **modal awal laci** (`opening_float`), **penjualan tunai/non-tunai termasuk potongan penjualan** (`sale`, `4120 Potongan Penjualan`), **kas masuk/keluar kategori lama** (termasuk `LAINNYA` → `5210` sesuai `ADR-0038`), **selisih kas tutup kasir**, dan **setoran tutup kasir**. Dilengkapi **antrean periksa dan ulang otomatis** (*retry* backoff lalu `needs_review`). **`sale_cogs` (HPP) ditunda ke `4B.3`.**
  - **Cek:** diulang dua kali, jurnal tetap satu; jurnal stok awal dan potongan penjualan seimbang; gagal satu kejadian tidak menghentikan antrean lain dan masuk antrean periksa; kiriman ke periode tertutup dibukukan di periode terbuka dengan `source_date` asli.
  - **Ketergantungan:** `4B.1` selesai, `RFC-0024` disetujui pemilik.
  - **Status RFC/ADR:** `ADR-0038` (Disetujui); `RFC-0024` **Disetujui (`ADR-0040`)**. *(Penyelesaian antrean `needs_review` wajib dibuat sebelum pilot — lihat tugas `4B.2c` di bawah.)*
- [ ] **4B.2b Jurnal otomatis untuk perintah baru.** Tambah pemetaan jurnal untuk seluruh perintah baru dari `4C`–`4G`: terima barang (`lunas`/`tempo`/`bonus Rp 0`), pelunasan pemasok, koreksi harga beli terlambat (`cost_adjust` / `COST_CORRECT`), batal antrean (`QUEUE_ITEM_CANCEL`), **Ubah Bentuk (`STOCK_TRANSFORM = 26`)**, konsinyasi (termasuk `prive` & hilang titipan), layanan agen (status `tertunda`/`berhasil`/`gagal + uang kembali`) & `AGENT_VOID`, kasbon & cicilan, verifikasi non-tunai & MDR, `SALE_VOID = 9`, dan **retur `SALE_RETURN = 8`** (layak jual vs rusak, potong kasbon dulu).
  - **Cek:** setiap jenis perintah punya tes debit = kredit; diulang dua kali jurnal tetap satu; `SALE_VOID` dan `AGENT_VOID` hanya membalik jurnal yang masih aktif; `cost_adjust` untuk periode tertutup tidak membuka periode lama.
  - **Ketergantungan:** `4B.2a`, `4C`–`4G`, dan skema retur disetujui.
  - **Status RFC/ADR:** `RFC-0020`, `RFC-0021`, `RFC-0023` (Usulan/Disetujui — butuh ADR sebelum dikerjakan).
- [ ] **4B.2c Penyelesaian antrean `needs_review` (wajib sebelum pilot).** Alat operator/pemilik untuk memeriksa dan menyelesaikan baris `journal_retry_queue` berstatus `needs_review` (termasuk penjualan dengan selisih pembayaran `tunai_bersih + non_tunai != total`), mencatat keputusan *append-only* (siapa, alasan, perlakuan akuntansi), dan mengembalikan kejadian ke `pending_retry` (`next_retry_at = now()`) tanpa menghapus riwayat di `journal_retry_attempt`.
  - **Cek:** penjualan berselisih bisa diperiksa, dicatat keputusannya secara *append-only*, dimasukkan kembali ke antrean, dan dijurnal ulang secara idempoten; tidak ada penghapusan riwayat percobaan; tugas ini **wajib selesai sebelum pilot**.
  - **Ketergantungan:** `4B.2a`.
  - **Status RFC/ADR:** `ADR-0040` (usulan alur penyelesaian dicatat di bagian *Usulan Tindak Lanjut*).
- [ ] **4B.3 Harga pokok (`sale_cogs`)** (akuntansi bagian 4). Rata-rata bergerak 4 angka desimal (`i128`), termasuk penanganan stok minus, sisa pembulatan saat stok nol, `"modal belum diisi"`, serta **backfill jurnal `sale_cogs` idempoten untuk penjualan lama dari `4B.2a`** (lihat `RFC-0024` bagian 5).
  - **Cek:** tes hitungan stok minus, sisa pembulatan, modal kosong, 5 kasus harga beli terlambat (`RFC-0020`), dan *backfill* penjualan lama tanpa mengubah jurnal `sale` lama.
  - **Ketergantungan:** `4B.2a` (dan `4E` untuk `COST_CORRECT`).
  - **Status RFC/ADR:** `RFC-0020` **Disetujui**, `RFC-0024` **Disetujui (`ADR-0040`)**, `ADR-0001` (Disetujui).
- [ ] **4B.4 Laporan dan tutup bulan.** Laba rugi (pemisahan margin dagang, komisi titipan, jasa agen, beban operasional, gaji, non-operasional/sosial), posisi keuangan, neraca saldo, ekspor CSV, dan tutup periode lewat alat server.
  - **Cek:** aset = utang + modal + laba berjalan; `Prive` dan `Pindah Kas` tidak mengurangi Laba Rugi.
  - **Ketergantungan:** `4B.2a`, `4B.3` (dilengkapi ulang setelah `4B.2b`).
  - **Status RFC/ADR:** `RFC-0020` **Disetujui**.
- [ ] **4B.5 Pemeriksaan malam** (akuntansi bagian 5). Deteksi neraca saldo timpang, selisih akun Persediaan vs nilai stok barang, selisih Kas Laci vs tutup kasir, penjualan tanpa jurnal, dan peringatan retur dobel lintas HP.
  - **Cek:** selisih buatan terdeteksi; sistem tidak mengubah angka sendiri.
  - **Ketergantungan:** `4B.2a`, `4B.3`.
  - **Status RFC/ADR:** `RFC-0020`, `RFC-0023` **Disetujui**.
- [ ] **4B.6 Tinjauan akuntan** atas bagan akun, jurnal otomatis, retur, konsinyasi, dan contoh laporan.
  - **Cek:** catatan tertulis hasil tinjauan akuntan dan daftar perbaikan (jika ada).
  - **Ketergantungan:** `4B.2b`, `4B.4`, `4B.5`.
  - **Status RFC/ADR:** `RFC-0020` **Disetujui**.

## Status RFC Acuan (Tahap Sembako & Banyak Kasir)

Seluruh `RFC-0019` s/d `RFC-0024` sudah **Disetujui**. Khusus `RFC-0019` s/d `RFC-0022` disetujui pemilik pada **2026-12-29** sesudah uji bangun gabungan `aws-lc-rs 1.20.0` + SQLCipher di `ata-ffi` Android lulus tanpa bentrok simbol (`ADR-0042`). `RFC-0023` dan rencana pembuktian sudah **Disetujui (`ADR-0039`)**. `RFC-0024` sudah **Disetujui (`ADR-0040`)**.

| RFC | Topik | Lokasi | Status |
|---|---|---|---|
| `RFC-0019` | Kebutuhan sembako lengkap (barang, grosir popup/grup varian, Ubah Bentuk, kasbon jatuh tempo, stok/opname 2 tahap, kas, konsinyasi, agen, nota/struk) | `docs/rfc/RFC-0019-kebutuhan-sembako.md` | **Disetujui** (2026-12-29) |
| `RFC-0020` | Spesifikasi bagan akun (COA), pemetaan jurnal `4B` (termasuk `4130`, `2130`, Ubah Bentuk & retur), dan 5 kasus harga beli terlambat | `docs/rfc/RFC-0020-spek-coa-dan-jurnal-4b.md` | **Disetujui** (2026-12-29) |
| `RFC-0021` | Spesifikasi *wire format* (`perintah.proto`, `unduh.proto`, `format_version = 2`) dan migrasi `0013+`/`0009+` | `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md` | **Disetujui** (2026-12-29) |
| `RFC-0022` | Sesi pemilik, `device_seq` A1, *envelope encryption* offline (`aws-lc-rs` + SQLCipher lolos uji bangun Android — `ADR-0042`) | `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md` | **Disetujui** (2026-12-29) |
| `RFC-0023` | Arsitektur banyak kasir lokal dulu (LAN + Bluetooth otomatis + estafet HP bersinyal; tanpa Raft & tanpa jatah offline di MVP) | `docs/rfc/RFC-0023-banyak-kasir-lan-dan-server.md` | **Disetujui (`ADR-0039`)** |
| `RFC-0024` | Spesifikasi pekerja jurnal otomatis `4B.2a` dan antrean retry/periksa | `docs/rfc/RFC-0024-spek-jurnal-otomatis-4b.2a.md` | **Disetujui (`ADR-0040`)** |

> **Gerbang wajib (`ADR-0041`, Disetujui):**
> - Uji HP fisik `4M.1` **ditunda sementara** karena keterbatasan sumber daya (**bukan dibatalkan**; `4M.1` tetap `[ ]`).
> - **Syarat komputer `ADR-0041` SUDAH TERPENUHI (2026-12-29):** model **TLA+ `BanyakKasir` lulus di CI** dan **simulasi 8 HP di luar repo (`~/ata-purwarupa-4m1/simulasi_banyak_hp.py`, data palsu) lulus `500/500` seed (`0` gagal)**. Dengan demikian syarat pembuka kunci untuk skema **stok (`4C.1`, `4E.1`), kasbon (`4D.1`), retur (`4D.4`), dan banyak kasir lewat server (`4M.2`)** sudah terpenuhi (RFC terkait sudah Disetujui). Pengujian ke `ata-server` asli adalah **syarat selesai `4M.2`**, bukan syarat memulainya. (`4M.1` tetap **`[ ]`** sampai uji fisik 5–8 HP asli lulus.)
> - **LAN, Bluetooth, estafet (*titipan*) antar-HP (`4M.3`), dan pilot (`5.6`)** tetap **terkunci** sampai uji fisik **5–8 HP asli** pada `4M.1` lulus.

---

# Bagian A — Cakupan MVP (Siap Dipakai Operasional Toko)

## Fase 4P: Prasyarat Keamanan & Format Sebelum `4C–4G`
- [x] **4P.1 Kunci spesifikasi wire format, pembulatan, dan ADR enkripsi.** Uji bangun Android `aws-lc-rs 1.20.0` (`aarch64-linux-android`, API 24, NDK r28c) **sudah lulus** di `/tmp/uji-aws-lc-rs-android` dan dicatat di **`ADR-0042`**. Seluruh spesifikasi `format_version = 2`, pembulatan *half away from zero*, `device_seq` A1, *envelope encryption*, dan nomor migrasi `0014+`/`0009+` sudah dikunci di **`ADR-0043`**.
  - **Cek:** ADR disetujui pemilik (`ADR-0042` dan `ADR-0043` sudah **Disetujui**); uji jalan di emulator Android `x86_64` dan bentrok simbol dengan OpenSSL SQLCipher (`ADR-0009`) sudah lulus di `4P.2` (`run 52664234842`); uji **ARM64 di HP asli** tetap `[ ]` di `5.5`.
  - **Ketergantungan:** `RFC-0019`–`RFC-0022` disetujui pemilik.
  - **Status RFC/ADR:** `RFC-0021`, `RFC-0022` **Disetujui**; `ADR-0042` (Disetujui); `ADR-0043` (Disetujui).
- [x] **4P.2 Token sesi pemilik & *envelope encryption* antrean offline.** Implementasi token sesi pemilik berumur pendek (*idle lock* wajib jam monotonik `elapsedRealtime`), kunci publik enkripsi server bertanda tangan Ed25519 di data turun, dan pembungkus *ciphertext* memakai **`aws-lc-rs 1.20.0`** (tanpa pustaka AEAD baru, `ADR-0042`) untuk `harga_beli` dan `harga_setor` (AAD per baris sesuai `RFC-0022`).
  - **Catatan jujur:** perlindungan `harga_beli`/`harga_setor` di antrean kirim HP **belum terbukti** secara end-to-end (dipindah ke `4E.1` dan `4G.1`), dan uji runtime **ARM64 di HP asli masih wajib** (`5.5`).
  - **Cek:** kasir tidak pernah bisa membaca `harga_beli`/`harga_setor` di antrean maupun data turun; anti-bocor `BUG-0007` lolos tes otomatis; cek tidak ada bentrok simbol dengan SQLCipher OpenSSL (`ADR-0009`) di `ata-ffi`.
  - **a. Sudah di kode + CI (sudah di `main` dan punya tes):**
    - [x] Enkripsi offline `aws-lc-rs 1.20.0`, tanda tangan v2 (`ata.server_enc_key.v2`), `verify_strict` (`BUG-0065` bagian `ata-core`), pencocokan `tenant_id` & `alg_suite`, serta `SesiPemilik` berbasis jam monotonik (**PR #76, #81** — tes: `crates/ata-core/tests/enkripsi_offline_4p2.rs`).
    - [x] Migrasi server `0014_kunci_enkripsi_dan_antibocor.sql`, `kunci_enkripsi.rs`, RLS *fail-closed*, dan `CHECK` anti-bocor `sync_change_log` termasuk key bersarang (**PR #78** — tes: `crates/ata-server/tests/kunci_enkripsi_4p2_pg.rs`).
    - [x] Proto `ServerEncKeyChange` (tag `16`) dan migrasi lokal `0009_server_enc_public_key.sql` (`server_enc_verify_key` terkunci trigger + indeks unik `active = 1`) (**PR #82** — tes: `crates/ata-core/tests/migrasi_0009_kunci_server.rs`).
    - [x] Pemuatan file kunci `0600` (`kunci_file.rs`, tanpa fungsi simpan yang bisa menimpa), `GET /v1/devices/trust-anchor`, `verify_key_ed25519_hex` opsional pada `POST /v1/devices/enroll`, `ganti_kunci_aktif_tx` (`delete` sebelum `upsert`), dan `409 UPDATE_REQUIRED` bersyarat `max_entity_tag < 16` (**PR #83, #85** — tes: `kunci_file_4p2_test`, `kunci_enkripsi_4p2_test`, `kunci_enkripsi_4p2_pg`).
    - [x] Runbook & CLI operator `ata-kunci` (`buat-seed`, `buat-kunci`, `pasang`, `rotasi`, `cek`) dengan `flock(LOCK_EX)` via `spawn_blocking`, `O_CREAT | O_EXCL` `0600`, `fsync` file & direktori induk, backup `.bak.*`, wajib `--expected-verify-key` saat DB kosong, dan latihan pemulihan dummy `gpg` bag. 5.3 (**PR #84, #85** — tes: `operator_kunci_4p2_test`, `operator_kunci_4p2_pg`).
    - [x] Penerapan `ServerEncKeyChange` jalur normal & staging di `ata-core` (`kunci_server_lokal.rs`), pembanding `tenant_id` dari `device_state`, gerbang *trust anchor* menahan downlink tanpa memajukan cursor saat error sementara uplink tetap terkirim, serta `Ok(None)` tetap mengunduh produk/harga (**PR #86** — tes: `kunci_server_downlink_pr4`, `pekerja_unduh_trust_anchor_pr4`).
    - [x] Pengambilan `GET /v1/devices/trust-anchor` (TLS tervalidasi, `503 TRUST_ANCHOR_NOT_CONFIGURED -> Ok(None)`, tolak tenant lain), `max_entity_tag=16`, dan penyimpanan atomik `verify_key_ed25519` bersama `device_state` saat enroll di `ata-core`/`ata-ffi`/Android (**PR #87** — tes: `enroll_trust_anchor_pr5`, `KlienSinkronHttpsTrustAnchorTest`, `PengaturDaftarPerangkatTest`).
    - [x] Jalur HP hanya boleh memakai `enkripsi_nominal_rupiah_terverifikasi` (`enkripsi_nominal_rupiah` diubah dari `pub` menjadi `pub(crate)` di `crates/ata-core/src/enkripsi_offline.rs:331`; bukti compiler `E0603` dari luar `ata-core`, **PR #89**).
    - [x] Verifikasi Ed25519 di `ata-server` (`enroll.rs` dan `downlink.rs`) memakai `ed25519-dalek::VerifyingKey::verify_strict` sehingga menolak kunci titik identitas, kunci nol, dan `y = p` sambil tetap menerima tanda tangan sah (**PR #89** — tes: `crates/ata-server/tests/ed25519_aws_lc_rs_perilaku.rs`).
    - [x] Biner tes `ata-core` (`uji_runtime_android_4p2`) yang menggabungkan `SQLCipher` + `aws-lc-rs` + `Ed25519` dalam satu proses lulus di emulator Android `x86_64` CI (**PR #90** — run `52660313545`, `1 passed; 0 failed`).
    - [x] Tes instrumentasi Pilihan B (`UjiRuntimeFfiTest.kt`, feature Cargo `uji-runtime` yang terbukti tidak ada di build rilis `nm -D`) memuat `libata_ffi.so` langsung di dalam proses aplikasi Android dan lulus `connectedDebugAndroidTest` di emulator `x86_64` dari `main` (**PR #93** — run `52664234842`, `BUILD SUCCESSFUL in 3m 10s`).
  - **b. Belum ada kode:**
    - *(Tidak ada sisa kode di lingkup `4P.2`; butir melingkar sudah dipindah ke `4E.1`/`4G.1`/`4F.2`/`4M.2`/`5.4c`/`5.5`/`5.6`.)*
  - **c. Belum diuji di HP/emulator asli:**
    - *(Uji runtime `x86_64` di emulator sudah selesai lewat run `52664234842`. Uji **ARM64 di HP asli** tetap **`[ ]`** dan wajib di `5.5`.)*
  - **Ketergantungan:** `4P.1`.
  - **Status RFC/ADR:** `RFC-0022` **Disetujui**; `ADR-0042` (Disetujui); `ADR-0044` (Disetujui).

## Fase 4C: Barang dan Harga
- [ ] **4C.1 Master barang, satuan bertingkat/curah, dan lokasi rak.** Migrasi server `0013+`/HP `0009+` untuk `product_unit` (**isi per dus berbeda tiap barang: 6, 12, 24, 48+, dan satu barang boleh punya beberapa ukuran dus**), jual **per biji (mis. sosis), per berat, atau per nominal**, lokasi rak utama/cadangan, `track_expiry`, `expiry_alert_days` (**bawaan 30 hari, bisa diubah per barang**), `max_shrink_bps` (**batas susut bawaan toko, bisa diubah per barang**), `min_stock_milli`, penanda `ownership_kind` (`milik_sendiri`/`titipan` tanpa `harga_setor`), dan perintah offline `PRODUCT_CREATE = 23`.
  - **Cek:** beli per biji, `0,25 kg`, beberapa ukuran dus, atau *"beli gula Rp 5.000"* (`locked_subtotal_rp`, `format_version = 2`) mengunci total baris tepat tanpa selisih Rp 1; validasi `BUG-0015` tidak memicu tanda periksa palsu.
  - **Ketergantungan:** `4P.1`, `4P.2`, serta **`RFC-0023` disetujui (`ADR-0039`), TLA+ `BanyakKasir` lulus di CI, dan simulasi banyak HP memakai purwarupa + server tiruan di luar repo lulus (`ADR-0041`)**.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0021` **Disetujui**.
  - **Catatan uji HP asli:** **4C.1 tetap `[ ]`** sampai pemilik mencoba fitur tambah barang, satuan, jual nominal/karung, dan hapus baris keranjang di HP Android asli (uji runtime `ARM64` di HP asli juga tetap wajib di `5.5`).
  - **Catatan sinkronisasi migrasi `0015` (PR 1b):** kolom `product.category`, `product.avatar_symbol`, dan `product_unit.wholesale_price_rp` saat ini **hanya tersimpan lokal di HP** dan **belum** dikirim pada `PRODUCT_CREATE = 23`, sehingga **antrean sinkron tidak macet** (server tetap menerima format `PRODUCT_CREATE = 23` lama). Sinkronisasi server untuk `category` & `avatar_symbol` masuk **PR 1c**, sedangkan `wholesale_price_rp` disatukan dengan **`4C.2`**.
- [ ] **4C.2 Harga grosir (popup + grup varian), izin nego, dan daftar barang cepat.** Tabel `price_tier` (`eceran`, `grosir`, terbuka untuk tambahan), `product_tier_price`, **grup varian buatan pemilik** (`wholesale_group` / `wholesale_group_member`), daftar barang cepat/PLU, serta audit ubah harga satuan per baris (RBAC). **Harga grosir berlaku karena patokan jumlah atau member grosir, tidak pernah otomatis** (wajib popup `"Terapkan harga grosir? Ya/Tidak"`). Harga yang sudah ditetapkan pemilik tidak perlu izin; **harga hasil nego tetap perlu izin**. **Jumlah turun di bawah patokan → harga kembali eceran + pemberitahuan.**
  - **Cek:** popup selalu muncul saat syarat grosir terpenuhi; harga grosir resmi bisa diterapkan tanpa PIN izin; harga nego tanpa izin ditolak `ata-core` dan server; gabungan varian dalam grup dihitung tepat; jumlah turun mengembalikan harga eceran + pemberitahuan; jejak audit mencatat harga awal vs akhir dan pemberi izin.
  - **Ketergantungan:** `4C.1`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0021` **Disetujui**.
- [ ] **4C.3 Fitur "Ubah Bentuk" (`STOCK_TRANSFORM = 26`).** Pecah karung dan sortir telur yang presisi (*fixed-point* `i64`/`i128`, setengah menjauhi nol); **modal (HPP) ikut pindah** dari SKU asal ke SKU hasil (**sortir multi-hasil: modal dibagi menurut jumlah, pemilik boleh atur manual**); **susut dicatat terpisah** sebagai kerugian (`5230`). **Susut di atas batas wajar (bawaan toko, bisa diubah per barang) perlu persetujuan pemilik.**
  - **Cek:** total nilai modal asal = total nilai modal hasil + nilai susut (tanpa selisih pembulatan); susut di atas batas ditolak tanpa persetujuan pemilik; mutasi *append-only* di server dan kartu stok.
  - **Ketergantungan:** `4C.1`, `4E.1`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0020`, `RFC-0021` **Disetujui**.
- [ ] **4C.4 Arsipkan / Aktifkan Lagi barang lokal offline dari HP.** Memungkinkan Owner menonaktifkan/mengaktifkan kembali barang dari katalog tanpa menghapus riwayat transaksi. Dikerjakan sesudah alur `Barang -> Jual -> Bayar Tunai -> Tutup Kasir` jalan.
- [ ] **4C.5 Paket Sembako (impor cepat katalog bawaan).** Menambah paket barang sembako tanpa data contoh hardcoded di build rilis (mekanisme & ADR dirinci sebelum dikerjakan). Dikerjakan sesudah alur `Barang -> Jual -> Bayar Tunai -> Tutup Kasir` jalan.
- [ ] **4C.6 Impor & Ekspor CSV lokal di HP.** Impor katalog dan ekspor Inventori/Log Audit/Riwayat Transaksi (wajib diproses di `ata-core`, **tanpa `harga_beli`/HPP**). Dikerjakan sesudah alur `Barang -> Jual -> Bayar Tunai -> Tutup Kasir` jalan.
- [ ] **4C.7 Input Suara offline untuk tambah barang.** Wajib bekerja **offline**; **ajukan ADR library offline dulu dan tunggu persetujuan pemilik** sebelum menambah library. Dikerjakan sesudah alur `Barang -> Jual -> Bayar Tunai -> Tutup Kasir` jalan.

## Fase 4D: Transaksi Harian, Retur, dan Struk Kertas
- [ ] **4D.1 Pelanggan, saldo awal piutang, dan kasbon (FIFO, jatuh tempo, tahanan menunggak).** Data pelanggan (minim data pribadi di perintah), `CUSTOMER_CREATE = 24` offline, `RECEIVABLE_OPENING = 18`, `RECEIVABLE_PAYMENT = 19` (FIFO), batas utang (ubah batas online saja), **jatuh tempo per pelanggan** (`tidak ada`, `rutin`, atau `diisi tiap ngutang`), dan **tahanan kasbon baru saat ada tunggakan sampai PIN pemilik** (**PIN supervisor tidak bisa membuka tahanan kasbon menunggak**). **Server jadi wasit saat online**; bila offline (tanpa jatah offline di MVP), kasbon **wajib PIN pemilik** *(atau PIN supervisor berbatas nominal untuk kasbon tidak menunggak yang diatur pemilik, bawaan `Rp 0`, lihat `RFC-0023` bagian 2.3 dan `ADR-0039`)* dengan peringatan data mungkin belum terbaru, dan bentrok ditandai di server.
  - **Cek:** kasbon terhitung dari catatan *append-only*; cicilan memotong utang paling lama dulu; pelanggan menunggak ditahan sampai PIN pemilik (PIN supervisor ditolak); saat online lewat batas ditolak tanpa PIN pemilik; saat offline peringatan jelas; bentrok ditandai di server.
  - **Ketergantungan:** `4P.2`, **`RFC-0023` disetujui (`ADR-0039`), TLA+ `BanyakKasir` lulus di CI, dan simulasi banyak HP memakai purwarupa + server tiruan di luar repo lulus (`ADR-0041`)**.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0021` **Disetujui**, `RFC-0023` **Disetujui (`ADR-0039`)**.
- [ ] **4D.2 Multipembayaran, verifikasi MDR, potongan nota, *hold bill*, dan nota digital WA.** Campuran `tunai`/`transfer`/`QRIS`/`EDC`/`kasbon`, sakelar aktif/nonaktif per metode bayar, verifikasi manual non-tunai + biaya MDR (`PAYMENT_STATUS = 7`), potongan/pembulatan nota, tahan keranjang (*hold/park*), dan bagikan ringkasan nota/kasbon ke teks/gambar (WA).
  - **Cek:** jumlah seluruh pembayaran = total bersih; kembalian hanya dari tunai; potongan nota pada keranjang campuran tidak mengurangi `Utang Titipan`; keranjang yang ditahan selamat saat aplikasi ditutup paksa.
  - **Ketergantungan:** `4C.2`, `4D.1`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0021` (Usulan — butuh ADR menyimpang dari `Rancangan_Ata_revisi.md` bagian 7 untuk non-tunai manual).
- [ ] **4D.3 Batal transaksi salah input (`SALE_VOID = 9`).** Pembatalan penuh dengan persetujuan supervisor + alasan wajib, termasuk lintas shift (sumber kas wajib dipilih tanpa mengubah tutup kasir shift lama). Tolak *void* kasbon yang sudah teralokasi cicilan. **Wajib memakai `conversion_milli` yang tersimpan di baris penjualan (`sale_line.conversion_milli`), bukan dari katalog saat ini.**
  - **Cek:** stok, piutang, dan saldo kembali utuh (termasuk bila ukuran dus di katalog sudah berubah sesudah transaksi); data penjualan lama tidak pernah diubah; *void* lintas shift tidak menggeser laporan shift lama.
  - **Ketergantungan:** `4D.2`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0020`, `RFC-0021` **Disetujui**.
- [ ] **4D.4 Retur barang sebagian dan beda hari (`SALE_RETURN = 8`).** Retur merujuk `(original_sale_id, original_line_no)` dan `qty_return_milli` (**wajib memakai `conversion_milli` yang tersimpan di `sale_line`, bukan dari katalog saat ini**); penyelesaian **ganti uang**, **tukar barang**, atau **potong kasbon**; kasir memilih kondisi **`layak jual`** atau **`rusak`** (untuk **titipan rusak**, penanggung rugi `toko`/`penitip` dipilih saat persetujuan retur); memakai akun **`4130 Retur Penjualan`**; **kasbon asal belum lunas wajib potong utang dulu**; persetujuan supervisor/pemilik, sumber kas beda hari, jendela retur 30–90 hari. **Server jadi wasit saat online**; bila offline, retur lintas HP **wajib PIN pemilik** *(atau PIN supervisor berbatas nominal, bawaan `Rp 0`, lihat `RFC-0023` bagian 2.3 dan `ADR-0039`)* + peringatan risiko retur dobel (`RFC-0023` bagian 3.4).
  - **Cek:** total retur tidak melebihi jumlah beli; dua retur serentak saat online hanya meloloskan satu sesuai sisa; pengembalian stok memakai `conversion_milli` dari `sale_line` (bukan katalog); barang rusak tidak kembali ke stok jual; titipan rusak wajib memilih penanggung rugi; kasbon belum lunas terpotong dulu sebelum ganti uang; retur lintas HP offline meminta PIN pemilik/supervisor sesuai batas + peringatan jelas; retur dobel hasil override dicatat jujur + tugas periksa Kritis.
  - **Ketergantungan:** `4D.3`, **`RFC-0023` disetujui (`ADR-0039`), TLA+ `BanyakKasir` lulus di CI, dan simulasi banyak HP memakai purwarupa + server tiruan di luar repo lulus (`ADR-0041`)**.
  - **Status RFC/ADR:** `RFC-0023` **Disetujui (`ADR-0039`)** (menggantikan status lama retur di `ADR-0007` dan `Rancangan_Ata_revisi.md`).
- [ ] **4D.5 Struk kertas (printer termal diuji di alat asli).** Perluasan antrean `print_job` dan adapter cetak Bluetooth/USB di Android (sesuai batas arsitektur `ata-core` tidak menyentuh hardware langsung), **pengaturan cetak pemilik: `otomatis`, `tanya` (bawaan), atau `bila diminta`**, **printer awal 58 mm Bluetooth**, cetak ulang (*reprint*), dan status gagal cetak yang jujur.
  - **Cek:** perilaku cetak mengikuti pengaturan (`otomatis`/`tanya`/`bila diminta`); cetak struk penjualan, retur, dan cetak ulang berhasil di **minimal 1 printer termal 58 mm Bluetooth asli**; printer mati/kertas habis tidak menggagalkan transaksi bayar.
  - **Ketergantungan:** `4D.2` (diuji juga untuk struk retur `4D.4`).
  - **Status RFC/ADR:** Usulan baru arah pemilik (menggantikan batas luar lingkup di `ADR-0012`; library printer wajib disetujui lewat ADR sebelum ditambahkan).
- [ ] **4D.6 Barang Cepat (non-katalog) & Catat Permintaan Barang dari Kasir ke Pemilik.** Penjualan cepat non-katalog di keranjang dan pencatatan permintaan barang yang belum terdaftar agar muncul di layar Pemilik. Dikerjakan sesudah alur `Barang -> Jual -> Bayar Tunai -> Tutup Kasir` jalan.

## Fase 4E: Stok dan Pembelian
- [ ] **4E.1 Terima barang (`STOCK_RECEIVE = 12`), tempo (`SUPPLIER_SETTLE = 13`), bonus `Rp 0`, kedaluwarsa, dan `harga_beli` terenkripsi.** Status `lunas_laci`, `lunas_kas_toko`, dan `tempo` (`Tandai Lunas` satu kali); input harga per satuan atau total baris; peringatan bila harga beli naik mendekati harga jual; catat **tanggal kedaluwarsa** saat barang masuk untuk barang tertentu + pengingat (**bawaan 30 hari, bisa diubah per barang**); boleh offline terenkripsi.
  - **Cek:** baris bonus `Rp 0` menambah stok tanpa jurnal nominal; `harga_beli` terenkripsi tidak terbaca di sesi kasir dan tidak dikirim kembali di `sync_change_log`; pengingat kedaluwarsa muncul sesuai batas per barang; **kunci baru dapat terkirim ke HP sebelum server di-*restart*, sehingga data berkunci dengan `enc_key_id` yang belum dikenal server wajib ditahan (tunggu/retry), bukan ditolak atau dibuang**.
  - **Rincian keamanan pindahan dari `4P.2`:**
    - [ ] Enkripsi `harga_beli` dipakai di alur transaksi HP `STOCK_RECEIVE` (memakai `enkripsi_nominal_rupiah_terverifikasi`) — **Cek:** antrean lokal dan sesi kasir tidak memuat nominal polos `harga_beli`.
    - [ ] Server membuka (mendekripsi) amplop `harga_beli` masuk memakai kunci privat yang sudah dimuat di memori, serta menahan data dengan `enc_key_id` yang belum dikenal sebelum server di-*restart* — **Cek:** tes HTTP `ata-server` membuktikan amplop terenkripsi (termasuk yang memakai kunci **pensiun**) berhasil dibuka, dan `enc_key_id` tak dikenal ditahan/retry tanpa ditolak atau dibuang.
  - **Ketergantungan:** `4P.2`, `4C.1`, **`RFC-0023` disetujui (`ADR-0039`), TLA+ `BanyakKasir` lulus di CI, dan simulasi banyak HP memakai purwarupa + server tiruan di luar repo lulus (`ADR-0041`)**.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0021`, `RFC-0022` **Disetujui**.
- [ ] **4E.2 Koreksi harga beli (`COST_CORRECT = 17`) dan batal antrean (`QUEUE_ITEM_CANCEL = 22`).** Koreksi/lengkapi harga beli dan pembatalan catatan antrean salah ketik lewat perintah baru (antrean lama tidak dihapus sebelum `durable_seq`).
  - **Cek:** perintah lama tetap utuh di antrean lokal; server memproses pembatalan dan koreksi secara idempoten.
  - **Ketergantungan:** `4E.1`.
  - **Status RFC/ADR:** `RFC-0020`, `RFC-0021`, `RFC-0022` **Disetujui**.
- [ ] **4E.3 Saldo awal stok (`STOCK_OPENING = 14`), stok boleh minus, opname dua tahap (`OPNAME_COUNT = 27` & `OPNAME_APPROVE = 28`), rusak/kedaluwarsa/*prive* barang (`STOCK_ADJUST = 15`), kartu stok, dan stok minimum.** Semua mutasi dihitung dari catatan tambah-baru (*append-only*), bukan menimpa angka stok. **Karyawan menghitung opname (tanpa menampilkan angka sistem, bisa per rak, selisih terhadap stok saat rak itu dihitung); stok baru berubah setelah pemilik setuju.** Tanggal buku opname = **tanggal rak dihitung**; bila periode tertutup ikut aturan **`ADR-0038`**.
  - **Cek:** penjualan saat stok 0/minus tetap jalan dengan peringatan visual; hitungan opname karyawan tidak menampilkan angka sistem dan belum mengubah stok sampai pemilik menyetujui; tanggal buku mengikuti tanggal hitung (`ADR-0038` jika periode tertutup); kartu stok mencatat pelaku, waktu, dan alasan; daftar belanja menampilkan barang di bawah stok minimum.
  - **Ketergantungan:** `4E.1`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0021`, `RFC-0023` **Disetujui**.
- [ ] **4E.4 Scan Nota Distributor offline.** Foto nota kulakan untuk mencocokkan stok dan memperbarui harga beli *write-only* (tanpa menampilkan ulang HPP lama). Wajib bekerja **offline**; **ajukan ADR library OCR offline dulu dan tunggu persetujuan pemilik** sebelum menambah library. Dikerjakan sesudah alur `Barang -> Jual -> Bayar Tunai -> Tutup Kasir` jalan.

## Fase 4F: Kas dan Karyawan
- [ ] **4F.1 Arus kas laci lengkap, karyawan, dan kasbon karyawan.** Perluasan `CashMoveCategory` (`8–13` sesuai `RFC-0021`): modal awal laci, beban operasional, gaji harian/uang makan, kasbon karyawan, pengembalian kasbon karyawan, non-operasional/sosial, *prive* uang, pindah kas laci, dan suntik modal. Dukung juga pembayaran dari `Kas Toko / Bank`.
  - **Cek:** rumus tutup kasir cocok tepat dengan semua komponen masuk/keluar laci; kasbon karyawan tercatat sebagai piutang (bukan beban) sampai dipotong gaji atau dikembalikan.
  - **Ketergantungan:** `4P.2`, `4D.1`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0020`, `RFC-0021` **Disetujui**.
- [ ] **4F.2 Tampilan peran pemilik & kontrol akses (*idle lock*).** Satu HP dengan menu menurut peran & RBAC; pemilik bisa buka menunya tanpa menutup shift kasir; laporan modal/untung/stok/agen hanya diambil saat online dan tidak disimpan permanen di HP.
  - **Cek:** layar pemilik terkunci otomatis setelah idle; kasir tidak bisa mengakses laporan modal/untung maupun menu ubah barang/batas utang.
  - **Rincian pindahan dari `4P.2`:**
    - [ ] Sambungkan `SesiPemilik` (wajib memakai jam monotonik `elapsedRealtime` Android, bukan jam dinding) ke alur login dan layar pemilik — **Cek:** tes membuktikan *idle lock* mengunci sesi dan jam dinding dimundurkan tidak memperpanjang sesi.
  - **Ketergantungan:** `4P.2`, `4F.1`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0022` **Disetujui**.

## Fase 4G: Titipan (Konsinyasi) dan Layanan Agen
- [ ] **4G.1 Barang titip jual (konsinyasi ringan) & jadwal setoran per penitip.** Tambah penitip offline (`CONSIGNOR_CREATE = 25`), terima titipan (`STOCK_ADJUST = 15` dengan `harga_setor` terenkripsi), retur sisa tanpa rugi toko, hilang/opname kurang titipan, *prive* titipan, **jadwal setoran diatur per penitip**, **jumlah terutang bisa dilihat kapan saja + pengingat untuk yang berjadwal**, dan setor ke penitip (`CONSIGNMENT_PAYOUT = 16`).
  - **Cek:** stok titipan tidak menambah aset `Persediaan`; `harga_setor` tidak pernah bocor ke kasir atau `sync_change_log`; potongan nota campuran tidak memotong `Utang Titipan`; pengingat muncul untuk penitip berjadwal.
  - **Rincian keamanan pindahan dari `4P.2`:**
    - [ ] Enkripsi `harga_setor` dipakai di alur transaksi titipan HP (memakai `enkripsi_nominal_rupiah_terverifikasi`) dan dibuka server memakai kunci privat — **Cek:** antrean lokal, sesi kasir, dan `sync_change_log` tidak memuat nominal polos `harga_setor`.
  - **Ketergantungan:** `4P.2`, `4C.1`, `4E.3`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0020`, `RFC-0021`, `RFC-0022` **Disetujui**.
- [ ] **4G.2 Layanan agen manual (`AGENT_TX = 20`, `AGENT_VOID = 21`, `AGENT_TX_STATUS = 29`).** Kantong `Saldo Agen / E-Wallet` (bisa dinyalakan/dimatikan pemilik), **tarif agen dari tabel pemilik (kasir boleh ubah dengan izin RBAC)**, **status transaksi agen: `tertunda` (ke akun kliring sementara `2130`), `berhasil` (akui `4220`), `gagal + uang kembali`**, **daftar agen tertunda otomatis muncul sebelum tutup kasir**, tarik tunai, transfer/top-up/pulsa-token, isi/tarik saldo agen, dan batal transaksi agen dengan persetujuan supervisor + alasan wajib.
  - **Cek:** dana pokok tidak masuk omzet maupun beban; uang `tertunda` masuk `2130` dan `4220` hanya diakui saat `berhasil`; ubah tarif tanpa izin ditolak; status `gagal + uang kembali` membalik `2130` dan mengembalikan dana pelanggan penuh; daftar tertunda muncul sebelum tutup kasir; saldo laci cocok.
  - **Ketergantungan:** `4P.2`, `4D.3`.
  - **Status RFC/ADR:** `RFC-0019`, `RFC-0020`, `RFC-0021` **Disetujui**.

## Fase 4M: Banyak Kasir (MVP — Lokal Dulu: Pembuktian → Server → LAN & Bluetooth)
> Seluruh tiga langkah di bawah ini masuk **MVP** (dirancang untuk **10 HP**, diuji **5–8 HP asli**). **NATS, Raft/koordinator LAN, dan jatah offline tidak dipakai di MVP** (dipindah ke Bagian B Pengembangan).

- [ ] **4M.1 Pembuktian banyak kasir (TLA+ dan uji wajib 5–8 HP asli).** Jalankan rencana pada `docs/rencana-pembuktian-banyak-kasir.md`: buat model `tla/BanyakKasir.tla` (estafet multi-jalur, putus-sambung, retur dobel/bentrok offline, HP dicabut, `durable_seq` hanya dari server) dan percobaan fisik **5–8 HP asli** memakai **purwarupa buangan di luar repo utama** dengan **data palsu** dan **server tiruan penerima titipan** (**router mati**, **listrik padam beberapa jam**, **tanpa sinyal + 1 HP kurir**, **layar mati**, **konsumsi baterai**, **HP mati mendadak saat sinkron**, **sambung Bluetooth tanpa *pairing* satu per satu**, hotspot, isolasi klien, serta perbandingan kandidat **bawaan Android** vs **`Google Nearby Connections`** **tanpa menambah library dulu**). *(Status sementara per `ADR-0041` **Disetujui**: model TLA+ dan uji negatif sudah lulus di CI PR #71; **uji fisik 5–8 HP asli ditunda karena sumber daya, bukan dibatalkan**. Tugas ini **belum boleh dicentang** sampai uji fisik lulus.)*
  - **Cek:** 6 sifat TLA+ lolos TLC dan seluruh 10 kriteria lulus (Go/No-Go) di `docs/rencana-pembuktian-banyak-kasir.md` Bagian 3 terpenuhi (atau aktifkan rencana mundur ke hub bila gagal). **Wajib lulus sebelum `4M.3` (LAN/Bluetooth/titipan) dan pilot toko.**
  - **Ketergantungan:** PR #61 lalu PR #70 di-merge. Urutan: **model TLA+ dulu**, lalu **lapor rencana purwarupa buangan** sebelum menulis kode purwarupa.
  - **Status RFC/ADR:** `RFC-0023` & rencana pembuktian **Disetujui (`ADR-0039`)**; penundaan sementara uji fisik & syarat simulasi komputer **Disetujui (`ADR-0041`)**.
- [ ] **4M.2 Banyak kasir lewat server (wasit online + terima estafet).** Dukung >5 HP aktif bersamaan (rancang 10, uji 8) yang terhubung ke server: `store_device_roster` bertanda tangan server, tanda tangan Ed25519 per perintah, terima catatan **titipan dari HP lain** (validasi tanda tangan perangkat asal + balas `durable_seq` per `device_id` asal), stok dihitung dari mutasi *append-only*, pencabutan perangkat, serta deteksi & penandaan bentrok (kasbon, saldo agen, retur dobel).
  - **Cek (syarat selesai `4M.2`):** uji paralel 8 perangkat ke **`ata-server` asli + PostgreSQL 19** membuktikan tidak ada transaksi hilang/ganda, catatan estafet valid diterima sekali, *ciphertext* tidak terbaca di kurir, bentrok offline ditandai jujur, dan perangkat dicabut langsung ditolak.
  - **Rincian pindahan dari `4P.2`:**
    - [ ] Hitung otomatis `jumlah_hp_belum_rotasi` oleh server dari status unduhan perangkat `active` + `draining` dan antrean/karantina (migrasi `0015+`) — **jangan sambungkan `hapus_kunci_pensiun_aman` ke endpoint mana pun selama angka ini masih diisi pemanggil.** — **Cek:** tes PostgreSQL 19 membuktikan penghapusan kunci pensiun ditolak selama masih ada perangkat `active`/`draining` atau antrean/karantina yang belum memakai kunci baru.
  - **Ketergantungan (syarat mulai):** **TLA+ `BanyakKasir` lulus di CI, simulasi banyak HP memakai purwarupa + server tiruan di luar repo lulus (`ADR-0041`)**, `4D.1`, `4D.4`, `4E.1`. *(Pengujian ke `ata-server` asli adalah syarat selesai `4M.2`, bukan syarat memulainya.)*
  - **Status RFC/ADR:** `RFC-0023` **Disetujui (`ADR-0039`)** — butuh ADR lanjutan untuk format tanda tangan per perintah, estafet server, & `store_device_roster`.
- [ ] **4M.3 Pertukaran otomatis LAN (router/hotspot) & Bluetooth + estafet HP bersinyal.** Pertukaran catatan peer-to-peer otomatis lewat *version vector* `device_seq`, autentikasi & enkripsi saluran berbasis `store_device_roster`, penemuan otomatis LAN + Bluetooth (cadangan QR), deteksi isolasi klien, pengikatan socket Wi-Fi tanpa internet, serta penerusan otomatis catatan HP tanpa sinyal lewat HP yang kebetulan bersinyal. **Penjualan tunai biasa tidak menunggu siapa pun.**
  - **Cek:** uji 5–8 HP asli di router normal, router mati (Bluetooth), tanpa sinyal + 1 HP kurir, layar mati, hotspot, dan isolasi klien lulus kriteria `docs/rencana-pembuktian-banyak-kasir.md`; antrean HP tetap hanya dibuang jika `device_seq <= durable_seq` dari server.
  - **Ketergantungan:** **Uji fisik 5–8 HP asli `4M.1` lulus** (tetap terkunci per `ADR-0041`), `4M.2`.
  - **Status RFC/ADR:** `RFC-0023` **Disetujui (`ADR-0039`)** — butuh ADR pilihan API/library Bluetooth & Wi-Fi Android berdasarkan hasil `4M.1`.

## Fase 5: Siap dipakai
- [ ] **5.1 Cadangan dan pemulihan** dengan `device_id` baru. Antrean lama tetap terkirim (`draining`). Modelkan dulu di TLA+.
- [ ] **5.2 Laporan bug** tanpa data pribadi (14.2).
- [ ] **5.3 Checkpoint bertanda tangan** (13.2).
- [ ] **5.4 Kani** untuk uang, pembaca kiriman, dan nomor urut.
- [ ] **5.4b Fuzzing (`cargo fuzz`)** *(wajib sebelum `5.5`; rencana saja — menunggu persetujuan alat `cargo-fuzz` dan Rust `nightly` khusus fuzzing)*: uji masukan rusak untuk pembaca format kiriman (`perintah.rs`) dan paket unduh (`sinkron_turun.rs`), dijalankan terjadwal tiap malam tanpa mengubah toolchain utama.
- [ ] **5.4c Autentikasi perangkat pada API server** *(wajib sebelum `5.5` dan sebelum server bisa dijangkau dari luar lokal; rujuk `BUG-0002`, `BUG-0011`, `BUG-0026`)*: pasang mTLS atau tanda tangan Ed25519 per permintaan HTTP pada `POST /v1/commands` (`BUG-0002`), `GET /v1/sync/downlink` (`BUG-0011`), dan `GET /v1/devices/status` (`BUG-0026`) — serta endpoint `GET /v1/devices/trust-anchor` bila ditambahkan di `4P.2` — dan pastikan `tenant_id` diturunkan/diverifikasi dari identitas perangkat yang terautentikasi, bukan dipercaya mentah dari query parameter.
- [ ] **5.5 Server sungguhan:** hosting, TLS, backup otomatis, latihan pemulihan. *(Wajib ditutup sebelum `5.5`: `BUG-0002`, `BUG-0011`, `BUG-0026`, `BUG-0051`, `BUG-0053`, **`BUG-0066`**, tugas `5.4b` fuzzing, tugas `5.4c` autentikasi perangkat, **layar pemilik untuk menyelesaikan barang `KONFLIK-<uuid>` (`product_review_flag`: `SKU_CONFLICT` / `BARCODE_CONFLICT`)**, dan **tanda periksa di server bila harga satuan pada penjualan berbeda dari harga katalog tanpa menolak penjualan**. Uji pendaftaran dari `4.2b.5` yang ditunda ke sini: pindai QR fisik di HP asli, penyimpanan kunci Android Keystore asli, daftar ke server HTTPS asli, dan unduhan awal sampai `initial_sync_done == true`; lihat `ADR-0032`.)*
  - **Rincian pindahan dari `4P.2`:**
    - [ ] Prosedur ganti *trust anchor* Ed25519 / *re-enroll* beserta nasib penjualan belum terkirim (`BUG-0066`) — **Cek:** RFC/ADR disetujui dan tes membuktikan tidak ada transaksi belum terkirim hilang saat rotasi *trust anchor*.
    - [ ] Validasi sertifikat TLS sungguhan (OS Android / *network security config*) saat memanggil `GET /v1/devices/trust-anchor` — **Cek:** sertifikat sah diterima, sertifikat *self-signed*/tidak tepercaya ditolak di HP asli.
    - [ ] Penyimpanan `verify_key_ed25519` dari balasan `POST /v1/devices/enroll` ke SQLCipher lokal di alur layar penuh — **Cek:** pindai QR fisik, tutup paksa lalu buka lagi aplikasi, `server_enc_verify_key` terisi dan `/v1/devices/trust-anchor` tidak dipanggil.
    - [ ] Latihan pemulihan bag. 5.3 memakai kunci **pensiun** lewat HTTP end-to-end di `ata-server` — **Cek:** amplop yang dienkripsi memakai kunci pensiun tetap berhasil didekripsi server sesudah *restore*.
    - [ ] Uji runtime `SQLCipher` + `aws-lc-rs` + `Ed25519` **ARM64 di HP asli** masih **wajib** (emulator `x86_64` di CI hanya menangkap bentrok dasar dan tidak menggantikan pengujian di perangkat ARM64 fisik) — **Cek:** buka SQLCipher, enkripsi terverifikasi, verifikasi Ed25519, serta baca/tulis database berjalan dalam satu proses tanpa crash di HP Android ARM64 asli.
    - [ ] **Wajib sebelum rilis — pemadatan APK lanjutan (ditunda dari PR "ukuran APK"):** aktifkan R8 (`isMinifyEnabled = true`) dan pembuangan resource (`isShrinkResources = true`) dengan aturan keep **UniFFI/JNA** (`android/app/proguard-rules.pro`; butuh persetujuan pemilik menambahkan `.pro` ke `scripts/ui-target.conf` + label `disetujui-pemilik-penjaga`), jalankan tes emulator pada hasil yang sudah dipadatkan, pertimbangkan menghapus `libjnidispatch.so` arsitektur lama yang tidak dipakai (`mips`, `mips64`, `armeabi`), evaluasi ulang `opt-level = "z"` (menghemat ~2,39 MB di x86_64 tetapi memperlambat Argon2id ~1,83×; opsi `[profile.release.package.argon2] opt-level = 3`), dan pasang batas ukuran maksimal APK di CI sesudah angka disepakati.
- [ ] **5.6 Uji lapangan:** cabut daya, mode pesawat, router mati (Bluetooth), estafet 1 HP bersinyal, HP termurah, printer termal asli, 8 HP kasir bersamaan, ukur target performa rancangan bagian 3 (`simpan p99 < 20 ms`, `cari barcode p99 < 5 ms`, `buka setelah mati mendadak < 2 detik`), 1 minggu berdampingan dengan catatan lama.
  - **Rincian pindahan dari `4P.2`:**
    - [ ] Pengukuran latensi enkripsi offline pada HP Android kelas rendah (target `< 20 ms`) — **Cek:** catat hasil ukur p99 untuk 100 baris berurutan di perangkat target termurah.

**Syarat lanjut ke pilot:** tidak ada transaksi hilang atau ganda, pemulihan backup pernah berhasil, tinjauan akuntan (`4B.6`) selesai, penyelesaian antrean `needs_review` (`4B.2c`) selesai, printer asli lulus uji, dan **uji fisik banyak kasir (`4M.1` & `4M.3`) lulus kriteria**. Minta juga seorang programmer berpengalaman meninjau bagian keamanan dan sinkronisasi.

---

## Tabel Pemetaan: Keputusan / Butir RFC → Bagian RFC → Nomor Tugas

| Keputusan / Butir | Bagian RFC | Nomor Tugas di Roadmap |
|---|---|---|
| Sesi pemilik, *idle lock*, *envelope encryption* offline (**`aws-lc-rs 1.20.0`**, `ADR-0042`) | `RFC-0019` B.1 & 8.4; `RFC-0022` bag. 1, 5, 6, 7 | `4P.1`, `4P.2`, `4F.2` |
| Presisi *fixed-point* `i64`/`i128`, pembulatan setengah menjauhi nol | `RFC-0019` B.2 & 8.1; `RFC-0020` | `1.1` (selesai), `4P.1`, `4C.1`, `4B.3` |
| Beberapa ukuran dus per barang (`6, 12, 24, 48+`); jual per biji/berat/nominal | `RFC-0019` bag. 1; `RFC-0021` bag. 1.4, 2, 3 | `4C.1` |
| Harga grosir (patokan jumlah / member, popup Ya/Tidak, tanpa izin utk harga resmi, izin RBAC utk nego) + grup varian buatan pemilik | `RFC-0019` bag. 2; `RFC-0021` bag. 1.4, 2 (`17`), 3 | `4C.2` |
| Jumlah turun di bawah patokan → kembali eceran + pemberitahuan | `RFC-0019` bag. 2 | `4C.2` |
| Fitur **"Ubah Bentuk"** (pecah karung, sortir telur), modal ikut pindah, susut terpisah | `RFC-0019` bag. 1 & 7; `RFC-0020` (`stock_transform`); `RFC-0021` (`STOCK_TRANSFORM = 26`) | `4C.3`, `4B.2b` |
| Susut di atas batas wajar perlu persetujuan pemilik | `RFC-0019` bag. 1; `RFC-0021` (`26`) | `4C.3` |
| Kasbon FIFO, **jatuh tempo per pelanggan** (`tidak ada`/`rutin`/`tiap ngutang`), **tahanan menunggak sampai PIN pemilik** | `RFC-0019` bag. 3; `RFC-0021` (`SaleCompleteBody`, `CustomerChange`); `RFC-0022` bag. 8 | `4D.1`, `4M.2`, `4M.3` |
| PIN supervisor tidak bisa membuka tahanan kasbon menunggak | `RFC-0019` bag. 3; `RFC-0022` bag. 8 | `4D.1` |
| Multipembayaran, sakelar metode bayar, verifikasi manual + MDR, potongan nota, *hold bill*, nota WA | `RFC-0019` bag. 4; `RFC-0021` | `4D.2` |
| Batal transaksi salah input (`SALE_VOID = 9`), lintas shift, larang *void* kasbon terlanjur dicicil | `RFC-0019` bag. 4 & 8.2; `RFC-0020`; `RFC-0021` (`9`) | `4D.3`, `4B.2b` |
| **Retur** (`SALE_RETURN = 8`): ganti uang/tukar barang/potong kasbon; layak jual/rusak; kasbon belum lunas potong utang dulu | `RFC-0019` bag. 4 & 7; `RFC-0020` (`sale_return`); `RFC-0021` (`8`); `RFC-0023` bag. 3.4 | `4D.4`, `4B.2b`, `4M.2`, `4M.3` |
| **Cetak struk** diatur pemilik (`otomatis`/`tanya` [bawaan]/`bila diminta`); printer awal **58 mm Bluetooth** | `RFC-0019` bag. 4; `RFC-0021` (`StoreSettingChange = 15`) | `4D.5`, `5.6` |
| Terima barang (`lunas_laci`/`lunas_kas_toko`/`tempo`), bonus `Rp 0`, **kedaluwarsa saat barang masuk + pengingat** (30 hari per barang) | `RFC-0019` bag. 5 & 5c; `RFC-0021` (`12`, `ProductChange.10`) | `4E.1`, `4E.2`, `4B.2b` |
| Saldo awal stok, stok minus, **opname 2 tahap** (karyawan hitung, pemilik setuju); (tanpa angka sistem, per rak, snapshot; tanggal buku = tanggal rak dihitung / `ADR-0038`) | `RFC-0019` bag. 5b; `RFC-0021` (`OPNAME_COUNT = 27`, `OPNAME_APPROVE = 28`) | `4E.3` |
| Arus kas laci lengkap, gaji harian, kasbon karyawan, sosial, *prive* uang, pindah kas, suntik modal | `RFC-0019` bag. 4; `RFC-0020`; `RFC-0021` | `4F.1` |
| Satu HP tampilan menurut peran & RBAC pemilik tanpa tutup shift kasir | `RFC-0019` bag. 6; `RFC-0022` | `4F.2` |
| Titipan (konsinyasi), **jadwal setoran per penitip**, jumlah terutang kapan saja + pengingat berjadwal | `RFC-0019` bag. 5d; `RFC-0021` (`ConsignorScheduleChange = 19`) | `4G.1`, `4B.2b` |
| Layanan agen: **tabel tarif pemilik** (ubah dengan izin RBAC), **status `tertunda`/`berhasil`/`gagal + uang kembali`**, (daftar tertunda muncul sebelum tutup kasir) | `RFC-0019` bag. 5e; `RFC-0020`; `RFC-0021` (`18`, `20`, `21`, `29`) | `4G.2`, `4B.2b` |
| Matriks jurnal pembukuan, penyesuaian HPP/*prive* menyusul, struktur Laba Rugi | `RFC-0019` bag. 7 & 8.3; `RFC-0020` | `4B.2a`, `4B.2b`, `4B.3`, `4B.4`, `4B.5`, `4B.6` |
| Banyak kasir >5 HP aktif (rancang 10, uji 5–8), lokal dulu (LAN + Bluetooth + estafet) | `RFC-0019` risiko; `RFC-0023` (`ADR-0039`) | `4M.1`, `4M.2`, `4M.3`, `5.6` |

---

# Bagian B — Pengembangan (Sesudah MVP, Dirinci Nanti)

1. **Pilot lanjutan & web pemilik:** web laporan pemilik, integrasi otomatis QRIS/transfer/EDC dan API agen/PPOB (RFC terpisah). Pajak dikonfirmasi akuntan.
2. **Koordinator LAN otomatis (Raft) & jatah offline (*quota lease*):** dipindah dari MVP. Baru dipertimbangkan setelah toko nyata membutuhkan aksi berbatas otomatis (kasbon/stok langka/saldo agen/retur) tanpa PIN pemilik saat internet mati; wajib dimodelkan ulang di TLA+ (`lease_epoch`, kuorum, jam HP).
3. **Hub lokal opsional:** hanya ditambahkan bila uji lapangan menunjukkan router/jaringan toko membutuhkan perangkat tetap di LAN (lihat rencana mundur di `docs/rencana-pembuktian-banyak-kasir.md`).
4. **Merkle bucket:** untuk sinkronisasi skala sangat besar atau audit integritas arsip lintas hari.
5. **Fitur toko lanjutan:** cetak label barcode, pelacakan stok per rak (*multi-bin* / WMS), cicilan bertahap pemasok, konsinyasi bagi hasil bertingkat, *tier pricing* grosir **otomatis tanpa konfirmasi kasir**, pinjam-meminjam wadah (tabung gas/galon/krat), poin/promo bertahap/bonus pembeli.
6. **Platform lain:** Windows/Linux, lalu iOS/macOS (butuh Mac).
7. **Perluasan:** banyak sel, arsip Parquet, pemantauan, uji beban skala penuh.
8. **Analitik dan AI:** setelah ada minimal 3 bulan data.

