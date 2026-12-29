//! Pemetaan 6 jenis `outbox.event_type` aktual ke jurnal `4B.2a` (`ADR-0040`).

use super::super::ErrorAkuntansi;
use super::super::jurnal::{BarisJurnalInput, JurnalInput};
use super::bantu::{
    akun_kategori_kas, ambil_i64, ambil_sesi_store_date_tx, ambil_str, ambil_uuid,
    bangun_baris_penjualan, hitung_nilai_stok_awal, sisip_jurnal_idempoten_tx,
    tentukan_posting_date_tx,
};
use super::{EventOutbox, RULE_VERSION_4B2A};
use serde_json::Value;
use tokio_postgres::Transaction;
use uuid::Uuid;

/// Memproses satu event `outbox` di dalam transaksi `ata_app` yang sudah diset `app.tenant_id`.
/// Mengembalikan `Ok(true)` jika membuat jurnal baru, `Ok(false)` jika dilewati/sudah ada.
pub(super) async fn terapkan_event_ke_jurnal_tx(
    tx: &Transaction<'_>,
    event: &EventOutbox,
) -> Result<bool, ErrorAkuntansi> {
    let t = event.tenant_id;
    match event.event_type.as_str() {
        "checkpoint_recorded" => Ok(false),
        "opening_stock_recorded" => map_opening_stock_tx(tx, t, &event.payload).await,
        "session_opened" => map_session_opened_tx(tx, t, &event.payload).await,
        "sale_completed" => map_sale_completed_tx(tx, t, &event.payload).await,
        "cash_moved" => map_cash_moved_tx(tx, t, &event.payload).await,
        "session_closed" => map_session_closed_tx(tx, t, &event.payload).await,
        lain => Err(ErrorAkuntansi::InputTidakValid(format!(
            "event_type outbox belum didukung di 4B.2a: {lain}"
        ))),
    }
}

async fn map_opening_stock_tx(
    tx: &Transaction<'_>,
    t: Uuid,
    payload: &Value,
) -> Result<bool, ErrorAkuntansi> {
    let Some(cost_str) = payload.get("unit_cost").and_then(Value::as_str) else {
        // Modal belum diisi -> tidak boleh dijurnal Rp 0 (`Rancangan_Ata_akuntansi.md` bag. 4).
        return Ok(false);
    };
    let store_id = ambil_uuid(payload, "store_id")?;
    let source_id = ambil_uuid(payload, "source_id")?;
    let source_date = ambil_str(payload, "business_date")?;
    let qty_str = ambil_str(payload, "qty")?;
    let nilai = hitung_nilai_stok_awal(qty_str, cost_str)?;
    if nilai <= 0 {
        return Ok(false);
    }
    let posting_date = tentukan_posting_date_tx(tx, t, store_id, source_date).await?;
    let jurnal = JurnalInput {
        entry_id: Uuid::now_v7(),
        store_id,
        posting_date,
        source_date: source_date.to_owned(),
        source_type: "opening_stock".to_owned(),
        source_id,
        rule_version: RULE_VERSION_4B2A,
        reverses_id: None,
        baris: vec![
            BarisJurnalInput {
                account: "1310".to_owned(),
                debit: nilai,
                credit: 0,
            },
            BarisJurnalInput {
                account: "3120".to_owned(),
                debit: 0,
                credit: nilai,
            },
        ],
    };
    sisip_jurnal_idempoten_tx(tx, t, &jurnal).await
}

async fn map_session_opened_tx(
    tx: &Transaction<'_>,
    t: Uuid,
    payload: &Value,
) -> Result<bool, ErrorAkuntansi> {
    let session_id = ambil_uuid(payload, "session_id")?;
    let opening_cash = ambil_i64(payload, "opening_cash")?;
    if opening_cash <= 0 {
        return Ok(false);
    }
    let (store_id, source_date) = ambil_sesi_store_date_tx(tx, t, session_id).await?;
    let posting_date = tentukan_posting_date_tx(tx, t, store_id, &source_date).await?;
    let jurnal = JurnalInput {
        entry_id: Uuid::now_v7(),
        store_id,
        posting_date,
        source_date,
        source_type: "opening_float".to_owned(),
        source_id: session_id,
        rule_version: RULE_VERSION_4B2A,
        reverses_id: None,
        baris: vec![
            BarisJurnalInput {
                account: "1110".to_owned(),
                debit: opening_cash,
                credit: 0,
            },
            BarisJurnalInput {
                account: "1120".to_owned(),
                debit: 0,
                credit: opening_cash,
            },
        ],
    };
    sisip_jurnal_idempoten_tx(tx, t, &jurnal).await
}

async fn map_sale_completed_tx(
    tx: &Transaction<'_>,
    t: Uuid,
    payload: &Value,
) -> Result<bool, ErrorAkuntansi> {
    let sale_id = ambil_uuid(payload, "sale_id")?;
    let session_id = ambil_uuid(payload, "session_id")?;
    let cart_discount = payload
        .get("cart_discount")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let change_due = payload
        .get("change_due")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let total = ambil_i64(payload, "total")?;
    let (store_id, source_date) = ambil_sesi_store_date_tx(tx, t, session_id).await?;

    let disc_row = tx
        .query_one(
            "SELECT COALESCE(SUM(discount), 0)::bigint FROM sale_line
             WHERE tenant_id = $1 AND business_date = $2::text::date AND sale_id = $3",
            &[&t, &source_date, &sale_id],
        )
        .await?;
    let diskon_baris: i64 = disc_row.get(0);

    let pay_row = tx
        .query_one(
            "SELECT
               COALESCE(SUM(CASE WHEN method = 'cash' THEN amount ELSE 0 END), 0)::bigint,
               COALESCE(SUM(CASE WHEN method <> 'cash' THEN amount ELSE 0 END), 0)::bigint
             FROM payment
             WHERE tenant_id = $1 AND business_date = $2::text::date AND sale_id = $3",
            &[&t, &source_date, &sale_id],
        )
        .await?;
    let cash_kotor: i64 = pay_row.get(0);
    let non_tunai: i64 = pay_row.get(1);
    let tunai_bersih = cash_kotor
        .checked_sub(change_due)
        .ok_or_else(|| ErrorAkuntansi::InputTidakValid("overflow tunai_bersih".to_owned()))?;
    if tunai_bersih.saturating_add(non_tunai) != total {
        return Err(ErrorAkuntansi::InputTidakValid(format!(
            "pembayaran tidak cocok dengan total sale {sale_id}: tunai={tunai_bersih}, non_tunai={non_tunai}, total={total}"
        )));
    }

    let baris = bangun_baris_penjualan(tunai_bersih, non_tunai, diskon_baris, cart_discount)?;
    if baris.is_empty() {
        return Ok(false);
    }
    let posting_date = tentukan_posting_date_tx(tx, t, store_id, &source_date).await?;
    let jurnal = JurnalInput {
        entry_id: Uuid::now_v7(),
        store_id,
        posting_date,
        source_date,
        source_type: "sale".to_owned(),
        source_id: sale_id,
        rule_version: RULE_VERSION_4B2A,
        reverses_id: None,
        baris,
    };
    sisip_jurnal_idempoten_tx(tx, t, &jurnal).await
}

async fn map_cash_moved_tx(
    tx: &Transaction<'_>,
    t: Uuid,
    payload: &Value,
) -> Result<bool, ErrorAkuntansi> {
    let movement_id = ambil_uuid(payload, "movement_id")?;
    let session_id = ambil_uuid(payload, "session_id")?;
    let amount = ambil_i64(payload, "amount")?;
    let kategori = ambil_str(payload, "category")?;
    if amount == 0 {
        return Ok(false);
    }
    let akun_lawan = akun_kategori_kas(kategori)?;
    let nilai = amount.abs();
    let (store_id, source_date) = ambil_sesi_store_date_tx(tx, t, session_id).await?;
    let posting_date = tentukan_posting_date_tx(tx, t, store_id, &source_date).await?;
    let baris = if amount < 0 {
        vec![
            BarisJurnalInput {
                account: akun_lawan.to_owned(),
                debit: nilai,
                credit: 0,
            },
            BarisJurnalInput {
                account: "1110".to_owned(),
                debit: 0,
                credit: nilai,
            },
        ]
    } else {
        vec![
            BarisJurnalInput {
                account: "1110".to_owned(),
                debit: nilai,
                credit: 0,
            },
            BarisJurnalInput {
                account: akun_lawan.to_owned(),
                debit: 0,
                credit: nilai,
            },
        ]
    };
    let jurnal = JurnalInput {
        entry_id: Uuid::now_v7(),
        store_id,
        posting_date,
        source_date,
        source_type: "cash_move".to_owned(),
        source_id: movement_id,
        rule_version: RULE_VERSION_4B2A,
        reverses_id: None,
        baris,
    };
    sisip_jurnal_idempoten_tx(tx, t, &jurnal).await
}

async fn map_session_closed_tx(
    tx: &Transaction<'_>,
    t: Uuid,
    payload: &Value,
) -> Result<bool, ErrorAkuntansi> {
    let session_id = ambil_uuid(payload, "session_id")?;
    let difference = payload
        .get("difference")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let deposited_cash = payload
        .get("deposited_cash")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let (store_id, source_date) = ambil_sesi_store_date_tx(tx, t, session_id).await?;
    let posting_date = tentukan_posting_date_tx(tx, t, store_id, &source_date).await?;
    let mut dibuat = false;

    if difference != 0 {
        let nilai = difference.abs();
        let baris = if difference < 0 {
            vec![
                BarisJurnalInput {
                    account: "5250".to_owned(),
                    debit: nilai,
                    credit: 0,
                },
                BarisJurnalInput {
                    account: "1110".to_owned(),
                    debit: 0,
                    credit: nilai,
                },
            ]
        } else {
            vec![
                BarisJurnalInput {
                    account: "1110".to_owned(),
                    debit: nilai,
                    credit: 0,
                },
                BarisJurnalInput {
                    account: "5250".to_owned(),
                    debit: 0,
                    credit: nilai,
                },
            ]
        };
        let j_diff = JurnalInput {
            entry_id: Uuid::now_v7(),
            store_id,
            posting_date: posting_date.clone(),
            source_date: source_date.clone(),
            source_type: "session_diff".to_owned(),
            source_id: session_id,
            rule_version: RULE_VERSION_4B2A,
            reverses_id: None,
            baris,
        };
        dibuat |= sisip_jurnal_idempoten_tx(tx, t, &j_diff).await?;
    }

    if deposited_cash > 0 {
        let j_dep = JurnalInput {
            entry_id: Uuid::now_v7(),
            store_id,
            posting_date,
            source_date,
            source_type: "session_deposit".to_owned(),
            source_id: session_id,
            rule_version: RULE_VERSION_4B2A,
            reverses_id: None,
            baris: vec![
                BarisJurnalInput {
                    account: "1120".to_owned(),
                    debit: deposited_cash,
                    credit: 0,
                },
                BarisJurnalInput {
                    account: "1110".to_owned(),
                    debit: 0,
                    credit: deposited_cash,
                },
            ],
        };
        dibuat |= sisip_jurnal_idempoten_tx(tx, t, &j_dep).await?;
    }
    Ok(dibuat)
}
