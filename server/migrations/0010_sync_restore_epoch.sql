-- Migrasi 0010: Penanda restore server global (sync_restore_epoch) dan tanda acak
-- per baris log perubahan (sync_change_log.change_token).
-- Acuan: docs/rfc/RFC-0017-penanda-restore-unduh-ulang.md,
--        docs/adr/ADR-0033-penanda-restore-epoch-dan-change-token.md,
--        docs/BUG.md (BUG-0057).
--
-- Catatan penting:
-- - Migrasi lama (0001-0009) tidak diubah.
-- - sync_restore_epoch adalah tabel global SATU BARIS milik server (one = 1),
--   TIDAK menyimpan data tenant apa pun (keputusan pemilik PR 2 RFC-0017).
--   Karena itu tabel ini sengaja tidak memakai tenant_id atau RLS tenant_only.
-- - Tabel tenant lain tetap wajib memakai RLS fail-closed tanpa pelonggaran.

-- 1) Lapisan 2: tanda acak per baris sync_change_log.
--    Baris lama dan INSERT eksisting otomatis mendapat UUID acak baru dari DEFAULT.
ALTER TABLE sync_change_log
  ADD COLUMN change_token uuid NOT NULL DEFAULT gen_random_uuid();

-- 2) Lapisan 1: catatan epoch restore aktif milik cluster server (satu baris global).
CREATE TABLE sync_restore_epoch (
  one                  smallint PRIMARY KEY CHECK (one = 1),
  restore_epoch        uuid NOT NULL,
  pg_system_identifier bigint,
  updated_at           timestamptz NOT NULL DEFAULT now()
);

-- Peran aplikasi hanya boleh membaca, menambahkan baris pertama, dan memperbarui
-- epoch saat startup guard mendeteksi rotasi ATA_RESTORE_EPOCH (tanpa hak DELETE).
GRANT SELECT, INSERT, UPDATE ON TABLE sync_restore_epoch TO ata_app;
