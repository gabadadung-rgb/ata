//! Penyimpanan lokal *trust anchor* Ed25519 dan penerapan `ServerEncKeyChange` (`4P.2 PR-4`).
//!
//! Acuan: `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md`,
//! `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md`, dan
//! `docs/adr/ADR-0044-distribusi-kunci-publik-server-dan-tanda-tangan-v2.md`.
//!
//! Prinsip keamanan:
//! - `server_enc_verify_key` hanya boleh dipasang **sekali** (dilindungi trigger SQLite di `0009`).
//! - `tenant_id` pembanding **wajib** berasal dari data pendaftaran HP sendiri (`device_state`),
//!   **bukan** dari paket unduhan.
//! - Jika *trust anchor* belum ada saat menerima `ServerEncKeyChange` (`upsert`), fungsi
//!   mengembalikan [`ErrorUnduh::TrustAnchorBelumAda`] sehingga transaksi downlink di-*rollback*
//!   dan **cursor tidak maju**.
//! - Tanda tangan v2 wajib lolos `verify_strict` terhadap *trust anchor*, `tenant_id` HP sendiri,
//!   dan `alg_suite`.

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::enkripsi_offline::{KunciPublikServer, KunciPublikServerBertanda};
use crate::sinkron_turun::ErrorUnduh;
use crate::sinkron_turun::proto::{ChangeOperation, ServerEncKeyChange};

const BATAS_MAKS_MLKEM768_PUB: usize = 16_384;

/// *Trust anchor* Ed25519 milik server yang tersimpan di HP (`server_enc_verify_key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustAnchor {
    pub tenant_id: [u8; 16],
    pub verify_key_ed25519: [u8; 32],
}

struct BarisKunciLokal {
    enc_key_id: Vec<u8>,
    tenant_id: Vec<u8>,
    alg_suite: i64,
    x25519_pub: Vec<u8>,
    mlkem768_pub: Vec<u8>,
    signature_ed25519: Vec<u8>,
}

/// Pilihan tabel target saat menerapkan perubahan kunci publik server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabelKunciPublik {
    Aktif,
    Staging,
}

impl TabelKunciPublik {
    const fn nama(self) -> &'static str {
        match self {
            Self::Aktif => "server_enc_public_key",
            Self::Staging => "sync_staging_server_enc_key",
        }
    }
}

/// Menyimpan *trust anchor* Ed25519 server ke tabel `server_enc_verify_key` (hanya sekali).
///
/// Jika sudah ada baris sebelumnya, trigger database `trg_server_enc_verify_key_only_once`
/// menolak penimpaan.
pub fn simpan_trust_anchor(
    conn: &Connection,
    tenant_id: &[u8; 16],
    verify_key_ed25519: &[u8; 32],
    installed_at_ms: i64,
) -> Result<(), ErrorUnduh> {
    conn.execute(
        "INSERT INTO server_enc_verify_key (one, tenant_id, verify_key_ed25519, installed_at_ms) \
         VALUES (1, ?1, ?2, ?3)",
        params![&tenant_id[..], &verify_key_ed25519[..], installed_at_ms],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menyimpan trust anchor: {e}")))?;
    Ok(())
}

/// Membaca *trust anchor* Ed25519 yang sudah terpasang di HP.
pub fn muat_trust_anchor(conn: &Connection) -> Result<Option<TrustAnchor>, ErrorUnduh> {
    let baris: Option<(Vec<u8>, Vec<u8>)> = conn
        .query_row(
            "SELECT tenant_id, verify_key_ed25519 FROM server_enc_verify_key WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca trust anchor: {e}")))?;

    konversi_baris_trust_anchor(baris)
}

/// Versi transaksional pembacaan *trust anchor* Ed25519.
pub fn muat_trust_anchor_tx(tx: &Transaction<'_>) -> Result<Option<TrustAnchor>, ErrorUnduh> {
    let baris: Option<(Vec<u8>, Vec<u8>)> = tx
        .query_row(
            "SELECT tenant_id, verify_key_ed25519 FROM server_enc_verify_key WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca trust anchor: {e}")))?;

    konversi_baris_trust_anchor(baris)
}

fn konversi_baris_trust_anchor(
    baris: Option<(Vec<u8>, Vec<u8>)>,
) -> Result<Option<TrustAnchor>, ErrorUnduh> {
    let Some((t_vec, k_vec)) = baris else {
        return Ok(None);
    };
    let tenant_id: [u8; 16] = t_vec.try_into().map_err(|_| {
        ErrorUnduh::Database("panjang tenant_id trust anchor bukan 16 byte".to_owned())
    })?;
    let verify_key_ed25519: [u8; 32] = k_vec.try_into().map_err(|_| {
        ErrorUnduh::Database("panjang verify_key trust anchor bukan 32 byte".to_owned())
    })?;
    Ok(Some(TrustAnchor {
        tenant_id,
        verify_key_ed25519,
    }))
}

/// Membaca kunci publik enkripsi aktif (`active = 1`) dan **memverifikasi ulang** tanda tangan v2
/// terhadap *trust anchor* dan `tenant_lokal` dari data pendaftaran HP sendiri.
pub fn muat_kunci_publik_aktif_terverifikasi(
    conn: &Connection,
    tenant_lokal: &[u8; 16],
) -> Result<Option<KunciPublikServerBertanda>, ErrorUnduh> {
    let Some(anchor) = muat_trust_anchor(conn)? else {
        return Err(ErrorUnduh::TrustAnchorBelumAda);
    };
    if anchor.tenant_id != *tenant_lokal {
        return Err(ErrorUnduh::TenantTidakCocok);
    }

    let baris = conn
        .query_row(
            "SELECT enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519 \
             FROM server_enc_public_key \
             WHERE active = 1 \
             LIMIT 1",
            [],
            |r| {
                Ok(BarisKunciLokal {
                    enc_key_id: r.get(0)?,
                    tenant_id: r.get(1)?,
                    alg_suite: r.get(2)?,
                    x25519_pub: r.get(3)?,
                    mlkem768_pub: r.get(4)?,
                    signature_ed25519: r.get(5)?,
                })
            },
        )
        .optional()
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca kunci publik aktif: {e}")))?;

    let Some(b) = baris else {
        return Ok(None);
    };

    let enc_key_id: [u8; 16] = b
        .enc_key_id
        .try_into()
        .map_err(|_| ErrorUnduh::Database("panjang enc_key_id lokal bukan 16 byte".to_owned()))?;
    let row_tenant: [u8; 16] = b.tenant_id.try_into().map_err(|_| {
        ErrorUnduh::Database("panjang tenant_id kunci lokal bukan 16 byte".to_owned())
    })?;
    if row_tenant != *tenant_lokal {
        return Err(ErrorUnduh::TenantTidakCocok);
    }
    let alg_suite = validasi_alg_suite_i64(b.alg_suite)?;
    let x25519_pub: [u8; 32] = b
        .x25519_pub
        .try_into()
        .map_err(|_| ErrorUnduh::Database("panjang x25519_pub lokal bukan 32 byte".to_owned()))?;
    let tanda_tangan_ed25519: [u8; 64] = b
        .signature_ed25519
        .try_into()
        .map_err(|_| ErrorUnduh::Database("panjang signature lokal bukan 64 byte".to_owned()))?;

    let paket = KunciPublikServerBertanda {
        tenant_id: *tenant_lokal,
        alg_suite,
        kunci_publik: KunciPublikServer {
            enc_key_id,
            x25519_pub,
            mlkem768_pub: b.mlkem768_pub,
        },
        tanda_tangan_ed25519,
    };
    paket
        .verifikasi(&anchor.verify_key_ed25519, tenant_lokal, alg_suite)
        .map_err(|_| ErrorUnduh::TandaTanganTidakValid)?;
    Ok(Some(paket))
}

/// Menerapkan satu perubahan `ServerEncKeyChange` ke tabel aktif atau staging di dalam transaksi.
///
/// **`tenant_lokal` wajib berasal dari `device_state.tenant_id` (data pendaftaran HP sendiri),**
/// bukan dari paket unduhan.
pub fn terapkan_server_enc_key_tx(
    tx: &Transaction<'_>,
    op: ChangeOperation,
    k: &ServerEncKeyChange,
    tenant_lokal: &[u8; 16],
    tabel: TabelKunciPublik,
) -> Result<(), ErrorUnduh> {
    let nama_tabel = tabel.nama();
    let enc_key_id: [u8; 16] = k.enc_key_id.as_slice().try_into().map_err(|_| {
        ErrorUnduh::PaketTidakKonsisten("enc_key_id wajib tepat 16 byte".to_owned())
    })?;

    match op {
        ChangeOperation::ChangeOpUpsert => {
            // Wajib punya trust anchor dulu; bila belum ada, seluruh transaksi downlink rollback
            // dan cursor TIDAK boleh maju.
            let Some(anchor) = muat_trust_anchor_tx(tx)? else {
                return Err(ErrorUnduh::TrustAnchorBelumAda);
            };
            if anchor.tenant_id != *tenant_lokal {
                return Err(ErrorUnduh::TenantTidakCocok);
            }

            if k.alg_suite != 1 && k.alg_suite != 2 {
                return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                    "alg_suite ServerEncKeyChange tidak didukung: {}",
                    k.alg_suite
                )));
            }
            let x25519_pub: [u8; 32] = k.x25519_pub.as_slice().try_into().map_err(|_| {
                ErrorUnduh::PaketTidakKonsisten("x25519_pub wajib tepat 32 byte".to_owned())
            })?;
            if k.mlkem768_pub.is_empty() || k.mlkem768_pub.len() > BATAS_MAKS_MLKEM768_PUB {
                return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                    "panjang mlkem768_pub tidak valid: {}",
                    k.mlkem768_pub.len()
                )));
            }
            let signature_ed25519: [u8; 64] =
                k.signature_ed25519.as_slice().try_into().map_err(|_| {
                    ErrorUnduh::PaketTidakKonsisten(
                        "signature_ed25519 wajib tepat 64 byte".to_owned(),
                    )
                })?;

            // Verifikasi v2 (verify_strict) memakai tenant_lokal dari pendaftaran HP sendiri.
            let kandidat = KunciPublikServerBertanda {
                tenant_id: *tenant_lokal,
                alg_suite: k.alg_suite,
                kunci_publik: KunciPublikServer {
                    enc_key_id,
                    x25519_pub,
                    mlkem768_pub: k.mlkem768_pub.clone(),
                },
                tanda_tangan_ed25519: signature_ed25519,
            };
            kandidat
                .verifikasi(&anchor.verify_key_ed25519, tenant_lokal, k.alg_suite)
                .map_err(|_| ErrorUnduh::TandaTanganTidakValid)?;

            let alg_i64 = i64::from(k.alg_suite);
            let sql = format!(
                "INSERT INTO {nama_tabel} \
                 (enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, active) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1) \
                 ON CONFLICT(enc_key_id) DO UPDATE SET \
                   tenant_id = excluded.tenant_id, \
                   alg_suite = excluded.alg_suite, \
                   x25519_pub = excluded.x25519_pub, \
                   mlkem768_pub = excluded.mlkem768_pub, \
                   signature_ed25519 = excluded.signature_ed25519, \
                   active = 1"
            );
            tx.execute(
                &sql,
                params![
                    &enc_key_id[..],
                    &tenant_lokal[..],
                    alg_i64,
                    &x25519_pub[..],
                    k.mlkem768_pub.as_slice(),
                    &signature_ed25519[..],
                ],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal upsert {nama_tabel}: {e}")))?;
            Ok(())
        }
        ChangeOperation::ChangeOpDelete => {
            // Nonaktifkan (active = 0), jangan pernah menghapus baris agar riwayat tetap terjaga.
            let sql = format!("UPDATE {nama_tabel} SET active = 0 WHERE enc_key_id = ?1");
            tx.execute(&sql, params![&enc_key_id[..]]).map_err(|e| {
                ErrorUnduh::Database(format!("gagal nonaktifkan {nama_tabel}: {e}"))
            })?;
            Ok(())
        }
        ChangeOperation::ChangeOpUnspecified => Err(ErrorUnduh::PaketTidakKonsisten(
            "operasi ServerEncKeyChange unspecified".to_owned(),
        )),
    }
}

/// Menukar hasil staging `sync_staging_server_enc_key` ke `server_enc_public_key` secara atomik.
pub fn tukar_staging_kunci_ke_aktif_tx(tx: &Transaction<'_>) -> Result<(), ErrorUnduh> {
    tx.execute("UPDATE server_enc_public_key SET active = 0", [])
        .map_err(|e| ErrorUnduh::Database(format!("gagal menonaktifkan kunci publik lama: {e}")))?;
    tx.execute(
        "INSERT INTO server_enc_public_key \
         (enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, active) \
         SELECT enc_key_id, tenant_id, alg_suite, x25519_pub, mlkem768_pub, signature_ed25519, active \
         FROM sync_staging_server_enc_key \
         WHERE 1=1 \
         ON CONFLICT(enc_key_id) DO UPDATE SET \
           tenant_id = excluded.tenant_id, \
           alg_suite = excluded.alg_suite, \
           x25519_pub = excluded.x25519_pub, \
           mlkem768_pub = excluded.mlkem768_pub, \
           signature_ed25519 = excluded.signature_ed25519, \
           active = excluded.active",
        [],
    )
    .map_err(|e| {
        ErrorUnduh::Database(format!(
            "gagal menyalin server_enc_public_key dari staging: {e}"
        ))
    })?;
    Ok(())
}

fn validasi_alg_suite_i64(alg_i64: i64) -> Result<u32, ErrorUnduh> {
    let alg_u32 = u32::try_from(alg_i64)
        .map_err(|_| ErrorUnduh::Database(format!("alg_suite lokal tidak valid: {alg_i64}")))?;
    if alg_u32 != 1 && alg_u32 != 2 {
        return Err(ErrorUnduh::Database(format!(
            "alg_suite lokal tidak didukung: {alg_u32}"
        )));
    }
    Ok(alg_u32)
}
