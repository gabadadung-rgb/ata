-- Migrasi lokal 0018 (PR 3): status kunci publik pemulihan (tanpa kode polos
-- dan tanpa kunci privat), pengingat cadangan, serta log audit pemulihan
-- append-only berantai hash (`blake3`).

CREATE TABLE recovery_key_state (
  one INTEGER PRIMARY KEY CHECK (one = 1),
  recovery_pubkey_x25519 BLOB NOT NULL CHECK (length(recovery_pubkey_x25519) = 32),
  recovery_code_hash TEXT NOT NULL,
  failed_tries INTEGER NOT NULL DEFAULT 0 CHECK (failed_tries >= 0),
  locked_until_ms INTEGER NOT NULL DEFAULT 0,
  created_at_ms INTEGER NOT NULL,
  last_backup_at_ms INTEGER,
  needs_rotation INTEGER NOT NULL DEFAULT 0 CHECK (needs_rotation IN (0, 1))
);

CREATE TABLE recovery_audit_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  event_kind TEXT NOT NULL CHECK (event_kind IN ('rotate', 'backup_created', 'restore_ok', 'reset_ok', 'reset_fail', 'reset_locked')),
  note TEXT NOT NULL DEFAULT '',
  created_at_ms INTEGER NOT NULL,
  prev_hash BLOB NOT NULL CHECK (length(prev_hash) = 32),
  row_hash BLOB NOT NULL UNIQUE CHECK (length(row_hash) = 32)
);

CREATE TRIGGER trg_recovery_audit_no_update
BEFORE UPDATE ON recovery_audit_log
BEGIN
  SELECT RAISE(ABORT, 'recovery_audit_log bersifat append-only');
END;

CREATE TRIGGER trg_recovery_audit_no_delete
BEFORE DELETE ON recovery_audit_log
BEGIN
  SELECT RAISE(ABORT, 'recovery_audit_log bersifat append-only');
END;
