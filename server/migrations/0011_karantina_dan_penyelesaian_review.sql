-- Migrasi 0011: Audit tombstone karantina, tindak lanjut uang append-only,
-- dan penyelesaian session_review_flag (tugas 4.4).
-- Acuan: docs/Rancangan_Ata_revisi.md bagian 6 dan 10.1, docs/ROADMAP.md tugas 4.4,
-- dan docs/BUG.md (BUG-0013, BUG-0014).
--
-- Catatan:
-- - Migrasi lama (0001-0010) tidak diubah.
-- - Byte asli (payload) dan alasan awal (reason) pada quarantined_command tidak
--   pernah diubah atau dihapus.
-- - Saat operator melewati satu perintah rusak (tombstone), wajib mencatat:
--   pelaksana tim Ata (executed_by_operator), penyetuju toko (skipped_by),
--   alasan melewati (skip_reason), catatan persetujuan (approval_note: kapan
--   dan lewat apa owner/manager menyetujui), serta penanda rantai putus (chain_broken).
-- - Tabel quarantine_financial_followup dan session_review_resolution bersifat
--   append-only (ata_app hanya SELECT dan INSERT) dengan RLS FORCE fail-closed.

-- 1) Tambah kolom audit tombstone pada quarantined_command.
ALTER TABLE quarantined_command
  ADD COLUMN executed_by_operator text,
  ADD COLUMN skip_reason          text,
  ADD COLUMN approval_note        text,
  ADD COLUMN chain_broken         boolean NOT NULL DEFAULT false;

ALTER TABLE quarantined_command
  ADD CONSTRAINT quarantined_command_skip_audit_check CHECK (
    (
      skipped_at IS NULL
      AND skipped_by IS NULL
      AND executed_by_operator IS NULL
      AND skip_reason IS NULL
      AND approval_note IS NULL
      AND chain_broken = false
    )
    OR (
      skipped_at IS NOT NULL
      AND skipped_by IS NOT NULL
      AND length(trim(executed_by_operator)) > 0
      AND length(trim(skip_reason)) > 0
      AND length(trim(approval_note)) > 0
    )
  );

-- Trigger pengaman: isi asli karantina tidak boleh diubah, dan baris yang sudah
-- dilewati (skipped_at IS NOT NULL) tidak boleh diubah lagi oleh UPDATE kedua.
CREATE OR REPLACE FUNCTION ata_guard_quarantined_command_update()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
  IF OLD.skipped_at IS NOT NULL THEN
    RAISE EXCEPTION 'baris quarantined_command yang sudah dilewati tidak boleh diubah lagi'
      USING ERRCODE = '22023';
  END IF;

  IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id
     OR NEW.device_id IS DISTINCT FROM OLD.device_id
     OR NEW.device_seq IS DISTINCT FROM OLD.device_seq
     OR NEW.payload IS DISTINCT FROM OLD.payload
     OR NEW.declared_hash IS DISTINCT FROM OLD.declared_hash
     OR NEW.reason IS DISTINCT FROM OLD.reason THEN
    RAISE EXCEPTION 'isi asli quarantined_command tidak boleh diubah'
      USING ERRCODE = '22023';
  END IF;

  RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_guard_quarantined_command_update ON quarantined_command;
CREATE TRIGGER trg_guard_quarantined_command_update
  BEFORE UPDATE ON quarantined_command
  FOR EACH ROW
  EXECUTE FUNCTION ata_guard_quarantined_command_update();

-- 2) Tabel append-only riwayat tindak lanjut uang dari perintah karantina.
CREATE TABLE quarantine_financial_followup (
  followup_id          uuid        NOT NULL,
  tenant_id            uuid        NOT NULL,
  device_id            uuid        NOT NULL,
  device_seq           bigint      NOT NULL CHECK (device_seq >= 1),
  status               text        NOT NULL CHECK (status IN (
    'menunggu_rekonsiliasi',
    'dicatat_ulang_manual',
    'tidak_berdampak_uang',
    'dibatalkan_pelanggan'
  )),
  amount_rupiah        bigint,
  note                 text        NOT NULL CHECK (length(trim(note)) > 0),
  recorded_by_operator text        NOT NULL CHECK (length(trim(recorded_by_operator)) > 0),
  approved_by          uuid        NOT NULL,
  approval_note        text        NOT NULL CHECK (length(trim(approval_note)) > 0),
  recorded_at          timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, followup_id),
  FOREIGN KEY (tenant_id, device_id, device_seq) REFERENCES quarantined_command,
  FOREIGN KEY (tenant_id, approved_by) REFERENCES app_user
);

CREATE INDEX ON quarantine_financial_followup (tenant_id, device_id, device_seq, recorded_at);

ALTER TABLE quarantine_financial_followup ENABLE ROW LEVEL SECURITY;
ALTER TABLE quarantine_financial_followup FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON quarantine_financial_followup
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

REVOKE ALL ON TABLE quarantine_financial_followup FROM PUBLIC;
GRANT SELECT, INSERT ON TABLE quarantine_financial_followup TO ata_app;

-- 3) Tabel append-only penyelesaian tanda periksa session_review_flag (BUG-0014).
--    Tabel asli session_review_flag tetap utuh tanpa UPDATE/DELETE.
CREATE TABLE session_review_resolution (
  tenant_id            uuid        NOT NULL,
  device_id            uuid        NOT NULL,
  device_seq           bigint      NOT NULL CHECK (device_seq >= 1),
  executed_by_operator text        NOT NULL CHECK (length(trim(executed_by_operator)) > 0),
  approved_by          uuid        NOT NULL,
  approval_note        text        NOT NULL CHECK (length(trim(approval_note)) > 0),
  resolution_note      text        NOT NULL CHECK (length(trim(resolution_note)) > 0),
  resolved_at          timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, device_id, device_seq),
  FOREIGN KEY (tenant_id, device_id, device_seq) REFERENCES session_review_flag,
  FOREIGN KEY (tenant_id, approved_by) REFERENCES app_user
);

CREATE INDEX ON session_review_resolution (tenant_id, resolved_at);

ALTER TABLE session_review_resolution ENABLE ROW LEVEL SECURITY;
ALTER TABLE session_review_resolution FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON session_review_resolution
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

REVOKE ALL ON TABLE session_review_resolution FROM PUBLIC;
GRANT SELECT, INSERT ON TABLE session_review_resolution TO ata_app;
