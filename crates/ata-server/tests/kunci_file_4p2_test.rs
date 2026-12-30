//! Tes unit PR-3 `4P.2` pada `ata-server` (berjalan tanpa PostgreSQL):
//! - Pemuatan berkas kunci privat `X25519`/`ML-KEM-768` dan *seed* Ed25519 berizin `0600`.
//! - Penolakan berkas berizin longgar (`0644`), symlink, format rusak, panjang salah, dan ID duplikat.
//! - Roundtrip `PerubahanAmanKasir::ServerEncKey` -> `sync_change_log` JSONB -> `DownlinkChange`.
//! - Validasi `max_entity_tag` pada `DownlinkRequestValid::dari_query`.

use std::fs;

use ata_core::enkripsi_offline::{
    ALG_SUITE_X25519_MLKEM768_AES256GCM, ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305, KonteksAad,
    KunciPrivatServer, dekripsi_nominal_rupiah, enkripsi_nominal_rupiah_terverifikasi,
};
use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_server::downlink::{
    DownlinkQuery, DownlinkRequestValid, ErrorValidasiDownlink, OperasiSync, PerubahanAmanKasir,
    TAG_SERVER_ENC_KEY, bangun_downlink_change,
};
use ata_server::kunci_enkripsi::tandatangani_kunci_publik_ed25519;
use ata_server::kunci_file::{
    kunci_verifikasi_dari_seed, muat_kunci_privat_dari_file, muat_seed_ed25519_dari_file,
    simpan_kunci_privat_baru_0600, simpan_seed_ed25519_baru_0600,
};
use uuid::Uuid;

#[test]
fn simpan_dan_muat_seed_ed25519_dan_kunci_privat_0600() {
    let dir = tempfile::tempdir().unwrap();
    let seed_path = dir.path().join("ed25519.seed");
    let keys_path = dir.path().join("enc_keys.bin");

    let seed = [0x33u8; 32];
    simpan_seed_ed25519_baru_0600(&seed_path, &seed).unwrap();
    let seed_baca = muat_seed_ed25519_dari_file(&seed_path).unwrap();
    assert_eq!(*seed_baca, seed);
    let vk = kunci_verifikasi_dari_seed(&seed_baca).unwrap();
    assert_eq!(vk.len(), 32);

    let (pub1, priv1) = KunciPrivatServer::buat_pasangan([0x11u8; 16]).unwrap();
    let (_pub2, priv2) = KunciPrivatServer::buat_pasangan([0x22u8; 16]).unwrap();
    simpan_kunci_privat_baru_0600(&keys_path, &[priv1, priv2]).unwrap();

    let dimuat = muat_kunci_privat_dari_file(&keys_path).unwrap();
    assert_eq!(dimuat.len(), 2);
    assert_eq!(dimuat[0].kunci_publik(), pub1);

    // Pastikan kunci hasil muat dapat mendekripsi amplop terverifikasi.
    let tenant_id = Uuid::from_bytes([1u8; 16]);
    let aad = KonteksAad {
        tenant_id: [1u8; 16],
        device_id: [2u8; 16],
        command_id: [3u8; 16],
        enc_key_id: [0x11u8; 16],
        line_no: 1,
        product_id: [4u8; 16],
    };
    let (bertanda, verif_pk) = tandatangani_kunci_publik_ed25519(
        tenant_id,
        ALG_SUITE_X25519_MLKEM768_AES256GCM,
        pub1,
        &seed,
    )
    .unwrap();
    let amplop = enkripsi_nominal_rupiah_terverifikasi(
        &bertanda,
        &verif_pk,
        ALG_SUITE_X25519_MLKEM768_AES256GCM,
        &aad,
        50_000,
    )
    .unwrap();
    assert_eq!(
        dekripsi_nominal_rupiah(&dimuat[0], &amplop, &aad),
        Ok(50_000)
    );
}

#[cfg(unix)]
#[test]
fn tolak_berkas_kunci_berizin_terlalu_longgar_dan_symlink() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let seed_path = dir.path().join("seed_0644.bin");
    let keys_path = dir.path().join("keys_0644.bin");

    simpan_seed_ed25519_baru_0600(&seed_path, &[0x44u8; 32]).unwrap();
    fs::set_permissions(&seed_path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        muat_seed_ed25519_dari_file(&seed_path).is_err(),
        "seed 0644 wajib ditolak"
    );

    let (_pub1, priv1) = KunciPrivatServer::buat_pasangan([0x12u8; 16]).unwrap();
    simpan_kunci_privat_baru_0600(&keys_path, &[priv1]).unwrap();
    fs::set_permissions(&keys_path, fs::Permissions::from_mode(0o640)).unwrap();
    assert!(
        muat_kunci_privat_dari_file(&keys_path).is_err(),
        "berkas kunci 0640 wajib ditolak"
    );

    // Symlink wajib ditolak meskipun target berizin 0600.
    let target_ok = dir.path().join("seed_ok.bin");
    let link = dir.path().join("seed_link.bin");
    simpan_seed_ed25519_baru_0600(&target_ok, &[0x55u8; 32]).unwrap();
    std::os::unix::fs::symlink(&target_ok, &link).unwrap();
    assert!(
        muat_seed_ed25519_dari_file(&link).is_err(),
        "symlink berkas kunci wajib ditolak"
    );
}

#[test]
fn tolak_berkas_kunci_rusak_dan_id_duplikat() {
    let dir = tempfile::tempdir().unwrap();
    let rusak_path = dir.path().join("rusak.bin");
    fs::write(&rusak_path, b"BUKAN_FORMAT_VALID").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&rusak_path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert!(muat_kunci_privat_dari_file(&rusak_path).is_err());

    let dup_path = dir.path().join("dup.bin");
    let (_p1, k1) = KunciPrivatServer::buat_pasangan([0xAAu8; 16]).unwrap();
    let (_p2, k2) = KunciPrivatServer::buat_pasangan([0xAAu8; 16]).unwrap();
    assert!(simpan_kunci_privat_baru_0600(&dup_path, &[k1, k2]).is_err());
}

#[test]
fn server_enc_key_roundtrip_log_ke_downlink_change_tanpa_kunci_privat() {
    let tenant_id = Uuid::from_bytes([1u8; 16]);
    let enc_key_id = [0x77u8; 16];
    let (pub_k, _priv_k) = KunciPrivatServer::buat_pasangan(enc_key_id).unwrap();
    let (bertanda, _vk) = tandatangani_kunci_publik_ed25519(
        tenant_id,
        ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305,
        pub_k,
        &[0x88u8; 32],
    )
    .unwrap();

    let perubahan = PerubahanAmanKasir::ServerEncKey {
        enc_key_id: Uuid::from_bytes(enc_key_id),
        alg_suite: ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305,
        x25519_pub: bertanda.kunci_publik.x25519_pub,
        mlkem768_pub: bertanda.kunci_publik.mlkem768_pub.clone(),
        signature_ed25519: bertanda.tanda_tangan_ed25519,
    };

    let (store_opt, entity_type, _entity_key, payload) = perubahan.ke_baris_log().unwrap();
    assert_eq!(store_opt, None);
    assert_eq!(entity_type, "server_enc_key");

    let payload_str = payload.to_string();
    assert!(!payload_str.contains("private_key"));
    assert!(!payload_str.contains("x25519_priv"));
    assert!(!payload_str.contains("mlkem768_priv"));
    assert!(!payload_str.contains("status"));

    let dc =
        bangun_downlink_change(10, entity_type, OperasiSync::Upsert.ke_sql(), &payload).unwrap();
    match dc.entity {
        Some(Entity::ServerEncKey(k)) => {
            assert_eq!(k.enc_key_id, enc_key_id.to_vec());
            assert_eq!(k.alg_suite, ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305);
            assert_eq!(k.x25519_pub, bertanda.kunci_publik.x25519_pub.to_vec());
            assert_eq!(k.mlkem768_pub, bertanda.kunci_publik.mlkem768_pub);
            assert_eq!(k.signature_ed25519, bertanda.tanda_tangan_ed25519.to_vec());
        }
        other => panic!("diharapkan Entity::ServerEncKey, dapat {other:?}"),
    }
}

#[test]
fn validasi_max_entity_tag_pada_downlink_query() {
    let q_ok = DownlinkQuery {
        tenant_id: "11111111-1111-4111-8111-111111111111".to_owned(),
        store_id: "22222222-2222-4222-8222-222222222222".to_owned(),
        cursor: 0,
        limit: Some(10),
        epoch: None,
        cursor_token: None,
        max_entity_tag: Some(TAG_SERVER_ENC_KEY),
    };
    let valid = DownlinkRequestValid::dari_query(&q_ok).unwrap();
    assert_eq!(valid.max_entity_tag, Some(16));

    let q_neg = DownlinkQuery {
        max_entity_tag: Some(-1),
        ..q_ok
    };
    assert!(matches!(
        DownlinkRequestValid::dari_query(&q_neg),
        Err(ErrorValidasiDownlink::MasukanTidakValid(_))
    ));
}

#[test]
fn muat_konfig_kunci_dari_env_lengkap_setengah_dan_debug_aman() {
    use ata_server::downlink::ke_hex;
    use ata_server::kunci_file::muat_konfig_kunci_dari_env;

    // 1) Dua-duanya tidak diisi / kosong -> Ok(None) (fitur mati, server tetap jalan).
    assert!(muat_konfig_kunci_dari_env(None, None).unwrap().is_none());
    assert!(
        muat_konfig_kunci_dari_env(Some("  "), Some(""))
            .unwrap()
            .is_none()
    );

    let dir = tempfile::tempdir().unwrap();
    let seed_path = dir.path().join("ed25519.seed");
    let keys_path = dir.path().join("enc_keys.bin");
    let seed = [0x91u8; 32];
    simpan_seed_ed25519_baru_0600(&seed_path, &seed).unwrap();
    let (_pub1, priv1) = KunciPrivatServer::buat_pasangan([0x92u8; 16]).unwrap();
    simpan_kunci_privat_baru_0600(&keys_path, &[priv1]).unwrap();

    let keys_str = keys_path.to_str().unwrap();
    let seed_str = seed_path.to_str().unwrap();

    // 2) Hanya salah satu diisi -> wajib gagal (menolak start).
    assert!(muat_konfig_kunci_dari_env(Some(keys_str), None).is_err());
    assert!(muat_konfig_kunci_dari_env(None, Some(seed_str)).is_err());
    assert!(muat_konfig_kunci_dari_env(Some(keys_str), Some("   ")).is_err());

    // 3) Keduanya valid berizin 0600 -> Ok(Some(...)) dan Debug tidak membocorkan seed.
    let konfig = muat_konfig_kunci_dari_env(Some(keys_str), Some(seed_str))
        .unwrap()
        .unwrap();
    assert_eq!(konfig.kunci_privat.len(), 1);
    assert_eq!(
        konfig.verify_key_ed25519,
        kunci_verifikasi_dari_seed(&seed).unwrap()
    );
    let debug_str = format!("{konfig:?}");
    assert!(!debug_str.contains(&ke_hex(&seed)));
    assert!(!debug_str.contains(&ke_hex(&konfig.verify_key_ed25519)));

    // 4) Izin longgar (0644) -> wajib gagal (menolak start).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&seed_path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(muat_konfig_kunci_dari_env(Some(keys_str), Some(seed_str)).is_err());
    }

    // 5) Berkas rusak -> wajib gagal (menolak start).
    let rusak = dir.path().join("rusak_keys.bin");
    fs::write(&rusak, b"rusak").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&rusak, fs::Permissions::from_mode(0o600)).unwrap();
    }
    assert!(muat_konfig_kunci_dari_env(rusak.to_str(), Some(seed_str)).is_err());
}
