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

/// Menyimpan kunci publik enkripsi aktif baru dan langsung menulis `upsert` `server_enc_key`
/// ke `sync_change_log` di dalam satu transaksi PostgreSQL ber-RLS.
pub async fn simpan_dan_siarkan_kunci_aktif_tx(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: Uuid,
    alg_suite: i32,
    kunci_bertanda: &KunciPublikServerBertanda,
) -> Result<i64, String> {
    if kunci_bertanda.tenant_id != *tenant_id.as_bytes() {
        return Err("tenant_id pada kunci bertanda tidak cocok dengan target tenant".to_owned());
    }
    let alg_u32 = u32::try_from(alg_suite)
        .map_err(|_| format!("alg_suite tidak valid (negatif): {alg_suite}"))?;
    if kunci_bertanda.alg_suite != alg_u32 {
        return Err("alg_suite pada kunci bertanda tidak cocok dengan parameter".to_owned());
    }
    let enc_key_id = Uuid::from_bytes(kunci_bertanda.kunci_publik.enc_key_id);
    tx.execute(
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

    let perubahan = crate::downlink::PerubahanAmanKasir::ServerEncKey {
        enc_key_id,
        alg_suite: alg_u32,
        x25519_pub: kunci_bertanda.kunci_publik.x25519_pub,
        mlkem768_pub: kunci_bertanda.kunci_publik.mlkem768_pub.clone(),
        signature_ed25519: kunci_bertanda.tanda_tangan_ed25519,
    };
    let seq = crate::store::StorePg::catat_perubahan_sync_tx(
        tx,
        tenant_id,
        crate::downlink::OperasiSync::Upsert,
        &perubahan,
    )
    .await
    .map_err(|e| format!("gagal mencatat upsert server_enc_key: {e}"))?;
    Ok(seq)
}

/// Mengganti kunci publik enkripsi aktif dalam **satu transaksi atomik**:
/// 1. Memensiunkan kunci lama (`active -> retired`) di `server_encryption_key`.
/// 2. Menulis **`delete`** kunci lama ke `sync_change_log` **TERLEBIH DAHULU** (`seq_delete`).
/// 3. Menyimpan kunci baru (`active`) di `server_encryption_key`.
/// 4. Menulis **`upsert`** kunci baru ke `sync_change_log` **SESUDAHNYA** (`seq_upsert`).
///
/// Urutan `delete` sebelum `upsert` wajib agar HP yang memiliki indeks unik `active = 1`
/// tidak pernah gagal saat menerapkan rotasi berurutan.
pub async fn ganti_kunci_aktif_tx(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: Uuid,
    kunci_lama_id: Uuid,
    alg_suite_baru: i32,
    kunci_baru: &KunciPublikServerBertanda,
) -> Result<(i64, i64), String> {
    let row_lama = tx
        .query_opt(
            "SELECT alg_suite, x25519_pub, mlkem768_pub, signature_ed25519 \
             FROM server_encryption_key \
             WHERE tenant_id = $1 AND enc_key_id = $2 AND status = 'active' \
             FOR UPDATE",
            &[&tenant_id, &kunci_lama_id],
        )
        .await
        .map_err(|e| format!("gagal membaca kunci aktif lama: {e}"))?
        .ok_or_else(|| "kunci aktif lama tidak ditemukan atau sudah pensiun".to_owned())?;

    let alg_lama_i32: i32 = row_lama
        .try_get("alg_suite")
        .map_err(|e| format!("kolom alg_suite lama tidak terbaca: {e}"))?;
    let alg_lama = u32::try_from(alg_lama_i32)
        .map_err(|_| format!("alg_suite lama tidak valid: {alg_lama_i32}"))?;
    let x_vec: Vec<u8> = row_lama
        .try_get("x25519_pub")
        .map_err(|e| format!("kolom x25519_pub lama tidak terbaca: {e}"))?;
    let x25519_pub_lama: [u8; 32] = x_vec
        .try_into()
        .map_err(|_| "panjang x25519_pub lama bukan 32 byte".to_owned())?;
    let mlkem768_pub_lama: Vec<u8> = row_lama
        .try_get("mlkem768_pub")
        .map_err(|e| format!("kolom mlkem768_pub lama tidak terbaca: {e}"))?;
    let sig_vec: Vec<u8> = row_lama
        .try_get("signature_ed25519")
        .map_err(|e| format!("kolom signature_ed25519 lama tidak terbaca: {e}"))?;
    let signature_ed25519_lama: [u8; 64] = sig_vec
        .try_into()
        .map_err(|_| "panjang signature_ed25519 lama bukan 64 byte".to_owned())?;

    let pensiun = tx
        .execute(
            "UPDATE server_encryption_key \
             SET status = 'retired', retired_at = now() \
             WHERE tenant_id = $1 AND enc_key_id = $2 AND status = 'active'",
            &[&tenant_id, &kunci_lama_id],
        )
        .await
        .map_err(|e| format!("gagal memensiunkan kunci aktif lama: {e}"))?;
    if pensiun != 1 {
        return Err("gagal memensiunkan tepat satu kunci aktif lama".to_owned());
    }

    // Wajib tulis "delete" kunci lama SEBELUM "upsert" kunci baru.
    let perubahan_hapus = crate::downlink::PerubahanAmanKasir::ServerEncKey {
        enc_key_id: kunci_lama_id,
        alg_suite: alg_lama,
        x25519_pub: x25519_pub_lama,
        mlkem768_pub: mlkem768_pub_lama,
        signature_ed25519: signature_ed25519_lama,
    };
    let seq_delete = crate::store::StorePg::catat_perubahan_sync_tx(
        tx,
        tenant_id,
        crate::downlink::OperasiSync::Delete,
        &perubahan_hapus,
    )
    .await
    .map_err(|e| format!("gagal mencatat delete server_enc_key lama: {e}"))?;

    let seq_upsert =
        simpan_dan_siarkan_kunci_aktif_tx(tx, tenant_id, alg_suite_baru, kunci_baru).await?;

    Ok((seq_delete, seq_upsert))
}
