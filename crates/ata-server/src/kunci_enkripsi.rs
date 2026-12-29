//! Pengelolaan kunci publik enkripsi server bertanda tangan Ed25519 dan guard rotasi (`4P.2`).
//!
//! Catatan keamanan:
//! - Kunci privat `X25519`/`ML-KEM-768` **tidak pernah** disimpan di tabel PostgreSQL
//!   `server_encryption_key` maupun di repo git.
//! - Fungsi penandatanganan memakai `aws-lc-rs::signature::Ed25519KeyPair` dan format payload
//!   baku `ata_core::enkripsi_offline::KunciPublikServerBertanda::payload_tanda_tangan`.
//! - Kunci pensiun tidak boleh dihapus/ditandai `purged` selama masih ada HP yang mungkin
//!   memakainya (lihat `ROADMAP.md` sisa `4P.2`).

use ata_core::enkripsi_offline::{ErrorEnkripsi, KunciPublikServer, KunciPublikServerBertanda};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use deadpool_postgres::Client;
use uuid::Uuid;

/// Menandatangani kunci publik enkripsi server memakai format v2 (`ata.server_enc_key.v2`)
/// dan seed Ed25519 (32 byte) milik server.
///
/// Mengembalikan paket [`KunciPublikServerBertanda`] beserta kunci verifikasi publik Ed25519
/// (32 byte) agar pemanggil dapat menguji/mengirimnya ke HP.
pub fn tandatangani_kunci_publik_ed25519(
    tenant_id: Uuid,
    alg_suite: u32,
    kunci_publik: KunciPublikServer,
    seed_ed25519: &[u8; 32],
) -> Result<(KunciPublikServerBertanda, [u8; 32]), ErrorEnkripsi> {
    let keypair = Ed25519KeyPair::from_seed_unchecked(seed_ed25519)
        .map_err(|_| ErrorEnkripsi::KunciTidakValid)?;
    let tenant_bytes = *tenant_id.as_bytes();
    let payload =
        KunciPublikServerBertanda::payload_tanda_tangan(&tenant_bytes, alg_suite, &kunci_publik);
    let sig_raw = keypair.sign(&payload);

    let mut tanda_tangan_ed25519 = [0u8; 64];
    if sig_raw.as_ref().len() != 64 {
        return Err(ErrorEnkripsi::KriptoGagal);
    }
    tanda_tangan_ed25519.copy_from_slice(sig_raw.as_ref());

    let mut pub_verif = [0u8; 32];
    let pk_bytes = keypair.public_key().as_ref();
    if pk_bytes.len() != 32 {
        return Err(ErrorEnkripsi::KriptoGagal);
    }
    pub_verif.copy_from_slice(pk_bytes);

    Ok((
        KunciPublikServerBertanda {
            tenant_id: tenant_bytes,
            alg_suite,
            kunci_publik,
            tanda_tangan_ed25519,
        },
        pub_verif,
    ))
}

/// Menentukan apakah kunci pensiun aman ditandai `purged`.
///
/// Aturan `4P.2`: **kunci pensiun tidak boleh dihapus selama masih ada HP yang mungkin memakainya.**
#[must_use]
pub const fn boleh_hapus_kunci_pensiun(jumlah_hp_belum_rotasi: u64) -> bool {
    jumlah_hp_belum_rotasi == 0
}

/// Menyimpan kunci publik enkripsi aktif baru untuk `tenant_id` (harus di dalam transaksi ber-RLS).
pub async fn simpan_kunci_publik_aktif(
    client: &Client,
    tenant_id: Uuid,
    alg_suite: i32,
    kunci_bertanda: &KunciPublikServerBertanda,
) -> Result<(), String> {
    if kunci_bertanda.tenant_id != *tenant_id.as_bytes() {
        return Err("tenant_id pada kunci bertanda tidak cocok dengan target tenant".to_owned());
    }
    let alg_u32 = u32::try_from(alg_suite)
        .map_err(|_| format!("alg_suite tidak valid (negatif): {alg_suite}"))?;
    if kunci_bertanda.alg_suite != alg_u32 {
        return Err("alg_suite pada kunci bertanda tidak cocok dengan parameter".to_owned());
    }
    let enc_key_id = Uuid::from_bytes(kunci_bertanda.kunci_publik.enc_key_id);
    client
        .execute(
            "INSERT INTO server_encryption_key \
             (tenant_id, enc_key_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, status) \
             VALUES ($1, $2, $3, $4, $5, $6, 'active')",
            &[
                &tenant_id,
                &enc_key_id,
                &alg_suite,
                &kunci_bertanda.kunci_publik.x25519_pub.as_slice(),
                &kunci_bertanda.kunci_publik.mlkem768_pub.as_slice(),
                &kunci_bertanda.tanda_tangan_ed25519.as_slice(),
            ],
        )
        .await
        .map_err(|e| format!("gagal menyimpan kunci publik enkripsi server: {e}"))?;
    Ok(())
}

/// Memensiunkan kunci aktif saat ini (transisi `active -> retired`) agar kunci baru dapat dipasang.
pub async fn pensiunkan_kunci_aktif(
    client: &Client,
    tenant_id: Uuid,
    enc_key_id: Uuid,
) -> Result<u64, String> {
    let baris = client
        .execute(
            "UPDATE server_encryption_key \
             SET status = 'retired', retired_at = now() \
             WHERE tenant_id = $1 AND enc_key_id = $2 AND status = 'active'",
            &[&tenant_id, &enc_key_id],
        )
        .await
        .map_err(|e| format!("gagal memensiunkan kunci enkripsi server: {e}"))?;
    Ok(baris)
}

/// Menandai kunci pensiun sebagai `purged` hanya jika tidak ada lagi HP yang mungkin memakainya.
pub async fn hapus_kunci_pensiun_aman(
    client: &Client,
    tenant_id: Uuid,
    enc_key_id: Uuid,
    jumlah_hp_belum_rotasi: u64,
) -> Result<u64, String> {
    if !boleh_hapus_kunci_pensiun(jumlah_hp_belum_rotasi) {
        return Err(format!(
            "kunci pensiun tidak boleh dihapus: masih ada {jumlah_hp_belum_rotasi} HP yang mungkin memakainya"
        ));
    }
    let baris = client
        .execute(
            "UPDATE server_encryption_key \
             SET status = 'purged', purged_at = now() \
             WHERE tenant_id = $1 AND enc_key_id = $2 AND status = 'retired'",
            &[&tenant_id, &enc_key_id],
        )
        .await
        .map_err(|e| format!("gagal menandai kunci pensiun purged: {e}"))?;
    Ok(baris)
}
