-- Migrasi 0016 (4C.1 PR-4a): tambah kolom `allow_fraction` pada `product_unit`.
-- Nilai bawaan `false` = satuan bijian/utuh (tidak boleh pecahan atau beli per nominal).
-- Nilai `true` = satuan timbangan/curah (boleh pecahan dan beli per nominal).
--
-- Migrasi lama 0015 tidak diubah.

ALTER TABLE product_unit
  ADD COLUMN allow_fraction boolean NOT NULL DEFAULT false;

-- Tanda periksa append-only untuk pemilik saat PRODUCT_CREATE mengalami bentrok SKU/barcode.
CREATE TABLE product_review_flag (
  tenant_id        uuid NOT NULL,
  flag_id          uuid NOT NULL DEFAULT uuidv7(),
  product_id       uuid NOT NULL,
  reason           text NOT NULL CHECK (btrim(reason) <> ''),
  original_sku     text,
  conflict_barcode text,
  created_at       timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, flag_id),
  FOREIGN KEY (tenant_id, product_id) REFERENCES product (tenant_id, product_id)
);

CREATE INDEX ON product_review_flag (tenant_id, product_id);

ALTER TABLE product_review_flag ENABLE ROW LEVEL SECURITY;
ALTER TABLE product_review_flag FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON product_review_flag
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

REVOKE ALL ON TABLE product_review_flag FROM PUBLIC;
GRANT SELECT, INSERT ON TABLE product_review_flag TO ata_app;
