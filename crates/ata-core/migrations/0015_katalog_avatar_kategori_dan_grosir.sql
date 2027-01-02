-- Migrasi lokal 0015 (PR 1b): kategori, avatar/simbol barang, dan harga grosir opsional per satuan.
--
-- Seluruh kolom baru memakai DEFAULT / NULL aman agar database versi 14 tetap utuh.
-- Tidak ada kolom harga_beli atau harga_setor pada tabel katalog kasir.

ALTER TABLE product ADD COLUMN category TEXT NOT NULL DEFAULT '';
ALTER TABLE product ADD COLUMN avatar_symbol TEXT NOT NULL DEFAULT '';

ALTER TABLE product_unit ADD COLUMN wholesale_price_rp INTEGER
  CHECK (wholesale_price_rp IS NULL OR wholesale_price_rp >= 0);

-- Perluasan tabel staging agar unduh ulang penuh (migrasi 0008/0010) tetap sejalan.
ALTER TABLE sync_staging_product ADD COLUMN category TEXT NOT NULL DEFAULT '';
ALTER TABLE sync_staging_product ADD COLUMN avatar_symbol TEXT NOT NULL DEFAULT '';

ALTER TABLE sync_staging_product_unit ADD COLUMN wholesale_price_rp INTEGER
  CHECK (wholesale_price_rp IS NULL OR wholesale_price_rp >= 0);
