-- BUG-0022: simpan jenis diskon dan nilai basis poin agar diskon persen selalu
-- dihitung ulang saat jumlah barang, isi keranjang, atau diskon baris berubah.

ALTER TABLE cart
  ADD COLUMN discount_kind TEXT NOT NULL DEFAULT 'nominal'
    CHECK (discount_kind IN ('nominal', 'percent_bps'));

ALTER TABLE cart
  ADD COLUMN discount_bps INTEGER NOT NULL DEFAULT 0
    CHECK (discount_bps >= 0 AND discount_bps <= 10000);

ALTER TABLE cart_line
  ADD COLUMN discount_kind TEXT NOT NULL DEFAULT 'nominal'
    CHECK (discount_kind IN ('nominal', 'percent_bps'));

ALTER TABLE cart_line
  ADD COLUMN discount_bps INTEGER NOT NULL DEFAULT 0
    CHECK (discount_bps >= 0 AND discount_bps <= 10000);
