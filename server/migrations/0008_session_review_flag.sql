-- Migrasi 0008: Tabel tanda periksa sesi kasir (BUG-0014, Keputusan 1A & 2B).
-- Acuan: docs/Rancangan_Ata_revisi.md bagian 5, 7, 10.1, dan docs/BUG.md (BUG-0014).
--
-- Catatan:
-- - Migrasi lama (0001-0007) tidak diubah.
-- - Mencatat penjualan atau kas masuk/keluar yang diterima setelah sesi kasir
--   sudah ditutup (closed_at IS NOT NULL), agar transaksi sah tidak hilang dan
--   dapat diperiksa manusia.
-- - Tidak boleh diubah atau dihapus oleh aplikasi (ata_app hanya SELECT dan INSERT).
-- - PRIMARY KEY (tenant_id, device_id, device_seq) mencegah tanda ganda saat
--   kiriman ulang maupun pengulangan.
-- - RLS bersifat fail-closed (Pilihan A): wajib set_config('app.tenant_id', ..., true).

CREATE TABLE session_review_flag (
  tenant_id         uuid        NOT NULL,
  device_id         uuid        NOT NULL,
  device_seq        bigint      NOT NULL CHECK (device_seq >= 1),
  session_id        uuid        NOT NULL,
  sale_id           uuid,
  movement_id       uuid,
  business_date     date        NOT NULL,
  amount            bigint      NOT NULL,
  reason            text        NOT NULL CHECK (length(trim(reason)) > 0),
  session_closed_at timestamptz NOT NULL,
  received_at       timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, device_id, device_seq),
  CHECK ((sale_id IS NOT NULL) <> (movement_id IS NOT NULL)),
  FOREIGN KEY (tenant_id, device_id) REFERENCES device,
  FOREIGN KEY (tenant_id, session_id) REFERENCES cash_session
);

CREATE INDEX ON session_review_flag (tenant_id, session_id);
CREATE INDEX ON session_review_flag (tenant_id, business_date);
CREATE UNIQUE INDEX ON session_review_flag (tenant_id, sale_id)
  WHERE sale_id IS NOT NULL;
CREATE UNIQUE INDEX ON session_review_flag (tenant_id, movement_id)
  WHERE movement_id IS NOT NULL;

-- RLS fail-closed mengikuti ADR-0014 (Pilihan A).
ALTER TABLE session_review_flag ENABLE ROW LEVEL SECURITY;
ALTER TABLE session_review_flag FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON session_review_flag
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

-- Hak akses minimum untuk peran aplikasi: hanya SELECT dan INSERT (tanpa UPDATE/DELETE).
REVOKE ALL ON TABLE session_review_flag FROM PUBLIC;
GRANT SELECT, INSERT ON TABLE session_review_flag TO ata_app;
