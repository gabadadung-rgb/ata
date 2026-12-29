# RFC-0020: Spesifikasi Kode Akun Baku (COA) dan Aturan Jurnal Fase 4B

- **Status:** **Disetujui** (2026-12-29 oleh pemilik proyek; tetap menunggu tinjauan akuntan di `4B.6`)
- **Tanggal:** 2026-12-29
- **Terkait:** `docs/rfc/RFC-0019-kebutuhan-sembako.md` (bagian 7 dan 8), `docs/Rancangan_Ata_akuntansi.md`, `docs/ROADMAP.md` (`4B.1`–`4B.6`), `crates/ata-core/src/uang.rs`

## Tujuan
Menetapkan daftar kode akun baku (COA), aturan pembulatan yang konsisten dengan kode saat ini, serta pemetaan seluruh kejadian di `RFC-0019` ke baris jurnal debit/kredit sebagai draf pendamping sebelum `4B` dikodekan.

> Catatan: Semua akun dan pemetaan ini wajib ditinjau akuntan sebelum dipakai di toko sungguhan (`docs/Rancangan_Ata_akuntansi.md` pembuka dan tugas `4B.6`).

## Keputusan sementara yang dipegang draf ini
1. **Pembulatan:** mengikuti fungsi yang sudah berjalan di `crates/ata-core/src/uang.rs` (`bagi_bulat_setengah_jauh_dari_nol`, yaitu **setengah menjauhi nol / *half away from zero***).
   - Contoh positif: `4,5` → `5`.
   - Contoh negatif: `-4,5` → `-5` (perlu ditegaskan di `RFC-0019` bagian 8.1 karena teks awal menyebut `HALF_UP`, yang pada sebagian pustaka membulatkan `-4,5` ke `-4`).
2. **Representasi angka:**
   - Uang dan nominal jurnal: `i64` Rupiah penuh (tanpa sen).
   - Kuantitas stok: `i64` skala $10^{-3}$ (`qty_milli`).
   - HPP rata-rata bergerak (*moving average*): disimpan di server dengan skala $10^{-4}$ Rupiah (`numeric(18,4)`), perhitungan antara memakai `i128` agar bebas *overflow*.
   - Tidak ada angka pecahan (*floating-point* `f32`/`f64`).
3. **Prinsip jurnal:** dibuat hanya oleh server, seimbang (`SUM(debit) = SUM(credit)`), paling banyak satu kali per kejadian (`UNIQUE (tenant_id, source_type, source_id)`), tidak pernah diubah/dihapus (*append-only*), koreksi selalu lewat jurnal pembalik (`reverses_id`).

## Daftar Kode Akun Baku (COA) Usulan

Mengikuti kolom `account.kind` pada `docs/Rancangan_Ata_akuntansi.md` bagian 6: `asset`, `liability`, `equity`, `revenue`, `expense`.

### 1000 — Aset (`asset`)
| Kode | Nama akun | Kegunaan |
|---|---|---|
| `1110` | Kas Laci | Uang tunai fisik di laci kasir shift aktif |
| `1120` | Kas Toko / Bank | Brankas toko, kas pemilik di luar laci, dan rekening bank |
| `1130` | Saldo Agen / E-Wallet | Kantong dana layanan agen (BRILink, DANA, OVO, PPOB) |
| `1210` | Piutang Non-Tunai (Belum Diverifikasi) | QRIS, transfer, dan EDC manual menunggu cocok mutasi bank |
| `1220` | Piutang Pelanggan | Kasbon pelanggan terdaftar (*append-only*) |
| `1230` | Piutang Karyawan | Kasbon / pinjaman karyawan (belum menjadi beban) |
| `1310` | Persediaan | Nilai stok barang **milik sendiri** (dihitung dalam HPP rata-rata) |

> Catatan konsinyasi: barang titipan **bukan** aset toko, sehingga tidak masuk `1310 Persediaan`.

### 2000 — Liabilitas / Utang (`liability`)
| Kode | Nama akun | Kegunaan |
|---|---|---|
| `2110` | Utang Pemasok | Pembelian barang milik sendiri dengan status `Tempo (Belum Bayar)` |
| `2120` | Utang Titipan | Kewajiban setor ke penitip sebesar `harga_setor` atas barang titipan terjual, hilang opname, atau diambil *prive* |
| `2130` | Kliring Transaksi Agen Tertunda | Penampung sementara uang yang diterima dari pelanggan untuk transaksi agen berstatus `tertunda` sampai berubah menjadi `berhasil` atau `gagal + uang kembali` |

### 3000 — Ekuitas / Modal (`equity`)
| Kode | Nama akun | Kegunaan |
|---|---|---|
| `3110` | Modal / Setoran Pemilik | Suntik modal/uang pribadi pemilik ke usaha |
| `3120` | Ekuitas Saldo Awal | Lawan migrasi awal (saldo awal stok, piutang, kas toko, saldo agen) |
| `3130` | Prive Pemilik | Pengambilan pribadi pemilik (uang maupun barang milik sendiri/titipan); **mengurangi ekuitas, bukan laba** |

### 4000 — Pendapatan (`revenue`)
| Kode | Nama akun | Kegunaan |
|---|---|---|
| `4110` | Penjualan | Pendapatan kotor penjualan barang milik sendiri |
| `4120` | Potongan Penjualan | Akun pengurang pendapatan (*contra-revenue*) untuk diskon/pembulatan nota. **Pada transaksi campuran, seluruh potongan tetap masuk sini (ditanggung toko) dan tidak mengurangi `2120 Utang Titipan`.** |
| `4130` | Retur Penjualan | Akun pengurang pendapatan (*contra-revenue*, saldo normal Debit) khusus retur barang `SALE_RETURN = 8` |
| `4210` | Pendapatan Komisi Titipan | Margin bersih barang titipan (`harga_jual - harga_setor`) |
| `4220` | Pendapatan Jasa Agen | Margin/biaya admin bersih layanan agen (bukan dana pokok) |
| `4910` | Penyesuaian Opname Lebih | Selisih lebih hasil hitung fisik stok milik sendiri |

> Catatan skema: karena `account.kind` di `docs/Rancangan_Ata_akuntansi.md` hanya memiliki 5 jenis (`asset`, `liability`, `equity`, `revenue`, `expense`), `4120 Potongan Penjualan` diberi `kind = 'revenue'` tetapi saldo normalnya **Debit** (mengurangi penjualan kotor di laporan Laba Rugi). Alternatif yang lebih sederhana adalah `kind = 'expense'` hanya jika disetujui akuntan; usulan awal memakai `revenue` agar sesuai SAK EMKM sebagai pengurang pendapatan.

### 5000 — Beban (`expense`)
| Kode | Nama akun | Kegunaan |
|---|---|---|
| `5110` | Beban HPP | Harga pokok barang milik sendiri yang terjual |
| `5210` | Beban Operasional | Biaya menjalankan warung (plastik, kuli bongkar, listrik/air warung, sewa, perlengkapan) |
| `5220` | Beban Gaji & Upah | Gaji harian/mingguan dan uang makan karyawan |
| `5230` | Beban Susut / Kerugian Stok | Barang rusak, kedaluwarsa, opname kurang milik sendiri, dan kehilangan barang titipan |
| `5240` | Beban Admin / MDR | Potongan biaya admin bank/QRIS/EDC saat verifikasi mutasi |
| `5250` | Selisih Kas | Selisih kurang/lebih uang fisik saat tutup kasir (kurang = Debit `5250`, lebih = Kredit `5250`) |
| `5910` | Beban Non-Operasional / Sosial | Sumbangan Agustusan, iuran warga/RT, santunan (di bawah Laba Operasional, tetap mengurangi Laba Bersih) |

## Pemetaan Jurnal Lengkap (Berdasarkan `RFC-0019` bagian 7)

| `source_type` (usulan) | Kejadian | Debit | Kredit | Catatan |
|---|---|---|---|---|
| `sale` | Penjualan barang milik sendiri | `1110` / `1210` / `1220` (+ `4120` bila ada potongan) | `4110` | Non-tunai masuk `1210` (belum diverifikasi) |
| `sale_cogs` | HPP penjualan barang milik sendiri | `5110` | `1310` | Ditunda jika `"modal belum diisi"` |
| `cost_adjust` | Penyesuaian modal menyusul (sudah terjual / *prive*) | `5110` atau `3130` | `1310` | `posting_date` = tanggal kelengkapan harga beli; `source_date` = tanggal transaksi asal |
| `sale_consignment` | Penjualan barang titipan | `1110` / `1210` / `1220` (+ `4120` bila ada potongan) | `2120` (`harga_setor`) & `4210` (margin) | Tidak menyentuh `1310` / `5110` |
| `payment_verify` | Verifikasi non-tunai (dengan/tanpa MDR) | `1120` (bersih) + `5240` (MDR) | `1210` | Dilakukan pemilik saat cocok mutasi |
| `receivable_payment` | Terima cicilan kasbon pelanggan | `1110` / `1210` / `1120` | `1220` | Bukan penjualan baru |
| `sale_void` | Batal transaksi (*void*) | Jurnal balik penuh atas `sale`, `sale_cogs`, `sale_consignment` | — | Kas mengikuti shift aktif atau `1120` (lintas shift) |
| `stock_receive_paid` | Terima barang milik sendiri (lunas) | `1310` | `1110` atau `1120` | Barang bonus `Rp 0` tidak membuat jurnal bernominal |
| `stock_receive_tempo` | Terima barang milik sendiri (tempo) | `1310` | `2110` | Stok langsung aktif |
| `supplier_settle` | Pelunasan tempo pemasok (`Tandai Lunas`) | `2110` | `1110` atau `1120` | Satu kali penuh di MVP |
| `consignment_shortage` | Opname kurang / hilang barang titipan | `5230` | `2120` | Toko wajib mengganti ke penitip |
| `prive_goods_consign` | *Prive* barang titipan | `3130` | `2120` | Sebesar `harga_setor` |
| `consignment_payout` | Bayar setoran ke penitip | `2120` | `1110` atau `1120` | Penuh atau sebagian |
| `agent_cash_out` | Tarik tunai agen | `1130` | `1110` & `4220` | Pokok bukan omzet |
| `agent_topup_transfer` | Transfer / top-up / pulsa-token | `1110` / `1210` / `1220` | `1130` & `4220` | Pokok memotong `1130` |
| `agent_refill` | Isi ulang saldo agen | `1130` | `1110` atau `1120` | Pindah kantong internal |
| `agent_withdraw` | Tarik saldo agen ke kas/laci | `1110` atau `1120` | `1130` | Pindah kantong internal |
| `agent_void` | Batal transaksi agen | Jurnal balik penuh | — | Wajib PIN pemilik + alasan |
| `opening_stock` | Saldo awal stok (milik sendiri) | `1310` | `3120` | Migrasi awal |
| `opening_receivable` | Saldo awal piutang (pelanggan/karyawan) | `1220` atau `1230` | `3120` | Bukan penjualan |
| `opening_cash_agent` | Saldo awal kas toko / saldo agen | `1120` atau `1130` | `3120` | Migrasi awal |
| `opening_float` | Modal awal laci | `1110` | `1120` | Awal shift |
| `cash_expense_ops` | Beban operasional warung | `5210` | `1110` atau `1120` | Wajib alasan |
| `cash_salary` | Gaji harian / uang makan | `5220` | `1110` atau `1120` | Wajib pilih karyawan |
| `employee_advance` | Kasbon karyawan | `1230` | `1110` atau `1120` | Belum jadi beban |
| `salary_net_advance` | Bayar gaji potong kasbon | `5220` | (`1110` atau `1120`) & `1230` | Melunasi sebagian/seluruh `1230` |
| `employee_repay` | Pengembalian kasbon karyawan | `1110` atau `1120` | `1230` | Bukan omzet |
| `cash_expense_social` | Beban non-operasional / sosial | `5910` | `1110` atau `1120` | Di bawah Laba Operasional |
| `prive_cash` | *Prive* uang pemilik | `3130` | `1110` atau `1120` | Tidak mengurangi laba |
| `cash_transfer` | Setor / pindah kas laci | `1120` | `1110` | Bukan *prive*, bukan beban |
| `capital_injection` | Tambah modal pemilik | `1110` atau `1120` | `3110` | Bukan omzet |
| `stock_loss_own` | Opname kurang / rusak / kedaluwarsa (milik sendiri) | `5230` | `1310` | Wajib alasan |
| `stock_gain_own` | Opname lebih (milik sendiri) | `1310` | `4910` | Wajib alasan |
| `prive_goods_own` | *Prive* barang milik sendiri | `3130` | `1310` | Sebesar HPP rata-rata |
| `stock_transform` | Ubah Bentuk (pecah karung, sortir telur) | `1310` (SKU hasil) + `5230` (bila susut) | `1310` (SKU asal) | Sortir multi-hasil: modal dibagi menurut jumlah, pemilik boleh atur manual |
| `sale_return` (`layak_jual`) | Retur barang layak jual (`SALE_RETURN = 8`) | `4130` & `1310` | (`1220` dulu bila kasbon asal belum lunas, lalu `1110`/`1120`) & `5110` | Pilihan: ganti uang, tukar barang, atau potong kasbon |
| `sale_return` (`rusak`) | Retur barang rusak (`SALE_RETURN = 8`) | `4130` & `5230` | (`1220` dulu bila kasbon asal belum lunas, lalu `1110`/`1120`) & `5110` | Barang rusak tidak kembali ke stok jual; titipan rusak: penanggung rugi (`toko` / `penitip`) dipilih saat persetujuan retur |
| `agent_tx_pending` | Transaksi agen status `tertunda` | `1110` / `1210` / `1220` | `2130` | Uang ditampung sementara di kliring; pendapatan belum diakui |
| `agent_tx_succeeded` | Transaksi agen berubah ke `berhasil` | `2130` | `1130` & `4220` | Pendapatan Jasa Agen (`4220`) diakui saat `berhasil` |
| `agent_tx_failed_refunded` | Transaksi agen berubah ke `gagal + uang kembali` | `2130` | `1110` / `1120` / `1220` | Saldo kliring dibalik dan uang pelanggan dikembalikan penuh |
| `session_diff` | Selisih kas tutup shift | `5250` (kurang) / `1110` (lebih) | `1110` (kurang) / `5250` (lebih) | `docs/Rancangan_Ata_akuntansi.md` bagian 2 |

> Terima barang titipan dan pengembalian sisa titipan **tidak menghasilkan jurnal** (hanya mutasi kuantitas stok titipan).
> **Tanggal buku opname dua tahap:** dibukukan pada **tanggal rak dihitung**; bila periode tersebut sudah ditutup, mengikuti aturan **`ADR-0038`** (dibukukan di periode bulan berjalan yang terbuka dengan menyimpan `source_date` asli).

## Rumus Laporan Laba Rugi (dasar `4B.4`)
- `Laba Kotor = (4110 + 4210 + 4220 - 4120 - 4130) - 5110`
- `Laba Operasional = Laba Kotor - 5210 - 5220 - 5230 - 5240 - 5250 + 4910`
- `Laba Bersih = Laba Operasional - 5910`
- Akun `1110`, `1120`, `1130`, `1210`, `1220`, `1230`, `1310`, `2110`, `2120`, `2130`, `3110`, `3120`, `3130` tidak masuk Laba Rugi (tampil di Posisi Keuangan / ringkasan kas & ekuitas).

## Kasus Harga Beli Terlambat (dengan Contoh Angka)

Prinsip wajib: **jurnal lama tidak pernah diubah atau dihapus.** Setiap koreksi harga beli yang datang belakangan selalu diterbitkan sebagai **jurnal baru** (*append-only*) dengan `source_type = cost_adjust`, memakai bilangan bulat Rupiah dan pembulatan **setengah menjauhi nol** (`crates/ata-core/src/uang.rs`).

> Catatan: angka di bawah adalah contoh buatan untuk menjelaskan aturan (bukan data toko asli).

### Kasus 1 — Stok masih ada (pembelian terlambat, barang belum habis terjual)
- **Kondisi awal:** stok barang A ada `6` pcs dengan rata-rata bergerak `Rp 5.000/pcs` (nilai buku `1310 Persediaan` = `Rp 30.000`).
- **Kejadian:** nota terima barang `10` pcs @ `Rp 5.800` (total `Rp 58.000`, lunas kas toko) baru diinput belakangan.
- **Yang dilakukan server:**
  - Jurnal lama tidak disentuh.
  - Terbitkan jurnal penerimaan baru: Debit `1310 Persediaan Rp 58.000` / Kredit `1120 Kas Toko Rp 58.000`.
  - Rata-rata bergerak baru dihitung: `(30.000 + 58.000) / (6 + 10) = 88.000 / 16 = Rp 5.500/pcs` (disimpan sebagai `5500.0000` di server).

### Kasus 2 — Stok minus (terjual dulu sebelum nota masuk)
- **Kondisi awal:** stok barang B `0` pcs, tetapi pernah punya harga rata-rata terakhir `Rp 4.000/pcs`.
- **Hari ke-1 (terjual saat stok 0):** kasir menjual `3` pcs. Server tetap mencatat HPP sementara memakai rata-rata terakhir:
  - Jurnal `sale_cogs` (tidak diubah): Debit `5110 Beban HPP Rp 12.000` / Kredit `1310 Persediaan Rp 12.000`.
  - Stok menjadi `-3` pcs.
- **Hari ke-2 (nota masuk datang):** terima barang `10` pcs @ `Rp 5.000` (total `Rp 50.000`).
  - Jurnal penerimaan: Debit `1310 Persediaan Rp 50.000` / Kredit `1120 Kas Toko Rp 50.000`.
  - Selisih untuk `3` pcs yang sudah terjual: `3 × (5.000 - 4.000) = Rp 3.000`.
  - Jurnal koreksi baru (`cost_adjust`): Debit `5110 Beban HPP Rp 3.000` / Kredit `1310 Persediaan Rp 3.000`.
  - Sisa stok `7` pcs bernilai `50.000 - 12.000 - 3.000 = Rp 35.000` (`Rp 5.000/pcs`).

### Kasus 3 — Modal belum pernah diisi (pertama kali barang punya harga beli)
- **Kondisi awal:** barang C baru dibuat tanpa harga beli (status `"modal belum diisi"`).
- **Hari ke-1 (terjual 2 pcs):** penjualan tetap dicatat, tetapi jurnal `sale_cogs` **ditunda** (tidak dianggap `Rp 0`), dan laporan untung diberi tanda `"belum lengkap"`.
- **Hari ke-3 (nota masuk datang):** terima barang `10` pcs @ `Rp 6.000` (total `Rp 60.000`).
  - Jurnal penerimaan: Debit `1310 Persediaan Rp 60.000` / Kredit `1120 Kas Toko Rp 60.000`.
  - Jurnal pengakuan HPP susulan (`cost_adjust`, merujuk transaksi penjualan hari ke-1): Debit `5110 Beban HPP Rp 12.000` / Kredit `1310 Persediaan Rp 12.000`.
  - Sisa stok `8` pcs bernilai `Rp 48.000` (`Rp 6.000/pcs`).

### Kasus 4 — Periode sudah ditutup
- **Kondisi:** transaksi penjualan barang C (`2` pcs, modal belum diisi) terjadi pada `2026-12-28`, dan periode Desember 2026 **sudah ditutup** (`accounting_period.closed_at IS NOT NULL`). Nota masuk `10` pcs @ `Rp 6.000` baru diinput pada `2027-01-03`.
- **Aturan (`docs/Rancangan_Ata_akuntansi.md` bagian 3):**
  - Buku Desember 2026 **tidak dibuka ulang** dan jurnal lama tidak diubah.
  - Jurnal koreksi baru (`cost_adjust`: Debit `5110 Beban HPP Rp 12.000` / Kredit `1310 Persediaan Rp 12.000`) dibukukan dengan:
    - `posting_date = 2027-01-03` (periode Januari 2027 yang terbuka),
    - `source_date = 2026-12-28` (tanggal kejadian asal tetap tercatat).
  - Laporan Laba Rugi Januari 2027 menampilkan penanda ringkas bahwa ada penyesuaian modal dari periode sebelumnya.

### Kasus 5 — Harga beli tiba **sesudah** penjualan dibatalkan (`SALE_VOID = 9`)
- **Kondisi:** penjualan barang C (`2` pcs, modal belum diisi atau stok minus) terjadi hari ke-1, lalu **dibatalkan** (`SALE_VOID = 9`) pada hari ke-2. Nota masuk `10` pcs @ `Rp 6.000` baru tiba pada hari ke-3.
- **Aturan:**
  - Karena penjualan hari ke-1 sudah dibatalkan sebelum harga beli tiba, penjualan tersebut berstatus **netral** (tidak pernah lagi meninggalkan beban HPP aktif).
  - Server **tidak** menerbitkan `cost_adjust` baru untuk penjualan yang sudah di-*void*.
  - Nota masuk hari ke-3 masuk seluruhnya ke `1310 Persediaan` (Debit `1310 Rp 60.000` / Kredit `1120 Rp 60.000`).
  - *Bila penjualan hari ke-1 sudah sempat punya `sale_cogs` sementara (stok minus):* saat `SALE_VOID = 9` hari ke-2 dijalankan, `sale_cogs` sementara itu sudah dibalik penuh, sehingga pada hari ke-3 stok sudah kembali utuh dan tidak ada selisih HPP yang perlu dikoreksi untuk penjualan tersebut.

### Aturan `source_id` untuk `cost_adjust` (Koreksi Berulang Aman, Kiriman Ganda Tetap Ditolak)
Tabel `journal_entry` memiliki batasan `UNIQUE (tenant_id, source_type, source_id)`. Agar koreksi **berulang yang sah** tidak bentrok, tetapi **kiriman ulang (*retry*) perintah yang sama** tetap tidak membuat jurnal ganda:
- `source_id` untuk `cost_adjust` diturunkan secara deterministik (**bukan acak**) dari pemicu koreksinya:
  - `source_id = uuid_v5_atau_blake3_uuid("ata.journal.cost_adjust.v1" || tenant_id || trigger_command_id || ref_sale_id || product_id || line_no)`.
- Akibatnya:
  1. **Kiriman ulang** perintah pemicu yang sama (`trigger_command_id` sama) menghasilkan `source_id` yang **sama** → ditolak/dilewati oleh `UNIQUE (tenant_id, source_type, source_id)` sehingga tidak pernah ganda.
  2. **Koreksi baru yang sah** (memakai perintah baru `trigger_command_id` berbeda, misalnya setelah `COST_CORRECT = 17` kedua) menghasilkan `source_id` **berbeda** → diterima sebagai jurnal koreksi baru (*append-only*).

### Catatan Batal Transaksi (`SALE_VOID = 9` dan `AGENT_VOID = 21`)
- Pembatalan penjualan memakai **`SALE_VOID = 9`**, dan pembatalan transaksi agen memakai **`AGENT_VOID = 21`**. Keduanya cukup dengan **persetujuan supervisor** (`approved_by`) dan alasan wajib.
- **Hanya jurnal yang masih aktif:** `SALE_VOID = 9` (dan `AGENT_VOID = 21`) **hanya membalik jurnal yang masih aktif** — yaitu jurnal yang belum pernah dibalik oleh `journal_entry` lain (`NOT EXISTS (SELECT 1 FROM journal_entry r WHERE r.tenant_id = j.tenant_id AND r.reverses_id = j.entry_id)`).
- Cakupan jurnal aktif yang dibalik oleh `SALE_VOID = 9`: `sale`, `sale_cogs`, `sale_consignment`, seluruh `cost_adjust` yang masih aktif, **termasuk seluruh `cost_correct` terkait yang masih aktif**. Jurnal yang sebelumnya sudah dibalik (misalnya oleh `cost_correct_reversal`) **tidak** dibalik ulang.
- Untuk **batal lintas shift**, sumber kas pengembalian **wajib** dipilih dan dicatat (`1110 Kas Laci` shift aktif atau `1120 Kas Toko / Bank`), tanpa mengubah tutup kasir shift lama.

### Aturan `source_type` dan `source_id` Jurnal Pembalik (Unik per Jurnal Asal)
Karena satu perintah pembatalan atau koreksi bisa membalik lebih dari satu jurnal asal yang masih aktif (misalnya `sale` + `sale_cogs` + `cost_adjust` / `cost_correct` aktif), setiap jurnal pembalik **wajib** memakai **`source_id = original_entry_id`** (ID jurnal asal yang dibalik) dan mengisi **`reverses_id = original_entry_id`**:

| Kejadian pembalik | `source_type` jurnal pembalik | `source_id` | `reverses_id` | Alasan |
|---|---|---|---|---|
| Batal penjualan (`SALE_VOID = 9`) | `sale_void_reversal` | `original_entry_id` | `original_entry_id` | Tiap jurnal asal **yang masih aktif** (`sale`, `sale_cogs`, `sale_consignment`, `cost_adjust`, `cost_correct`) punya baris pembalik sendiri yang unik; *retry* tidak pernah menggandakan |
| Batal transaksi agen (`AGENT_VOID = 21`) | `agent_void_reversal` | `original_entry_id` | `original_entry_id` | Unik per jurnal agen asal yang masih aktif dan idempoten saat *retry* |
| Batal antrean yang sudah dijurnal (`QUEUE_ITEM_CANCEL = 22`) | `queue_cancel_reversal` | `original_entry_id` | `original_entry_id` | Unik per jurnal aktif yang dibatalkan dan idempoten saat *retry* |
| Koreksi harga yang sudah dijurnal (`COST_CORRECT = 17`) | `cost_correct_reversal` | `original_entry_id` | `original_entry_id` | Unik per jurnal lama aktif yang diganti dan idempoten saat *retry* |

> Catatan: satu jurnal asal hanya boleh dibalik paling banyak **satu kali** (dijaga `UNIQUE (tenant_id, reverses_id)` di `docs/Rancangan_Ata_akuntansi.md` bagian 6).

### Pemetaan Jurnal `COST_CORRECT = 17` dan `QUEUE_ITEM_CANCEL = 22`

**Keputusan cara koreksi harga (`COST_CORRECT = 17`) — satu cara baku:** selalu memakai **jurnal pembalik penuh atas jurnal lama + jurnal baru bernilai benar** (tidak memakai metode selisih). Alasannya: jejak audit paling jelas, tidak rawan salah hitung saat harga dikoreksi lebih dari sekali, dan setiap angka baru mudah dicocokkan langsung dengan nota pemasok.

| `source_type` | `source_id` | Kondisi perintah lama | Debit / Kredit | Catatan |
|---|---|---|---|---|
| `cost_correct` | UUID deterministik dari `(tenant_id, correction_id, product_id, line_no)` | Harga beli baru **melengkapi** yang kosong (`"modal belum diisi"`) | Jurnal penerimaan / HPP susulan sesuai nilai benar (`1310`/`5110`/`3130`) | Tidak ada jurnal lama yang dibalik |
| `cost_correct_reversal` + `cost_correct` | Pembalik: `original_entry_id`; Baru: UUID deterministik dari `(tenant_id, correction_id, product_id, line_no)` | Mengoreksi harga beli yang **sudah pernah dijurnal** | 1) Balik penuh jurnal lama (`cost_correct_reversal`, `reverses_id = original_entry_id`), lalu 2) catat jurnal baru bernilai benar (`cost_correct`) | Jurnal lama tidak pernah diubah; `posting_date` mengikuti periode terbuka, `source_date` tetap tanggal asal |
| *(tidak ada jurnal)* | — | `QUEUE_ITEM_CANCEL = 22` saat perintah lama **belum sempat dijurnal** | Tidak membuat jurnal | Server menandai perintah lama dibatalkan; antrean lokal tetap utuh sampai `durable_seq` |
| `queue_cancel_reversal` | `original_entry_id` | `QUEUE_ITEM_CANCEL = 22` saat perintah lama **sudah sempat dijurnal** | Jurnal pembalik penuh atas `original_entry_id` (`reverses_id = original_entry_id`) | Semua efek stok/utang/HPP terkait ikut dibalik secara atomik |

## Keputusan pemilik yang sudah masuk (2026-12-29)
- **Ubah Bentuk multi-hasil (sortir):** modal dibagi **menurut jumlah**, dan **pemilik boleh mengatur manual**.
- **Retur `SALE_RETURN = 8`:** memakai akun **`4130 Retur Penjualan`**; untuk **barang titipan rusak**, penanggung rugi (`toko` atau `penitip`) **dipilih saat persetujuan retur**.
- **Transaksi agen status `tertunda`:** uang dicatat ke **akun kliring sementara (`2130 Kliring Transaksi Agen Tertunda`)**; pendapatan (`4220 Pendapatan Jasa Agen`) **diakui saat `berhasil`**.
- **Opname dua tahap:** dibukukan pada **tanggal rak dihitung**; bila periode tersebut sudah ditutup, mengikuti aturan **`ADR-0038`** (periode bulan berjalan yang terbuka dengan menyimpan `source_date` asli).

## Pertanyaan terbuka untuk tinjauan akuntan (`4B.6`)
1. Apakah `4120 Potongan Penjualan` dan `4130 Retur Penjualan` memakai `kind = 'revenue'` (saldo normal Debit) atau dipecah kolom di laporan?
2. Apakah `5250 Selisih Kas` selalu masuk `Laba Operasional` (atau terpisah di bawahnya)?
3. Konfirmasi akhir akuntan (`4B.6`) untuk pemetaan akun dan perlakuan pajak (PPN tetap ditunda di MVP).
