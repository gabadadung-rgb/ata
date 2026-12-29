-- Migrasi 0013: Antrean retry dan periksa jurnal otomatis (`4B.2a`, `ADR-0040`).
--
-- Keputusan pemilik:
-- 1. `journal_retry_queue` boleh diperbarui statusnya oleh `ata_app` (tanpa DELETE/TRUNCATE).
-- 2. `journal_retry_attempt` bersifat append-only (riwayat setiap percobaan tetap dicatat).
-- 3. Kedua tabel wajib memakai RLS fail-closed per `tenant_id`.

CREATE TABLE journal_retry_queue (
  tenant_id     uuid NOT NULL REFERENCES tenant,
  event_id      uuid NOT NULL,
  event_type    text NOT NULL,
  state         text NOT NULL CHECK (state IN ('pending_retry', 'needs_review', 'resolved')),
  attempts      int  NOT NULL DEFAULT 0 CHECK (attempts >= 0),
  next_retry_at timestamptz NOT NULL DEFAULT now(),
  last_error    text,
  updated_at    timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, event_id)
);

CREATE INDEX journal_retry_queue_due_idx
  ON journal_retry_queue (state, next_retry_at)
  WHERE state = 'pending_retry';

CREATE TABLE journal_retry_attempt (
  tenant_id     uuid NOT NULL REFERENCES tenant,
  attempt_id    uuid NOT NULL DEFAULT uuidv7(),
  event_id      uuid NOT NULL,
  attempt_no    int  NOT NULL CHECK (attempt_no >= 1),
  outcome       text NOT NULL CHECK (outcome IN ('succeeded', 'retry_scheduled', 'needs_review', 'skipped')),
  error_message text,
  recorded_at   timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, attempt_id),
  UNIQUE (tenant_id, event_id, attempt_no)
);

CREATE INDEX journal_retry_attempt_event_idx
  ON journal_retry_attempt (tenant_id, event_id, attempt_no);

CREATE TRIGGER journal_retry_attempt_frozen
  BEFORE UPDATE OR DELETE ON journal_retry_attempt
  FOR EACH ROW EXECUTE FUNCTION no_change();

-- RLS fail-closed untuk kedua tabel.
ALTER TABLE journal_retry_queue ENABLE ROW LEVEL SECURITY;
ALTER TABLE journal_retry_queue FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON journal_retry_queue
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

ALTER TABLE journal_retry_attempt ENABLE ROW LEVEL SECURITY;
ALTER TABLE journal_retry_attempt FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON journal_retry_attempt
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

-- Hak akses peran aplikasi (`ata_app`):
-- - `journal_retry_queue`: boleh SELECT, INSERT, UPDATE (tidak boleh DELETE/TRUNCATE).
-- - `journal_retry_attempt`: hanya SELECT, INSERT (append-only).
REVOKE ALL ON TABLE journal_retry_queue, journal_retry_attempt FROM PUBLIC, ata_outbox;
GRANT SELECT, INSERT, UPDATE ON TABLE journal_retry_queue TO ata_app;
GRANT SELECT, INSERT ON TABLE journal_retry_attempt TO ata_app;
