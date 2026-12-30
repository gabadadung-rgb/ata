-- Migrasi 0015 (4C.1 PR-1): master barang, satuan bertingkat/curah, lokasi rak,
-- pengingat kedaluwarsa, batas susut bawaan toko, dan pengaturan struk.
--
-- Aturan keamanan:
-- - Tidak ada kolom `harga_beli` atau `harga_setor` pada tabel yang aman-kasir.
-- - Seluruh tabel baru memakai RLS fail-closed untuk peran `ata_app`.
-- - Seluruh nilai uang memakai BIGINT (rupiah bulat) dan jumlah/konversi memakai
--   BIGINT perseribu (milli). Tidak memakai float.

-- 1) Perluas CHECK entity_type pada sync_change_log untuk menyertakan 'product_unit' dan 'store_setting'.
ALTER TABLE sync_change_log
  DROP CONSTRAINT IF EXISTS sync_change_log_entity_type_check;
ALTER TABLE sync_change_log
  ADD CONSTRAINT sync_change_log_entity_type_check
  CHECK (
    entity_type IN (
      'product',
      'barcode',
      'price',
      'user',
      'role',
      'server_enc_key',
      'product_unit',
      'store_setting'
    )
  );

-- 2) Kolom baru pada tabel `product` (semua punya DEFAULT aman untuk data lama).
ALTER TABLE product
  ADD COLUMN ownership_kind text NOT NULL DEFAULT 'milik_sendiri'
    CHECK (ownership_kind IN ('milik_sendiri', 'titipan')),
  ADD COLUMN primary_location text NOT NULL DEFAULT '',
  ADD COLUMN backup_location text NOT NULL DEFAULT '',
  ADD COLUMN track_expiry boolean NOT NULL DEFAULT false,
  ADD COLUMN expiry_alert_days integer NOT NULL DEFAULT 30
    CHECK (expiry_alert_days >= 0 AND expiry_alert_days <= 3650),
  ADD COLUMN max_shrink_bps integer
    CHECK (max_shrink_bps IS NULL OR (max_shrink_bps >= 0 AND max_shrink_bps <= 10000)),
  ADD COLUMN min_stock_milli bigint NOT NULL DEFAULT 0
    CHECK (min_stock_milli >= 0);

-- 3) Tabel `product_unit`: mendukung jual per biji, berat, atau beberapa ukuran dus
--    per barang (mis. 6, 12, 24, 48 atau lebih) tanpa menyimpan harga beli/setor.
CREATE TABLE product_unit (
  tenant_id        uuid NOT NULL,
  unit_id          uuid NOT NULL DEFAULT uuidv7(),
  product_id       uuid NOT NULL,
  unit_name        text NOT NULL CHECK (btrim(unit_name) <> ''),
  conversion_milli bigint NOT NULL CHECK (conversion_milli > 0),
  barcode          text,
  sell_price_rp    bigint CHECK (sell_price_rp IS NULL OR sell_price_rp >= 0),
  is_base          boolean NOT NULL DEFAULT false,
  active           boolean NOT NULL DEFAULT true,
  PRIMARY KEY (tenant_id, unit_id),
  FOREIGN KEY (tenant_id, product_id) REFERENCES product (tenant_id, product_id),
  CHECK (barcode IS NULL OR btrim(barcode) <> ''),
  CHECK (NOT is_base OR conversion_milli = 1000)
);

CREATE INDEX product_unit_by_product
  ON product_unit (tenant_id, product_id)
  WHERE active = true;

-- Hanya boleh ada satu satuan dasar aktif per barang.
CREATE UNIQUE INDEX product_unit_one_active_base
  ON product_unit (tenant_id, product_id)
  WHERE is_base = true AND active = true;

-- Barcode unik hanya untuk satuan aktif per tenant.
CREATE UNIQUE INDEX product_unit_unique_active_barcode
  ON product_unit (tenant_id, barcode)
  WHERE barcode IS NOT NULL AND active = true;

ALTER TABLE product_unit ENABLE ROW LEVEL SECURITY;
ALTER TABLE product_unit FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON product_unit
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

GRANT SELECT, INSERT, UPDATE ON TABLE product_unit TO ata_app;

-- 4) Trigger lintas tabel: cegah barcode yang sama dalam satu tenant antara
--    `product_barcode` dan `product_unit` aktif untuk barang berbeda ATAU satuan
--    bukan dasar (is_base = false) walaupun barangnya sama.
--    Barcode yang sama hanya boleh untuk satuan dasar (is_base = true) pada barang yang sama.
--    Memakai pg_advisory_xact_lock per (tenant_id, barcode) agar aman dari race condition.
CREATE OR REPLACE FUNCTION cek_barcode_lintas_tabel_product_unit()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
  IF NEW.active IS TRUE AND NEW.barcode IS NOT NULL THEN
    PERFORM pg_advisory_xact_lock(
      hashtextextended(NEW.tenant_id::text || ':' || NEW.barcode, 0)
    );
    IF EXISTS (
      SELECT 1
      FROM product_barcode pb
      WHERE pb.tenant_id = NEW.tenant_id
        AND pb.code = NEW.barcode
        AND (pb.product_id <> NEW.product_id OR NEW.is_base IS FALSE)
    ) THEN
      RAISE EXCEPTION
        'Barcode % bentrok dengan product_barcode (hanya boleh sama untuk satuan dasar barang yang sama)',
        NEW.barcode
        USING ERRCODE = '23505';
    END IF;
  END IF;
  RETURN NEW;
END;
$$;

CREATE TRIGGER trg_product_unit_cek_barcode_lintas_tabel
  BEFORE INSERT OR UPDATE OF tenant_id, product_id, barcode, active, is_base ON product_unit
  FOR EACH ROW
  EXECUTE FUNCTION cek_barcode_lintas_tabel_product_unit();

CREATE OR REPLACE FUNCTION cek_barcode_lintas_tabel_product_barcode()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
  PERFORM pg_advisory_xact_lock(
    hashtextextended(NEW.tenant_id::text || ':' || NEW.code, 0)
  );
  IF EXISTS (
    SELECT 1
    FROM product_unit pu
    WHERE pu.tenant_id = NEW.tenant_id
      AND pu.barcode = NEW.code
      AND pu.active IS TRUE
      AND (pu.product_id <> NEW.product_id OR pu.is_base IS FALSE)
  ) THEN
    RAISE EXCEPTION
      'Barcode % bentrok dengan product_unit aktif (hanya boleh sama untuk satuan dasar barang yang sama)',
      NEW.code
      USING ERRCODE = '23505';
  END IF;
  RETURN NEW;
END;
$$;

CREATE TRIGGER trg_product_barcode_cek_barcode_lintas_tabel
  BEFORE INSERT OR UPDATE OF tenant_id, code, product_id ON product_barcode
  FOR EACH ROW
  EXECUTE FUNCTION cek_barcode_lintas_tabel_product_barcode();

-- 5) Tabel `store_setting`: pengaturan per toko yang disinkronkan ke HP.
--    Keputusan pemilik: batas susut bawaan toko = 100 bps (1%), mode struk bawaan = 'tanya'.
CREATE TABLE store_setting (
  tenant_id              uuid NOT NULL,
  store_id               uuid NOT NULL,
  default_max_shrink_bps integer NOT NULL DEFAULT 100
    CHECK (default_max_shrink_bps >= 0 AND default_max_shrink_bps <= 10000),
  receipt_print_mode     text NOT NULL DEFAULT 'tanya'
    CHECK (receipt_print_mode IN ('otomatis', 'tanya', 'diminta')),
  PRIMARY KEY (tenant_id, store_id),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store (tenant_id, store_id)
);

ALTER TABLE store_setting ENABLE ROW LEVEL SECURITY;
ALTER TABLE store_setting FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON store_setting
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

GRANT SELECT, INSERT, UPDATE ON TABLE store_setting TO ata_app;

-- Pastikan migrasi 0015 dijalankan oleh peran superuser atau BYPASSRLS
-- agar backfill store_setting mencakup seluruh tenant (karena FORCE RLS aktif).
DO $$
DECLARE
  v_bisa_bypass boolean;
BEGIN
  SELECT (rolsuper OR rolbypassrls)
    INTO v_bisa_bypass
    FROM pg_roles
   WHERE rolname = current_user;

  IF NOT COALESCE(v_bisa_bypass, false) THEN
    RAISE EXCEPTION
      'Migrasi 0015 wajib dijalankan oleh peran superuser atau BYPASSRLS agar backfill store_setting mencakup seluruh tenant (peran saat ini: %)',
      current_user
      USING ERRCODE = '42501';
  END IF;
END $$;

-- Isi otomatis baris store_setting untuk toko yang sudah ada sebelumnya.
INSERT INTO store_setting (tenant_id, store_id)
SELECT tenant_id, store_id
FROM store
ON CONFLICT (tenant_id, store_id) DO NOTHING;

-- Pastikan setiap toko baru otomatis mendapat baris store_setting bawaan.
CREATE OR REPLACE FUNCTION buat_store_setting_otomatis()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
  INSERT INTO store_setting (tenant_id, store_id)
  VALUES (NEW.tenant_id, NEW.store_id)
  ON CONFLICT (tenant_id, store_id) DO NOTHING;
  RETURN NEW;
END;
$$;

CREATE TRIGGER trg_store_buat_setting_otomatis
  AFTER INSERT ON store
  FOR EACH ROW
  EXECUTE FUNCTION buat_store_setting_otomatis();
