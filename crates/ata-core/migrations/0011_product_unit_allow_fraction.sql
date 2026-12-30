-- Migrasi lokal 0011 (4C.1 PR-4a): tambah kolom `allow_fraction` pada `product_unit`
-- dan tabel staging `sync_staging_product_unit`.
-- Nilai bawaan `0` (false) = satuan bijian/utuh (tidak boleh pecahan atau beli per nominal).
-- Nilai `1` (true) = satuan timbangan/curah (boleh pecahan dan beli per nominal).
--
-- Migrasi lama 0010 tidak diubah.

ALTER TABLE product_unit
  ADD COLUMN allow_fraction INTEGER NOT NULL DEFAULT 0 CHECK (allow_fraction IN (0, 1));

ALTER TABLE sync_staging_product_unit
  ADD COLUMN allow_fraction INTEGER NOT NULL DEFAULT 0 CHECK (allow_fraction IN (0, 1));
