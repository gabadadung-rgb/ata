-- Migrasi 0009: Kolom cart_discount pada sale dan tabel sale_amount_review_flag (BUG-0015).
-- Acuan: docs/Rancangan_Ata_revisi.md bagian 5, 9, 10.1, 14.1, dan docs/BUG.md (BUG-0015).
--
-- Catatan:
-- - Migrasi lama (0001-0008) tidak diubah.
-- - Urutan pemasangan: terapkan migrasi ini dan rilis server terlebih dahulu,
--   baru perbarui aplikasi kasir yang mengirim field cart_discount = 9.
-- - sale.cart_discount menyimpan diskon tingkat keranjang (rupiah bulat >= 0).
-- - sale_amount_review_flag mencatat penjualan sah yang angkanya tidak cocok
--   dengan hitungan ulang server (Keputusan 2C & 3B) agar tidak ada transaksi hilang.
-- - Tidak boleh diubah atau dihapus oleh aplikasi (ata_app hanya SELECT dan INSERT).
-- - PRIMARY KEY (tenant_id, device_id, device_seq) dan indeks unik (tenant_id, sale_id)
--   mencegah tanda ganda saat kiriman ulang.
-- - RLS bersifat fail-closed (Pilihan A): wajib set_config('app.tenant_id', ..., true).

ALTER TABLE sale
  ADD COLUMN cart_discount bigint NOT NULL DEFAULT 0 CHECK (cart_discount >= 0);

CREATE TABLE sale_amount_review_flag (
  tenant_id           uuid        NOT NULL,
  device_id           uuid        NOT NULL,
  device_seq          bigint      NOT NULL CHECK (device_seq >= 1),
  session_id          uuid        NOT NULL,
  sale_id             uuid        NOT NULL,
  business_date       date        NOT NULL,
  reported_total      bigint      NOT NULL,
  expected_total      bigint      NOT NULL,
  cart_discount       bigint      NOT NULL CHECK (cart_discount >= 0),
  sum_payments        bigint      NOT NULL,
  reported_paid       bigint      NOT NULL,
  reported_change_due bigint      NOT NULL,
  expected_change_due bigint,
  reason              text        NOT NULL CHECK (length(trim(reason)) > 0),
  received_at         timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (tenant_id, device_id, device_seq),
  FOREIGN KEY (tenant_id, device_id) REFERENCES device,
  FOREIGN KEY (tenant_id, session_id) REFERENCES cash_session
);

CREATE UNIQUE INDEX ON sale_amount_review_flag (tenant_id, sale_id);
CREATE INDEX ON sale_amount_review_flag (tenant_id, business_date);

-- RLS fail-closed mengikuti ADR-0014 (Pilihan A).
ALTER TABLE sale_amount_review_flag ENABLE ROW LEVEL SECURITY;
ALTER TABLE sale_amount_review_flag FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_only ON sale_amount_review_flag
  FOR ALL
  TO ata_app
  USING (tenant_id = current_setting('app.tenant_id')::uuid)
  WITH CHECK (tenant_id = current_setting('app.tenant_id')::uuid);

-- Hak akses minimum untuk peran aplikasi: hanya SELECT dan INSERT (tanpa UPDATE/DELETE).
REVOKE ALL ON TABLE sale_amount_review_flag FROM PUBLIC;
GRANT SELECT, INSERT ON TABLE sale_amount_review_flag TO ata_app;
