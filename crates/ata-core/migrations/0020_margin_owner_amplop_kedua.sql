-- Migrasi 0020 (PR 5): Amplop kedua harga_beli untuk margin owner (ADR-0055).
--
-- Prinsip:
-- 1. Kunci privat X25519 owner TIDAK PERNAH disimpan polos di disk; hanya disimpan
--    sebagai ciphertext AES-256-GCM yang dibungkus oleh gabungan KEK Android Keystore
--    dan turunan Argon2id dari PIN owner.
-- 2. Tabel harga_beli_amplop_owner hanya menyimpan ciphertext terenkripsi ke kunci
--    publik owner sehingga karyawan bisa mengisi tanpa membaca.
-- 3. Produk lama tanpa amplop kedua ditandai "belum bisa dibaca" oleh ata-core.

CREATE TABLE owner_margin_key_state (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    owner_pubkey_x25519 BLOB NOT NULL CHECK (length(owner_pubkey_x25519) = 32),
    wrapped_privkey_keystore_and_pin BLOB NOT NULL,
    salt_pin BLOB NOT NULL CHECK (length(salt_pin) = 16),
    nonce BLOB NOT NULL CHECK (length(nonce) = 12),
    created_at_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE harga_beli_amplop_owner (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    product_id BLOB NOT NULL,
    command_id BLOB NOT NULL,
    eph_pub BLOB NOT NULL CHECK (length(eph_pub) = 32),
    nonce BLOB NOT NULL CHECK (length(nonce) = 12),
    ciphertext_and_tag BLOB NOT NULL,
    created_at_ms INTEGER NOT NULL
);

CREATE INDEX idx_harga_beli_amplop_owner_product
    ON harga_beli_amplop_owner (product_id, id DESC);
