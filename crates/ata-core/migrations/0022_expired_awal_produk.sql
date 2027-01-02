-- Migrasi 0022: Kolom opsional Expired Awal (MM/YYYY) pada tabel product.
-- Dipakai oleh Tab Manual, Impor CSV pratinjau, dan filter Exp pada layar Barang.
ALTER TABLE product ADD COLUMN expired_awal TEXT NOT NULL DEFAULT '';
