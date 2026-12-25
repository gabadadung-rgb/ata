# Ata

[![CI](https://github.com/gabadadung-rgb/ata/actions/workflows/ci.yml/badge.svg)](https://github.com/gabadadung-rgb/ata/actions/workflows/ci.yml)

**Ata** adalah sistem kasir (*point of sale*) dan manajemen toko ritel Indonesia yang dirancang *offline-first*. Kasir harus tetap dapat melayani penjualan saat internet putus, dengan satu inti logika bersama (`ata-core`) berbahasa Rust.

> **Status pengembangan:** Tahap persiapan repo dan gerbang kualitas (Fase 0: tugas `0.2` dan `0.3`) sudah selesai dan CI berjalan hijau. Fitur aplikasi kasir belum dibangun (dimulai pada Fase 1). Seluruh angka performa pada dokumen ini merupakan **target rancangan dan belum diuji**.

---

## Prinsip Inti Rancangan

- **Offline-first & tahan gangguan** — Transaksi penjualan dan antrean kirim (pola *outbox*) di kasir ditulis dalam satu transaksi SQLite (`WAL`, `synchronous=FULL`, enkripsi SQLCipher). Antrean lokal hanya boleh dibuang jika nomor urutnya sudah masuk salinan pemulihan pusat (`device_seq <= durable_seq`).
- **Satu otak inti (`ata-core`) berbahasa Rust** — Seluruh aturan uang, stok, izin, dan sinkronisasi dipusatkan di `ata-core` yang melarang kode `unsafe` (`#![forbid(unsafe_code)]`). Antarmuka native tiap platform hanya menampilkan keadaan dan meneruskan perintah; sambungan UniFFI dipisahkan di crate tersendiri.
- **Aritmetika pasti tanpa *float*** — Uang disimpan sebagai bilangan bulat rupiah (`int64`), jumlah barang disimpan sebagai bilangan bulat perseribu (`int64`), dengan pembulatan setengah ke atas.
- **Riwayat tidak diubah (*append-only*) & akuntansi seimbang** — Riwayat transaksi tidak pernah di-UPDATE atau dihapus dan dirangkai dengan hash BLAKE3. Jurnal akuntansi hanya dibuat oleh server, harus seimbang, sekali per kejadian, dan tidak pernah diubah.
- **Verifikasi formal lebih dulu** — Protokol sinkronisasi dimodelkan dan diperiksa dengan TLA+ ([`tla/Sinkronisasi.tla`](tla/Sinkronisasi.tla)) sebelum kode sinkronisasi dimulai.

---

## Status Pengembangan

Mengacu pada [`docs/ROADMAP.md`](docs/ROADMAP.md):

| Fase | Ruang Lingkup | Status |
|---|---|---|
| **Fase 0** | Persiapan alat (`0.1`), struktur repo & dokumen (`0.2`), workspace `ata-core` + `gate.sh` + GitHub Actions (`0.3`) | `0.2` & `0.3` selesai; `0.1` (cek laptop lokal) belum |
| **Fase 1** | Otak kasir `ata-core` tanpa layar (uang, Protobuf/BLAKE3, SQLCipher, sesi, bayar tunai, uji mati mendadak, pintu UI) | Berikutnya (mulai `1.1` Uang) |
| **Fase 2** | Aplikasi Android (Kotlin, Jetpack Compose, sambungan UniFFI) | Direncanakan |
| **Fase 3** | Server Rust HTTPS dan PostgreSQL 18 (skema, terima perintah, daftar perangkat, impor CSV) | Direncanakan |
| **Fase 4** | Sinkronisasi, antrean kirim, uji gangguan, dan karantina | Direncanakan |
| **Fase 4B** | Otak akuntansi (buku besar, jurnal otomatis, harga pokok, laporan, tinjauan akuntan) | Direncanakan |
| **Fase 5** | Cadangan/pemulihan (`draining`), laporan bug, *checkpoint* bertanda tangan, Kani, dan uji lapangan | Direncanakan |

---

## Ringkasan Arsitektur & Target Rancangan

### Lapisan Arsitektur

| Lapisan | Teknologi | Peran |
|---|---|---|
| **Inti bersama** | Rust (`ata-core`, tanpa `unsafe`) | Aturan uang, stok, izin, sinkronisasi, dan kriptografi |
| **Antarmuka MVP** | Android (Kotlin, Jetpack Compose) via UniFFI | Menampilkan keadaan dari `ata-core` dan meneruskan aksi pengguna |
| **Penyimpanan kasir** | SQLite (`WAL`, `synchronous=FULL`, SQLCipher) | Penyimpanan lokal terenkripsi dan antrean kirim *outbox* |
| **Hub toko (multi-kasir)** | NATS Server dengan JetStream (`leaf node`, `sync_interval: always`) | Sinkronisasi di jaringan lokal (LAN) dan antrean ke pusat |
| **Sel pusat** | Aplikasi Rust modular (API HTTPS) dan PostgreSQL 18 | Buku besar resmi, isolasi tenant (RLS), dan penulisan outbox |

### Target Layanan Utama *(target rancangan, belum diuji)*

Diambil dari Bagian 3 [`docs/Rancangan_Ata_revisi.md`](docs/Rancangan_Ata_revisi.md):

| Ukuran | Target Rancangan | Status |
|---|---|---|
| Simpan transaksi di kasir (p99) | < 20 ms (tersimpan permanen) | Belum diuji |
| Cari barang dari barcode (p99) | < 5 ms | Belum diuji |
| Buka aplikasi setelah mati mendadak | < 2 detik | Belum diuji |
| Sinkronisasi ke pusat saat online | < 1 menit | Belum diuji |
| Penjualan tunai tanpa internet | Minimal 5 tahun | Belum diuji |
| Ketersediaan layanan pusat | 99,9% per bulan | Belum diuji |
| Kehilangan data pusat maksimal (RPO) | 5 menit | Belum diuji |
| Waktu pemulihan pusat (RTO) | 1 jam | Belum diuji |

---

## Struktur Repositori

```text
.
├── .agents/
│   └── rules/
│       └── kontrak-kerja.md       # Aturan kerja, larangan jalan pintas, dan standar mutu
├── .githooks/
│   ├── commit-msg                 # Hook penolak teks co-author/sesi AI di pesan commit
│   └── pre-commit                 # Hook yang otomatis menjalankan ./gate.sh cepat
├── .github/
│   └── workflows/
│       └── ci.yml                 # Alur kerja GitHub Actions untuk ./gate.sh penuh
├── crates/
│   └── ata-core/                  # Paket inti Rust (bebas unsafe)
│       ├── Cargo.toml
│       └── src/lib.rs
├── docs/
│   ├── Rancangan_Ata_revisi.md    # Rancangan sistem utama
│   ├── Rancangan_Ata_teknis.md    # Rancangan teknis MVP (sinkronisasi, skema kasir, batas UI)
│   └── ROADMAP.md                 # Urutan pengerjaan bertahap
├── scripts/
│   └── cek-pesan-commit.sh        # Skrip bersama pemeriksa pesan commit dan deskripsi PR
├── tla/
│   ├── Sinkronisasi.tla           # Model formal TLA+ protokol sinkronisasi dasar
│   └── Sinkronisasi.cfg           # Konfigurasi pemeriksaan model TLC
├── Cargo.lock                     # Pengunci versi dependensi Rust
├── Cargo.toml                     # Konfigurasi Rust workspace & aturan lint ketat
├── clippy.toml                    # Pengecualian unwrap/expect/panic khusus di dalam tes
├── deny.toml                      # Aturan cargo-deny (keamanan, lisensi, sumber, versi ganda)
└── gate.sh                        # Gerbang pengecekan tunggal (lokal dan CI)
```

---

## Menjalankan Pengecekan Kualitas (`gate.sh`)

Satu skrip [`gate.sh`](gate.sh) dipakai bersama di komputer lokal maupun di GitHub Actions agar standar pemeriksaan selalu sama.

### Prasyarat Alat

- Rust (`rustc` dan `cargo`) beserta komponen `rustfmt` dan `clippy`
- `cargo-deny` (`0.22.3`, terkunci di [`.github/workflows/ci.yml`](.github/workflows/ci.yml))
- `gitleaks` (`8.30.1`, terkunci di [`.github/workflows/ci.yml`](.github/workflows/ci.yml))

### Aktifkan Git Hooks (sekali setelah clone)

```bash
git config --local core.hooksPath .githooks
```

Setelah diaktifkan:
- `pre-commit` otomatis menjalankan `./gate.sh cepat` sebelum commit.
- `commit-msg` otomatis memeriksa pesan commit lewat [`scripts/cek-pesan-commit.sh`](scripts/cek-pesan-commit.sh) agar bebas dari penanda *co-author* atau sesi AI yang dilarang kontrak kerja.

### Mode Cepat (sebelum commit)

```bash
./gate.sh cepat
```

Memeriksa format kode (`cargo fmt --all -- --check`) serta menjalankan `cargo clippy` dan `cargo test` hanya untuk paket Rust yang berubah (atau seluruh workspace jika file konfigurasi akar berubah).

### Mode Penuh (lokal dan GitHub Actions)

```bash
./gate.sh penuh
```

Menjalankan seluruh pemeriksaan wajib tanpa pengecualian:
1. `cargo fmt --all -- --check` — kerapian format kode.
2. `cargo clippy --workspace --all-targets -- -D warnings` — menolak `unwrap`, `expect`, `panic`, `todo`, dan `unimplemented` di luar tes, serta melarang `unsafe`.
3. `cargo test --workspace --all-targets` — semua tes unit dan integrasi.
4. `cargo test --workspace --doc` — semua doctest.
5. `cargo deny check` — kerentanan keamanan (RustSec), daftar lisensi terbuka, sumber paket (`crates.io`), larangan wildcard, dan larangan versi ganda (`multiple-versions = "deny"`).
6. `gitleaks` — pemindaian kebocoran rahasia pada riwayat git (dan perubahan yang di-stage jika ada).
7. [`scripts/cek-pesan-commit.sh`](scripts/cek-pesan-commit.sh) — pemeriksaan seluruh riwayat pesan commit.

> Jika salah satu alat wajib belum terpasang, `./gate.sh penuh` berhenti dengan status gagal (tidak melewati pemeriksaan secara diam-diam).

---

## Dokumentasi Acuan

- [`docs/Rancangan_Ata_revisi.md`](docs/Rancangan_Ata_revisi.md) — Rancangan arsitektur, data, keamanan, offline jangka panjang, dan tahapan pengujian.
- [`docs/Rancangan_Ata_teknis.md`](docs/Rancangan_Ata_teknis.md) — Rancangan teknis MVP: format perintah, rantai hash BLAKE3, skema SQLite kasir, dan antarmuka UI ↔ `ata-core`.
- [`docs/ROADMAP.md`](docs/ROADMAP.md) — Daftar tugas berurutan beserta syarat cek tiap nomor.
- [`tla/Sinkronisasi.tla`](tla/Sinkronisasi.tla) & [`tla/Sinkronisasi.cfg`](tla/Sinkronisasi.cfg) — Model formal TLA+ untuk sinkronisasi dasar.
- [`.agents/rules/kontrak-kerja.md`](.agents/rules/kontrak-kerja.md) — Kontrak kerja, standar mutu, dan larangan jalan pintas.
