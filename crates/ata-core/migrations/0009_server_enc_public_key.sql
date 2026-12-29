-- Migrasi 9: Trust anchor Ed25519 (tidak boleh ditimpa) dan penyimpanan kunci publik server (4P.2 PR-2).
-- Acuan: docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md (subbagian 2.1, 3.2),
--        docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md (bagian 7),
--        docs/adr/ADR-0044-distribusi-kunci-publik-server-dan-tanda-tangan-v2.md.
--
-- Catatan:
-- - Migrasi lama (0001-0008) tidak diubah.
-- - Tabel server_enc_verify_key hanya boleh diisi SEKALI dan dilindungi trigger database
--   terhadap INSERT ulang (termasuk INSERT OR REPLACE), UPDATE, maupun DELETE.
-- - Tabel server_enc_public_key dan sync_staging_server_enc_key menyimpan tenant_id,
--   alg_suite, dan signature_ed25519 agar tanda tangan v2 dapat diverifikasi ulang.

CREATE TABLE server_enc_verify_key (
  one                INTEGER PRIMARY KEY CHECK (one = 1),
  tenant_id          BLOB NOT NULL CHECK (length(tenant_id) = 16),
  verify_key_ed25519 BLOB NOT NULL CHECK (length(verify_key_ed25519) = 32),
  installed_at_ms    INTEGER NOT NULL
) STRICT;

-- Larang menimpa trust anchor lewat INSERT kedua maupun INSERT OR REPLACE
-- (tetap bekerja meskipun PRAGMA recursive_triggers = OFF).
CREATE TRIGGER trg_server_enc_verify_key_only_once
BEFORE INSERT ON server_enc_verify_key
WHEN EXISTS (SELECT 1 FROM server_enc_verify_key)
BEGIN
  SELECT RAISE(ABORT, 'server_enc_verify_key sudah terpasang dan tidak boleh ditimpa');
END;

CREATE TRIGGER trg_server_enc_verify_key_no_update
BEFORE UPDATE ON server_enc_verify_key
BEGIN
  SELECT RAISE(ABORT, 'server_enc_verify_key tidak boleh diubah');
END;

CREATE TRIGGER trg_server_enc_verify_key_no_delete
BEFORE DELETE ON server_enc_verify_key
BEGIN
  SELECT RAISE(ABORT, 'server_enc_verify_key tidak boleh dihapus');
END;

CREATE TABLE server_enc_public_key (
  enc_key_id        BLOB PRIMARY KEY CHECK (length(enc_key_id) = 16),
  tenant_id         BLOB NOT NULL CHECK (length(tenant_id) = 16),
  alg_suite         INTEGER NOT NULL CHECK (alg_suite IN (1, 2)),
  x25519_pub        BLOB NOT NULL CHECK (length(x25519_pub) = 32),
  mlkem768_pub      BLOB NOT NULL CHECK (length(mlkem768_pub) > 0),
  signature_ed25519 BLOB NOT NULL CHECK (length(signature_ed25519) = 64),
  active            INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
) STRICT;

-- Paling banyak satu kunci publik enkripsi aktif di database HP lokal.
CREATE UNIQUE INDEX server_enc_public_key_one_active
  ON server_enc_public_key (active)
  WHERE active = 1;

CREATE TABLE sync_staging_server_enc_key (
  enc_key_id        BLOB PRIMARY KEY CHECK (length(enc_key_id) = 16),
  tenant_id         BLOB NOT NULL CHECK (length(tenant_id) = 16),
  alg_suite         INTEGER NOT NULL CHECK (alg_suite IN (1, 2)),
  x25519_pub        BLOB NOT NULL CHECK (length(x25519_pub) = 32),
  mlkem768_pub      BLOB NOT NULL CHECK (length(mlkem768_pub) > 0),
  signature_ed25519 BLOB NOT NULL CHECK (length(signature_ed25519) = 64),
  active            INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
) STRICT;
