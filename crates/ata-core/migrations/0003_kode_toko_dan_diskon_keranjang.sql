-- Migrasi 3: Tambah kolom store_code pada device_state (untuk format receipt_no A1)
-- dan kolom discount pada cart (untuk diskon tingkat keranjang E3).
-- Migrasi lama (0001 dan 0002) tidak diubah.

ALTER TABLE device_state
  ADD COLUMN store_code TEXT NOT NULL DEFAULT '';

ALTER TABLE cart
  ADD COLUMN discount INTEGER NOT NULL DEFAULT 0 CHECK (discount >= 0);
