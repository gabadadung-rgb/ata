//! Pencatatan jurnal berpasangan (`journal_entry` dan `journal_line`).

use super::{ErrorAkuntansi, set_tenant_lokal};
use tokio_postgres::Client;
use uuid::Uuid;

/// Satu baris debit atau kredit dalam satu jurnal.
///
/// Nilai uang wajib bilangan bulat rupiah (`i64`), tidak boleh memakai float.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarisJurnalInput {
    pub account: String,
    pub debit: i64,
    pub credit: i64,
}

/// Data lengkap untuk mencatat satu jurnal seimbang dalam satu transaksi database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JurnalInput {
    pub entry_id: Uuid,
    pub store_id: Uuid,
    pub posting_date: String,
    pub source_date: String,
    pub source_type: String,
    pub source_id: Uuid,
    pub rule_version: i32,
    pub reverses_id: Option<Uuid>,
    pub baris: Vec<BarisJurnalInput>,
}

/// Memeriksa aturan dasar jurnal sebelum dikirim ke PostgreSQL.
///
/// Database tetap memiliki trigger `check_balanced`, `check_period`, `check_same_tx`,
/// dan `no_change` sebagai benteng terakhir.
pub fn validasi_jurnal_input(input: &JurnalInput) -> Result<(), ErrorAkuntansi> {
    if input.posting_date.trim().is_empty() || input.source_date.trim().is_empty() {
        return Err(ErrorAkuntansi::InputTidakValid(
            "posting_date dan source_date wajib diisi".to_owned(),
        ));
    }
    if input.source_type.trim().is_empty() {
        return Err(ErrorAkuntansi::InputTidakValid(
            "source_type wajib diisi".to_owned(),
        ));
    }
    if input.rule_version < 1 {
        return Err(ErrorAkuntansi::InputTidakValid(
            "rule_version minimal 1".to_owned(),
        ));
    }
    if input.baris.is_empty() {
        return Err(ErrorAkuntansi::JurnalTidakSeimbang {
            debit: 0,
            credit: 0,
        });
    }

    let mut total_debit = 0i128;
    let mut total_credit = 0i128;
    for baris in &input.baris {
        if baris.account.trim().is_empty() {
            return Err(ErrorAkuntansi::InputTidakValid(
                "kode akun baris jurnal wajib diisi".to_owned(),
            ));
        }
        if baris.debit < 0 || baris.credit < 0 {
            return Err(ErrorAkuntansi::InputTidakValid(
                "nilai debit dan credit tidak boleh negatif".to_owned(),
            ));
        }
        if (baris.debit == 0) == (baris.credit == 0) {
            return Err(ErrorAkuntansi::InputTidakValid(
                "setiap baris harus berisi tepat satu sisi: debit atau credit".to_owned(),
            ));
        }
        total_debit = total_debit.saturating_add(i128::from(baris.debit));
        total_credit = total_credit.saturating_add(i128::from(baris.credit));
    }

    if total_debit != total_credit {
        return Err(ErrorAkuntansi::JurnalTidakSeimbang {
            debit: total_debit,
            credit: total_credit,
        });
    }

    Ok(())
}

/// Mencatat satu header `journal_entry` beserta seluruh `journal_line` dalam satu transaksi.
pub async fn catat_jurnal_seimbang(
    client: &mut Client,
    tenant_id: Uuid,
    input: &JurnalInput,
) -> Result<(), ErrorAkuntansi> {
    validasi_jurnal_input(input)?;

    let tx = client.transaction().await?;
    set_tenant_lokal(&tx, tenant_id).await?;

    tx.execute(
        "INSERT INTO journal_entry (
            tenant_id, entry_id, store_id, posting_date, source_date,
            source_type, source_id, rule_version, reverses_id
         ) VALUES ($1, $2, $3, $4::text::date, $5::text::date, $6, $7, $8, $9)",
        &[
            &tenant_id,
            &input.entry_id,
            &input.store_id,
            &input.posting_date.trim(),
            &input.source_date.trim(),
            &input.source_type.trim(),
            &input.source_id,
            &input.rule_version,
            &input.reverses_id,
        ],
    )
    .await?;

    for (idx, baris) in input.baris.iter().enumerate() {
        let line_no = i32::try_from(idx + 1).map_err(|_| {
            ErrorAkuntansi::InputTidakValid("jumlah baris melebihi batas i32".to_owned())
        })?;
        tx.execute(
            "INSERT INTO journal_line (tenant_id, entry_id, line_no, account, debit, credit)
             VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                &tenant_id,
                &input.entry_id,
                &line_no,
                &baris.account.trim(),
                &baris.debit,
                &baris.credit,
            ],
        )
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{BarisJurnalInput, ErrorAkuntansi, JurnalInput, validasi_jurnal_input};
    use uuid::Uuid;

    fn contoh_jurnal(baris: Vec<BarisJurnalInput>) -> JurnalInput {
        JurnalInput {
            entry_id: Uuid::now_v7(),
            store_id: Uuid::now_v7(),
            posting_date: "2026-12-10".to_owned(),
            source_date: "2026-12-10".to_owned(),
            source_type: "sale_complete".to_owned(),
            source_id: Uuid::now_v7(),
            rule_version: 1,
            reverses_id: None,
            baris,
        }
    }

    #[test]
    fn validasi_menolak_jurnal_tidak_seimbang_dan_menerima_yang_seimbang() {
        let ok = contoh_jurnal(vec![
            BarisJurnalInput {
                account: "1110".to_owned(),
                debit: 10_000,
                credit: 0,
            },
            BarisJurnalInput {
                account: "4110".to_owned(),
                debit: 0,
                credit: 10_000,
            },
        ]);
        assert!(validasi_jurnal_input(&ok).is_ok());

        let tidak_seimbang = contoh_jurnal(vec![
            BarisJurnalInput {
                account: "1110".to_owned(),
                debit: 10_000,
                credit: 0,
            },
            BarisJurnalInput {
                account: "4110".to_owned(),
                debit: 0,
                credit: 9_000,
            },
        ]);
        assert!(matches!(
            validasi_jurnal_input(&tidak_seimbang),
            Err(ErrorAkuntansi::JurnalTidakSeimbang {
                debit: 10_000,
                credit: 9_000
            })
        ));
    }
}
