-- Migrasi 0016 (4C.1 PR-4a): tambah kolom `allow_fraction` pada `product_unit`.
-- Nilai bawaan `false` = satuan bijian/utuh (tidak boleh pecahan atau beli per nominal).
-- Nilai `true` = satuan timbangan/curah (boleh pecahan dan beli per nominal).
--
-- Migrasi lama 0015 tidak diubah.

ALTER TABLE product_unit
  ADD COLUMN allow_fraction boolean NOT NULL DEFAULT false;
