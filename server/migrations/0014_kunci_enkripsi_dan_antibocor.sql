-- Migrasi 0014: Kunci publik enkripsi server dan perluasan anti-bocor sync_change_log (4P.2 tahap 2).
-- Acuan: docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md,
-- docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md,
-- docs/adr/ADR-0042-enkripsi-antrean-offline-aws-lc-rs.md,
-- docs/adr/ADR-0043-kunci-format-v2-pembulatan-device-seq-dan-migrasi.md.
--
-- Catatan:
-- - Migrasi lama (0001-0013) tidak diubah.
-- - Kunci PRIVAT server TIDAK PERNAH disimpan di database ini; tabel ini hanya menyimpan
--   kunci publik beserta tanda tangan Ed25519 untuk dikirim ke perangkat kasir.
-- - RLS bersifat fail-closed: wajib set_config('app.tenant_id', ..., true).

-- 1) Perluas CHECK entity_type pada sync_change_log untuk menyertakan 'server_enc_key'.
ALTER TABLE sync_change_log
  DROP CONSTRAINT IF EXISTS sync_change_log_entity_type_check;
ALTER TABLE sync_change_log
  ADD CONSTRAINT sync_change_log_entity_type_check
  CHECK (entity_type IN ('product', 'barcode', 'price', 'user', 'role', 'server_enc_key'));

-- 2) Perluas CHECK anti-bocor payload pada sync_change_log (BUG-0007 + harga_setor + kunci privat)
--    di semua kedalaman objek maupun array (top-level dan bersarang).
ALTER TABLE sync_change_log
  DROP CONSTRAINT IF EXISTS sync_change_log_payload_check;
ALTER TABLE sync_change_log
  ADD CONSTRAINT sync_change_log_payload_check
  CHECK (
    jsonb_typeof(payload) = 'object'
    AND NOT (
      payload ?| ARRAY[
        'unit_cost',
        'avg_cost',
        'opening_unit_cost',
        'harga_setor',
        'consignment_cost',
        'supplier_cost',
        'private_key',
        'x25519_priv',
        'mlkem768_priv'
      ]
    )
    AND NOT jsonb_path_exists(
      payload,
      '$.** ? (@.type() == "object").keyvalue() ? (@.key == "unit_cost" || @.key == "avg_cost" || @.key == "opening_unit_cost" || @.key == "harga_setor" || @.key == "consignment_cost" || @.key == "supplier_cost" || @.key == "private_key" || @.key == "x25519_priv" || @.key == "mlkem768_priv")'
    )
  );

-- 3) Tabel kunci publik enkripsi server (tanpa kolom kunci privat).
CREATE TABLE server_encryption_key (
  tenant_id          uuid NOT NULL REFERENCES tenant,
  enc_key_id         uuid NOT NULL,
  alg_suite          integer NOT NULL CHECK (alg_suite IN (1, 2)),
  x25519_pub         bytea NOT NULL CHECK (octet_length(x25519_pub) = 32),
  mlkem768_pub       bytea NOT NULL CHECK (octet_length(mlkem768_pub) > 0),
  signature_ed25519  bytea NOT NULL CHECK (octet_length(signature_ed25519) = 64),
  status             text NOT NULL CHECK (status IN ('active', 'retired', 'purged')),
  created_at         timestamptz NOT NULL DEFAULT now(),
  retired_at         timestamptz,
  purged_at          timestamptz,
  PRIMARY KEY (tenant_id, enc_key_id),
  CHECK (
    (status = 'active' AND retired_at IS NULL AND purged_at IS NULL)
    OR (status = 'retired' AND retired_at IS NOT NULL AND purged_at IS NULL)
    OR (status = 'purged' AND retired_at IS NOT NULL AND purged_at IS NOT NULL)
  )
);

-- Paling banyak satu kunci aktif per tenant.
CREATE UNIQUE INDEX server_encryption_key_one_active
  ON server_encryption_key (tenant_id)
  WHERE status = 'active';

-- Trigger pengaman transisi status satu arah: active -> retired -> purged.
CREATE OR REPLACE FUNCTION server_encryption_key_status_guard()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
  IF NEW.tenant_id <> OLD.tenant_id
     OR NEW.enc_key_id <> OLD.enc_key_id
     OR NEW.alg_suite <> OLD.alg_suite
     OR NEW.x25519_pub <> OLD.x25519_pub
     OR NEW.mlkem768_pub <> OLD.mlkem768_pub
     OR NEW.signature_ed25519 <> OLD.signature_ed25519
     OR NEW.created_at <> OLD.created_at THEN
    RAISE EXCEPTION 'kolom identitas kunci enkripsi server tidak boleh diubah';
  END IF;

  IF OLD.status = 'active' AND NEW.status NOT IN ('active', 'retired') THEN
    RAISE EXCEPTION 'transisi status kunci enkripsi tidak sah: % -> %', OLD.status, NEW.status;
  END IF;
  IF OLD.status = 'retired' AND NEW.status NOT IN ('retired', 'purged') THEN
    RAISE EXCEPTION 'transisi status kunci enkripsi tidak sah: % -> %', OLD.status, NEW.status;
  END IF;
  IF OLD.status = 'purged' AND NEW.status <> 'purged' THEN
    RAISE EXCEPTION 'kunci enkripsi yang sudah purged tidak boleh diaktifkan kembali';
  END IF;

  RETURN NEW;
END;
$$;

CREATE TRIGGER trg_server_encryption_key_status_guard
  BEFORE UPDATE ON server_encryption_key
  FOR EACH ROW
  EXECUTE FUNCTION server_encryption_key_status_guard();

ALTER TABLE server_encryption_key ENABLE ROW LEVEL SECURITY;
ALTER TABLE server_encryption_key FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON server_encryption_key
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

-- Peran aplikasi tidak boleh DELETE/TRUNCATE atau mengubah isi kunci publik.
GRANT SELECT, INSERT ON TABLE server_encryption_key TO ata_app;
GRANT UPDATE (status, retired_at, purged_at) ON TABLE server_encryption_key TO ata_app;
