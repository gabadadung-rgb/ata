-- 0014_harga_beli_amplop_write_only.sql
-- Tabel amplop terenkripsi write-only untuk harga beli awal barang (`PR Barang`, Opsi A).
--
-- Aturan keamanan:
-- - Tidak ada kolom nominal rupiah polos.
-- - Hanya menyimpan amplop `aws-lc-rs` (X25519 + ML-KEM-768 + AEAD) dengan konteks AAD baku v1
--   yang sama persis dengan `4P.2` dan akan dipakai ulang di `4E.1`.
-- - Bersifat append-only: UPDATE dan DELETE ditolak trigger database.
-- - Tidak ada fungsi baca nominal di HP.

CREATE TABLE IF NOT EXISTS harga_beli_amplop_wo (
    id                    INTEGER PRIMARY KEY AUTOINCREMENT,
    command_id            BLOB    NOT NULL CHECK (length(command_id) = 16),
    product_id            BLOB    NOT NULL CHECK (length(product_id) = 16),
    line_no               INTEGER NOT NULL CHECK (line_no >= 1),
    enc_key_id            BLOB    NOT NULL CHECK (length(enc_key_id) = 16),
    alg_suite             INTEGER NOT NULL CHECK (alg_suite IN (1, 2)),
    x25519_ephemeral_pub  BLOB    NOT NULL CHECK (length(x25519_ephemeral_pub) = 32),
    mlkem_ciphertext      BLOB    NOT NULL CHECK (length(mlkem_ciphertext) > 0),
    nonce                 BLOB    NOT NULL CHECK (length(nonce) = 12),
    ciphertext_and_tag    BLOB    NOT NULL CHECK (length(ciphertext_and_tag) >= 16),
    created_at_ms         INTEGER NOT NULL CHECK (created_at_ms >= 0),
    UNIQUE (command_id, product_id, line_no),
    FOREIGN KEY (product_id) REFERENCES product(product_id)
);

CREATE TRIGGER IF NOT EXISTS trg_harga_beli_amplop_wo_no_update
BEFORE UPDATE ON harga_beli_amplop_wo
BEGIN
    SELECT RAISE(ABORT, 'harga_beli_amplop_wo_immutable');
END;

CREATE TRIGGER IF NOT EXISTS trg_harga_beli_amplop_wo_no_delete
BEFORE DELETE ON harga_beli_amplop_wo
BEGIN
    SELECT RAISE(ABORT, 'harga_beli_amplop_wo_immutable');
END;
