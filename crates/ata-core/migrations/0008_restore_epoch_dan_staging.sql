-- Migrasi 8: Penanda restore_epoch, change_token, dan tabel sementara staging unduh ulang.
-- Acuan: docs/rfc/RFC-0017-penanda-restore-unduh-ulang.md,
--        docs/adr/ADR-0033-penanda-restore-epoch-dan-change-token.md,
--        docs/BUG.md (BUG-0057).
--
-- Catatan:
-- - Migrasi lama (0001-0007) tidak diubah.
-- - Semua kolom baru bersifat opsional (NULL) atau memiliki DEFAULT aman sehingga
--   database HP yang sudah ada tidak kehilangan atau mengubah data apa pun.
-- - Lima tabel sync_staging_* dimulai dalam keadaan kosong dan baru dipakai di PR 4.
-- - Tabel transaksi lokal (command, sale, sale_line, cash_session, cash_movement,
--   print_job, bug_report) tidak disentuh sama sekali.

ALTER TABLE device_state ADD COLUMN server_restore_epoch BLOB;
ALTER TABLE device_state ADD COLUMN sync_cursor_token BLOB;
ALTER TABLE device_state ADD COLUMN resync_target_epoch BLOB;
ALTER TABLE device_state ADD COLUMN resync_cursor INTEGER NOT NULL DEFAULT 0;
ALTER TABLE device_state ADD COLUMN resync_cursor_token BLOB;

CREATE TABLE sync_staging_product (
  product_id BLOB PRIMARY KEY,
  sku        TEXT NOT NULL,
  name       TEXT NOT NULL,
  active     INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE sync_staging_barcode (
  code       TEXT PRIMARY KEY,
  product_id BLOB NOT NULL
) STRICT;

CREATE TABLE sync_staging_price (
  product_id BLOB NOT NULL,
  valid_from INTEGER NOT NULL,
  valid_to   INTEGER,
  amount     INTEGER NOT NULL CHECK (amount >= 0),
  PRIMARY KEY (product_id, valid_from)
) STRICT;

CREATE TABLE sync_staging_user (
  user_id  BLOB PRIMARY KEY,
  name     TEXT NOT NULL,
  pin_hash TEXT NOT NULL,
  active   INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE sync_staging_role (
  user_id  BLOB NOT NULL,
  role     TEXT NOT NULL CHECK (role IN ('cashier', 'supervisor', 'manager', 'owner')),
  store_id BLOB NOT NULL DEFAULT X'',
  PRIMARY KEY (user_id, role, store_id)
) STRICT;
