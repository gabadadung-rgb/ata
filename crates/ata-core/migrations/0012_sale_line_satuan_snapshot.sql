-- Migrasi lokal 0012 (4C.1 PR-4c): simpan salinan (snapshot) satuan dan subtotal terkunci
-- pada `cart_line` dan `sale_line` agar riwayat tidak berubah bila ukuran dus/karung diganti.
--
-- Catatan:
-- - Migrasi lama (0001-0011) tidak diubah.
-- - Semua kolom baru bersifat nullable agar penjualan format v1 tetap berjalan normal.
-- - Aturan all-or-nothing dijaga juga oleh CHECK constraint database.

ALTER TABLE cart_line
  ADD COLUMN locked_subtotal_rp INTEGER CHECK (locked_subtotal_rp IS NULL OR locked_subtotal_rp >= 0);
ALTER TABLE cart_line
  ADD COLUMN unit_id BLOB CHECK (unit_id IS NULL OR length(unit_id) = 16);
ALTER TABLE cart_line
  ADD COLUMN unit_name TEXT CHECK (unit_name IS NULL OR length(trim(unit_name)) > 0);
ALTER TABLE cart_line
  ADD COLUMN conversion_milli INTEGER CHECK (conversion_milli IS NULL OR conversion_milli > 0);

ALTER TABLE sale_line
  ADD COLUMN locked_subtotal_rp INTEGER CHECK (locked_subtotal_rp IS NULL OR locked_subtotal_rp >= 0);
ALTER TABLE sale_line
  ADD COLUMN unit_id BLOB CHECK (unit_id IS NULL OR length(unit_id) = 16);
ALTER TABLE sale_line
  ADD COLUMN unit_name TEXT CHECK (unit_name IS NULL OR length(trim(unit_name)) > 0);
ALTER TABLE sale_line
  ADD COLUMN conversion_milli INTEGER CHECK (conversion_milli IS NULL OR conversion_milli > 0);
