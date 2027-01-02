-- Migrasi 0021: Salinan kunci margin owner yang dienkripsi ke kunci publik pemulihan (ADR-0055).
--
-- Memungkinkan:
-- 1. Lupa PIN owner -> buka kunci margin memakai Kode Pemulihan lalu bungkus ulang dengan PIN baru.
-- 2. Pulih cadangan ke HP baru (Keystore baru) -> buka kunci margin memakai Kode Pemulihan lalu
--    bungkus dengan Keystore KEK baru + PIN owner.

ALTER TABLE owner_margin_key_state ADD COLUMN recovery_eph_pub BLOB;
ALTER TABLE owner_margin_key_state ADD COLUMN recovery_wrap_nonce BLOB;
ALTER TABLE owner_margin_key_state ADD COLUMN recovery_wrapped_privkey BLOB;
