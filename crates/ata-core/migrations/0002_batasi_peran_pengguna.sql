-- Migrasi 2: Batasi kolom app_user.role ke 4 peran baku.
-- Sesuai docs/Rancangan_Ata_revisi.md bagian 10 dan ADR-0004.
-- Memakai trigger agar migrasi 0001 tidak diubah dan tabel app_user tidak perlu dibangun ulang.

CREATE TRIGGER app_user_role_check_insert
BEFORE INSERT ON app_user
WHEN NEW.role NOT IN ('cashier', 'supervisor', 'manager', 'owner')
BEGIN
  SELECT RAISE(ABORT, 'peran pengguna tidak valid');
END;

CREATE TRIGGER app_user_role_check_update
BEFORE UPDATE OF role ON app_user
WHEN NEW.role NOT IN ('cashier', 'supervisor', 'manager', 'owner')
BEGIN
  SELECT RAISE(ABORT, 'peran pengguna tidak valid');
END;
