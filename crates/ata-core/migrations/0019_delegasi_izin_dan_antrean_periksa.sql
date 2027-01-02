-- Migrasi lokal 0019 (PR 4): delegasi izin per karyawan (awalnya mati),
-- log pemberian/pencabutan append-only berantai hash (`blake3`), dan
-- daftar "menunggu diperiksa" untuk owner.

CREATE TABLE employee_permission_state (
  user_id BLOB NOT NULL,
  permission_key TEXT NOT NULL CHECK (permission_key IN ('tambah_barang', 'isi_harga_beli', 'ubah_harga')),
  enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
  updated_at_ms INTEGER NOT NULL,
  updated_by_owner_id BLOB NOT NULL,
  PRIMARY KEY (user_id, permission_key),
  FOREIGN KEY (user_id) REFERENCES app_user(user_id)
);

CREATE TABLE employee_permission_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id BLOB NOT NULL,
  permission_key TEXT NOT NULL CHECK (permission_key IN ('tambah_barang', 'isi_harga_beli', 'ubah_harga')),
  event_kind TEXT NOT NULL CHECK (event_kind IN ('grant', 'revoke')),
  note TEXT NOT NULL DEFAULT '',
  granted_by_owner_id BLOB NOT NULL,
  created_at_ms INTEGER NOT NULL,
  prev_hash BLOB NOT NULL CHECK (length(prev_hash) = 32),
  row_hash BLOB NOT NULL UNIQUE CHECK (length(row_hash) = 32),
  FOREIGN KEY (user_id) REFERENCES app_user(user_id)
);

CREATE TRIGGER trg_emp_perm_log_no_update
BEFORE UPDATE ON employee_permission_log
BEGIN
  SELECT RAISE(ABORT, 'employee_permission_log bersifat append-only');
END;

CREATE TRIGGER trg_emp_perm_log_no_delete
BEFORE DELETE ON employee_permission_log
BEGIN
  SELECT RAISE(ABORT, 'employee_permission_log bersifat append-only');
END;

CREATE TABLE owner_review_queue (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  actor_user_id BLOB NOT NULL,
  action_kind TEXT NOT NULL CHECK (action_kind IN ('tambah_barang', 'isi_harga_beli', 'ubah_harga')),
  target_id BLOB,
  summary TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected')),
  created_at_ms INTEGER NOT NULL,
  reviewed_at_ms INTEGER,
  reviewed_by_owner_id BLOB,
  FOREIGN KEY (actor_user_id) REFERENCES app_user(user_id)
);
