-- Migrasi 6: Status sinkronisasi persisten pada device_state.
-- Mengikuti ADR-0022 (tugas 4.2). Migrasi 0001-0005 tidak diubah.
-- Menyimpan waktu sinkron terakhir, status tahan, kode error terakhir,
-- dan jadwal ulang otomatis agar bertahan saat aplikasi ditutup atau HP restart.

ALTER TABLE device_state ADD COLUMN last_sync_at_ms INTEGER;
ALTER TABLE device_state ADD COLUMN sync_held_status TEXT;
ALTER TABLE device_state ADD COLUMN sync_last_error_code TEXT;
ALTER TABLE device_state ADD COLUMN sync_retry_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE device_state ADD COLUMN sync_next_retry_at_ms INTEGER;
