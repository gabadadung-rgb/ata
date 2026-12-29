-- Migrasi 0012: Skema buku besar akuntansi (tugas 4B.1).
-- Acuan: docs/Rancangan_Ata_akuntansi.md bagian 3 & 6, docs/adr/ADR-0038-bagan-akun-awal-4b.md.
--
-- Catatan:
-- - Migrasi lama (0001-0011) tidak diubah.
-- - Ekstensi btree_gist sudah dipasang pada migrasi 0001.
-- - Ditambahkan FK eksplisit ke tenant dan (tenant_id, store_id) REFERENCES store.
-- - Semua tabel dilindungi RLS ENABLE/FORCE fail-closed berbasis app.tenant_id.
-- - Peran ata_app tidak diberi hak TRUNCATE, serta tidak diberi UPDATE/DELETE
--   pada tabel jurnal (journal_entry, journal_line) dan akun (account).

CREATE TABLE account (
  tenant_id uuid NOT NULL REFERENCES tenant,
  code      text NOT NULL CHECK (length(trim(code)) > 0),
  name      text NOT NULL CHECK (length(trim(name)) > 0),
  kind      text NOT NULL CHECK (kind IN ('asset', 'liability', 'equity', 'revenue', 'expense')),
  PRIMARY KEY (tenant_id, code)
);

CREATE TABLE accounting_period (
  tenant_id  uuid NOT NULL REFERENCES tenant,
  start_date date NOT NULL,
  end_date   date NOT NULL CHECK (end_date >= start_date),
  closed_at  timestamptz,
  PRIMARY KEY (tenant_id, start_date),
  EXCLUDE USING gist (tenant_id WITH =, daterange(start_date, end_date, '[]') WITH &&)
);

CREATE TABLE journal_entry (
  tenant_id    uuid   NOT NULL REFERENCES tenant,
  entry_id     uuid   NOT NULL,
  store_id     uuid   NOT NULL,
  posting_date date   NOT NULL, -- tanggal periode pembukuan
  source_date  date   NOT NULL, -- tanggal kejadian asli
  source_type  text   NOT NULL CHECK (length(trim(source_type)) > 0),
  source_id    uuid   NOT NULL,
  rule_version int    NOT NULL CHECK (rule_version >= 1),
  reverses_id  uuid,
  created_txid bigint NOT NULL DEFAULT 0, -- diisi otomatis oleh trigger check_period
  PRIMARY KEY (tenant_id, entry_id),
  UNIQUE (tenant_id, source_type, source_id),
  UNIQUE (tenant_id, reverses_id),
  FOREIGN KEY (tenant_id, store_id) REFERENCES store,
  FOREIGN KEY (tenant_id, reverses_id) REFERENCES journal_entry
);

CREATE TABLE journal_line (
  tenant_id uuid   NOT NULL,
  entry_id  uuid   NOT NULL,
  line_no   int    NOT NULL CHECK (line_no >= 1),
  account   text   NOT NULL,
  debit     bigint NOT NULL DEFAULT 0 CHECK (debit >= 0),
  credit    bigint NOT NULL DEFAULT 0 CHECK (credit >= 0),
  CHECK ((debit = 0) <> (credit = 0)),
  PRIMARY KEY (tenant_id, entry_id, line_no),
  FOREIGN KEY (tenant_id, entry_id) REFERENCES journal_entry,
  FOREIGN KEY (tenant_id, account)  REFERENCES account
);

-- Diperiksa saat commit: jurnal wajib punya minimal satu baris dan seimbang.
CREATE FUNCTION check_balanced() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
  d numeric;
  c numeric;
BEGIN
  SELECT sum(debit), sum(credit) INTO d, c
    FROM journal_line
   WHERE tenant_id = NEW.tenant_id AND entry_id = NEW.entry_id;
  IF d IS NULL OR d <> c THEN
    RAISE EXCEPTION 'jurnal tidak seimbang: %', NEW.entry_id;
  END IF;
  RETURN NULL;
END $$;

CREATE CONSTRAINT TRIGGER entry_balanced
  AFTER INSERT ON journal_entry
  DEFERRABLE INITIALLY DEFERRED
  FOR EACH ROW EXECUTE FUNCTION check_balanced();

CREATE CONSTRAINT TRIGGER line_balanced
  AFTER INSERT ON journal_line
  DEFERRABLE INITIALLY DEFERRED
  FOR EACH ROW EXECUTE FUNCTION check_balanced();

-- Tanggal pembukuan wajib berada di periode yang terbuka.
-- FOR SHARE mencegah periode ditutup di tengah pencatatan jurnal.
CREATE FUNCTION check_period() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  PERFORM 1 FROM accounting_period
   WHERE tenant_id = NEW.tenant_id
     AND closed_at IS NULL
     AND NEW.posting_date BETWEEN start_date AND end_date
   FOR SHARE;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'periode tertutup atau belum dibuat';
  END IF;
  NEW.created_txid := txid_current();
  RETURN NEW;
END $$;

CREATE TRIGGER entry_period
  BEFORE INSERT ON journal_entry
  FOR EACH ROW EXECUTE FUNCTION check_period();

-- Baris jurnal hanya boleh ditambahkan dalam transaksi yang sama dengan headernya.
CREATE FUNCTION check_same_tx() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  PERFORM 1 FROM journal_entry
   WHERE tenant_id = NEW.tenant_id
     AND entry_id = NEW.entry_id
     AND created_txid = txid_current();
  IF NOT FOUND THEN
    RAISE EXCEPTION 'jurnal lama tidak boleh ditambah baris';
  END IF;
  RETURN NEW;
END $$;

CREATE TRIGGER line_same_tx
  BEFORE INSERT ON journal_line
  FOR EACH ROW EXECUTE FUNCTION check_same_tx();

-- Jurnal bersifat abadi: tidak boleh diubah atau dihapus.
CREATE FUNCTION no_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  RAISE EXCEPTION 'jurnal tidak boleh diubah atau dihapus';
END $$;

CREATE TRIGGER entry_frozen
  BEFORE UPDATE OR DELETE ON journal_entry
  FOR EACH ROW EXECUTE FUNCTION no_change();

CREATE TRIGGER line_frozen
  BEFORE UPDATE OR DELETE ON journal_line
  FOR EACH ROW EXECUTE FUNCTION no_change();

-- Periode akuntansi hanya boleh ditutup sekali (closed_at NULL -> terisi).
-- Kolom tenant_id, start_date, dan end_date tidak boleh diubah.
-- Periode yang sudah ditutup tidak boleh dibuka kembali atau ditimpa closed_at-nya.
CREATE FUNCTION guard_accounting_period_update() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF OLD.closed_at IS NOT NULL THEN
    RAISE EXCEPTION 'periode yang sudah ditutup tidak boleh dibuka kembali atau diubah';
  END IF;

  IF NEW.tenant_id IS DISTINCT FROM OLD.tenant_id
     OR NEW.start_date IS DISTINCT FROM OLD.start_date
     OR NEW.end_date IS DISTINCT FROM OLD.end_date THEN
    RAISE EXCEPTION 'identitas dan rentang tanggal periode akuntansi tidak boleh diubah';
  END IF;

  IF NEW.closed_at IS NULL THEN
    RAISE EXCEPTION 'pembaruan periode akuntansi hanya boleh menutup periode (closed_at wajib terisi)';
  END IF;

  RETURN NEW;
END $$;

CREATE TRIGGER period_update_guard
  BEFORE UPDATE ON accounting_period
  FOR EACH ROW EXECUTE FUNCTION guard_accounting_period_update();

-- Aktifkan RLS fail-closed untuk keempat tabel buku besar.
DO $$
DECLARE t text;
BEGIN
  FOREACH t IN ARRAY ARRAY['account', 'accounting_period', 'journal_entry', 'journal_line'] LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format(
      'CREATE POLICY tenant_only ON %I FOR ALL TO ata_app USING (tenant_id = current_setting(''app.tenant_id'')::uuid) WITH CHECK (tenant_id = current_setting(''app.tenant_id'')::uuid)',
      t
    );
    EXECUTE format('REVOKE ALL ON TABLE %I FROM PUBLIC', t);
  END LOOP;
END $$;

GRANT SELECT, INSERT ON TABLE account TO ata_app;
GRANT SELECT, INSERT, UPDATE (closed_at) ON TABLE accounting_period TO ata_app;
GRANT SELECT, INSERT ON TABLE journal_entry TO ata_app;
GRANT SELECT, INSERT ON TABLE journal_line TO ata_app;
