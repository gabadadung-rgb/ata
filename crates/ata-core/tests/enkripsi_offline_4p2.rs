//! Tes untuk `4P.2` (`ata_core::enkripsi_offline`):
//! - Roundtrip amplop enkripsi hibrida `X25519` + `ML-KEM-768` + `HKDF-SHA256`
//!   untuk `AES-256-GCM` dan `CHACHA20-POLY1305` (termasuk harga bonus `Rp 0`).
//! - Uji negatif perubahan 1 field AAD, perubahan 1 byte ciphertext/nonce/KEM,
//!   ketidakcocokan `enc_key_id`, `alg_suite` tak dikenal, dan nominal negatif.
//! - Uji `SesiPemilik` (aktif, *idle lock*, kedaluwarsa, kunci manual).

use ata_core::enkripsi_offline::{
    ALG_SUITE_X25519_MLKEM768_AES256GCM, ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305, ErrorEnkripsi,
    KonteksAad, KunciPrivatServer, SesiPemilik, dekripsi_nominal_rupiah, enkripsi_nominal_rupiah,
};

fn contoh_aad(enc_key_id: [u8; 16]) -> KonteksAad {
    KonteksAad {
        tenant_id: [1u8; 16],
        device_id: [2u8; 16],
        command_id: [3u8; 16],
        enc_key_id,
        line_no: 7,
        product_id: [4u8; 16],
    }
}

#[test]
fn roundtrip_aes256gcm_dan_chacha20poly1305() {
    let key_id = [9u8; 16];
    let (pub_k, priv_k) = KunciPrivatServer::buat_pasangan(key_id).unwrap();
    let aad = contoh_aad(key_id);

    for suite in [
        ALG_SUITE_X25519_MLKEM768_AES256GCM,
        ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305,
    ] {
        for nominal in [0_i64, 5_000, 125_500, 999_999_999] {
            let amplop = enkripsi_nominal_rupiah(&pub_k, suite, &aad, nominal).unwrap();
            let hasil = dekripsi_nominal_rupiah(&priv_k, &amplop, &aad).unwrap();
            assert_eq!(hasil, nominal);
        }
    }
}

#[test]
fn uji_negatif_ubah_satu_field_aad_ditolak() {
    let key_id = [10u8; 16];
    let (pub_k, priv_k) = KunciPrivatServer::buat_pasangan(key_id).unwrap();
    let aad = contoh_aad(key_id);
    let amplop =
        enkripsi_nominal_rupiah(&pub_k, ALG_SUITE_X25519_MLKEM768_AES256GCM, &aad, 42_000).unwrap();

    let mut aad_tenant = aad;
    aad_tenant.tenant_id[0] ^= 1;
    assert!(dekripsi_nominal_rupiah(&priv_k, &amplop, &aad_tenant).is_err());

    let mut aad_device = aad;
    aad_device.device_id[0] ^= 1;
    assert!(dekripsi_nominal_rupiah(&priv_k, &amplop, &aad_device).is_err());

    let mut aad_cmd = aad;
    aad_cmd.command_id[0] ^= 1;
    assert!(dekripsi_nominal_rupiah(&priv_k, &amplop, &aad_cmd).is_err());

    let mut aad_line = aad;
    aad_line.line_no += 1;
    assert!(dekripsi_nominal_rupiah(&priv_k, &amplop, &aad_line).is_err());

    let mut aad_prod = aad;
    aad_prod.product_id[0] ^= 1;
    assert!(dekripsi_nominal_rupiah(&priv_k, &amplop, &aad_prod).is_err());
}

#[test]
fn uji_negatif_ubah_ciphertext_nonce_atau_kem_ditolak() {
    let key_id = [11u8; 16];
    let (pub_k, priv_k) = KunciPrivatServer::buat_pasangan(key_id).unwrap();
    let aad = contoh_aad(key_id);
    let amplop = enkripsi_nominal_rupiah(
        &pub_k,
        ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305,
        &aad,
        15_000,
    )
    .unwrap();

    let mut ct_rusak = amplop.clone();
    ct_rusak.ciphertext_and_tag[0] ^= 0x01;
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &ct_rusak, &aad),
        Err(ErrorEnkripsi::KriptoGagal)
    );

    let mut nonce_rusak = amplop.clone();
    nonce_rusak.nonce[0] ^= 0x01;
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &nonce_rusak, &aad),
        Err(ErrorEnkripsi::KriptoGagal)
    );

    let mut kem_rusak = amplop;
    kem_rusak.mlkem_ciphertext[0] ^= 0x01;
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &kem_rusak, &aad),
        Err(ErrorEnkripsi::KriptoGagal)
    );
}

#[test]
fn uji_negatif_kunci_beda_alg_suite_dan_nominal_negatif() {
    let (pub_k, _priv_k) = KunciPrivatServer::buat_pasangan([20u8; 16]).unwrap();
    let (_pub_lain, priv_lain) = KunciPrivatServer::buat_pasangan([21u8; 16]).unwrap();
    let aad = contoh_aad([20u8; 16]);

    assert_eq!(
        enkripsi_nominal_rupiah(&pub_k, ALG_SUITE_X25519_MLKEM768_AES256GCM, &aad, -1),
        Err(ErrorEnkripsi::NominalNegatif { nilai: -1 })
    );
    assert_eq!(
        enkripsi_nominal_rupiah(&pub_k, 99, &aad, 1_000),
        Err(ErrorEnkripsi::AlgSuiteTidakDikenal { alg_suite: 99 })
    );

    let amplop =
        enkripsi_nominal_rupiah(&pub_k, ALG_SUITE_X25519_MLKEM768_AES256GCM, &aad, 1_000).unwrap();
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_lain, &amplop, &aad),
        Err(ErrorEnkripsi::KunciTidakCocok)
    );
}

#[test]
fn sesi_pemilik_idle_lock_dan_kedaluwarsa() {
    let mut sesi = SesiPemilik::buka(
        [7u8; 16],
        b"token-rahasia-123".to_vec(),
        1_000,
        5_000,
        20_000,
    );
    assert_eq!(sesi.actor_user_id(), [7u8; 16]);
    assert_eq!(
        sesi.ambil_token(2_000),
        Some(b"token-rahasia-123".as_slice())
    );

    // Sentuh memperpanjang batas idle (tetap tunduk pada umur maks).
    assert!(sesi.sentuh(4_000));
    assert!(sesi.ambil_token(8_000).is_some());

    // Diam >= 5.000 ms sejak sentuh terakhir (4.000) -> terkunci otomatis.
    assert_eq!(sesi.ambil_token(9_000), None);
    assert!(sesi.terkunci());
    // Tidak bisa dihidupkan kembali sesudah terkunci.
    assert!(!sesi.sentuh(9_100));

    // Uji batas umur maksimum.
    let mut sesi2 = SesiPemilik::buka([8u8; 16], b"tok-2".to_vec(), 1_000, 100_000, 3_000);
    assert!(sesi2.sentuh(2_500));
    assert_eq!(sesi2.ambil_token(4_000), None);
    assert!(sesi2.terkunci());

    // Uji kunci manual.
    let mut sesi3 = SesiPemilik::buka([9u8; 16], b"tok-3".to_vec(), 1_000, 10_000, 20_000);
    sesi3.kunci();
    assert!(sesi3.terkunci());
    assert_eq!(sesi3.ambil_token(1_100), None);
}
