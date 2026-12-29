use super::cek_partisi::cocok_constraint_partisi_bulanan;
use super::{ErrorDomain, ErrorStore};

/// Memeriksa apakah error PostgreSQL adalah ketiadaan partisi (`23514` tanpa nama
/// constraint dan berasal dari routine `ExecFindPartition`). Tidak bergantung pada
/// bahasa/terjemahan pesan (`lc_messages`).
pub(super) fn apakah_partisi_hilang_pg(err: &tokio_postgres::Error) -> bool {
    let Some(db_err) = err.as_db_error() else {
        return false;
    };
    db_err.code().code() == "23514"
        && db_err.constraint().is_none()
        && db_err.routine() == Some("ExecFindPartition")
}

/// Memeriksa apakah kode SQLSTATE termasuk gangguan sementara yang aman dikirim ulang.
pub(super) fn apakah_error_sementara_sqlstate(code: &str) -> bool {
    matches!(
        code,
        "55P03" | "40P01" | "40001" | "53300" | "53100" | "53200" | "57P01" | "57P02" | "57P03"
    ) || code.starts_with("08")
}

/// Memetakan error PostgreSQL di luar jalur `SAVEPOINT` menjadi `Sementara` atau `Database`.
pub(super) fn map_err_store(konteks: &str, err: &tokio_postgres::Error) -> ErrorStore {
    if apakah_partisi_hilang_pg(err)
        || err
            .code()
            .is_some_and(|c| apakah_error_sementara_sqlstate(c.code()))
    {
        return ErrorStore::Sementara(format!("{konteks}: {err}"));
    }
    ErrorStore::Database(format!("{konteks}: {err}"))
}

/// Mengklasifikasikan error PostgreSQL di dalam `SAVEPOINT` menjadi `Sementara`,
/// `Permanen` (khusus allowlist constraint domain yang terverifikasi di PG 19),
/// atau `TidakDikenal` (default aman: HTTP 500, tidak dikarantina).
pub(super) fn klasifikasi_error_pg(konteks: &str, err: &tokio_postgres::Error) -> ErrorDomain {
    if apakah_partisi_hilang_pg(err) {
        return ErrorDomain::Sementara(format!(
            "{konteks}: partisi tabel belum tersedia (ExecFindPartition)"
        ));
    }

    let Some(db_err) = err.as_db_error() else {
        return ErrorDomain::TidakDikenal(format!("{konteks}: {err}"));
    };

    let code = db_err.code().code();
    if apakah_error_sementara_sqlstate(code) {
        return ErrorDomain::Sementara(format!("{konteks}: gangguan sementara ({code}): {err}"));
    }

    if let Some(nama_constraint) = db_err.constraint()
        && let Some(kode_alasan) = klasifikasi_constraint_permanen(code, nama_constraint)
    {
        return ErrorDomain::Permanen(format!(
            "{kode_alasan}: {konteks} (constraint {nama_constraint}, SQLSTATE {code})"
        ));
    }

    if matches!(code, "22P02" | "22003" | "22007" | "22008") {
        return ErrorDomain::Permanen(format!("INVALID_DATA_FORMAT: {konteks} (SQLSTATE {code})"));
    }

    ErrorDomain::TidakDikenal(format!("{konteks}: {err}"))
}

/// Daftar putih (allowlist) constraint domain permanen hasil verifikasi `pg_constraint` PG 19.
/// Constraint di luar daftar ini WAJIB dianggap `TidakDikenal` (`500 DATABASE_ERROR`).
pub(super) fn klasifikasi_constraint_permanen(code: &str, nama: &str) -> Option<&'static str> {
    match code {
        "23505" => {
            if nama == "payment_ref_pkey" {
                return Some("DUPLICATE_PROVIDER_REF");
            }
            if matches!(
                nama,
                "cash_session_pkey"
                    | "cash_movement_pkey"
                    | "session_review_flag_pkey"
                    | "sale_amount_review_flag_pkey"
            ) {
                return Some("DUPLICATE_DOMAIN_KEY");
            }
            if cocok_constraint_partisi_bulanan(nama, "sale", "pkey")
                || cocok_constraint_partisi_bulanan(
                    nama,
                    "sale",
                    "tenant_id_business_date_receipt_no_key",
                )
                || cocok_constraint_partisi_bulanan(nama, "sale_line", "pkey")
                || cocok_constraint_partisi_bulanan(nama, "payment", "pkey")
                || cocok_constraint_partisi_bulanan(nama, "payment_event", "pkey")
                || cocok_constraint_partisi_bulanan(nama, "stock_movement", "pkey")
                || cocok_constraint_partisi_bulanan(nama, "chain_checkpoint", "pkey")
            {
                return Some("DUPLICATE_DOMAIN_KEY");
            }
            None
        }
        "23503" => match nama {
            "sale_tenant_id_session_id_fkey"
            | "payment_tenant_id_session_id_fkey"
            | "cash_movement_tenant_id_session_id_fkey"
            | "session_review_flag_tenant_id_session_id_fkey"
            | "sale_amount_review_flag_tenant_id_session_id_fkey" => Some("FK_SESSION_NOT_FOUND"),
            "sale_line_tenant_id_product_id_fkey" => Some("FK_PRODUCT_NOT_FOUND"),
            _ => None,
        },
        "23514" => match nama {
            "sale_line_qty_check" => Some("CHECK_SALE_QTY_INVALID"),
            "payment_method_check" => Some("CHECK_PAYMENT_METHOD_INVALID"),
            "chain_checkpoint_kind_check"
            | "chain_checkpoint_check"
            | "chain_checkpoint_check1" => Some("CHECK_CHECKPOINT_INVALID"),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_constraint_permanen_dan_tidak_dikenal() {
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "payment_ref_pkey"),
            Some("DUPLICATE_PROVIDER_REF")
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "sale_2026_12_pkey"),
            Some("DUPLICATE_DOMAIN_KEY")
        );
        assert_eq!(
            klasifikasi_constraint_permanen(
                "23505",
                "sale_2026_12_tenant_id_business_date_receipt_no_key"
            ),
            Some("DUPLICATE_DOMAIN_KEY")
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23503", "sale_tenant_id_session_id_fkey"),
            Some("FK_SESSION_NOT_FOUND")
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23514", "sale_line_qty_check"),
            Some("CHECK_SALE_QTY_INVALID")
        );

        // Constraint di luar allowlist WAJIB ditolak (masuk golongan TidakDikenal).
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "command_log_pkey"),
            None
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "outbox_pkey"),
            None
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23503", "sale_tenant_id_device_id_fkey"),
            None
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23514", "sale_sale_type_check"),
            None
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23514", "constraint_asing_masa_depan"),
            None
        );
    }
}
