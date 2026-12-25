# Rancangan Akuntansi Ata

Prinsip: **rumit di dalam, sederhana di layar.** Kasir dan pemilik tidak pernah melihat debit atau kredit. Acuan awal laporan: SAK EMKM (basis akrual). Semua perlu ditinjau akuntan sebelum dipakai toko sungguhan.

## 1. Yang dilihat pengguna

| Siapa | Yang dilakukan | Yang dilihat |
|---|---|---|
| Kasir | jual, kas masuk/keluar dengan **pilih kategori**, tutup kasir | total dan selisih kas |
| Pemilik | tutup bulan dengan satu tombol | "Untung bulan ini", "Uang saya di mana", "Nilai stok", "Utang dan piutang" |
| Akuntan | ekspor | jurnal, buku besar, neraca saldo, laba rugi, posisi keuangan |

Kategori kas keluar: listrik/air, gaji, sewa, perlengkapan, ambil pribadi, setor ke bank, lainnya (wajib diberi catatan, masuk daftar periksa).

## 2. Jurnal otomatis

| Kejadian | Debit | Kredit | Tahap |
|---|---|---|---|
| Stok awal | Persediaan | Modal | MVP |
| Modal laci saat buka kasir | Kas Laci | Kas Toko | MVP |
| Penjualan tunai | Kas Laci; Diskon Penjualan | Penjualan (kotor) | MVP |
| Harga pokok penjualan | HPP | Persediaan | MVP |
| Biaya dari laci | Akun biaya sesuai kategori | Kas Laci | MVP |
| Ambil pribadi | Prive | Kas Laci | MVP |
| Selisih kas kurang (lebih: dibalik) | Selisih Kas | Kas Laci | MVP |
| Setoran saat tutup kasir | Kas Toko atau Bank | Kas Laci | MVP |
| Beli barang, bayar nanti | Persediaan | Utang Usaha | pilot |
| Bayar utang | Utang Usaha | Kas/Bank | pilot |
| Retur penjualan | Retur Penjualan; Persediaan | Kas; HPP | pilot |
| Barang rusak, selisih opname | Beban Persediaan | Persediaan | pilot |
| QRIS/EDC cair | Bank; Biaya Admin | Piutang Penyedia | pilot |

## 3. Aturan yang tidak boleh dilanggar

1. Setiap jurnal seimbang: total debit = total kredit.
2. Satu kejadian menghasilkan jurnal paling banyak sekali.
3. Jurnal tidak diubah atau dihapus. Koreksi memakai jurnal pembalik.
4. Periode yang sudah ditutup tidak menerima jurnal. Kiriman terlambat dibukukan di periode berjalan, tanggal asli tetap dicatat.
5. Aturan jurnal berversi; jurnal menyimpan versi yang dipakai.
6. Jurnal dibuat di server dari `outbox`. Jika gagal, penjualan tetap tersimpan, kejadian masuk antrean periksa dan diulang.

## 4. Harga pokok (rata-rata bergerak)

- Rata-rata baru = (nilai stok lama + nilai barang masuk) / (jumlah lama + jumlah masuk), 4 angka desimal.
- Nilai jurnal dalam rupiah bulat (setengah ke atas). Saat stok menjadi nol, sisa pembulatan di akun Persediaan untuk barang itu dijurnal ke HPP.
- Stok minus (jual sebelum penerimaan dicatat): pakai rata-rata terakhir, tandai; saat barang diterima, selisihnya dikoreksi ke HPP.
- Barang tanpa harga beli **tidak dianggap bermodal nol**: tampil di daftar "modal belum diisi", dan laporan untung diberi tanda "belum lengkap".

## 5. Pemeriksaan otomatis (tiap malam)

- Neraca saldo seimbang.
- Akun Persediaan = jumlah nilai stok per barang.
- Kas Laci di buku = uang dihitung saat tutup kasir (setelah jurnal selisih).
- Setiap penjualan punya jurnal.

Jika ada yang gagal, pemilik melihat "perlu diperiksa". Sistem tidak memperbaiki angka sendiri.

## 6. Skema (PostgreSQL 18)

```sql
CREATE EXTENSION IF NOT EXISTS btree_gist;

CREATE TABLE account (
  tenant_id uuid NOT NULL,
  code      text NOT NULL,
  name      text NOT NULL,
  kind      text NOT NULL CHECK (kind IN ('asset','liability','equity','revenue','expense')),
  PRIMARY KEY (tenant_id, code)
);

CREATE TABLE accounting_period (
  tenant_id  uuid NOT NULL,
  start_date date NOT NULL,
  end_date   date NOT NULL CHECK (end_date >= start_date),
  closed_at  timestamptz,
  PRIMARY KEY (tenant_id, start_date),
  EXCLUDE USING gist (tenant_id WITH =, daterange(start_date, end_date, '[]') WITH &&)
);

CREATE TABLE journal_entry (
  tenant_id    uuid NOT NULL,
  entry_id     uuid NOT NULL,
  store_id     uuid NOT NULL,
  posting_date date NOT NULL,   -- periode pembukuan
  source_date  date NOT NULL,   -- tanggal kejadian asli
  source_type  text NOT NULL,
  source_id    uuid NOT NULL,
  rule_version int  NOT NULL,
  reverses_id  uuid,
  created_txid bigint NOT NULL DEFAULT 0,  -- diisi trigger
  PRIMARY KEY (tenant_id, entry_id),
  UNIQUE (tenant_id, source_type, source_id),
  UNIQUE (tenant_id, reverses_id),
  FOREIGN KEY (tenant_id, reverses_id) REFERENCES journal_entry
);

CREATE TABLE journal_line (
  tenant_id uuid NOT NULL,
  entry_id  uuid NOT NULL,
  line_no   int  NOT NULL,
  account   text NOT NULL,
  debit     bigint NOT NULL DEFAULT 0 CHECK (debit >= 0),
  credit    bigint NOT NULL DEFAULT 0 CHECK (credit >= 0),
  CHECK ((debit = 0) <> (credit = 0)),
  PRIMARY KEY (tenant_id, entry_id, line_no),
  FOREIGN KEY (tenant_id, entry_id) REFERENCES journal_entry,
  FOREIGN KEY (tenant_id, account)  REFERENCES account
);

-- Diperiksa saat commit: jurnal harus punya baris dan seimbang
CREATE FUNCTION check_balanced() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE d numeric; c numeric;
BEGIN
  SELECT sum(debit), sum(credit) INTO d, c FROM journal_line
   WHERE tenant_id = NEW.tenant_id AND entry_id = NEW.entry_id;
  IF d IS NULL OR d <> c THEN
    RAISE EXCEPTION 'jurnal tidak seimbang: %', NEW.entry_id;
  END IF;
  RETURN NULL;
END $$;

CREATE CONSTRAINT TRIGGER entry_balanced AFTER INSERT ON journal_entry
  DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION check_balanced();
CREATE CONSTRAINT TRIGGER line_balanced AFTER INSERT ON journal_line
  DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION check_balanced();

-- Tanggal harus berada di periode yang terbuka.
-- FOR SHARE mencegah periode ditutup di tengah pencatatan.
CREATE FUNCTION check_period() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  PERFORM 1 FROM accounting_period
   WHERE tenant_id = NEW.tenant_id AND closed_at IS NULL
     AND NEW.posting_date BETWEEN start_date AND end_date
   FOR SHARE;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'periode tertutup atau belum dibuat';
  END IF;
  NEW.created_txid := txid_current();
  RETURN NEW;
END $$;

CREATE TRIGGER entry_period BEFORE INSERT ON journal_entry
  FOR EACH ROW EXECUTE FUNCTION check_period();

-- Baris hanya boleh ditambahkan dalam transaksi yang membuat jurnalnya
CREATE FUNCTION check_same_tx() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  PERFORM 1 FROM journal_entry
   WHERE tenant_id = NEW.tenant_id AND entry_id = NEW.entry_id
     AND created_txid = txid_current();
  IF NOT FOUND THEN
    RAISE EXCEPTION 'jurnal lama tidak boleh ditambah baris';
  END IF;
  RETURN NEW;
END $$;

CREATE TRIGGER line_same_tx BEFORE INSERT ON journal_line
  FOR EACH ROW EXECUTE FUNCTION check_same_tx();

CREATE FUNCTION no_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN RAISE EXCEPTION 'jurnal tidak boleh diubah atau dihapus'; END $$;

CREATE TRIGGER entry_frozen BEFORE UPDATE OR DELETE ON journal_entry
  FOR EACH ROW EXECUTE FUNCTION no_change();
CREATE TRIGGER line_frozen BEFORE UPDATE OR DELETE ON journal_line
  FOR EACH ROW EXECUTE FUNCTION no_change();

DO $$
DECLARE t text;
BEGIN
  FOREACH t IN ARRAY ARRAY['account','accounting_period','journal_entry','journal_line'] LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('CREATE POLICY tenant_only ON %I USING
      (tenant_id = current_setting(''app.tenant_id'')::uuid)', t);
  END LOOP;
END $$;
```

Peran aplikasi tidak diberi hak `TRUNCATE`. Skema di atas diuji di PostgreSQL 16; wajib diuji ulang di PostgreSQL 18.

## 7. Yang harus sudah ada sejak MVP

- Impor produk memuat **harga beli** stok awal.
- `CASH_MOVE` membawa **kategori**; `SESSION_CLOSE` membawa uang yang disetor.
- Server mencatat `unit_cost` di `stock_movement`. Harga beli tidak dikirim ke HP kasir.

## 8. Ditunda

PPN dan PPh, penyusutan aset, pinjaman, rekonsiliasi bank otomatis, anggaran, gabungan banyak cabang. Pajak dikonfirmasi konsultan.
