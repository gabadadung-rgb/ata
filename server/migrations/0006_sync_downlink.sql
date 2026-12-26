-- Migrasi 0006: Mekanisme unduh data arah turun (pusat ke kasir / tugas 4.1).
-- Acuan: docs/Rancangan_Ata_teknis.md bagian 2.5, docs/rfc/RFC-0011-unduh-data-kasir.md,
-- dan docs/adr/ADR-0020-unduh-data-kasir.md.
--
-- Catatan:
-- - Migrasi lama (0001-0005) tidak diubah.
-- - Memakai Pilihan 1A: counter ter-serialisasi per tenant (sync_tenant_cursor)
--   dikunci FOR UPDATE agar tidak ada baris terlewat akibat transaksi commit terlambat.
-- - Memakai Pilihan 2A: backfill otomatis data induk yang sudah ada ke sync_change_log.
-- - Harga beli (unit_cost/avg_cost) DILARANG masuk ke sync_change_log (BUG-0007).
-- - RLS bersifat fail-closed (Pilihan A): wajib set_config('app.tenant_id', ..., true).

-- 1) Menyelaraskan penonaktifan produk dengan kolom product.active di SQLite lokal.
ALTER TABLE product
  ADD COLUMN IF NOT EXISTS active boolean NOT NULL DEFAULT true;

-- 2) Counter cursor berurutan per tenant (satu bigint tunggal per tenant).
CREATE TABLE sync_tenant_cursor (
  tenant_id uuid PRIMARY KEY REFERENCES tenant,
  last_seq  bigint NOT NULL DEFAULT 0 CHECK (last_seq >= 0)
);

ALTER TABLE sync_tenant_cursor ENABLE ROW LEVEL SECURITY;
ALTER TABLE sync_tenant_cursor FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON sync_tenant_cursor
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

GRANT SELECT, INSERT ON TABLE sync_tenant_cursor TO ata_app;
GRANT UPDATE (last_seq) ON TABLE sync_tenant_cursor TO ata_app;

-- 3) Log perubahan arah turun (append-only, hanya data aman kasir).
CREATE TABLE sync_change_log (
  tenant_id   uuid NOT NULL REFERENCES tenant,
  change_seq  bigint NOT NULL CHECK (change_seq > 0),
  store_id    uuid,  -- NULL = berlaku untuk semua toko tenant ini
  entity_type text NOT NULL CHECK (entity_type IN ('product', 'barcode', 'price', 'user', 'role')),
  operation   text NOT NULL CHECK (operation IN ('upsert', 'delete')),
  entity_key  text NOT NULL,
  payload     jsonb NOT NULL CHECK (
    jsonb_typeof(payload) = 'object'
    AND NOT (payload ?| ARRAY['unit_cost', 'avg_cost', 'opening_unit_cost'])
  ),
  created_at  timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, change_seq),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store
);

CREATE INDEX sync_change_log_store_seq
  ON sync_change_log (tenant_id, store_id, change_seq);

ALTER TABLE sync_change_log ENABLE ROW LEVEL SECURITY;
ALTER TABLE sync_change_log FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON sync_change_log
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

-- Peran aplikasi hanya boleh membaca dan menambah log perubahan (tanpa UPDATE/DELETE).
GRANT SELECT, INSERT ON TABLE sync_change_log TO ata_app;

-- 4) Backfill awal data induk eksisting per tenant (Pilihan 2A).
--    Berjalan aman baik pada database kosong maupun database yang sudah berisi data.
DO $$
DECLARE
  r_tenant record;
  v_seq bigint;
  r_prod record;
  r_bc record;
  r_pr record;
  r_usr record;
  r_role record;
BEGIN
  FOR r_tenant IN SELECT tenant_id FROM tenant ORDER BY tenant_id LOOP
    INSERT INTO sync_tenant_cursor (tenant_id, last_seq)
    VALUES (r_tenant.tenant_id, 0)
    ON CONFLICT (tenant_id) DO NOTHING;

    SELECT last_seq INTO v_seq
    FROM sync_tenant_cursor
    WHERE tenant_id = r_tenant.tenant_id
    FOR UPDATE;

    -- Backfill hanya jika tenant belum punya log perubahan sama sekali.
    IF v_seq = 0 AND NOT EXISTS (
      SELECT 1 FROM sync_change_log WHERE tenant_id = r_tenant.tenant_id LIMIT 1
    ) THEN
      FOR r_prod IN
        SELECT product_id, sku, name, active
        FROM product
        WHERE tenant_id = r_tenant.tenant_id
        ORDER BY product_id
      LOOP
        v_seq := v_seq + 1;
        INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload)
        VALUES (
          r_tenant.tenant_id,
          v_seq,
          NULL,
          'product',
          'upsert',
          r_prod.product_id::text,
          jsonb_build_object(
            'product_id', r_prod.product_id::text,
            'sku', r_prod.sku,
            'name', r_prod.name,
            'active', r_prod.active
          )
        );
      END LOOP;

      FOR r_bc IN
        SELECT code, product_id
        FROM product_barcode
        WHERE tenant_id = r_tenant.tenant_id
        ORDER BY code
      LOOP
        v_seq := v_seq + 1;
        INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload)
        VALUES (
          r_tenant.tenant_id,
          v_seq,
          NULL,
          'barcode',
          'upsert',
          r_bc.code,
          jsonb_build_object(
            'code', r_bc.code,
            'product_id', r_bc.product_id::text
          )
        );
      END LOOP;

      FOR r_pr IN
        SELECT store_id, product_id, valid_at, amount
        FROM price
        WHERE tenant_id = r_tenant.tenant_id
          AND upper_inf(recorded_at)
        ORDER BY store_id, product_id, lower(valid_at)
      LOOP
        v_seq := v_seq + 1;
        INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload)
        VALUES (
          r_tenant.tenant_id,
          v_seq,
          r_pr.store_id,
          'price',
          'upsert',
          r_pr.store_id::text || ':' || r_pr.product_id::text || ':' || (floor(extract(epoch from lower(r_pr.valid_at)) * 1000))::bigint::text,
          jsonb_build_object(
            'product_id', r_pr.product_id::text,
            'valid_from_ms', (floor(extract(epoch from lower(r_pr.valid_at)) * 1000))::bigint,
            'valid_to_ms', CASE WHEN upper(r_pr.valid_at) IS NOT NULL AND NOT upper_inf(r_pr.valid_at)
                                THEN (floor(extract(epoch from upper(r_pr.valid_at)) * 1000))::bigint
                                ELSE NULL
                           END,
            'amount_rp', r_pr.amount
          )
        );
      END LOOP;

      FOR r_usr IN
        SELECT user_id, name, pin_hash, active
        FROM app_user
        WHERE tenant_id = r_tenant.tenant_id
        ORDER BY user_id
      LOOP
        v_seq := v_seq + 1;
        INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload)
        VALUES (
          r_tenant.tenant_id,
          v_seq,
          NULL,
          'user',
          'upsert',
          r_usr.user_id::text,
          jsonb_build_object(
            'user_id', r_usr.user_id::text,
            'name', r_usr.name,
            'pin_hash', COALESCE(r_usr.pin_hash, ''),
            'active', r_usr.active
          )
        );
      END LOOP;

      FOR r_role IN
        SELECT user_id, role, store_id
        FROM role_assignment
        WHERE tenant_id = r_tenant.tenant_id
        ORDER BY user_id, role, store_id NULLS FIRST
      LOOP
        v_seq := v_seq + 1;
        INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload)
        VALUES (
          r_tenant.tenant_id,
          v_seq,
          r_role.store_id,
          'role',
          'upsert',
          r_role.user_id::text || ':' || r_role.role || ':' || COALESCE(r_role.store_id::text, ''),
          jsonb_build_object(
            'user_id', r_role.user_id::text,
            'role', r_role.role,
            'store_id', CASE WHEN r_role.store_id IS NOT NULL THEN r_role.store_id::text ELSE '' END
          )
        );
      END LOOP;

      UPDATE sync_tenant_cursor
      SET last_seq = v_seq
      WHERE tenant_id = r_tenant.tenant_id;
    END IF;
  END LOOP;
END $$;
