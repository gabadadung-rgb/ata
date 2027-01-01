-- Migrasi 0013: jangkar waktu keamanan untuk kunci PIN dan peringatan jam mundur (ADR-0049).
--
-- 1. app_user.locked_until_boot_ms: target akhir kunci PIN berbasis CLOCK_BOOTTIME (ms).
--    Jam dinding (locked_until) tidak pernah dipakai untuk membuka kunci.
-- 2. device_state.last_seen_wall_ms: waktu dinding UTC tertinggi yang pernah diamati
--    (hanya untuk peringatan jam mundur; tidak pernah memblokir penjualan/membuka kunci).

ALTER TABLE app_user
  ADD COLUMN locked_until_boot_ms INTEGER;

ALTER TABLE device_state
  ADD COLUMN last_seen_wall_ms INTEGER NOT NULL DEFAULT 0;
