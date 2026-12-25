-- Migrasi 1: Skema awal SQLite/SQLCipher di kasir.
-- Mengikuti docs/Rancangan_Ata_teknis.md bagian 3.
-- ID berupa BLOB 16 byte, waktu berupa milidetik UTC.

CREATE TABLE device_state (
  one          INTEGER PRIMARY KEY CHECK (one = 1),
  tenant_id    BLOB NOT NULL,
  store_id     BLOB NOT NULL,
  device_id    BLOB NOT NULL,
  device_code  TEXT NOT NULL,
  next_seq     INTEGER NOT NULL,
  head_hash    BLOB NOT NULL,
  sent_seq     INTEGER NOT NULL DEFAULT 0,
  durable_seq  INTEGER NOT NULL DEFAULT 0,
  sync_cursor  INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Jurnal sekaligus antrean kirim.
CREATE TABLE command (
  device_seq   INTEGER PRIMARY KEY,
  command_id   BLOB NOT NULL UNIQUE,
  header       BLOB NOT NULL,
  body         BLOB NOT NULL,
  prev_hash    BLOB NOT NULL,
  hash         BLOB NOT NULL
) STRICT;

CREATE TRIGGER command_no_update BEFORE UPDATE ON command
BEGIN SELECT RAISE(ABORT, 'command tidak boleh diubah'); END;

CREATE TABLE product (
  product_id BLOB PRIMARY KEY,
  sku        TEXT NOT NULL,
  name       TEXT NOT NULL,
  active     INTEGER NOT NULL DEFAULT 1
) STRICT;
CREATE INDEX product_name ON product (name COLLATE NOCASE);

CREATE TABLE barcode (
  code       TEXT PRIMARY KEY,
  product_id BLOB NOT NULL REFERENCES product
) STRICT;

CREATE TABLE price (
  product_id BLOB NOT NULL REFERENCES product,
  valid_from INTEGER NOT NULL,
  valid_to   INTEGER,
  amount     INTEGER NOT NULL CHECK (amount >= 0),
  PRIMARY KEY (product_id, valid_from)
) STRICT;

CREATE TABLE app_user (
  user_id      BLOB PRIMARY KEY,
  name         TEXT NOT NULL,
  role         TEXT NOT NULL,
  pin_hash     TEXT NOT NULL,
  failed_tries INTEGER NOT NULL DEFAULT 0,
  locked_until INTEGER,
  active       INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE cash_session (
  session_id     BLOB PRIMARY KEY,
  business_date  INTEGER NOT NULL,
  cashier_id     BLOB NOT NULL REFERENCES app_user,
  opened_at      INTEGER NOT NULL,
  opening_cash   INTEGER NOT NULL,
  closed_at      INTEGER,
  counted_cash   INTEGER,
  deposited_cash INTEGER
) STRICT;
CREATE UNIQUE INDEX one_open_session ON cash_session ((1))
  WHERE closed_at IS NULL;

-- Keranjang disimpan agar selamat saat aplikasi mati.
CREATE TABLE cart (
  cart_id  BLOB PRIMARY KEY,
  revision INTEGER NOT NULL,
  state    TEXT NOT NULL CHECK (state IN ('open','held','paid','dropped')),
  sale_id  BLOB NOT NULL UNIQUE
) STRICT;

CREATE TABLE cart_line (
  cart_id    BLOB NOT NULL REFERENCES cart,
  line_no    INTEGER NOT NULL,
  product_id BLOB NOT NULL REFERENCES product,
  qty_milli  INTEGER NOT NULL CHECK (qty_milli > 0),
  unit_price INTEGER NOT NULL,
  discount   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (cart_id, line_no)
) STRICT;

CREATE TABLE sale (
  sale_id    BLOB PRIMARY KEY,
  session_id BLOB NOT NULL REFERENCES cash_session,
  device_seq INTEGER NOT NULL UNIQUE,
  receipt_no TEXT NOT NULL UNIQUE,
  total      INTEGER NOT NULL,
  paid       INTEGER NOT NULL,
  change_due INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  CHECK (paid - change_due = total)
) STRICT;

CREATE TABLE sale_line (
  sale_id    BLOB NOT NULL REFERENCES sale,
  line_no    INTEGER NOT NULL,
  product_id BLOB NOT NULL,
  name       TEXT NOT NULL,
  qty_milli  INTEGER NOT NULL,
  unit_price INTEGER NOT NULL,
  discount   INTEGER NOT NULL,
  tax        INTEGER NOT NULL,
  PRIMARY KEY (sale_id, line_no)
) STRICT;

CREATE TABLE cash_movement (
  movement_id BLOB PRIMARY KEY,
  session_id  BLOB NOT NULL REFERENCES cash_session,
  amount      INTEGER NOT NULL,
  category    TEXT NOT NULL,
  reason      TEXT NOT NULL
) STRICT;

CREATE TABLE stock_local (
  product_id BLOB PRIMARY KEY,
  qty_milli  INTEGER NOT NULL
) STRICT;

CREATE TABLE print_job (
  job_id  BLOB PRIMARY KEY,
  sale_id BLOB NOT NULL REFERENCES sale,
  state   TEXT NOT NULL CHECK (state IN ('waiting','done','failed'))
) STRICT;

CREATE TABLE bug_report (
  fingerprint TEXT PRIMARY KEY,
  body        BLOB NOT NULL,
  hits        INTEGER NOT NULL
) STRICT;
