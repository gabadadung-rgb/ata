-- Migrasi lokal 0017 (PR 1d): buku mutasi stok append-only berantai hash (`blake3`).
-- Saldo stok selalu dihitung dari SUM(delta_milli), tidak pernah ditimpa langsung.

CREATE TABLE stock_ledger (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  product_id BLOB NOT NULL,
  delta_milli INTEGER NOT NULL CHECK (delta_milli <> 0),
  reason_kind TEXT NOT NULL CHECK (reason_kind IN ('opening', 'receive', 'sale', 'adjust', 'return')),
  note TEXT NOT NULL DEFAULT '',
  actor_user_id BLOB NOT NULL,
  created_at_ms INTEGER NOT NULL,
  prev_hash BLOB NOT NULL CHECK (length(prev_hash) = 32),
  row_hash BLOB NOT NULL UNIQUE CHECK (length(row_hash) = 32),
  FOREIGN KEY (product_id) REFERENCES product(product_id)
);

CREATE INDEX idx_stock_ledger_product
  ON stock_ledger(product_id, id DESC);

CREATE TRIGGER trg_stock_ledger_no_update
BEFORE UPDATE ON stock_ledger
BEGIN
  SELECT RAISE(ABORT, 'stock_ledger bersifat append-only');
END;

CREATE TRIGGER trg_stock_ledger_no_delete
BEFORE DELETE ON stock_ledger
BEGIN
  SELECT RAISE(ABORT, 'stock_ledger bersifat append-only');
END;
