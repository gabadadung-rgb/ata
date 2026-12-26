-- Migrasi 0002: Peran aplikasi, peran penerbit outbox, dan pembatasan hak akses.
-- Acuan: docs/Rancangan_Ata_revisi.md bagian 10.1 dan ADR-0014.
--
-- Kata sandi peran sengaja tidak ditulis di migrasi; administrator mengatur
-- password lewat mekanisme rahasia / ALTER ROLE di lingkungan masing-masing.

DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'ata_app') THEN
    CREATE ROLE ata_app NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOLOGIN;
  END IF;
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'ata_outbox') THEN
    CREATE ROLE ata_outbox NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOLOGIN;
  END IF;
END $$;

-- Cabut hak bawaan dari PUBLIC pada skema public dan semua tabel.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA public FROM PUBLIC;

-- Beri hak memakai skema public saja (bukan CREATE).
GRANT USAGE ON SCHEMA public TO ata_app, ata_outbox;

-- Pastikan peran aplikasi dan outbox bersih sebelum pemberian hak eksplisit.
REVOKE ALL ON ALL TABLES IN SCHEMA public FROM ata_app, ata_outbox;

-- 1) Tabel buku besar: hanya boleh SELECT dan INSERT.
--    Tidak diberi hak UPDATE maupun DELETE untuk peran aplikasi.
GRANT SELECT, INSERT ON TABLE
  sale,
  sale_line,
  payment,
  payment_event,
  stock_movement,
  cash_movement,
  chain_checkpoint,
  command_log
TO ata_app;

-- 2) Tabel data referensi/operasional lain yang boleh SELECT, INSERT, dan UPDATE terbatas.
--    Sesuai bagian 10.1:
--    - price (menutup recorded_at)
--    - price_override (pencabutan)
--    - device
--    - stock_balance
--    - cash_session (tutup kasir)
--    - quarantined_command
--    - outbox (aplikasi hanya menulis kejadian baru dan membaca milik tenant-nya)
--    - data induk (tenant, store, app_user, role_assignment, product, product_barcode, payment_ref)
GRANT SELECT, INSERT ON TABLE
  tenant,
  store,
  device,
  app_user,
  role_assignment,
  product,
  product_barcode,
  price,
  price_override,
  quarantined_command,
  payment_ref,
  stock_balance,
  cash_session,
  outbox
TO ata_app;

GRANT UPDATE ON TABLE
  tenant,
  store,
  device,
  app_user,
  role_assignment,
  product,
  product_barcode,
  stock_balance,
  quarantined_command
TO ata_app;

-- UPDATE kolom spesifik sesuai maksud rancangan bagian 10.1.
GRANT UPDATE (recorded_at) ON TABLE price TO ata_app;
GRANT UPDATE (revoked_at, revoked_by) ON TABLE price_override TO ata_app;
GRANT UPDATE (closed_at, counted_cash, difference) ON TABLE cash_session TO ata_app;

-- 3) Peran penerbit outbox (ata_outbox):
--    Hanya boleh membaca tabel outbox dan menandai kolom published_at lintas semua tenant.
GRANT SELECT ON TABLE outbox TO ata_outbox;
GRANT UPDATE (published_at) ON TABLE outbox TO ata_outbox;

-- Kebijakan RLS khusus pada tabel outbox agar ata_outbox dapat membaca & menandai terkirim lintas tenant.
DROP POLICY IF EXISTS outbox_publisher_select ON outbox;
CREATE POLICY outbox_publisher_select ON outbox
  FOR SELECT
  TO ata_outbox
  USING (true);

DROP POLICY IF EXISTS outbox_publisher_update ON outbox;
CREATE POLICY outbox_publisher_update ON outbox
  FOR UPDATE
  TO ata_outbox
  USING (true)
  WITH CHECK (true);

-- Batasi kebijakan tenant_only pada tabel outbox agar hanya berlaku untuk non-ata_outbox (atau tetap aman karena kebijakan permissive).
-- Catatan: kebijakan tenant_only memakai current_setting('app.tenant_id')::uuid.
-- Di PostgreSQL, kebijakan RLS digabung dengan OR. Jika tidak dibatasi `TO`, evaluasi
-- ekspresi tenant_only saat ata_outbox berjalan tanpa app.tenant_id akan gagal.
-- Oleh karena itu, pada tabel outbox kita batasi kebijakan tenant_only ke peran selain ata_outbox
-- dengan `TO ata_app`.
DROP POLICY IF EXISTS tenant_only ON outbox;
CREATE POLICY tenant_only ON outbox
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);
