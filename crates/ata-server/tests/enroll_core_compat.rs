//! Tes kompatibilitas `ata-server::enroll` dengan `ata_core::pendaftaran` (`BUG-0039`).
//!
//! Memastikan fungsi pembungkus `hash_kode_daftar` dan `pesan_bukti_kunci(tenant_id: Uuid, ...)`
//! menghasilkan byte yang identik dengan fungsi di `ata-core`, tanpa mengubah tes lama.

use ata_core::pendaftaran as core_daftar;
use ata_server::enroll::{hash_kode_daftar, pesan_bukti_kunci};
use uuid::Uuid;

#[test]
fn pembungkus_server_identik_dengan_ata_core() {
    let tenant_id = Uuid::from_bytes([0x5A; 16]);
    let kode_raw = [0x9C; 16];
    let public_key = [0x7E; 32];

    let hash_server = hash_kode_daftar(&kode_raw);
    let hash_core = core_daftar::hash_kode_daftar(&kode_raw);
    assert_eq!(hash_server, hash_core);

    let pesan_server = pesan_bukti_kunci(tenant_id, &hash_server, &public_key);
    let pesan_core = core_daftar::pesan_bukti_kunci(tenant_id.as_bytes(), &hash_core, &public_key);
    assert_eq!(pesan_server, pesan_core);

    let tenant_lain = Uuid::from_bytes([0x5B; 16]);
    assert_ne!(
        pesan_bukti_kunci(tenant_lain, &hash_server, &public_key),
        pesan_core
    );
}
