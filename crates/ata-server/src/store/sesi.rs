use super::ErrorDomain;
use super::error_pg::klasifikasi_error_pg;
use crate::proto_api::cek_id_16;
use ata_core::perintah::{
    CashMoveBody, CashMoveCategory, CheckpointBody, CheckpointKind, SessionCloseBody,
    SessionOpenBody,
};
use deadpool_postgres::Transaction;
use prost::Message;
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) async fn proses_session_open(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    device_id: Uuid,
    tgl_bisnis: &str,
    occurred_at_ms: i64,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let body = SessionOpenBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("decode SessionOpenBody gagal: {e}")))?;
    let (session_id, _) =
        cek_id_16(&body.session_id, "session_id").map_err(ErrorDomain::Permanen)?;

    tx.execute(
        "INSERT INTO cash_session \
         (tenant_id, session_id, device_id, business_date, opened_at, opening_cash) \
         VALUES ($1, $2, $3, $4::text::date, to_timestamp(($5::bigint)::numeric / 1000), $6)",
        &[
            &tenant_id,
            &session_id,
            &device_id,
            &tgl_bisnis,
            &occurred_at_ms,
            &body.opening_cash,
        ],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis cash_session", &e))?;

    Ok((
        "session_opened",
        json!({
            "session_id": session_id.to_string(),
            "device_id": device_id.to_string(),
            "business_date": tgl_bisnis,
            "opening_cash": body.opening_cash,
        }),
    ))
}

/// Snapshot baris `cash_session` yang sudah dikunci dengan `FOR UPDATE`.
pub(super) struct InfoSesi {
    device_id: Uuid,
    business_date: String,
    sudah_ditutup: bool,
}

/// Hasil validasi `cash_session` untuk `SALE_COMPLETE` dan `CASH_MOVE`.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum HasilCekSesiTransaksi {
    /// Sesi masih terbuka dan cocok: simpan tanpa tanda periksa.
    Terbuka,
    /// Sesi sudah ditutup: tetap simpan transaksi sah beserta tanda periksa.
    SudahDitutup,
}

/// Mengunci baris `cash_session` dengan `FOR UPDATE`.
/// Urutan kunci baku (anti-deadlock): `device` -> `cash_session` -> `stock_balance`.
pub(super) async fn kunci_sesi(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    session_id: Uuid,
    alasan_tidak_ada: &'static str,
) -> Result<InfoSesi, ErrorDomain> {
    let baris = tx
        .query_opt(
            "SELECT device_id, business_date::text, (closed_at IS NOT NULL) \
             FROM cash_session \
             WHERE tenant_id = $1 AND session_id = $2 \
             FOR UPDATE",
            &[&tenant_id, &session_id],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal mengunci cash_session", &e))?;

    let Some(row) = baris else {
        return Err(ErrorDomain::Permanen(alasan_tidak_ada.to_owned()));
    };

    Ok(InfoSesi {
        device_id: row.get(0),
        business_date: row.get(1),
        sudah_ditutup: row.get(2),
    })
}

/// Validasi kepemilikan perangkat, `business_date`, dan status buka/tutup sesi
/// untuk perintah transaksi (`SALE_COMPLETE` dan `CASH_MOVE`).
pub(super) fn validasi_sesi_transaksi(
    sesi: &InfoSesi,
    device_id: Uuid,
    tgl_bisnis: &str,
) -> Result<HasilCekSesiTransaksi, ErrorDomain> {
    if sesi.device_id != device_id {
        return Err(ErrorDomain::Permanen(
            "SESSION_DEVICE_MISMATCH: session_id dimiliki perangkat lain".to_owned(),
        ));
    }
    if sesi.business_date != tgl_bisnis {
        return Err(ErrorDomain::Permanen(format!(
            "BUSINESS_DATE_MISMATCH: business_date {tgl_bisnis} berbeda dari cash_session ({})",
            sesi.business_date
        )));
    }
    if sesi.sudah_ditutup {
        Ok(HasilCekSesiTransaksi::SudahDitutup)
    } else {
        Ok(HasilCekSesiTransaksi::Terbuka)
    }
}

/// Validasi kepemilikan perangkat, `business_date`, dan status belum ditutup
/// untuk perintah `SESSION_CLOSE`.
pub(super) fn validasi_sesi_tutup(
    sesi: &InfoSesi,
    device_id: Uuid,
    tgl_bisnis: &str,
) -> Result<(), ErrorDomain> {
    if sesi.device_id != device_id {
        return Err(ErrorDomain::Permanen(
            "SESSION_DEVICE_MISMATCH: session_id dimiliki perangkat lain".to_owned(),
        ));
    }
    if sesi.business_date != tgl_bisnis {
        return Err(ErrorDomain::Permanen(format!(
            "BUSINESS_DATE_MISMATCH: business_date {tgl_bisnis} berbeda dari cash_session ({})",
            sesi.business_date
        )));
    }
    if sesi.sudah_ditutup {
        return Err(ErrorDomain::Permanen(
            "SESSION_ALREADY_CLOSED: session_id sudah ditutup sebelumnya".to_owned(),
        ));
    }
    Ok(())
}

pub(super) struct KonteksTandaPeriksa<'a> {
    pub(super) tenant_id: Uuid,
    pub(super) device_id: Uuid,
    pub(super) device_seq: i64,
    pub(super) session_id: Uuid,
    pub(super) sale_id: Option<Uuid>,
    pub(super) movement_id: Option<Uuid>,
    pub(super) tgl_bisnis: &'a str,
    pub(super) amount: i64,
    pub(super) reason: &'static str,
}

/// Mencatat tanda periksa dalam transaksi yang sama dengan transaksi penjualan/kas.
/// `session_closed_at` disalin langsung dari `cash_session.closed_at` (presisi penuh).
pub(super) async fn tulis_tanda_periksa_sesi(
    tx: &Transaction<'_>,
    p: &KonteksTandaPeriksa<'_>,
) -> Result<(), ErrorDomain> {
    let terdampak = tx
        .execute(
            "INSERT INTO session_review_flag \
             (tenant_id, device_id, device_seq, session_id, sale_id, movement_id, \
              business_date, amount, reason, session_closed_at) \
             SELECT $1, $2, $3, $4, $5, $6, $7::text::date, $8, $9, cs.closed_at \
             FROM cash_session cs \
             WHERE cs.tenant_id = $1 AND cs.session_id = $4 AND cs.closed_at IS NOT NULL",
            &[
                &p.tenant_id,
                &p.device_id,
                &p.device_seq,
                &p.session_id,
                &p.sale_id,
                &p.movement_id,
                &p.tgl_bisnis,
                &p.amount,
                &p.reason,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis session_review_flag", &e))?;

    if terdampak != 1 {
        return Err(ErrorDomain::TidakDikenal(
            "gagal mencatat session_review_flag: cash_session tertutup tidak ditemukan".to_owned(),
        ));
    }
    Ok(())
}

pub(super) struct KonteksCashMove<'a> {
    pub(super) tenant_id: Uuid,
    pub(super) device_id: Uuid,
    pub(super) device_seq: i64,
    pub(super) tgl_bisnis: &'a str,
}

pub(super) async fn proses_cash_move(
    tx: &Transaction<'_>,
    km: &KonteksCashMove<'_>,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let tenant_id = km.tenant_id;
    let device_id = km.device_id;
    let device_seq = km.device_seq;
    let tgl_bisnis = km.tgl_bisnis;
    let body = CashMoveBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("decode CashMoveBody gagal: {e}")))?;
    let (movement_id, _) =
        cek_id_16(&body.movement_id, "movement_id").map_err(ErrorDomain::Permanen)?;
    let (session_id, _) =
        cek_id_16(&body.session_id, "session_id").map_err(ErrorDomain::Permanen)?;

    let sesi = kunci_sesi(
        tx,
        tenant_id,
        session_id,
        "FK_SESSION_NOT_FOUND: session_id untuk CASH_MOVE tidak ditemukan",
    )
    .await?;
    let status_sesi = validasi_sesi_transaksi(&sesi, device_id, tgl_bisnis)?;

    let kategori = match CashMoveCategory::try_from(body.category) {
        Ok(CashMoveCategory::ListrikAir) => "listrik_air",
        Ok(CashMoveCategory::Gaji) => "gaji",
        Ok(CashMoveCategory::Sewa) => "sewa",
        Ok(CashMoveCategory::Perlengkapan) => "perlengkapan",
        Ok(CashMoveCategory::AmbilPribadi) => "ambil_pribadi",
        Ok(CashMoveCategory::SetorBank) => "setor_bank",
        Ok(CashMoveCategory::Lainnya) => "lainnya",
        _ => {
            return Err(ErrorDomain::Permanen(format!(
                "kategori kas tidak dikenal: {}",
                body.category
            )));
        }
    };

    // Migrasi 0001 belum memiliki kolom category terpisah; simpan kategori sebagai awalan reason.
    let reason = if body.reason.trim().is_empty() {
        format!("[{kategori}]")
    } else {
        format!("[{kategori}] {}", body.reason.trim())
    };

    tx.execute(
        "INSERT INTO cash_movement (tenant_id, movement_id, session_id, amount, reason) \
         VALUES ($1, $2, $3, $4, $5)",
        &[&tenant_id, &movement_id, &session_id, &body.amount, &reason],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis cash_movement", &e))?;

    let perlu_periksa = status_sesi == HasilCekSesiTransaksi::SudahDitutup;
    if perlu_periksa {
        tulis_tanda_periksa_sesi(
            tx,
            &KonteksTandaPeriksa {
                tenant_id,
                device_id,
                device_seq,
                session_id,
                sale_id: None,
                movement_id: Some(movement_id),
                tgl_bisnis,
                amount: body.amount,
                reason: "SESSION_ALREADY_CLOSED",
            },
        )
        .await?;
    }

    Ok((
        "cash_moved",
        json!({
            "movement_id": movement_id.to_string(),
            "session_id": session_id.to_string(),
            "amount": body.amount,
            "category": kategori,
            "reason": body.reason,
            "needs_review": perlu_periksa,
        }),
    ))
}

pub(super) async fn proses_session_close(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    device_id: Uuid,
    tgl_bisnis: &str,
    occurred_at_ms: i64,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let body = SessionCloseBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("decode SessionCloseBody gagal: {e}")))?;
    let (session_id, _) =
        cek_id_16(&body.session_id, "session_id").map_err(ErrorDomain::Permanen)?;

    let sesi = kunci_sesi(
        tx,
        tenant_id,
        session_id,
        "SESSION_NOT_FOUND: session_id untuk SESSION_CLOSE tidak ditemukan",
    )
    .await?;
    validasi_sesi_tutup(&sesi, device_id, tgl_bisnis)?;

    let terdampak = tx
        .execute(
            "UPDATE cash_session \
             SET closed_at = to_timestamp(($3::bigint)::numeric / 1000), \
                 counted_cash = $4, \
                 difference = $5 \
             WHERE tenant_id = $1 AND session_id = $2 \
               AND device_id = $6 AND closed_at IS NULL",
            &[
                &tenant_id,
                &session_id,
                &occurred_at_ms,
                &body.counted_cash,
                &body.difference,
                &device_id,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal memperbarui cash_session", &e))?;

    if terdampak != 1 {
        return Err(ErrorDomain::Permanen(
            "SESSION_ALREADY_CLOSED: session_id gagal ditutup karena sudah tertutup atau bukan milik perangkat".to_owned(),
        ));
    }

    Ok((
        "session_closed",
        json!({
            "session_id": session_id.to_string(),
            "counted_cash": body.counted_cash,
            "difference": body.difference,
            "deposited_cash": body.deposited_cash,
        }),
    ))
}

pub(super) async fn proses_checkpoint(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    device_id: Uuid,
    tgl_bisnis: &str,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let body = CheckpointBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("decode CheckpointBody gagal: {e}")))?;
    let kind = match CheckpointKind::try_from(body.kind) {
        Ok(CheckpointKind::Periodic) => "periodic",
        Ok(CheckpointKind::Close) => "close",
        _ => {
            return Err(ErrorDomain::Permanen(format!(
                "jenis checkpoint tidak dikenal: {}",
                body.kind
            )));
        }
    };
    let (key_id, _) = cek_id_16(&body.key_id, "key_id").map_err(ErrorDomain::Permanen)?;
    let first_seq = i64::try_from(body.first_seq)
        .map_err(|_| ErrorDomain::Permanen("first_seq melebihi i64".to_owned()))?;
    let last_seq = i64::try_from(body.last_seq)
        .map_err(|_| ErrorDomain::Permanen("last_seq melebihi i64".to_owned()))?;
    let catalog_version = i64::try_from(body.catalog_version)
        .map_err(|_| ErrorDomain::Permanen("catalog_version melebihi i64".to_owned()))?;
    let alg_suite = i16::try_from(body.alg_suite)
        .map_err(|_| ErrorDomain::Permanen("alg_suite melebihi i16".to_owned()))?;
    let frontier: Value = if body.frontier_json.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&body.frontier_json)
            .map_err(|e| ErrorDomain::Permanen(format!("frontier_json tidak valid: {e}")))?
    };
    let sig_pqc: Option<&[u8]> = if body.sig_pqc.is_empty() {
        None
    } else {
        Some(body.sig_pqc.as_slice())
    };
    let chain_hash = body.chain_hash.as_slice();
    let prev_checkpoint = body.prev_checkpoint.as_slice();
    let sig_classic = body.sig_classic.as_slice();

    tx.execute(
        "INSERT INTO chain_checkpoint \
         (tenant_id, business_date, device_id, first_seq, last_seq, kind, \
          chain_hash, prev_checkpoint, frontier, catalog_version, alg_suite, \
          key_id, sig_classic, sig_pqc) \
         VALUES ($1, $2::text::date, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
        &[
            &tenant_id,
            &tgl_bisnis,
            &device_id,
            &first_seq,
            &last_seq,
            &kind,
            &chain_hash,
            &prev_checkpoint,
            &frontier,
            &catalog_version,
            &alg_suite,
            &key_id,
            &sig_classic,
            &sig_pqc,
        ],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis chain_checkpoint", &e))?;

    Ok((
        "checkpoint_recorded",
        json!({
            "device_id": device_id.to_string(),
            "first_seq": body.first_seq,
            "last_seq": body.last_seq,
            "kind": kind,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::error_pg::klasifikasi_constraint_permanen;
    use super::*;

    #[test]
    fn validasi_sesi_transaksi_dan_tutup_bug0014() {
        let dev_a = Uuid::now_v7();
        let dev_b = Uuid::now_v7();
        let terbuka = InfoSesi {
            device_id: dev_a,
            business_date: "2026-12-26".to_owned(),
            sudah_ditutup: false,
        };
        let tertutup = InfoSesi {
            device_id: dev_a,
            business_date: "2026-12-26".to_owned(),
            sudah_ditutup: true,
        };

        // Sesi terbuka cocok -> Terbuka & boleh ditutup.
        assert!(matches!(
            validasi_sesi_transaksi(&terbuka, dev_a, "2026-12-26"),
            Ok(HasilCekSesiTransaksi::Terbuka)
        ));
        assert!(validasi_sesi_tutup(&terbuka, dev_a, "2026-12-26").is_ok());

        // Sesi tertutup -> transaksi diterima dengan tanda periksa; tutup ulang ditolak.
        assert!(matches!(
            validasi_sesi_transaksi(&tertutup, dev_a, "2026-12-26"),
            Ok(HasilCekSesiTransaksi::SudahDitutup)
        ));
        assert!(matches!(
            validasi_sesi_tutup(&tertutup, dev_a, "2026-12-26"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("SESSION_ALREADY_CLOSED")
        ));

        // Perangkat lain -> kedua jalur ditolak SESSION_DEVICE_MISMATCH.
        assert!(matches!(
            validasi_sesi_transaksi(&terbuka, dev_b, "2026-12-26"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("SESSION_DEVICE_MISMATCH")
        ));
        assert!(matches!(
            validasi_sesi_tutup(&terbuka, dev_b, "2026-12-26"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("SESSION_DEVICE_MISMATCH")
        ));

        // Beda business_date -> kedua jalur ditolak BUSINESS_DATE_MISMATCH (Keputusan 3A).
        assert!(matches!(
            validasi_sesi_transaksi(&terbuka, dev_a, "2026-12-27"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("BUSINESS_DATE_MISMATCH")
        ));
        assert!(matches!(
            validasi_sesi_tutup(&terbuka, dev_a, "2026-12-27"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("BUSINESS_DATE_MISMATCH")
        ));

        // Allowlist constraint session_review_flag.
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "session_review_flag_pkey"),
            Some("DUPLICATE_DOMAIN_KEY")
        );
        assert_eq!(
            klasifikasi_constraint_permanen(
                "23503",
                "session_review_flag_tenant_id_session_id_fkey"
            ),
            Some("FK_SESSION_NOT_FOUND")
        );
    }
}
