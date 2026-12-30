//! Tes untuk `4P.2` (`ata_core::enkripsi_offline`):
//! - Roundtrip amplop enkripsi hibrida `X25519` + `ML-KEM-768` + `HKDF-SHA256`
//!   untuk `AES-256-GCM` dan `CHACHA20-POLY1305` (termasuk harga bonus `Rp 0`).
//! - Uji negatif AAD, ciphertext, nonce, KEM, `alg_suite`, dan kunci ephemeral.
//! - Uji verifikasi tanda tangan Ed25519 kunci publik server (positif & negatif).
//! - Uji ekspor/muat kunci privat server dan rotasi kunci masa transisi.
//! - Uji `SesiPemilik` (aktif, *idle lock*, kedaluwarsa, kunci manual, dan **jam mundur**).

use ata_core::enkripsi_offline::{
    ALG_SUITE_X25519_MLKEM768_AES256GCM, ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305, ErrorEnkripsi,
    KonteksAad, KunciPrivatServer, KunciPublikServer, KunciPublikServerBertanda, RotasiKunciServer,
    SesiPemilik, dekripsi_nominal_rupiah, enkripsi_nominal_rupiah_terverifikasi,
};
use ed25519_dalek::{Signer, SigningKey};

fn tandatangani_kunci_uji(
    tenant_id: [u8; 16],
    alg_suite: u32,
    pub_k: &KunciPublikServer,
) -> (KunciPublikServerBertanda, [u8; 32]) {
    let signing_key = SigningKey::from_bytes(&[77u8; 32]);
    let verifying_bytes = signing_key.verifying_key().to_bytes();
    let payload = KunciPublikServerBertanda::payload_tanda_tangan(&tenant_id, alg_suite, pub_k);
    let sig = signing_key.sign(&payload).to_bytes();
    (
        KunciPublikServerBertanda {
            tenant_id,
            alg_suite,
            kunci_publik: pub_k.clone(),
            tanda_tangan_ed25519: sig,
        },
        verifying_bytes,
    )
}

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
        let (bertanda, vk) = tandatangani_kunci_uji(aad.tenant_id, suite, &pub_k);
        for nominal in [0_i64, 5_000, 125_500, 999_999_999] {
            let amplop =
                enkripsi_nominal_rupiah_terverifikasi(&bertanda, &vk, suite, &aad, nominal)
                    .unwrap();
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
    let suite = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    let (bertanda, vk) = tandatangani_kunci_uji(aad.tenant_id, suite, &pub_k);
    let amplop =
        enkripsi_nominal_rupiah_terverifikasi(&bertanda, &vk, suite, &aad, 42_000).unwrap();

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
fn uji_negatif_ubah_ciphertext_nonce_kem_ephemeral_atau_alg_suite() {
    let key_id = [11u8; 16];
    let (pub_k, priv_k) = KunciPrivatServer::buat_pasangan(key_id).unwrap();
    let aad = contoh_aad(key_id);
    let suite = ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305;
    let (bertanda, vk) = tandatangani_kunci_uji(aad.tenant_id, suite, &pub_k);
    let amplop =
        enkripsi_nominal_rupiah_terverifikasi(&bertanda, &vk, suite, &aad, 15_000).unwrap();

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

    let mut kem_rusak = amplop.clone();
    kem_rusak.mlkem_ciphertext[0] ^= 0x01;
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &kem_rusak, &aad),
        Err(ErrorEnkripsi::KriptoGagal)
    );

    let mut eph_rusak = amplop.clone();
    eph_rusak.x25519_ephemeral_pub[0] ^= 0x01;
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &eph_rusak, &aad),
        Err(ErrorEnkripsi::KriptoGagal)
    );

    // Ganti alg_suite harus gagal (HKDF mengikat alg_suite).
    let mut suite_diubah = amplop;
    suite_diubah.alg_suite = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &suite_diubah, &aad),
        Err(ErrorEnkripsi::KriptoGagal)
    );
}

#[test]
fn uji_negatif_kunci_beda_alg_suite_dan_nominal_negatif() {
    let (pub_k, _priv_k) = KunciPrivatServer::buat_pasangan([20u8; 16]).unwrap();
    let (_pub_lain, priv_lain) = KunciPrivatServer::buat_pasangan([21u8; 16]).unwrap();
    let aad = contoh_aad([20u8; 16]);
    let suite_aes = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    let (bertanda_aes, vk_aes) = tandatangani_kunci_uji(aad.tenant_id, suite_aes, &pub_k);
    let (bertanda_99, vk_99) = tandatangani_kunci_uji(aad.tenant_id, 99, &pub_k);

    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(&bertanda_aes, &vk_aes, suite_aes, &aad, -1),
        Err(ErrorEnkripsi::NominalNegatif { nilai: -1 })
    );
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(&bertanda_99, &vk_99, 99, &aad, 1_000),
        Err(ErrorEnkripsi::AlgSuiteTidakDikenal { alg_suite: 99 })
    );

    let amplop =
        enkripsi_nominal_rupiah_terverifikasi(&bertanda_aes, &vk_aes, suite_aes, &aad, 1_000)
            .unwrap();
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_lain, &amplop, &aad),
        Err(ErrorEnkripsi::KunciTidakCocok)
    );
}

#[test]
fn verifikasi_tanda_tangan_ed25519_v2_kunci_publik_server() {
    let key_id = [30u8; 16];
    let tenant_a = [1u8; 16];
    let tenant_b = [9u8; 16];
    let suite_aes = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    let suite_chacha = ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305;

    let (pub_k, priv_k) = KunciPrivatServer::buat_pasangan(key_id).unwrap();
    let signing_key = SigningKey::from_bytes(&[42u8; 32]);
    let verifying_bytes = signing_key.verifying_key().to_bytes();
    let payload_v2 = KunciPublikServerBertanda::payload_tanda_tangan(&tenant_a, suite_aes, &pub_k);
    let sig = signing_key.sign(&payload_v2).to_bytes();

    let bertanda = KunciPublikServerBertanda {
        tenant_id: tenant_a,
        alg_suite: suite_aes,
        kunci_publik: pub_k.clone(),
        tanda_tangan_ed25519: sig,
    };
    let aad_a = contoh_aad(key_id);

    // Sah -> enkripsi & dekripsi berhasil.
    let amplop = enkripsi_nominal_rupiah_terverifikasi(
        &bertanda,
        &verifying_bytes,
        suite_aes,
        &aad_a,
        75_000,
    )
    .unwrap();
    assert_eq!(
        dekripsi_nominal_rupiah(&priv_k, &amplop, &aad_a),
        Ok(75_000)
    );

    // Uji negatif 1: ubah 1 byte tanda tangan.
    let mut sig_rusak = bertanda.clone();
    sig_rusak.tanda_tangan_ed25519[0] ^= 0x01;
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &sig_rusak,
            &verifying_bytes,
            suite_aes,
            &aad_a,
            75_000
        ),
        Err(ErrorEnkripsi::TandaTanganTidakSah)
    );

    // Uji negatif 2: ubah 1 byte kunci publik server.
    let mut pub_rusak = bertanda.clone();
    pub_rusak.kunci_publik.x25519_pub[0] ^= 0x01;
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &pub_rusak,
            &verifying_bytes,
            suite_aes,
            &aad_a,
            75_000
        ),
        Err(ErrorEnkripsi::TandaTanganTidakSah)
    );

    // Uji negatif 3: kunci verifikasi Ed25519 salah.
    let vk_salah = SigningKey::from_bytes(&[99u8; 32])
        .verifying_key()
        .to_bytes();
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(&bertanda, &vk_salah, suite_aes, &aad_a, 75_000),
        Err(ErrorEnkripsi::TandaTanganTidakSah)
    );

    // Uji negatif 4: kunci yang ditandatangani SAH untuk tenant A ditolak di HP tenant B.
    let mut aad_b = aad_a;
    aad_b.tenant_id = tenant_b;
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &bertanda,
            &verifying_bytes,
            suite_aes,
            &aad_b,
            75_000
        ),
        Err(ErrorEnkripsi::KunciTidakCocok)
    );

    // Uji negatif 5: tenant_id pada struct diubah ke B tanpa tanda tangan ulang -> ditolak.
    let mut tenant_dipalsukan = bertanda.clone();
    tenant_dipalsukan.tenant_id = tenant_b;
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &tenant_dipalsukan,
            &verifying_bytes,
            suite_aes,
            &aad_b,
            75_000
        ),
        Err(ErrorEnkripsi::TandaTanganTidakSah)
    );

    // Uji negatif 6: alg_suite tidak cocok ditolak.
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &bertanda,
            &verifying_bytes,
            suite_chacha,
            &aad_a,
            75_000
        ),
        Err(ErrorEnkripsi::KunciTidakCocok)
    );

    // Uji negatif 7: alg_suite pada struct diubah tanpa tanda tangan ulang -> ditolak.
    let mut suite_dipalsukan = bertanda.clone();
    suite_dipalsukan.alg_suite = suite_chacha;
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &suite_dipalsukan,
            &verifying_bytes,
            suite_chacha,
            &aad_a,
            75_000
        ),
        Err(ErrorEnkripsi::TandaTanganTidakSah)
    );

    // Uji negatif 8: format lama v1 (ata.server_enc_key.v1 tanpa tenant_id/alg_suite) ditolak.
    let mut payload_v1 = Vec::new();
    payload_v1.extend_from_slice(b"ata.server_enc_key.v1");
    payload_v1.extend_from_slice(&pub_k.enc_key_id);
    payload_v1.extend_from_slice(&pub_k.x25519_pub);
    payload_v1.extend_from_slice(&(pub_k.mlkem768_pub.len() as u32).to_le_bytes());
    payload_v1.extend_from_slice(&pub_k.mlkem768_pub);
    let sig_v1 = signing_key.sign(&payload_v1).to_bytes();
    let bertanda_v1 = KunciPublikServerBertanda {
        tenant_id: tenant_a,
        alg_suite: suite_aes,
        kunci_publik: pub_k,
        tanda_tangan_ed25519: sig_v1,
    };
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(
            &bertanda_v1,
            &verifying_bytes,
            suite_aes,
            &aad_a,
            75_000
        ),
        Err(ErrorEnkripsi::TandaTanganTidakSah)
    );
}

#[test]
fn uji_negatif_tanda_tangan_ed25519_non_kanonis_ditolak_verify_strict() {
    let key_id = [31u8; 16];
    let tenant_a = [1u8; 16];
    let suite_aes = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    let (pub_k, _priv_k) = KunciPrivatServer::buat_pasangan(key_id).unwrap();

    // Titik identitas (small-order torsion point) pada Edwards25519:
    // encode(O) = [0x01, 0x00, ..., 0x00], R = O, s = 0.
    // Verifikasi non-strict bisa menerima pasangan torsion ini pada beberapa implementasi,
    // sedangkan verify_strict WAJIB menolaknya (BUG-0065).
    let mut torsion_point = [0u8; 32];
    torsion_point[0] = 0x01;
    let mut sig_non_kanonis = [0u8; 64];
    sig_non_kanonis[0..32].copy_from_slice(&torsion_point);

    let bertanda = KunciPublikServerBertanda {
        tenant_id: tenant_a,
        alg_suite: suite_aes,
        kunci_publik: pub_k,
        tanda_tangan_ed25519: sig_non_kanonis,
    };
    let aad = contoh_aad(key_id);
    assert_eq!(
        enkripsi_nominal_rupiah_terverifikasi(&bertanda, &torsion_point, suite_aes, &aad, 10_000),
        Err(ErrorEnkripsi::TandaTanganTidakSah)
    );
}

#[test]
fn ekspor_muat_dan_rotasi_kunci_privat_server() {
    let id_v1 = [51u8; 16];
    let id_v2 = [52u8; 16];
    let (pub_v1, priv_v1) = KunciPrivatServer::buat_pasangan(id_v1).unwrap();
    let (pub_v2, priv_v2) = KunciPrivatServer::buat_pasangan(id_v2).unwrap();

    // Simpan & muat kembali kunci v1.
    let rahasia_v1 = priv_v1.ekspor_rahasia();
    let priv_v1_dimuat = KunciPrivatServer::muat_dari_rahasia(&rahasia_v1).unwrap();
    assert_eq!(priv_v1_dimuat.kunci_publik(), pub_v1);

    let aad_v1 = contoh_aad(id_v1);
    let suite_v1 = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    let (bertanda_v1, vk_v1) = tandatangani_kunci_uji(aad_v1.tenant_id, suite_v1, &pub_v1);
    let amplop_v1 =
        enkripsi_nominal_rupiah_terverifikasi(&bertanda_v1, &vk_v1, suite_v1, &aad_v1, 12_345)
            .unwrap();

    let mut rotasi = RotasiKunciServer::baru(priv_v1_dimuat);
    assert_eq!(
        rotasi.dekripsi_nominal_rupiah(&amplop_v1, &aad_v1),
        Ok(12_345)
    );

    // Rotasi ke kunci v2: amplop lama v1 masih bisa didekripsi dari daftar pensiun.
    rotasi.rotasi(priv_v2).unwrap();
    assert_eq!(rotasi.aktif().enc_key_id(), id_v2);
    assert_eq!(rotasi.jumlah_pensiun(), 1);
    assert_eq!(
        rotasi.dekripsi_nominal_rupiah(&amplop_v1, &aad_v1),
        Ok(12_345)
    );

    let aad_v2 = contoh_aad(id_v2);
    let suite_v2 = ALG_SUITE_X25519_MLKEM768_CHACHA20POLY1305;
    let (bertanda_v2, vk_v2) = tandatangani_kunci_uji(aad_v2.tenant_id, suite_v2, &pub_v2);
    let amplop_v2 =
        enkripsi_nominal_rupiah_terverifikasi(&bertanda_v2, &vk_v2, suite_v2, &aad_v2, 67_890)
            .unwrap();
    assert_eq!(
        rotasi.dekripsi_nominal_rupiah(&amplop_v2, &aad_v2),
        Ok(67_890)
    );

    // Rotasi dengan ID yang sudah dipakai ditolak.
    let (_, duplikat) = KunciPrivatServer::buat_pasangan(id_v1).unwrap();
    assert_eq!(rotasi.rotasi(duplikat), Err(ErrorEnkripsi::KunciTidakCocok));

    // Hapus kunci pensiun sesudah masa transisi: amplop v1 ditolak KunciTidakDitemukan.
    assert!(rotasi.hapus_pensiun(id_v1));
    assert_eq!(rotasi.jumlah_pensiun(), 0);
    assert_eq!(
        rotasi.dekripsi_nominal_rupiah(&amplop_v1, &aad_v1),
        Err(ErrorEnkripsi::KunciTidakDitemukan)
    );
}

#[test]
fn sesi_pemilik_idle_lock_kedaluwarsa_dan_jam_mundur() {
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

    assert!(sesi.sentuh(4_000));
    assert!(sesi.ambil_token(8_000).is_some());

    // Diam >= 5.000 ms sejak sentuh terakhir (4.000) -> terkunci otomatis.
    assert_eq!(sesi.ambil_token(9_000), None);
    assert!(sesi.terkunci());
    assert!(!sesi.sentuh(9_100));

    // Uji jam mundur -> wajib langsung mengunci sesi dan menghapus token.
    let mut sesi_mundur = SesiPemilik::buka([10u8; 16], b"tok-m".to_vec(), 10_000, 60_000, 120_000);
    assert!(sesi_mundur.sentuh(12_000));
    assert_eq!(sesi_mundur.ambil_token(11_999), None);
    assert!(sesi_mundur.terkunci());
    // Bahkan bila jam maju kembali, sesi tetap terkunci.
    assert_eq!(sesi_mundur.ambil_token(12_500), None);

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

#[test]
fn sesi_pemilik_jam_dinding_dimundurkan_ke_sesudah_aktivitas_terakhir() {
    // Skenario: aktivitas terakhir pada t_mono = 10_000 ms (jam dinding 100_000 ms),
    // batas_idle = 5_000 ms, umur_maks = 60_000 ms.
    let t0_mono = 10_000_i64;
    let batas_idle = 5_000_i64;
    let mut sesi = SesiPemilik::buka(
        [11u8; 16],
        b"tok-mono".to_vec(),
        t0_mono,
        batas_idle,
        60_000,
    );

    // 6.000 ms berlalu menurut jam monotonik (elapsedRealtime = 16_000 ms),
    // meskipun pengguna memundurkan jam dinding ke 101_000 ms (masih "sesudah"
    // aktivitas terakhir jam dinding 100_000 ms).
    let _jam_dinding_dimundurkan = 101_000_i64;
    let t_sekarang_mono = t0_mono + 6_000;
    assert_eq!(sesi.ambil_token(t_sekarang_mono), None);
    assert!(sesi.terkunci());

    // Sebagai pembanding, jika pemanggil salah memakai jam dinding yang dimundurkan
    // (101_000 masih di antara terakhir_aktif=100_000 dan batas idle 105_000), sesi akan
    // tetap terbuka lebih lama dari seharusnya — inilah alasan wajib memakai elapsedRealtime.
    let mut sesi_salah_sumber = SesiPemilik::buka(
        [12u8; 16],
        b"tok-wall".to_vec(),
        100_000,
        batas_idle,
        60_000,
    );
    assert!(sesi_salah_sumber.ambil_token(101_000).is_some());
}
