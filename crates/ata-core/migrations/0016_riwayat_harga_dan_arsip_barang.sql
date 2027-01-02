-- Migrasi lokal 0016 (PR 1c): riwayat harga append-only berantai hash,
-- log perubahan/arsip barang append-only berantai hash, serta penanda
-- `local_pending_sync` agar unduh ulang penuh tidak menonaktifkan barang
-- dan satuan yang baru dibuat/diubah lokal dan belum tersinkron ke server.

ALTER TABLE product ADD COLUMN local_pending_sync INTEGER NOT NULL DEFAULT 0
  CHECK (local_pending_sync IN (0, 1));

ALTER TABLE product_unit ADD COLUMN local_pending_sync INTEGER NOT NULL DEFAULT 0
  CHECK (local_pending_sync IN (0, 1));

CREATE TABLE product_price_history (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  product_id BLOB NOT NULL,
  unit_id BLOB,
  unit_name TEXT NOT NULL,
  old_price_rp INTEGER NOT NULL CHECK (old_price_rp >= 0),
  new_price_rp INTEGER NOT NULL CHECK (new_price_rp > 0),
  old_wholesale_rp INTEGER CHECK (old_wholesale_rp IS NULL OR old_wholesale_rp >= 0),
  new_wholesale_rp INTEGER CHECK (new_wholesale_rp IS NULL OR new_wholesale_rp >= 0),
  reason TEXT NOT NULL DEFAULT '',
  actor_user_id BLOB NOT NULL,
  created_at_ms INTEGER NOT NULL,
  prev_hash BLOB NOT NULL CHECK (length(prev_hash) = 32),
  row_hash BLOB NOT NULL UNIQUE CHECK (length(row_hash) = 32),
  FOREIGN KEY (product_id) REFERENCES product(product_id)
);

CREATE INDEX idx_price_history_product
  ON product_price_history(product_id, id DESC);

CREATE TRIGGER trg_price_history_no_update
BEFORE UPDATE ON product_price_history
BEGIN
  SELECT RAISE(ABORT, 'product_price_history bersifat append-only');
END;

CREATE TRIGGER trg_price_history_no_delete
BEFORE DELETE ON product_price_history
BEGIN
  SELECT RAISE(ABORT, 'product_price_history bersifat append-only');
END;

CREATE TABLE product_change_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  product_id BLOB NOT NULL,
  event_kind TEXT NOT NULL CHECK (event_kind IN ('edit', 'archive', 'restore', 'price_change')),
  summary TEXT NOT NULL,
  actor_user_id BLOB NOT NULL,
  created_at_ms INTEGER NOT NULL,
  prev_hash BLOB NOT NULL CHECK (length(prev_hash) = 32),
  row_hash BLOB NOT NULL UNIQUE CHECK (length(row_hash) = 32),
  FOREIGN KEY (product_id) REFERENCES product(product_id)
);

CREATE INDEX idx_product_change_log_product
  ON product_change_log(product_id, id DESC);

CREATE TRIGGER trg_product_change_log_no_update
BEFORE UPDATE ON product_change_log
BEGIN
  SELECT RAISE(ABORT, 'product_change_log bersifat append-only');
END;

CREATE TRIGGER trg_product_change_log_no_delete
BEFORE DELETE ON product_change_log
BEGIN
  SELECT RAISE(ABORT, 'product_change_log bersifat append-only');
END;
