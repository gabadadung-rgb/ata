//! Tes bukti perilaku `aws-lc-rs 1.20.0` untuk verifikasi Ed25519 di `ata-server` (`BUG-0065`).
//!
//! Memeriksa secara empiris bagaimana `aws_lc_rs::signature::UnparsedPublicKey::new(&ED25519, ...).verify(...)`
//! (dipakai di `ata_server::enroll::verifikasi_bukti_kunci` dan `ata_server::downlink::VerifierEd25519Map`)
//! menangani:
//! 1. Tanda tangan sah kanonis (`S < L`).
//! 2. Tanda tangan non-kanonis (`S' = S + L`, malleability RFC 8032).
//! 3. Kunci publik lemah / berorde kecil (titik identitas `[0x01, 0..]`, titik nol `[0x00; 32]`,
//!    dan titik non-kanonis `y = p`).

use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

/// Orde subgrup utama Ed25519 `L = 2^252 + 27742317777372353535851937790883648493` (little-endian).
const ED25519_L_LE: [u8; 32] = [
    0xED, 0xD3, 0xF5, 0x5C, 0x1A, 0x63, 0x12, 0x58, 0xD6, 0x9C, 0xF7, 0xA2, 0xDE, 0xF9, 0xDE, 0x14,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
];

fn tambah_le_32(a: &[u8; 32], b: &[u8; 32]) -> ([u8; 32], bool) {
    let mut out = [0u8; 32];
    let mut carry: u16 = 0;
    for i in 0..32 {
        let sum = u16::from(a[i]) + u16::from(b[i]) + carry;
        out[i] = (sum & 0xFF) as u8;
        carry = sum >> 8;
    }
    (out, carry != 0)
}

#[test]
fn aws_lc_rs_menolak_tanda_tangan_non_kanonis_s_lebih_dari_atau_sama_dengan_l() {
    let seed = [0x42u8; 32];
    let kp = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let pk = kp.public_key().as_ref();
    let pesan = b"ata-uji-ed25519-non-kanonis";

    let sig_sah = kp.sign(pesan);
    let mut sig_arr = [0u8; 64];
    sig_arr.copy_from_slice(sig_sah.as_ref());

    let verifier = UnparsedPublicKey::new(&ED25519, pk);
    assert!(verifier.verify(pesan, &sig_arr).is_ok());

    let mut s_asli = [0u8; 32];
    s_asli.copy_from_slice(&sig_arr[32..64]);
    let (s_non_kanonis, overflow) = tambah_le_32(&s_asli, &ED25519_L_LE);
    assert!(!overflow, "S + L tidak boleh overflow untuk vektor uji ini");

    let mut sig_non_kanonis = sig_arr;
    sig_non_kanonis[32..64].copy_from_slice(&s_non_kanonis);

    let hasil = verifier.verify(pesan, &sig_non_kanonis);
    println!(
        "HASIL_S_GE_L={}",
        if hasil.is_ok() { "DITERIMA" } else { "DITOLAK" }
    );
    assert!(
        hasil.is_err(),
        "aws-lc-rs wajib menolak tanda tangan Ed25519 non-kanonis (S >= L)"
    );
}

#[test]
fn aws_lc_rs_laporan_kunci_publik_lemah_dan_non_kanonis() {
    let pesan = b"ata-uji-ed25519-kunci-lemah";

    let mut pk_identitas = [0u8; 32];
    pk_identitas[0] = 0x01;
    let mut sig_trivial = [0u8; 64];
    sig_trivial[0] = 0x01;

    let pk_nol = [0u8; 32];
    let sig_nol = [0u8; 64];

    let mut pk_y_p = [0xFFu8; 32];
    pk_y_p[0] = 0xED;
    pk_y_p[31] = 0x7F;

    let h_id = UnparsedPublicKey::new(&ED25519, &pk_identitas).verify(pesan, &sig_trivial);
    let h_nol = UnparsedPublicKey::new(&ED25519, &pk_nol).verify(pesan, &sig_nol);
    let h_yp = UnparsedPublicKey::new(&ED25519, &pk_y_p).verify(pesan, &sig_trivial);

    println!(
        "HASIL_PK_IDENTITAS={}",
        if h_id.is_ok() { "DITERIMA" } else { "DITOLAK" }
    );
    println!(
        "HASIL_PK_NOL={}",
        if h_nol.is_ok() { "DITERIMA" } else { "DITOLAK" }
    );
    println!(
        "HASIL_PK_Y_P={}",
        if h_yp.is_ok() { "DITERIMA" } else { "DITOLAK" }
    );
}

#[test]
fn enroll_dan_downlink_menolak_kunci_identitas_dan_menerima_tanda_tangan_sah() {
    use ata_core::sinkron_turun::PemverifikasiTandaTangan;
    use ata_server::downlink::VerifierEd25519Map;
    use ata_server::enroll::{DaftarPerangkatMasuk, pesan_bukti_kunci, verifikasi_bukti_kunci};
    use uuid::Uuid;

    let tenant_id = Uuid::now_v7();
    let key_id = Uuid::now_v7();
    let code_hash = [0xAAu8; 32];
    let pesan_hash = [0xBBu8; 32];

    // Kunci lemah / non-kanonis yang wajib ditolak kedua jalur.
    let mut pk_identitas = [0u8; 32];
    pk_identitas[0] = 0x01;
    let mut sig_trivial = [0u8; 64];
    sig_trivial[0] = 0x01;

    let pk_nol = [0u8; 32];
    let sig_nol = [0u8; 64];

    let mut pk_y_p = [0xFFu8; 32];
    pk_y_p[0] = 0xED;
    pk_y_p[31] = 0x7F;

    for (nama, pk, sig) in [
        ("identitas", pk_identitas, sig_trivial),
        ("nol", pk_nol, sig_nol),
        ("y_sama_dengan_p", pk_y_p, sig_trivial),
    ] {
        let masuk = DaftarPerangkatMasuk {
            tenant_id,
            code_hash,
            public_key: pk,
            proof_signature: sig,
        };
        assert!(
            verifikasi_bukti_kunci(&masuk).is_err(),
            "enroll wajib menolak kunci lemah: {nama}"
        );

        let mut map = VerifierEd25519Map::baru();
        map.tambah_kunci(key_id, pk);
        assert!(
            !map.verifikasi_ed25519(key_id.as_bytes(), &pesan_hash, &sig),
            "downlink wajib menolak kunci lemah: {nama}"
        );
    }

    // Tanda tangan sah kanonis wajib tetap diterima di kedua jalur.
    let kp = Ed25519KeyPair::from_seed_unchecked(&[0x55u8; 32]).unwrap();
    let mut pk_sah = [0u8; 32];
    pk_sah.copy_from_slice(kp.public_key().as_ref());

    let pesan_enroll = pesan_bukti_kunci(tenant_id, &code_hash, &pk_sah);
    let mut sig_enroll = [0u8; 64];
    sig_enroll.copy_from_slice(kp.sign(&pesan_enroll).as_ref());
    let masuk_sah = DaftarPerangkatMasuk {
        tenant_id,
        code_hash,
        public_key: pk_sah,
        proof_signature: sig_enroll,
    };
    assert!(verifikasi_bukti_kunci(&masuk_sah).is_ok());

    let mut sig_downlink = [0u8; 64];
    sig_downlink.copy_from_slice(kp.sign(&pesan_hash).as_ref());
    let mut map_sah = VerifierEd25519Map::baru();
    map_sah.tambah_kunci(key_id, pk_sah);
    assert!(map_sah.verifikasi_ed25519(key_id.as_bytes(), &pesan_hash, &sig_downlink));
}
