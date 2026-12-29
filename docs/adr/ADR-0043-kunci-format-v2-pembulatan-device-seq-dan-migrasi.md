# ADR-0043: Kunci `format_version = 2`, Pembulatan Setengah Menjauhi Nol, `device_seq` A1, Amplop Enkripsi, dan Nomor Migrasi `0014+`/`0009+`

- **Tanggal:** 2026-12-29
- **Status:** Usulan ADR (PR draf `4P.1` — menunggu persetujuan pemilik)
- **Acuan:** `docs/ROADMAP.md` (`4P.1`), `docs/rfc/RFC-0019-kebutuhan-sembako.md` (Disetujui), `docs/rfc/RFC-0020-spek-coa-dan-jurnal-4b.md` (Disetujui), `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md` (Disetujui), `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md` (Disetujui), `docs/adr/ADR-0042-enkripsi-antrean-offline-aws-lc-rs.md` (Disetujui)

## Konteks

Sebelum `4P.2` (token sesi pemilik & *envelope encryption* offline) dan fase `4C`–`4G` dimulai, seluruh kontrak lintas HP–server harus dikunci agar tidak ada selisih Rp 1, celah urutan antrean, atau tabrakan nomor migrasi.

## Keputusan yang Dikunci (`4P.1`)

### 1. `format_version = 2` (kompatibel mundur dengan `format_version = 1`)
- Perintah baru `SALE_COMPLETE` yang memakai `locked_subtotal_rp` (beli curah per nominal uang) **mengubah arti** perhitungan subtotal baris (tidak lagi selalu `round(qty_milli * unit_price / 1000)`).
- Karena itu perintah tersebut **wajib memakai `format_version = 2`**.
- Server wajib tetap menerima dan memproses **`format_version = 1`** dengan rumus lama agar perangkat lama tidak rusak.
- Nomor field `CommandHeader` (`1..11`), `CommandType` (`1..11`), `CashMoveCategory` (`1..7`), dan `PaymentMethod` (`1..3`) di `crates/ata-core/proto/perintah.proto` **tidak pernah diubah atau dipakai ulang**.

### 2. Representasi angka dan pembulatan *half away from zero*
- **Kuantitas:** `i64` skala $10^{-3}$ (`SKALA_MILLI = 1_000`).
- **Uang:** `i64` Rupiah penuh (tanpa sen).
- **HPP rata-rata bergerak di server:** skala $10^{-4}$ Rupiah (`numeric(18,4)`), perhitungan antara memakai `i128` agar bebas *overflow*.
- **Pembulatan baku:** **setengah menjauhi nol (*half away from zero*)**, identik dengan `ata_core::uang::bagi_bulat_setengah_jauh_dari_nol`:
  - `4,5` → `5` (`4_500 / 1_000 = 5`)
  - `-4,5` → `-5` (`-4_500 / 1_000 = -5`)
  - Pembagi `0` mengembalikan `ErrorUang::PembagiNol`.
- Tidak ada angka pecahan (*floating-point* `f32`/`f64`) di seluruh perhitungan uang, stok, dan pembukuan.

### 3. `device_seq` A1 (satu rantai per perangkat)
- Seluruh perintah dari satu HP — penjualan kasir maupun catatan sensitif pemilik yang terenkripsi — memakai **satu urutan `device_seq`** (`1, 2, 3, ...`) dan **satu rantai hash BLAKE3 (`prev_hash`)**.
- **Antrean lokal tidak pernah dibuang sebelum `device_seq <= durable_seq`** dari server untuk `device_id` asalnya.
- Pembatalan/koreksi atas catatan antrean yang salah ketik dilakukan dengan **perintah baru** (`QUEUE_ITEM_CANCEL = 22` atau `COST_CORRECT = 17`), bukan menghapus baris antrean lama.
- Karantina satu perintah hanya menahan **pengiriman** perintah sesudahnya ke server; penjualan di HP tetap berjalan normal.

### 4. Kontrak *envelope encryption* offline (merujuk `ADR-0042`)
- Pustaka: **`aws-lc-rs = "=1.20.0"`** (`aws-lc-sys 0.48.0`) saja, **tanpa pustaka AEAD baru** (sudah lolos uji bangun Android `aarch64-linux-android` sendiri maupun digabung dengan SQLCipher `vendored-openssl` di `ata-ffi` tanpa bentrok simbol; lihat `ADR-0042`).
- Pertukaran kunci hibrida: `X25519` + `ML_KEM_768` → `HKDF_SHA256` menghasilkan kunci simetris unik sekali pakai per catatan.
- AEAD: `AES_256_GCM` atau `CHACHA20_POLY1305` (nonce 96-bit).
- **AAD wajib** mengikat: label versi (`"ata.secret.aad.v1"`), `tenant_id`, `device_id`, `command_id`, `enc_key_id`, `line_no`, dan `product_id`.
- Kunci publik enkripsi server (`ServerEncKeyChange`) **wajib ditandatangani Ed25519**.
- Bukti otorisasi offline memakai **O1**: verifikasi PIN Argon2id lokal + tanda tangan Ed25519 perangkat (jujur: tidak membuktikan identitas orangnya bila HP dikuasai penuh).

### 5. Nomor migrasi database (penting: pergeseran ke `0014+` di server)
- **Temuan faktual pada `main` (2026-12-29):** berkas `server/migrations/0013_journal_retry_queue.sql` **sudah ada** (dibuat oleh tugas `4B.2a` / `ADR-0040`).
- Karena migrasi lama **tidak pernah diedit**, penomoran migrasi baru untuk fitur sembako (`RFC-0021`) ditetapkan sebagai berikut:
  - **Server PostgreSQL 19:** mulai **`0014+`** (bergeser dari rancangan `0013+` di `RFC-0021`; sesuaikan dengan nomor terakhir di `main` saat mulai kode).
  - **Lokal HP SQLite/SQLCipher (`crates/ata-core/migrations/`):** mulai **`0009+`** (berkas terakhir saat ini: `0008_restore_epoch_dan_staging.sql`).

## Akibat

- `4P.2` boleh dimulai setelah ADR ini disetujui pemilik.
- Implementasi skema barang, stok, kasbon, dan retur (`4C`–`4G`) **belum dimulai** di `4P.1`.
- Uji jalan `aws-lc-rs` di HP/emulator Android asli, target `armv7`, dan pengukuran waktu enkripsi di HP termurah tetap tercatat sebagai tugas `4P.2` / `5.6`.
