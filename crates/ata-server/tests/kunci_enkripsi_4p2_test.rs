//! Tes unit `4P.2` tahap 2 pada `ata-server` (berjalan tanpa PostgreSQL):
//! - Interoperabilitas tanda tangan Ed25519 server (`aws-lc-rs`) -> verifikasi HP (`ed25519-dalek`)
//!   -> enkripsi amplop -> dekripsi kembali di server.
//! - Uji negatif tanda tangan rusak 1 byte ditolak di HP.
//! - Guard penghapusan kunci pensiun (`boleh_hapus_kunci_pensiun`).
//! - Cek statis migrasi `0014_kunci_enkripsi_dan_antibocor.sql`.

use std::fs;
use std::path::Path;

use ata_core::enkripsi_offline::{
    ALG_SUITE_X25519_MLKEM768_AES256GCM, ErrorEnkripsi, KonteksAad, KunciPrivatServer,
    dekripsi_nominal_rupiah, enkripsi_nominal_rupiah_terverifikasi,
};
use ata_server::kunci_enkripsi::{boleh_hapus_kunci_pensiun, tandatangani_kunci_publik_ed25519};

use uuid::Uuid;

#[test]
fn tanda_tangan_server_lolos_verifikasi_hp_dan_roundtrip_enkripsi() {
    let key_id = [0x14u8; 16];
    let tenant_a = Uuid::from_bytes([1u8; 16]);
    let tenant_b = Uuid::from_bytes([9u8; 16]);
    let (pub_k, priv_k) = KunciPrivatServer::buat_pasangan(key_id).unwrap();
    let seed = [0x77u8; 32];

    let (bertanda, pub_verif) = tandatangani_kunci_publik_ed25519(
        tenant_a,
        ALG_SUITE_X25519_MLKEM768_AES256GCM,
        pub_k,
        &seed,
    )
    .unwrap();
    let aad = KonteksAad {
        tenant_id: *tenant_a.as_bytes(),
        device_id: [2u8; 16],
        command_id: [3u8; 16],
        enc_key_id: key_id,
        line_no: 1,
        product_id: [4u8; 16],
    };

    let amplop = enkripsi_nominal_rupiah_terverifikasi(
        &bertanda,
        &pub_verif,
        ALG_SUITE_X25519_MLKEM768_AES256GCM,
        &aad,
        250_000,
    )
    .unwrap();
    assert_eq!(dekripsi_nominal_rupiah(&priv_k, &amplop, &aad), Ok(250_000));

    // Uji negatif 1: tanda tangan dirusak 1 byte wajib ditolak di HP.
    let mut rusak = bertanda.clone();
    rusak.tanda_tangan_ed25519[5] ^= 0x01;
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &rusak,
            &pub_verif,
            ALG_SUITE_X25519_MLKEM768_AES256GCM,
            &aad,
            250_000
        ),
        Err(ErrorEnkripsi::TandaTanganTidakSah)
    );

    // Uji negatif 2: kunci sah tenant A ditolak di HP tenant B.
    let mut aad_b = aad;
    aad_b.tenant_id = *tenant_b.as_bytes();
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &bertanda,
            &pub_verif,
            ALG_SUITE_X25519_MLKEM768_AES256GCM,
            &aad_b,
            250_000
        ),
        Err(ErrorEnkripsi::KunciTidakCocok)
    );
}

#[test]
fn guard_kunci_pensiun_tidak_boleh_dihapus_bila_masih_ada_hp() {
    assert!(!boleh_hapus_kunci_pensiun(1));
    assert!(!boleh_hapus_kunci_pensiun(8));
    assert!(boleh_hapus_kunci_pensiun(0));
}

#[test]
fn migrasi_0014_punya_rls_antibocor_dan_tanpa_kolom_kunci_privat() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sql_path =
        manifest_dir.join("../../server/migrations/0014_kunci_enkripsi_dan_antibocor.sql");
    let sql = fs::read_to_string(&sql_path).unwrap();

    assert!(sql.contains("ENABLE ROW LEVEL SECURITY"));
    assert!(sql.contains("FORCE ROW LEVEL SECURITY"));
    assert!(sql.contains("'server_enc_key'"));
    assert!(sql.contains("'harga_setor'"));
    assert!(sql.contains("'consignment_cost'"));
    assert!(sql.contains("'supplier_cost'"));
    assert!(sql.contains("server_encryption_key_one_active"));
    assert!(sql.contains("server_encryption_key_status_guard"));

    // Pastikan tidak ada definisi kolom kunci privat di tabel server_encryption_key.
    let tabel_bagian = sql
        .split("CREATE TABLE server_encryption_key")
        .nth(1)
        .unwrap();
    let definisi_tabel = tabel_bagian.split(");").next().unwrap();
    assert!(!definisi_tabel.contains("x25519_priv"));
    assert!(!definisi_tabel.contains("mlkem768_priv"));
    assert!(!definisi_tabel.contains("private_key"));
}
