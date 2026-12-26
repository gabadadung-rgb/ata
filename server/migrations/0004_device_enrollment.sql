-- Migrasi 0004: Tabel kode pendaftaran perangkat sekali pakai (bagian 4.3).
-- Acuan: docs/Rancangan_Ata_revisi.md bagian 4.3, 6, 10, 10.1, 13.1-13.3, dan ADR-0017.
--
-- Catatan:
-- - Migrasi lama (0001-0003) tidak diubah.
-- - Teks asli kode daftar TIDAK disimpan; hanya hash BLAKE3 32 byte berdomain.
-- - RLS bersifat fail-closed (Pilihan A): wajib SET LOCAL app.tenant_id di awal transaksi.

CREATE TABLE device_enrollment_code (
  tenant_id         uuid NOT NULL,
  code_id           uuid NOT NULL DEFAULT uuidv7(),
  store_id          uuid NOT NULL,
  device_code       text NOT NULL CHECK (length(btrim(device_code)) > 0),
  code_hash         bytea NOT NULL CHECK (octet_length(code_hash) = 32),
  expires_at        timestamptz NOT NULL,
  created_by        uuid NOT NULL,
  created_at        timestamptz NOT NULL DEFAULT now(),
  used_at           timestamptz,
  used_by_device_id uuid,
  revoked_at        timestamptz,
  revoked_by        uuid,
  PRIMARY KEY (tenant_id, code_id),
  UNIQUE (tenant_id, code_hash),
  CHECK (expires_at > created_at),
  CHECK ((used_at IS NULL) = (used_by_device_id IS NULL)),
  CHECK ((revoked_at IS NULL) = (revoked_by IS NULL)),
  CHECK (used_at IS NULL OR revoked_at IS NULL),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, created_by) REFERENCES app_user,
  FOREIGN KEY (tenant_id, used_by_device_id) REFERENCES device,
  FOREIGN KEY (tenant_id, revoked_by) REFERENCES app_user
);

-- Mencegah dua kode aktif memesan device_code yang sama pada toko yang sama.
CREATE UNIQUE INDEX device_enrollment_code_active_device_code_idx
  ON device_enrollment_code (tenant_id, store_id, device_code)
  WHERE used_at IS NULL AND revoked_at IS NULL;

-- Mencegah satu kunci publik dipakai dua perangkat berbeda dalam satu tenant.
CREATE UNIQUE INDEX device_tenant_public_key_idx
  ON device (tenant_id, public_key);

-- RLS fail-closed mengikuti ADR-0014 (Pilihan A).
ALTER TABLE device_enrollment_code ENABLE ROW LEVEL SECURITY;
ALTER TABLE device_enrollment_code FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON device_enrollment_code
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

-- Hak akses minimum untuk peran aplikasi (tanpa DELETE dan tanpa mengubah hash/kedaluwarsa).
GRANT SELECT, INSERT ON TABLE device_enrollment_code TO ata_app;
GRANT UPDATE (used_at, used_by_device_id, revoked_at, revoked_by)
  ON TABLE device_enrollment_code TO ata_app;
