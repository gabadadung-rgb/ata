-- Migrasi 7: Penanda unduhan awal selesai dan status unduh arah turun pada device_state.
-- Acuan: docs/adr/ADR-0024-sambungan-android-ke-server.md (tugas 4.2b.2).
-- DEFAULT 1 agar database lama yang sudah memiliki device_state tetap bisa login dan berjualan.
-- simpan_identitas_perangkat menulis initial_sync_done = 0 secara eksplisit.

ALTER TABLE device_state ADD COLUMN initial_sync_done INTEGER NOT NULL DEFAULT 1;
ALTER TABLE device_state ADD COLUMN downlink_last_at_ms INTEGER;
ALTER TABLE device_state ADD COLUMN downlink_last_error_code TEXT;
ALTER TABLE device_state ADD COLUMN downlink_retry_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE device_state ADD COLUMN downlink_next_retry_at_ms INTEGER;
