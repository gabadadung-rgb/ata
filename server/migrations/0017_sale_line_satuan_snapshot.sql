-- Migrasi 0017 (4C.1 PR-4c): simpan salinan (snapshot) satuan dan subtotal terkunci
-- pada tabel `sale_line` agar riwayat tidak berubah bila ukuran dus/karung diganti.
--
-- Catatan:
-- - Migrasi lama (0001-0016) tidak diubah.
-- - Semua kolom baru bersifat nullable agar penjualan format v1 tetap berjalan normal.
-- - Aturan all-or-nothing: `unit_id`, `unit_name`, dan `conversion_milli` harus diisi
--   semua atau kosong semua.

ALTER TABLE sale_line
  ADD COLUMN locked_subtotal_rp bigint CHECK (locked_subtotal_rp IS NULL OR locked_subtotal_rp >= 0),
  ADD COLUMN unit_id uuid,
  ADD COLUMN unit_name text CHECK (unit_name IS NULL OR btrim(unit_name) <> ''),
  ADD COLUMN conversion_milli bigint CHECK (conversion_milli IS NULL OR conversion_milli > 0);

ALTER TABLE sale_line
  ADD CONSTRAINT sale_line_satuan_snapshot_lengkap CHECK (
    (unit_id IS NULL AND unit_name IS NULL AND conversion_milli IS NULL)
    OR (unit_id IS NOT NULL AND unit_name IS NOT NULL AND conversion_milli IS NOT NULL)
  );
