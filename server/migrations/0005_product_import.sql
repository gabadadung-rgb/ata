-- Migrasi 0005: Tabel pelacak impor stok awal (bagian 4.4 / tugas 3.4).
-- Acuan: docs/Rancangan_Ata_revisi.md bagian 4.4, docs/Rancangan_Ata_akuntansi.md
-- bagian 4 dan 7, ADR-0014, dan ADR-0019.
--
-- Catatan:
-- - Migrasi lama (0001-0004) tidak diubah.
-- - Tabel ini menjamin impor ulang CSV tidak pernah menggandakan stok awal
--   untuk pasangan (tenant_id, store_id, product_id).
-- - Kolom unit_cost adalah data internal akuntansi dan TIDAK PERNAH dikirim
--   ke perangkat kasir.
-- - RLS bersifat fail-closed (Pilihan A): wajib set_config('app.tenant_id', ..., true).

CREATE TABLE opening_stock_import (
  tenant_id     uuid NOT NULL,
  store_id      uuid NOT NULL,
  product_id    uuid NOT NULL,
  business_date date NOT NULL,
  movement_id   uuid NOT NULL,
  source_id     uuid NOT NULL,
  qty           numeric(18,3) NOT NULL CHECK (qty > 0),
  unit_cost     numeric(18,4) CHECK (unit_cost IS NULL OR unit_cost >= 0),
  imported_by   uuid NOT NULL,
  imported_at   timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, store_id, product_id),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, product_id) REFERENCES product,
  FOREIGN KEY (tenant_id, imported_by) REFERENCES app_user
);

-- RLS fail-closed mengikuti ADR-0014 (Pilihan A).
ALTER TABLE opening_stock_import ENABLE ROW LEVEL SECURITY;
ALTER TABLE opening_stock_import FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON opening_stock_import
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

-- Hak akses minimum untuk peran aplikasi: hanya SELECT dan INSERT (tanpa UPDATE/DELETE).
GRANT SELECT, INSERT ON TABLE opening_stock_import TO ata_app;
