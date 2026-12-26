-- Migrasi 4: Tabel role_assignment lokal untuk pencabutan/perubahan peran multi-toko yang akurat.
-- Acuan: RFC-0011, ADR-0020 (Pilihan 3A).
-- Migrasi lama (0001-0003) tidak diubah.
--
-- store_id berupa BLOB: kosong (length = 0) berarti berlaku untuk semua toko.

CREATE TABLE role_assignment (
  user_id  BLOB NOT NULL,
  role     TEXT NOT NULL CHECK (role IN ('cashier', 'supervisor', 'manager', 'owner')),
  store_id BLOB NOT NULL DEFAULT X'',
  PRIMARY KEY (user_id, role, store_id)
) STRICT;

CREATE INDEX role_assignment_user ON role_assignment (user_id);
