# RFC-0021: Spesifikasi Format Kiriman (*Wire Format*) dan Rancangan Migrasi Kebutuhan Sembako

- **Status:** **Disetujui** (2026-12-29 oleh pemilik proyek)
- **Tanggal:** 2026-12-29
- **Terkait:** `docs/rfc/RFC-0019-kebutuhan-sembako.md`, `crates/ata-core/proto/perintah.proto`, `crates/ata-core/proto/unduh.proto`, `server/migrations/0001_skema_inti.sql` s.d. `0011_karantina_dan_penyelesaian_review.sql`, `crates/ata-core/migrations/0001_skema_awal.sql` s.d. `0008_restore_epoch_dan_staging.sql`, `docs/BUG.md` (`BUG-0007`, `BUG-0015`)

## Tujuan
Menetapkan usulan alokasi nomor Protobuf baru, aturan kompatibilitas `format_version`, dan rancangan migrasi baru (server PostgreSQL 19 `0013+` dan lokal SQLite `0009+`) **tanpa mengedit migrasi lama** dan **tanpa memakai ulang nomor field Protobuf yang sudah ada**.

## 1. Alokasi `perintah.proto` (`ata.perintah.v1`)

### 1.1 `CommandType`
Nomor **`1–5`** (MVP saat ini) dan **`6–11`** (sudah dicadangkan di `crates/ata-core/proto/perintah.proto:17-23`) **tidak boleh diubah atau dipakai ulang**:

| Nomor | Nama | Status | Kaitan dengan `RFC-0019` |
|---|---|---|---|
| `1–5` | `SESSION_OPEN`, `SALE_COMPLETE`, `CASH_MOVE`, `SESSION_CLOSE`, `CHECKPOINT` | Sudah dipakai | Tetap |
| `6` | `PAYMENT_RECORD` | Dicadangkan | Dipakai untuk pembayaran terpisah/cicilan non-tunai bila diperlukan |
| `7` | `PAYMENT_STATUS` | Dicadangkan | Dipakai untuk verifikasi non-tunai manual & biaya MDR |
| `8` | `SALE_RETURN` | Masuk MVP | Retur sebagian & beda hari (ganti uang, tukar barang, atau potong kasbon; pilih `layak_jual` / `rusak`; potong kasbon asal dulu) |
| `9` | `SALE_VOID` | Dicadangkan | Langsung dipakai untuk batal (*void*) penjualan di `RFC-0019` |
| `10` | `PRICE_OVERRIDE_SET` | Dicadangkan | Tetap dicadangkan untuk harga darurat toko |
| `11` | `PRICE_OVERRIDE_REVOKE` | Dicadangkan | Tetap dicadangkan untuk cabut harga darurat |

Usulan nomor baru mulai **`12`**:

| Nomor | Nama usulan | Kegunaan |
|---|---|---|
| `12` | `STOCK_RECEIVE` | Terima barang milik sendiri (`lunas_laci`, `lunas_kas_toko`, `tempo`, bonus `Rp 0`; `harga_beli` terenkripsi) |
| `13` | `SUPPLIER_SETTLE` | `Tandai Lunas` pembelian tempo pemasok |
| `14` | `STOCK_OPENING` | Saldo awal stok (milik sendiri, `harga_beli` terenkripsi opsional) |
| `15` | `STOCK_ADJUST` | Mutasi stok non-penjualan (`opname`, `rusak`, `kedaluwarsa`, `prive_barang`, `terima_titipan`, `retur_titipan`, `hilang_titipan`) |
| `16` | `CONSIGNMENT_PAYOUT` | Bayar setoran ke penitip |
| `17` | `COST_CORRECT` | Koreksi/kelengkapan `harga_beli` atau `harga_setor` lewat perintah baru (bukan menghapus antrean) |
| `18` | `RECEIVABLE_OPENING` | Saldo awal piutang (pelanggan / karyawan) |
| `19` | `RECEIVABLE_PAYMENT` | Cicilan kasbon pelanggan (FIFO) |
| `20` | `AGENT_TX` | Transaksi layanan agen (`tarik_tunai`, `transfer_topup`, `isi_saldo`, `tarik_saldo`) |
| `21` | `AGENT_VOID` | Batal (*void*) transaksi agen |
| `22` | `QUEUE_ITEM_CANCEL` | Membatalkan catatan antrean sensitif sebelumnya lewat **perintah baru** (sesuai keputusan sementara: antrean tidak dihapus) |

> Catatan: apakah `CASH_MOVE` (`3`) diperluas untuk gaji/kasbon karyawan/sosial/*prive* uang/pindah kas/suntik modal atau dipisah ke `CommandType` baru akan dikunci saat review teknis `4B`/ADR. Usulan di bawah memperluas `CashMoveCategory` dulu agar tetap minimal.

### 1.2 `CashMoveCategory`
Nomor **`1–7`** sudah dipakai di `perintah.proto:43-52` (`LISTRIK_AIR=1`, `GAJI=2`, `SEWA=3`, `PERLENGKAPAN=4`, `AMBIL_PRIBADI=5`, `SETOR_BANK=6`, `LAINNYA=7`). **Tidak boleh dipakai ulang.**

Usulan nomor baru mulai **`8`**:
- `8 = CASH_MOVE_CATEGORY_OPENING_FLOAT` (modal awal laci)
- `9 = CASH_MOVE_CATEGORY_BEBAN_OPERASIONAL` (beban operasional warung)
- `10 = CASH_MOVE_CATEGORY_KASBON_KARYAWAN` (pinjaman karyawan)
- `11 = CASH_MOVE_CATEGORY_KEMBALI_KASBON_KARYAWAN` (pengembalian kasbon karyawan)
- `12 = CASH_MOVE_CATEGORY_BEBAN_NON_OPERASIONAL` (sosial/non-operasional)
- `13 = CASH_MOVE_CATEGORY_SUNTIK_MODAL` (tambah modal pemilik)

Pemetaan kategori lama ke akun COA (`RFC-0020`) agar riwayat lama tetap sah:
- `LISTRIK_AIR(1)`, `SEWA(3)`, `PERLENGKAPAN(4)` → `5210 Beban Operasional`
- `GAJI(2)` → `5220 Beban Gaji & Upah`
- `AMBIL_PRIBADI(5)` → `3130 Prive Pemilik`
- `SETOR_BANK(6)` → pindah kas internal (`1120` / `1110`)
- `LAINNYA(7)` → wajib catatan; masuk daftar periksa pemilik/akuntan

### 1.3 `PaymentMethod`
Nomor **`1–3`** sudah dipakai (`CASH=1`, `EDC=2`, `QRIS=3`). Usulan tambahan:
- `4 = PAYMENT_METHOD_TRANSFER`
- `5 = PAYMENT_METHOD_KASBON`

### 1.4 Field tambahan pada `SaleLine` dan `SaleCompleteBody`
Di `perintah.proto:76-84`, `SaleLine` saat ini berakhir di field `7` (`tax`). Usulan tambahan:
- `8 = bytes unit_id` (satuan saat transaksi; kosong = satuan dasar lama)
- `9 = int64 conversion_milli` (isi satuan dalam skala `10^-3` saat transaksi)
- `10 = int64 locked_subtotal_rp` (opsional/wajib untuk beli curah per nominal uang; dikunci tepat sesuai input pelanggan)
- `11 = int64 original_unit_price` (harga sebelum tawar-menawar untuk audit)
- `12 = bytes override_approved_by` (ID pemberi izin ubah harga nego; **kosong** bila memakai harga grosir yang sudah ditetapkan pemilik lewat popup)
- `13 = bool wholesale_applied` (penanda kasir memilih **Ya** pada popup `"Terapkan harga grosir?"`)
- `14 = bytes wholesale_group_id` (opsional, grup varian buatan pemilik yang memicu patokan jumlah grosir)

Di `SaleCompleteBody` (`perintah.proto:96-106`), field `9` sudah dipakai `cart_discount`. Usulan tambahan:
- `10 = bytes customer_id` (ID pelanggan member/kasbon; **tanpa data pribadi di dalam hash**)
- `11 = int64 rounding_discount_rp` (potongan pembulatan nota eksplisit, terpisah dari `cart_discount`)
- `12 = uint32 kasbon_due_date` (opsional, `YYYYMMDD`; diisi saat transaksi bila mode jatuh tempo pelanggan adalah `per_debt`)
- `13 = bytes overdue_override_owner_id` (opsional, wajib **PIN pemilik** — usulan: supervisor tidak boleh — bila pelanggan punya kasbon menunggak)

### 1.5 Aturan `format_version` & dampak ke `BUG-0015`
- Sesuai `docs/Rancangan_Ata_teknis.md` bagian 2.2, **perubahan arti** wajib memakai `format_version` baru.
- `SALE_COMPLETE` yang memakai `locked_subtotal_rp` (beli curah nominal uang) mengubah cara hitung baris (tidak lagi selalu `round(qty_milli * unit_price / 1000)`). Karena itu:
  - Perintah versi lama (`format_version = 1`) tetap diproses dengan rumus lama.
  - Perintah baru dengan `locked_subtotal_rp` memakai **`format_version = 2`** (server wajib mendukung `1` dan `2` bersamaan).
  - Validasi ulang uang server (`BUG-0015` / `server/migrations/0009_cart_discount_dan_review_uang.sql`) wajib mengenali `locked_subtotal_rp` agar penjualan curah nominal uang tidak memicu tanda periksa palsu.

## 2. Alokasi `unduh.proto` (`ata.unduh.v1`)

Di `unduh.proto:47-57`, `DownlinkChange.entity` (`oneof`) sudah memakai nomor `3–7` (`product`, `barcode`, `price`, `user`, `role`). Usulan tambahan mulai **`8`**:
- `8 = UnitChange` (satuan bertingkat & isi konversi; satu barang boleh punya beberapa ukuran dus, mis. `6`, `12`, `24`, `48`, atau lebih)
- `9 = PriceTierChange` (golongan harga: `eceran`, `grosir`, patokan jumlah grosir, dan harga per satuan/golongan)
- `10 = QuickItemChange` (daftar barang cepat / favorit / PLU)
- `11 = StockSnapshotChange` (stok perkiraan dari server)
- `12 = CustomerChange` (ID pelanggan, golongan, batas utang, sisa utang, **mode jatuh tempo `none`/`recurring`/`per_debt`**, jadwal rutin, **`has_overdue_debt`** — minim data pribadi)
- `13 = EmployeeChange` (daftar karyawan untuk gaji/kasbon)
- `14 = AgentAccountChange` (kantong saldo agen & status aktif/nonaktif modul agen)
- `15 = StoreSettingChange` (mode PIN kasbon ketat/batas, aktif/nonaktif metode bayar, **batas pengingat kedaluwarsa bawaan `30` hari**, **batas susut wajar bawaan toko**, **pengaturan cetak struk: `otomatis` / `tanya` [bawaan] / `bila_diminta`**)
- `16 = ServerEncKeyChange` (kunci publik enkripsi antrean server — **wajib bertanda tangan Ed25519 v2**, tanpa field `status`, lihat subbagian 2.1 dan `RFC-0022`)
- `17 = WholesaleGroupChange` (grup varian buatan pemilik beserta patokan jumlah grosir gabungan)
- `18 = AgentTariffChange` (tabel tarif/biaya admin layanan agen buatan pemilik)
- `19 = ConsignorScheduleChange` (jadwal setoran titipan per penitip & pengingat — **tanpa `harga_setor`**)

### 2.1 Rincian `ServerEncKeyChange` (Keputusan pemilik 2026-12-29, `ADR-0044`)
Sesuai keputusan pemilik, `ServerEncKeyChange` **tidak memakai field `status`**. Perubahan status memakai `DownlinkChange.operation`:
- `CHANGE_OP_UPSERT` (`1`): memasang kunci publik enkripsi aktif untuk dipakai pada enkripsi baru.
- `CHANGE_OP_DELETE` (`2`): menandai kunci tersebut sudah dipensiunkan/tidak boleh dipakai lagi untuk enkripsi baru (data yang sudah terenkripsi sebelumnya tetap menunggu dekripsi di server selama kunci pensiun disimpan).

```protobuf
message ServerEncKeyChange {
  bytes enc_key_id = 1;          // 16 byte UUID kunci enkripsi server
  uint32 alg_suite = 2;          // 1 = AES_256_GCM, 2 = CHACHA20_POLY1305
  bytes x25519_pub = 3;          // 32 byte kunci publik X25519
  bytes mlkem768_pub = 4;        // kunci publik ML-KEM-768
  bytes signature_ed25519 = 5;   // 64 byte tanda tangan Ed25519 v2 (lihat RFC-0022)
}
```
> `tenant_id` tidak diulang di dalam `ServerEncKeyChange` karena sudah ada di `DownlinkPacket.tenant_id` dan diverifikasi sebelum diterapkan.

**Kompatibilitas HP lama & jaminan uplink tidak terblokir:**
- Pada `crates/ata-core/src/sinkron_turun.rs`, HP versi lama yang belum mengenal tag `16` akan mengabaikan field tersebut (`entity = None`) lalu mengembalikan `ErrorUnduh::PaketTidakKonsisten("entity perubahan kosong")` dan macet.
- HP versi baru **wajib menandai dukungannya** saat memanggil `GET /v1/sync/downlink` dengan query parameter `max_entity_tag=16` (angka dapat dinaikkan kelak saat entity baru ditambahkan).
- **Syarat tepat `409 Conflict` (`{"code": "UPDATE_REQUIRED"}`):** server membalas `409 UPDATE_REQUIRED` pada `GET /v1/sync/downlink` **hanya jika KEDUA syarat terpenuhi**:
  1. query parameter `max_entity_tag` **tidak ada atau `< 16`**, **DAN**
  2. tenant tersebut **sudah memiliki minimal satu baris `entity_type = 'server_enc_key'` di `sync_change_log`**.
  - HP baru yang mengirim `max_entity_tag >= 16` **tidak pernah** terkena `409 UPDATE_REQUIRED` dari aturan ini.
  - HP lama di tenant yang **belum** punya baris `server_enc_key` juga tetap berjalan normal.
- **Kirim penjualan (`POST /v1/commands` / uplink) WAJIB tetap berjalan normal dan tidak boleh ikut diblokir** oleh `UPDATE_REQUIRED` arah turun.
  - **Bukti di kode HP saat ini:** di `crates/ata-core/src/ui/mod.rs:231-250`, pekerja kirim (`ata-sync-worker`) dan pekerja unduh (`ata-downlink-worker`) berjalan di **dua thread terpisah** dengan koordinator terpisah (`koord`/`cv` vs `koord_unduh`/`cv_unduh`). Saat menerima `ErrorUnduhJaringan::UpdateRequired(_)`, `crates/ata-core/src/ui/pekerja_unduh.rs:256-258` hanya mengembalikan `Err("UPDATE_REQUIRED")` dan mencatatnya ke kolom error unduhan (`downlink_update_required` hanya dipakai tampilan UI di `crates/ata-core/src/ui/tampilan.rs:87`). Seluruh panggilan jaringan dilakukan di luar kunci mutex DB (`pekerja_unduh.rs:227`), sehingga kegagalan downlink tidak menahan antrean uplink.
- **Migrasi server `0015`** (pelacakan status unduh kunci per perangkat untuk menghitung `jumlah_hp_belum_rotasi` otomatis) **ditunda** ke tahap berikutnya.

**Tes wajib tambahan untuk `ServerEncKeyChange`:**
1. HP baru mengirim `max_entity_tag=16` pada tenant yang sudah punya `server_enc_key` → **tidak** kena `409` dan menerima kunci.
2. HP lama tanpa `max_entity_tag` (atau `max_entity_tag < 16`) pada tenant yang sudah punya `server_enc_key` → kena `409 UPDATE_REQUIRED` di `/v1/sync/downlink`, sementara pada tenant yang belum punya `server_enc_key` tetap `200 OK`.
3. **Uplink tetap terkirim saat downlink membalas `409 UPDATE_REQUIRED`** (antrean `POST /v1/commands` tetap mengalir sampai tersimpan di server).

Field tambahan pada `ProductChange` (`unduh.proto:61-66`):
- `5 = string ownership_kind` (`milik_sendiri` atau `titipan`; **tanpa `harga_setor`**)
- `6 = string primary_location` (lokasi rak utama)
- `7 = string backup_location` (lokasi cadangan/gudang)
- `8 = bool track_expiry`
- `9 = int64 min_stock_milli`
- `10 = int32 expiry_alert_days` (pengingat kedaluwarsa per barang; bawaan `30` hari)
- `11 = int32 max_shrink_bps` (opsional, batas susut wajar per barang; kosong = ikut bawaan toko)

## 3. Rancangan Migrasi Database Baru (Ringkasan)

**Aturan wajib:** migrasi lama tidak pernah diedit; seluruh perubahan masuk file migrasi baru. Server diperbarui lebih dulu daripada aplikasi HP.

### 3.1 Server PostgreSQL 19 (mulai `0013_...`, bergeser dari `0012`)
*(Catatan: dokumen rancangan lama masih menulis PostgreSQL 18; server aktual memakai PostgreSQL 19 sesuai `ADR-0014`.)*
*(Catatan pergeseran 2026-12-29: nomor `0012` dipakai oleh tugas `4B.1` sebagai `0012_buku_besar.sql`. Karena itu seluruh rancangan migrasi server di bawah ini bergeser satu nomor: `0012` → `0013`, `0013` → `0014`, `0014` → `0015` — sesuaikan nomor akhirnya dengan migrasi terbaru di `main` saat mulai dikerjakan.)*
- **Migrasi `0013` (sebelumnya `0012`) — Keamanan & anti-bocor `harga_setor`:**
  - Perluas `CHECK` pada `sync_change_log.entity_type` (dari `0006_sync_downlink.sql:39`) untuk entitas baru.
  - Perluas `CHECK` anti-bocor pada `sync_change_log.payload` (`0006_sync_downlink.sql:44`) agar ikut melarang `'harga_setor'`, `'consignment_cost'`, `'supplier_cost'`.
  - Buat tabel kunci enkripsi server (`server_encryption_key`) dengan `key_id`, algoritma, kunci publik, masa berlaku, status aktif/rotasi.
- **Migrasi `0014` (sebelumnya `0013`) — Master barang, satuan, grup grosir, lokasi rak, konsinyasi, & tarif agen:**
  - Kolom baru di `product` (`ownership_kind`, `primary_location`, `backup_location`, `track_expiry`, `expiry_alert_days`, `max_shrink_bps`, `min_stock_milli`).
  - Tabel baru: `product_unit` (mendukung **beberapa ukuran dus per barang** dengan label/barcode/harga masing-masing), `price_tier`, `product_tier_price`, `wholesale_group`, `wholesale_group_member`, `quick_item`, `consignor` (termasuk kolom jadwal setoran per penitip), `consignment_item_cost` (kolom sensitif `harga_setor`, RLS *fail-closed*, tidak pernah masuk `sync_change_log`), dan `agent_tariff` (tabel tarif agen pemilik).
- **Migrasi `0015` (sebelumnya `0014`) — Transaksi, multipembayaran, *void*, retur, inventori, opname 2 tahap, & layanan agen:**
  - Perluas `CHECK` pada `payment.method` (`0001_skema_inti.sql:204`) untuk `'transfer'` dan `'kasbon'`.
  - Perluas `CHECK` pada `payment_event.status` (`0001_skema_inti.sql:227-228`) untuk `'unverified'` dan `'verified'`, tambah kolom `mdr_fee_rp`.
  - Perluas `CHECK` pada `stock_movement.reason` (`0001_skema_inti.sql:252-253`) untuk `'prive_barang'`, `'saldo_awal'`, `'terima_titipan'`, `'retur_titipan'`, `'hilang_titipan'`, `'ubah_bentuk_keluar'`, `'ubah_bentuk_masuk'`, `'ubah_bentuk_susut'`.
  - Tambah kolom di `sale_line` (`unit_id`, `conversion_milli`, `locked_subtotal_rp`, `original_unit_price`, `override_approved_by`, `wholesale_applied`, `wholesale_group_id`) dan di `sale` (`customer_id`, `rounding_discount_rp`, `void_cash_source`, `kasbon_due_date`, `overdue_override_owner_id`).
  - Tabel baru (*append-only* dengan RLS *fail-closed*): `customer` (termasuk mode jatuh tempo `none`/`recurring`/`per_debt`), `receivable_ledger`, `employee`, `employee_advance_ledger`, `supplier_payable`, `consignment_payable_ledger`, `agent_account`, `agent_transaction`, `agent_tx_status_event` (`pending`/`succeeded`/`failed_refunded`), `sale_return` (`refund`/`exchange`/`offset_kasbon`, `sellable`/`damaged`, `damaged_loss_bearer`: `toko`/`penitip` utk barang titipan rusak), `stock_transform` (Ubah Bentuk; kolom pembagian modal manual opsional utk sortir multi-hasil), `opname_session`, `opname_count` (dengan snapshot stok saat rak dihitung), `opname_approval` (tanggal buku = tanggal rak dihitung; periode tertutup ikut `ADR-0038`), `stock_batch_expiry`, dan `encrypted_sensitive_payload` (arsip *ciphertext* asli).

### 3.2 Lokal SQLite/SQLCipher di HP (`ata-core`, mulai `0009_...`)
- Tambah `cart_discount` pada tabel lokal `sale` (menutup kekurangan yang tercatat di `docs/BUG.md`).
- Tambah kolom satuan, konversi, `locked_subtotal_rp`, `original_unit_price`, `wholesale_applied`, dan `wholesale_group_id` pada `sale_line` lokal.
- Tambah tabel lokal aman-kasir: `product_unit`, `price_tier`, `product_tier_price`, `wholesale_group`, `wholesale_group_member`, `quick_item`, `customer_summary` (dengan mode jatuh tempo & tanda menunggak), `employee_summary`, `agent_account`, `agent_tariff`, `agent_tx_status_event`, `consignor_schedule` (tanpa `harga_setor`), `opname_draft` (tanpa menampilkan angka sistem), `store_setting` (termasuk pengaturan cetak struk bawaan `tanya` dan batas susut bawaan toko), `server_enc_public_key` (beserta `sync_staging_server_enc_key` untuk resync), `server_enc_verify_key` (*trust anchor* Ed25519 dari TLS enroll/bootstrap, **tidak boleh ditimpa downlink**), dan `pending_sensitive_note` (hanya *ciphertext* + metadata non-rahasia).

### 1.6 Rincian `SALE_VOID = 9` (masuk MVP)
- `CommandType`: memakai nomor **`9` (`COMMAND_TYPE_SALE_VOID`)** yang sudah dicadangkan di `crates/ata-core/proto/perintah.proto:21`.
- Usulan isi `SaleVoidBody`:
  - `1 = bytes void_sale_id` (UUIDv7 transaksi baru untuk pembatalan)
  - `2 = bytes ref_sale_id` (UUID penjualan asal yang dibatalkan)
  - `3 = uint32 ref_business_date` (`YYYYMMDD` penjualan asal)
  - `4 = bytes approved_by` (UUID **supervisor** yang menyetujui, termasuk untuk *void* lintas shift)
  - `5 = string reason` (alasan wajib diisi)
  - `6 = bytes session_id` (shift aktif saat pembatalan dibuat)
  - `7 = VoidCashSource refund_cash_source` (**wajib** dicatat untuk *void* lintas shift: `CURRENT_SHIFT_DRAWER = 1` atau `STORE_CASH_BANK = 2`)

### 1.7 Rincian field tambahan `CashMoveBody` (gaji & kasbon karyawan)
Di `perintah.proto:109-115`, `CashMoveBody` saat ini berakhir di field `5` (`reason`). Usulan tambahan:
- `6 = bytes employee_id` (UUID karyawan; **wajib** untuk `GAJI = 2`, `KASBON_KARYAWAN = 10`, dan `KEMBALI_KASBON_KARYAWAN = 11`)
- `7 = int64 advance_deduct_rp` (opsional, untuk bayar gaji sekaligus potong kasbon karyawan; `>= 0`)
- `8 = CashFundingSource funding_source` (`CURRENT_SHIFT_DRAWER = 1` atau `STORE_CASH_BANK = 2`, agar arus kas di luar laci juga dapat dicatat dengan kategori yang sama)

### 1.8 Rincian isi perintah baru `12–22` (usulan)

> Semua bidang sensitif (`harga_beli` / `harga_setor`) selalu dikirim sebagai `EncryptedBlob` (amplop terenkripsi sesuai `RFC-0022`: `enc_key_id`, `alg_suite`, `kem_ciphertext`, `nonce`, `ciphertext_and_tag`).

| No | `CommandType` | Isi utama body (usulan) |
|---|---|---|
| `12` | `STOCK_RECEIVE` | `receive_id`, `store_id`, `session_id` (opsional jika dari laci), `supplier_name`/`supplier_id` (opsional), `payment_status` (`lunas_laci` / `lunas_kas_toko` / `tempo`), `due_date` (opsional), `lines[]` (`product_id`, `unit_id`, `qty_milli`, `conversion_milli`, `expiry_date` opsional, `is_bonus_zero` bool, `encrypted_cost` opsional), `offline_auth_proof` |
| `13` | `SUPPLIER_SETTLE` | `settle_id`, `ref_receive_id`, `amount_rp`, `funding_source` (`lunas_laci` / `lunas_kas_toko`), `session_id` (bila dari laci), `note` |
| `14` | `STOCK_OPENING` | `opening_id`, `store_id`, `lines[]` (`product_id`, `qty_milli`, `encrypted_unit_cost` opsional / `"modal belum diisi"`), `offline_auth_proof` |
| `15` | `STOCK_ADJUST` | `adjust_id`, `store_id`, `reason` (`opname` / `rusak` / `kedaluwarsa` / `prive_barang` / `terima_titipan` / `retur_titipan` / `hilang_titipan`), `lines[]` (`product_id`, `qty_delta_milli`, `expiry_date` opsional, `encrypted_cost` opsional khusus `terima_titipan` untuk **`harga_setor`**), `consignor_id` (opsional), `approved_by` (wajib untuk `prive_barang`/opname), `note` |
| `16` | `CONSIGNMENT_PAYOUT` | `payout_id`, `consignor_id`, `amount_rp`, `funding_source` (`lunas_laci` / `lunas_kas_toko`), `session_id` (bila dari laci), `note` |
| `17` | `COST_CORRECT` | `correction_id`, `cost_kind` (`purchase_cost` untuk `harga_beli` atau `consignment_setor` untuk **`harga_setor`**), `ref_command_id` (perintah penerimaan/saldo awal/titipan asal yang dilengkapi atau dikoreksi), `product_id`, `line_no`, `encrypted_cost` (`EncryptedBlob` terenkripsi dengan AAD `RFC-0022`), `reason`, `offline_auth_proof` |
| `18` | `RECEIVABLE_OPENING` | `opening_id`, `party_kind` (`customer` / `employee`), `party_id` (`customer_id` atau `employee_id`), `amount_rp`, `note` |
| `19` | `RECEIVABLE_PAYMENT` | `payment_id`, `customer_id`, `session_id`, `payments[]` (`method`, `amount_rp`, `provider_ref` opsional), `note` (melunasi kasbon paling lama dulu / FIFO di server) |
| `20` | `AGENT_TX` | `agent_tx_id`, `session_id`, `agent_account_id`, `tx_kind` (`tarik_tunai` / `transfer_topup` / `isi_saldo` / `tarik_saldo`), `cash_amount_rp`, `agent_balance_delta_rp`, `fee_rp`, `tariff_id` (opsional, dari tabel tarif pemilik), `tariff_override_approved_by` (wajib bila kasir ubah tarif), `initial_status` (`pending` / `succeeded`), `payment_method` (untuk transfer/top-up), `customer_id` (opsional bila kasbon), `reference_no` (opsional), `note` |
| `21` | `AGENT_VOID` | `void_tx_id`, `ref_agent_tx_id`, `ref_business_date`, `session_id`, `approved_by` (UUID **supervisor**), `reason`, `refund_cash_source` (**wajib** bila lintas shift) |
| `22` | `QUEUE_ITEM_CANCEL` | `cancel_id`, `ref_command_id` (perintah antrean sebelumnya yang dibatalkan), `reason`, `approved_by` (UUID pelaku/pemilik atau supervisor sesuai jenis perintah asal) |
| `26` | `STOCK_TRANSFORM` | Fitur **"Ubah Bentuk"** (pecah karung, sortir telur): `transform_id`, `store_id`, `source_product_id`, `source_qty_milli`, `outputs[]` (`product_id`, `qty_milli`, `manual_cost_rp` opsional utk sortir multi-hasil; bawaan dibagi menurut jumlah), `shrink_qty_milli`, `approved_by` (wajib pemilik bila susut di atas batas wajar bawaan toko / per barang), `note` |
| `27` | `OPNAME_COUNT` | Hitung fisik opname oleh karyawan (belum mengubah stok): `opname_id`, `store_id`, `rack_code` (opsional, untuk opname per rak), `counted_at`, `lines[]` (`product_id`, `counted_qty_milli`, `snapshot_system_qty_milli` disimpan internal tanpa ditampilkan ke layar), `counted_by`, `note` |
| `28` | `OPNAME_APPROVE` | Persetujuan pemilik atas hasil opname (baru menerbitkan mutasi stok & jurnal; tanggal buku = tanggal rak dihitung, bila periode tertutup ikut `ADR-0038`): `approval_id`, `opname_id`, `decision` (`approve` / `reject_recount`), `approved_by` (wajib pemilik), `note` |
| `29` | `AGENT_TX_STATUS` | Perubahan status *append-only* transaksi agen: `event_id`, `ref_agent_tx_id`, `new_status` (`succeeded` / `failed_refunded`), `refund_cash_source` (wajib bila `failed_refunded`), `note` |

### 1.9 Cara Mengirim `harga_setor` Terenkripsi
- `harga_setor` (barang titipan) memakai amplop `EncryptedBlob` yang **sama persis** dengan `harga_beli` (pertukaran kunci + AEAD + AAD memuat `tenant_id`, `device_id`, `command_id`, `enc_key_id`, **`line_no`**, dan **`product_id`** sesuai `RFC-0022`).
- Ada dua jalur pengiriman:
  1. Saat menerima barang titipan baru offline/online: lewat `STOCK_ADJUST = 15` (`reason = terima_titipan`) pada field `lines[].encrypted_cost`.
  2. Saat melengkapi atau mengubah `harga_setor` barang titipan: lewat `COST_CORRECT = 17` dengan `cost_kind = consignment_setor`.
- Server menyimpan *ciphertext* dan nilai hasil dekripsi hanya di tabel internal `consignment_item_cost` (RLS *fail-closed*). `harga_setor` **tidak pernah** dikirim kembali ke HP kasir (diblokir `CHECK` di `sync_change_log`).

### 1.10 Data Induk: Keputusan Offline vs Online Saja

| Aksi data induk | Keputusan pemilik | Catatan |
|---|---|---|
| **Tambah barang baru** | **Bisa offline** | Masuk antrean HP lewat `PRODUCT_CREATE = 23` |
| **Tambah pelanggan baru** | **Bisa offline** | Masuk antrean HP lewat `CUSTOMER_CREATE = 24` |
| **Tambah penitip baru** | **Bisa offline** | Masuk antrean HP lewat `CONSIGNOR_CREATE = 25` |
| **Ubah barang** | **Online saja** | Hanya dari layar pemilik saat online |
| **Ubah penitip** | **Online saja** | Hanya dari layar pemilik saat online |
| **Ubah harga jual resmi** | **Online saja** | Harga tawar per baris transaksi tetap bisa offline lewat izin baris (`SaleLine`) |
| **Ubah batas utang pelanggan** | **Online saja** | Hanya dari layar pemilik saat online |

### 1.11 Rincian Perintah Tambah Data Induk Offline (`23–25`)

| No | `CommandType` | Isi utama body (usulan) | Validasi & penanganan konflik di server |
|---|---|---|---|
| `23` | `PRODUCT_CREATE` | `product_id` (UUIDv7), `sku`, `name`, `ownership_kind` (`milik_sendiri` / `titipan`), `base_unit_id`, `base_unit_name`, `barcodes[]`, `primary_location` (opsional), `backup_location` (opsional), `track_expiry` (bool), `min_stock_milli` (opsional), `initial_price_rp` (opsional, bukan harga beli), `offline_auth_proof` | Tidak pernah memuat `harga_beli`/`harga_setor` (dikirim terpisah via `STOCK_RECEIVE = 12` / `STOCK_ADJUST = 15`). Jika `sku` atau `barcode` bentrok saat sinkron, barang tetap dibuat/ditautkan sementara atau diberi tanda periksa pemilik agar transaksi penjualan yang sudah merujuk `product_id` baru tidak hilang. |
| `24` | `CUSTOMER_CREATE` | `customer_id` (UUIDv7), `display_name`, `tier_code` (bawaan `eceran`), `offline_auth_proof` | Data pribadi tambahan disimpan terpisah (tidak ikut hash penjualan). Pelanggan baru offline tidak otomatis mendapat batas utang bebas — batas utang tetap diatur **online saja**. |
| `25` | `CONSIGNOR_CREATE` | `consignor_id` (UUIDv7), `name`, `contact_note` (opsional), `offline_auth_proof` | Jika nama penitip mirip/ganda saat sinkron, server menandai untuk digabung/ditinjau pemilik saat online tanpa memutus referensi barang titipan yang sudah diterima. |

> *Catatan:* pengubahan data yang berstatus **online saja** (ubah barang, ubah penitip, ubah harga jual resmi, ubah batas utang) **tidak** dibuatkan `CommandType` offline dan ditolak jika dikirim lewat antrean perangkat tanpa sesi pemilik online.

## Urutan rilis aman
1. Terapkan migrasi server `0013+` dan perbarui binary server (wajib tetap menerima `format_version = 1` dan `CommandType` lama).
2. Baru perbarui aplikasi HP (`ata-core` + Android) dengan migrasi lokal `0009+`.
3. Periksa ulang `BUG-0007` (anti-bocor) dan `BUG-0015` (validasi uang curah) dengan tes otomatis sebelum fitur diaktifkan.

## Usulan Perubahan `docs/ROADMAP.md` (Hanya Usulan di RFC)
> `docs/ROADMAP.md` **tidak diubah** pada tahap ini. Jika draf ini disetujui, berikut perubahan yang diusulkan:
1. Menggeser **pembelian/terima barang** (`STOCK_RECEIVE = 12`) dan **batal transaksi (`SALE_VOID = 9`)** dari bagian **"Sesudah MVP (dirinci nanti) → 6. Pilot 1–3 toko"** masuk ke **MVP** (sebelum atau berdampingan dengan Fase `4B`).
2. Menambahkan tugas kecil sebelum `4B`:
   - Uji kompilasi Android untuk kandidat library kriptografi (`RFC-0022`).
   - Spesifikasi & migrasi `0013+` / `0009+` beserta `format_version = 2` untuk beli curah dan `SALE_VOID = 9`.
   - Penerimaan barang offline terenkripsi (`harga_beli` tidak dikirim kembali ke HP).
   - Batal transaksi `SALE_VOID = 9` dengan persetujuan supervisor offline & sumber kas lintas shift.
3. Menyesuaikan `4B.2` dan `4B.3` agar langsung mencakup jurnal penerimaan barang, koreksi harga beli terlambat (4 kasus di `RFC-0020`), dan pembalik `SALE_VOID = 9`.

## Daftar ADR yang Dibutuhkan Setelah Draf Disetujui
1. **ADR — Cakupan MVP Pembelian & Batal Transaksi (`SALE_VOID = 9`):** mencatat pergeseran dari pilot ke MVP beserta alasan operasional warung.
2. **ADR — Aturan Pembulatan *Setengah Menjauhi Nol*:** menyelaraskan `RFC-0019` dengan `crates/ata-core/src/uang.rs` untuk angka positif dan negatif.
3. **ADR — `device_seq` Satu Rantai (A1) & Pembatalan Antrean via Perintah Baru:** alasan memilih A1 dan tidak menghapus antrean sebelum `durable_seq`.
4. **ADR — Enkripsi `harga_beli` Offline & Pilihan Library Kriptografi:** **selesai (`ADR-0042`)** — cukup `aws-lc-rs 1.20.0` tanpa pustaka AEAD baru, sudah lolos uji bangun Android `aarch64-linux-android` di `/tmp/uji-aws-lc-rs-android`.
5. **ADR — Koreksi Harga Beli Terlambat (*Append-Only*):** mencatat 4 kasus koreksi tanpa mengubah jurnal lama maupun membuka periode tertutup (`RFC-0020`).
6. **ADR — Alokasi Nomor `perintah.proto`, `unduh.proto`, `format_version = 2`, dan Migrasi `0013+`/`0009+`.**
7. **ADR — Persetujuan Supervisor Offline untuk `SALE_VOID = 9` (termasuk Lintas Shift).**

## Keputusan yang masih diminta
1. Apakah pemetaan `CashMoveCategory` lama + tambahan `8–13` disetujui, atau ingin `CommandType` terpisah?
2. Apakah perubahan `locked_subtotal_rp` benar dinaikkan ke `format_version = 2`?
3. Apakah penamaan tabel baru di atas cocok untuk dirinci menjadi SQL pada tahap berikutnya?
