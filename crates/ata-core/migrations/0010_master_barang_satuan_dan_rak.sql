-- Migrasi lokal 0010 (4C.1 PR-1): kolom baru barang, satuan bertingkat/curah
-- (biji, berat, beberapa ukuran dus), lokasi rak, kedaluwarsa, pengaturan toko,
-- dan tabel staging untuk unduh ulang penuh.
--
-- Seluruh kolom baru memiliki DEFAULT aman agar data lama versi 9 tetap utuh.
-- Tidak ada kolom `harga_beli` atau `harga_setor` pada database kasir lokal.

ALTER TABLE product ADD COLUMN ownership_kind TEXT NOT NULL DEFAULT 'milik_sendiri'
  CHECK (ownership_kind IN ('milik_sendiri', 'titipan'));
ALTER TABLE product ADD COLUMN primary_location TEXT NOT NULL DEFAULT '';
ALTER TABLE product ADD COLUMN backup_location TEXT NOT NULL DEFAULT '';
ALTER TABLE product ADD COLUMN track_expiry INTEGER NOT NULL DEFAULT 0
  CHECK (track_expiry IN (0, 1));
ALTER TABLE product ADD COLUMN expiry_alert_days INTEGER NOT NULL DEFAULT 30
  CHECK (expiry_alert_days >= 0 AND expiry_alert_days <= 3650);
ALTER TABLE product ADD COLUMN max_shrink_bps INTEGER
  CHECK (max_shrink_bps IS NULL OR (max_shrink_bps >= 0 AND max_shrink_bps <= 10000));
ALTER TABLE product ADD COLUMN min_stock_milli INTEGER NOT NULL DEFAULT 0
  CHECK (min_stock_milli >= 0);

-- Satuan barang: mendukung jual per biji, berat, dan beberapa ukuran dus (6, 12, 24, 48+).
CREATE TABLE product_unit (
  unit_id          BLOB PRIMARY KEY,
  product_id       BLOB NOT NULL REFERENCES product (product_id),
  unit_name        TEXT NOT NULL CHECK (trim(unit_name) <> ''),
  conversion_milli INTEGER NOT NULL CHECK (conversion_milli > 0),
  barcode          TEXT CHECK (barcode IS NULL OR trim(barcode) <> ''),
  sell_price_rp    INTEGER CHECK (sell_price_rp IS NULL OR sell_price_rp >= 0),
  is_base          INTEGER NOT NULL DEFAULT 0 CHECK (is_base IN (0, 1)),
  active           INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
  CHECK (is_base = 0 OR conversion_milli = 1000)
) STRICT;

CREATE INDEX product_unit_by_product ON product_unit (product_id) WHERE active = 1;
-- Di HP, indeks satuan dasar biasa (tidak unik) agar penerapan downlink
-- saat pergantian satuan dasar tidak macet karena urutan sementara.
-- Aturan satu satuan dasar aktif per barang tetap ditegakkan di server.
CREATE INDEX product_unit_active_base
  ON product_unit (product_id)
  WHERE is_base = 1 AND active = 1;
-- Di HP, indeks barcode biasa (tidak unik) agar penerapan downlink/urutan bebas bentrok sementara.
CREATE INDEX product_unit_by_barcode ON product_unit (barcode) WHERE barcode IS NOT NULL;

-- Pengaturan toko lokal (aman-kasir).
-- Keputusan pemilik: batas susut bawaan toko = 100 bps (1%), mode struk bawaan = 'tanya'.
CREATE TABLE store_setting (
  one                    INTEGER PRIMARY KEY CHECK (one = 1),
  default_max_shrink_bps INTEGER NOT NULL DEFAULT 100
    CHECK (default_max_shrink_bps >= 0 AND default_max_shrink_bps <= 10000),
  receipt_print_mode     TEXT NOT NULL DEFAULT 'tanya'
    CHECK (receipt_print_mode IN ('otomatis', 'tanya', 'diminta'))
) STRICT;

INSERT INTO store_setting (one, default_max_shrink_bps, receipt_print_mode)
VALUES (1, 100, 'tanya');

-- Perluasan tabel staging unduh ulang penuh (migrasi 0008).
ALTER TABLE sync_staging_product ADD COLUMN ownership_kind TEXT NOT NULL DEFAULT 'milik_sendiri'
  CHECK (ownership_kind IN ('milik_sendiri', 'titipan'));
ALTER TABLE sync_staging_product ADD COLUMN primary_location TEXT NOT NULL DEFAULT '';
ALTER TABLE sync_staging_product ADD COLUMN backup_location TEXT NOT NULL DEFAULT '';
ALTER TABLE sync_staging_product ADD COLUMN track_expiry INTEGER NOT NULL DEFAULT 0
  CHECK (track_expiry IN (0, 1));
ALTER TABLE sync_staging_product ADD COLUMN expiry_alert_days INTEGER NOT NULL DEFAULT 30
  CHECK (expiry_alert_days >= 0 AND expiry_alert_days <= 3650);
ALTER TABLE sync_staging_product ADD COLUMN max_shrink_bps INTEGER
  CHECK (max_shrink_bps IS NULL OR (max_shrink_bps >= 0 AND max_shrink_bps <= 10000));
ALTER TABLE sync_staging_product ADD COLUMN min_stock_milli INTEGER NOT NULL DEFAULT 0
  CHECK (min_stock_milli >= 0);

CREATE TABLE sync_staging_product_unit (
  unit_id          BLOB PRIMARY KEY,
  product_id       BLOB NOT NULL,
  unit_name        TEXT NOT NULL CHECK (trim(unit_name) <> ''),
  conversion_milli INTEGER NOT NULL CHECK (conversion_milli > 0),
  barcode          TEXT CHECK (barcode IS NULL OR trim(barcode) <> ''),
  sell_price_rp    INTEGER CHECK (sell_price_rp IS NULL OR sell_price_rp >= 0),
  is_base          INTEGER NOT NULL DEFAULT 0 CHECK (is_base IN (0, 1)),
  active           INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
  CHECK (is_base = 0 OR conversion_milli = 1000)
) STRICT;

CREATE TABLE sync_staging_store_setting (
  one                    INTEGER PRIMARY KEY CHECK (one = 1),
  default_max_shrink_bps INTEGER NOT NULL DEFAULT 100
    CHECK (default_max_shrink_bps >= 0 AND default_max_shrink_bps <= 10000),
  receipt_print_mode     TEXT NOT NULL DEFAULT 'tanya'
    CHECK (receipt_print_mode IN ('otomatis', 'tanya', 'diminta'))
) STRICT;
