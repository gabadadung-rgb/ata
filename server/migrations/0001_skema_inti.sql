-- Migrasi 0001: Skema inti PostgreSQL 19 (acuan: docs/Rancangan_Ata_revisi.md bagian 10)
-- Semua tabel ber-tenant diawali kolom tenant_id dan dilindungi RLS fail-closed (Pilihan A).

CREATE EXTENSION IF NOT EXISTS btree_gist;

CREATE TABLE tenant (
  tenant_id uuid PRIMARY KEY DEFAULT uuidv7(),
  shard_id  int  NOT NULL CHECK (shard_id BETWEEN 0 AND 4095),
  name      text NOT NULL
);

CREATE TABLE store (
  tenant_id  uuid NOT NULL REFERENCES tenant,
  store_id   uuid NOT NULL DEFAULT uuidv7(),
  store_code text NOT NULL,
  timezone   text NOT NULL,
  PRIMARY KEY (tenant_id, store_id),
  UNIQUE (tenant_id, store_code)
);

CREATE TABLE device (
  tenant_id   uuid NOT NULL,
  device_id   uuid NOT NULL,
  store_id    uuid NOT NULL,
  device_code text NOT NULL,
  public_key  bytea NOT NULL,
  status      text NOT NULL CHECK (status IN
    ('active','draining','revoked','lost')),
  drain_until timestamptz,
  last_seq    bigint NOT NULL DEFAULT 0,
  last_hash   bytea,  -- ujung rantai, untuk memeriksa prev_hash
  PRIMARY KEY (tenant_id, device_id),
  UNIQUE (tenant_id, store_id, device_code),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store
);

CREATE TABLE app_user (
  tenant_id uuid NOT NULL REFERENCES tenant,
  user_id   uuid NOT NULL DEFAULT uuidv7(),
  name      text NOT NULL,
  pin_hash  text,
  active    boolean NOT NULL DEFAULT true,
  PRIMARY KEY (tenant_id, user_id)
);

CREATE TABLE role_assignment (
  tenant_id uuid NOT NULL,
  user_id   uuid NOT NULL,
  role      text NOT NULL CHECK (role IN
    ('cashier','supervisor','manager','owner')),
  store_id  uuid,  -- kosong = semua toko
  UNIQUE NULLS NOT DISTINCT (tenant_id, user_id, role, store_id),
  FOREIGN KEY (tenant_id, user_id) REFERENCES app_user,
  FOREIGN KEY (tenant_id, store_id) REFERENCES store
);

CREATE TABLE product (
  tenant_id  uuid NOT NULL REFERENCES tenant,
  product_id uuid NOT NULL DEFAULT uuidv7(),
  sku        text NOT NULL,
  name       text NOT NULL,
  attributes jsonb NOT NULL DEFAULT '{}',
  PRIMARY KEY (tenant_id, product_id),
  UNIQUE (tenant_id, sku)
);

CREATE TABLE product_barcode (
  tenant_id  uuid NOT NULL,
  code       text NOT NULL,
  product_id uuid NOT NULL,
  PRIMARY KEY (tenant_id, code),
  FOREIGN KEY (tenant_id, product_id) REFERENCES product
);

CREATE TABLE price (
  tenant_id   uuid NOT NULL,
  store_id    uuid NOT NULL,
  product_id  uuid NOT NULL,
  valid_at    tstzrange NOT NULL,
  recorded_at tstzrange NOT NULL DEFAULT tstzrange(now(), NULL),
  amount      bigint NOT NULL CHECK (amount >= 0),
  EXCLUDE USING gist (tenant_id WITH =, store_id WITH =,
    product_id WITH =, valid_at WITH &&, recorded_at WITH &&),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, product_id) REFERENCES product
);

CREATE TABLE price_override (
  tenant_id   uuid NOT NULL,
  override_id uuid NOT NULL,
  store_id    uuid NOT NULL,
  product_id  uuid NOT NULL,
  valid_at    tstzrange NOT NULL,
  amount      bigint NOT NULL CHECK (amount >= 0),
  created_by  uuid NOT NULL,
  revoked_at  timestamptz,
  revoked_by  uuid,
  PRIMARY KEY (tenant_id, override_id),
  CHECK ((revoked_at IS NULL) = (revoked_by IS NULL)),
  FOREIGN KEY (tenant_id, revoked_by) REFERENCES app_user,
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, product_id) REFERENCES product,
  FOREIGN KEY (tenant_id, created_by) REFERENCES app_user
);

-- Penjaga kiriman ganda: partisi waktu agar bisa di-DROP.
-- Keunikan lintas partisi dijaga oleh kunci baris device + last_seq.
CREATE TABLE command_log (
  tenant_id    uuid NOT NULL,
  device_id    uuid NOT NULL,
  device_seq   bigint NOT NULL,
  command_id   uuid NOT NULL,
  payload_hash bytea NOT NULL,
  received_at  timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, device_id, device_seq, received_at)
) PARTITION BY RANGE (received_at);
CREATE INDEX ON command_log (tenant_id, command_id);

CREATE TABLE quarantined_command (
  tenant_id     uuid NOT NULL,
  device_id     uuid NOT NULL,
  device_seq    bigint NOT NULL,
  payload       bytea NOT NULL,  -- byte asli, apa adanya
  declared_hash bytea,
  reason        text NOT NULL,
  skipped_by    uuid,            -- diisi saat operator melewati
  skipped_at    timestamptz,
  PRIMARY KEY (tenant_id, device_id, device_seq),
  CHECK ((skipped_at IS NULL) = (skipped_by IS NULL)),
  FOREIGN KEY (tenant_id, device_id) REFERENCES device
);

CREATE TABLE cash_session (
  tenant_id     uuid NOT NULL,
  session_id    uuid NOT NULL,
  device_id     uuid NOT NULL,
  business_date date NOT NULL,
  opened_at     timestamptz NOT NULL,
  opening_cash  bigint NOT NULL,
  closed_at     timestamptz,
  counted_cash  bigint,
  difference    bigint,
  PRIMARY KEY (tenant_id, session_id),
  FOREIGN KEY (tenant_id, device_id) REFERENCES device
);

CREATE TABLE sale (
  tenant_id         uuid NOT NULL,
  business_date     date NOT NULL,
  sale_id           uuid NOT NULL,
  store_id          uuid NOT NULL,
  device_id         uuid NOT NULL,
  device_seq        bigint NOT NULL,
  session_id        uuid NOT NULL,
  receipt_no        text NOT NULL,
  sale_type         text NOT NULL CHECK (sale_type IN
    ('sale','return','void')),
  -- tanpa FK: transaksi asal bisa sudah diarsipkan
  ref_business_date date,
  ref_sale_id       uuid,
  cashier_id        uuid NOT NULL,
  approved_by       uuid,
  total             bigint NOT NULL,
  occurred_at       timestamptz NOT NULL,
  recorded_at       timestamptz NOT NULL DEFAULT now(),
  prev_hash         bytea NOT NULL,
  hash              bytea NOT NULL,
  PRIMARY KEY (tenant_id, business_date, sale_id),
  UNIQUE (tenant_id, business_date, receipt_no),
  CHECK ((sale_type = 'sale') = (ref_sale_id IS NULL)),
  CHECK ((ref_sale_id IS NULL) = (ref_business_date IS NULL)),
  CHECK (sale_type = 'sale' OR approved_by IS NOT NULL),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, device_id) REFERENCES device,
  FOREIGN KEY (tenant_id, session_id) REFERENCES cash_session
) PARTITION BY RANGE (business_date);
CREATE INDEX ON sale (tenant_id, ref_business_date, ref_sale_id)
  WHERE ref_sale_id IS NOT NULL;

CREATE TABLE sale_line (
  tenant_id     uuid NOT NULL,
  business_date date NOT NULL,
  sale_id       uuid NOT NULL,
  line_no       int  NOT NULL,
  product_id    uuid NOT NULL,
  qty           numeric(18,3) NOT NULL CHECK (qty <> 0),
  unit_price    bigint NOT NULL,
  discount      bigint NOT NULL DEFAULT 0,
  tax           bigint NOT NULL DEFAULT 0,
  promo_id      uuid,
  promo_version int,
  ref_line_no   int,  -- baris asal untuk retur
  PRIMARY KEY (tenant_id, business_date, sale_id, line_no),
  FOREIGN KEY (tenant_id, business_date, sale_id) REFERENCES sale,
  FOREIGN KEY (tenant_id, product_id) REFERENCES product
) PARTITION BY RANGE (business_date);

CREATE TABLE payment (
  tenant_id     uuid NOT NULL,
  business_date date NOT NULL,  -- mengikuti cash_session
  payment_id    uuid NOT NULL,
  session_id    uuid NOT NULL,
  sale_id       uuid NOT NULL,  -- tanpa FK: bisa mendahului sale
  method        text NOT NULL CHECK (method IN ('cash','edc','qris')),
  amount        bigint NOT NULL,  -- negatif untuk pengembalian
  provider      text,
  provider_ref  text,
  PRIMARY KEY (tenant_id, business_date, payment_id),
  FOREIGN KEY (tenant_id, session_id) REFERENCES cash_session
) PARTITION BY RANGE (business_date);

-- Penjaga referensi penyedia lintas bulan (hanya non-tunai)
CREATE TABLE payment_ref (
  tenant_id     uuid NOT NULL,
  provider      text NOT NULL,
  provider_ref  text NOT NULL,
  business_date date NOT NULL,
  payment_id    uuid NOT NULL,
  PRIMARY KEY (tenant_id, provider, provider_ref)
);

CREATE TABLE payment_event (
  tenant_id     uuid NOT NULL,
  business_date date NOT NULL,  -- sama dengan payment
  event_id      uuid NOT NULL,
  payment_id    uuid NOT NULL,
  status        text NOT NULL CHECK (status IN
    ('pending','paid','failed','expired')),
  occurred_at   timestamptz NOT NULL,
  PRIMARY KEY (tenant_id, business_date, event_id),
  FOREIGN KEY (tenant_id, business_date, payment_id) REFERENCES payment
) PARTITION BY RANGE (business_date);

CREATE TABLE cash_movement (
  tenant_id   uuid NOT NULL,
  movement_id uuid NOT NULL,
  session_id  uuid NOT NULL,
  amount      bigint NOT NULL,
  reason      text NOT NULL,
  PRIMARY KEY (tenant_id, movement_id),
  FOREIGN KEY (tenant_id, session_id) REFERENCES cash_session
);

CREATE TABLE stock_movement (
  tenant_id     uuid NOT NULL,
  business_date date NOT NULL,
  movement_id   uuid NOT NULL,
  store_id      uuid NOT NULL,
  product_id    uuid NOT NULL,
  qty_delta     numeric(18,3) NOT NULL,
  unit_cost     numeric(18,4),
  reason        text NOT NULL CHECK (reason IN
    ('sale','void','receive','return','transfer','count','waste')),
  source_id     uuid NOT NULL,
  PRIMARY KEY (tenant_id, business_date, movement_id)
) PARTITION BY RANGE (business_date);

CREATE TABLE stock_balance (
  tenant_id  uuid NOT NULL,
  store_id   uuid NOT NULL,
  product_id uuid NOT NULL,
  on_hand    numeric(18,3) NOT NULL,
  avg_cost   numeric(18,4) NOT NULL DEFAULT 0,
  version    bigint NOT NULL,
  PRIMARY KEY (tenant_id, store_id, product_id)
);

CREATE TABLE chain_checkpoint (
  tenant_id       uuid NOT NULL,
  business_date   date NOT NULL,
  device_id       uuid NOT NULL,
  first_seq       bigint NOT NULL,
  last_seq        bigint NOT NULL,
  kind            text NOT NULL CHECK (kind IN ('periodic','close')),
  chain_hash      bytea NOT NULL,
  prev_checkpoint bytea NOT NULL,
  frontier        jsonb NOT NULL DEFAULT '{}',
  catalog_version bigint NOT NULL,
  alg_suite       smallint NOT NULL,
  key_id          uuid NOT NULL,
  sig_classic     bytea NOT NULL,
  sig_pqc         bytea,
  PRIMARY KEY (tenant_id, business_date, device_id, last_seq),
  CHECK (first_seq <= last_seq),
  CHECK (kind <> 'close' OR sig_pqc IS NOT NULL)
) PARTITION BY RANGE (business_date);

CREATE TABLE outbox (
  tenant_id    uuid NOT NULL,
  event_id     uuid NOT NULL DEFAULT uuidv7(),
  event_type   text NOT NULL,
  payload      jsonb NOT NULL,
  created_at   timestamptz NOT NULL DEFAULT now(),
  published_at timestamptz,
  PRIMARY KEY (tenant_id, event_id, created_at)
) PARTITION BY RANGE (created_at);
CREATE INDEX ON outbox (event_id) WHERE published_at IS NULL;

-- RLS untuk semua tabel ber-tenant (Pilihan A: fail-closed jika app.tenant_id belum di-set).
-- USING otomatis berlaku juga sebagai WITH CHECK untuk INSERT/UPDATE.
DO $$
DECLARE t text;
BEGIN
  FOREACH t IN ARRAY ARRAY['tenant','store','device','app_user',
    'role_assignment','product','price','price_override','command_log',
    'quarantined_command','payment_ref','product_barcode',
    'sale','sale_line','payment','payment_event','cash_session',
    'cash_movement','stock_movement','stock_balance',
    'chain_checkpoint','outbox']
  LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('CREATE POLICY tenant_only ON %I USING
      (tenant_id = current_setting(''app.tenant_id'')::uuid)', t);
  END LOOP;
END $$;
