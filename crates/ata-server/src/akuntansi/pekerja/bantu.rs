//! Fungsi bantu angka desimal, pemetaan kategori, query sesi, dan pencatatan retry.

use super::super::ErrorAkuntansi;
use super::super::jurnal::{BarisJurnalInput, JurnalInput, validasi_jurnal_input};
use super::super::periode::{pastikan_periode_bulanan_dari_tz_tx, rentang_bulan};
use ata_core::uang::bagi_bulat_setengah_jauh_dari_nol;
use serde_json::Value;
use tokio_postgres::Transaction;
use uuid::Uuid;

/// Menentukan jeda *exponential backoff* (dalam detik) berdasarkan nomor percobaan gagal.
pub fn backoff_detik(attempts: i32) -> i64 {
    match attempts {
        i32::MIN..=1 => 10,
        2 => 30,
        3 => 120,
        4 => 600,
        _ => 3600,
    }
}

/// Mem-parsing string desimal tetap (tanpa float) menjadi bilangan bulat berskala `10^skala`.
fn parse_desimal_skala(teks: &str, skala: u32) -> Result<i128, ErrorAkuntansi> {
    let bersih = teks.trim();
    if bersih.is_empty() {
        return Err(ErrorAkuntansi::InputTidakValid(
            "angka desimal kosong".to_owned(),
        ));
    }
    let (negatif, sisa) = if let Some(rest) = bersih.strip_prefix('-') {
        (true, rest)
    } else {
        (false, bersih)
    };
    let (bagian_bulat, bagian_pecahan) = match sisa.split_once('.') {
        Some((b, p)) => (b, p),
        None => (sisa, ""),
    };
    if bagian_pecahan.len() > skala as usize {
        return Err(ErrorAkuntansi::InputTidakValid(format!(
            "desimal melebihi skala {skala}: {teks}"
        )));
    }
    let bulat: i128 = bagian_bulat
        .parse()
        .map_err(|_| ErrorAkuntansi::InputTidakValid(format!("angka tidak valid: {teks}")))?;
    let mut faktor = 1i128;
    for _ in 0..skala {
        faktor = faktor
            .checked_mul(10)
            .ok_or_else(|| ErrorAkuntansi::InputTidakValid("overflow faktor skala".to_owned()))?;
    }
    let mut hasil = bulat
        .checked_mul(faktor)
        .ok_or_else(|| ErrorAkuntansi::InputTidakValid("overflow nilai bulat".to_owned()))?;

    if !bagian_pecahan.is_empty() {
        let pecah_str = format!("{bagian_pecahan:0<width$}", width = skala as usize);
        let pecah: i128 = pecah_str.parse().map_err(|_| {
            ErrorAkuntansi::InputTidakValid(format!("bagian pecahan tidak valid: {teks}"))
        })?;
        hasil = hasil
            .checked_add(pecah)
            .ok_or_else(|| ErrorAkuntansi::InputTidakValid("overflow nilai pecahan".to_owned()))?;
    }
    if negatif {
        hasil = hasil
            .checked_neg()
            .ok_or_else(|| ErrorAkuntansi::InputTidakValid("overflow tanda negatif".to_owned()))?;
    }
    Ok(hasil)
}

/// Menghitung nilai rupiah bulat stok awal: `round_half_away_from_zero(qty × unit_cost)`.
pub fn hitung_nilai_stok_awal(qty_str: &str, cost_str: &str) -> Result<i64, ErrorAkuntansi> {
    let qty_milli = parse_desimal_skala(qty_str, 3)?;
    let cost_micro4 = parse_desimal_skala(cost_str, 4)?;
    let pembilang = qty_milli
        .checked_mul(cost_micro4)
        .ok_or_else(|| ErrorAkuntansi::InputTidakValid("overflow qty x unit_cost".to_owned()))?;
    bagi_bulat_setengah_jauh_dari_nol(pembilang, 10_000_000)
        .map_err(|e| ErrorAkuntansi::InputTidakValid(format!("gagal membulatkan stok awal: {e}")))
}

/// Membangun baris jurnal `sale` seimbang termasuk `4120 Potongan Penjualan`.
pub fn bangun_baris_penjualan(
    tunai_bersih: i64,
    non_tunai: i64,
    diskon_baris: i64,
    cart_discount: i64,
) -> Result<Vec<BarisJurnalInput>, ErrorAkuntansi> {
    if tunai_bersih < 0 || non_tunai < 0 || diskon_baris < 0 || cart_discount < 0 {
        return Err(ErrorAkuntansi::InputTidakValid(
            "nilai komponen penjualan tidak boleh negatif".to_owned(),
        ));
    }
    let total_diskon = diskon_baris
        .checked_add(cart_discount)
        .ok_or_else(|| ErrorAkuntansi::InputTidakValid("overflow diskon penjualan".to_owned()))?;
    let total_kotor = tunai_bersih
        .checked_add(non_tunai)
        .and_then(|v| v.checked_add(total_diskon))
        .ok_or_else(|| ErrorAkuntansi::InputTidakValid("overflow penjualan kotor".to_owned()))?;
    if total_kotor == 0 {
        return Ok(Vec::new());
    }

    let mut baris = Vec::new();
    if tunai_bersih > 0 {
        baris.push(BarisJurnalInput {
            account: "1110".to_owned(),
            debit: tunai_bersih,
            credit: 0,
        });
    }
    if non_tunai > 0 {
        baris.push(BarisJurnalInput {
            account: "1210".to_owned(),
            debit: non_tunai,
            credit: 0,
        });
    }
    if total_diskon > 0 {
        baris.push(BarisJurnalInput {
            account: "4120".to_owned(),
            debit: total_diskon,
            credit: 0,
        });
    }
    baris.push(BarisJurnalInput {
        account: "4110".to_owned(),
        debit: 0,
        credit: total_kotor,
    });
    Ok(baris)
}

pub(super) fn ambil_uuid(payload: &Value, kunci: &str) -> Result<Uuid, ErrorAkuntansi> {
    let teks = payload.get(kunci).and_then(Value::as_str).ok_or_else(|| {
        ErrorAkuntansi::InputTidakValid(format!("payload kehilangan field string '{kunci}'"))
    })?;
    Uuid::parse_str(teks).map_err(|e| {
        ErrorAkuntansi::InputTidakValid(format!("field '{kunci}' bukan UUID valid: {e}"))
    })
}

pub(super) fn ambil_str<'a>(payload: &'a Value, kunci: &str) -> Result<&'a str, ErrorAkuntansi> {
    payload
        .get(kunci)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ErrorAkuntansi::InputTidakValid(format!("payload kehilangan field string '{kunci}'"))
        })
}

pub(super) fn ambil_i64(payload: &Value, kunci: &str) -> Result<i64, ErrorAkuntansi> {
    payload.get(kunci).and_then(Value::as_i64).ok_or_else(|| {
        ErrorAkuntansi::InputTidakValid(format!("payload kehilangan field angka '{kunci}'"))
    })
}

/// Menentukan `posting_date` sesuai `ADR-0038`:
/// - jika periode bulan `source_date` terbuka -> `source_date`
/// - selain itu -> tanggal hari ini menurut zona waktu toko (memastikan periode bulan berjalan terbuka).
pub(super) async fn tentukan_posting_date_tx(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    store_id: Uuid,
    source_date: &str,
) -> Result<String, ErrorAkuntansi> {
    let tz_row = tx
        .query_opt(
            "SELECT timezone, (now() AT TIME ZONE timezone)::date::text
             FROM store WHERE tenant_id = $1 AND store_id = $2",
            &[&tenant_id, &store_id],
        )
        .await?;
    let (tz, hari_ini): (String, String) = match tz_row {
        Some(r) => (r.get(0), r.get(1)),
        None => {
            return Err(ErrorAkuntansi::InputTidakValid(format!(
                "toko {store_id} tidak ditemukan"
            )));
        }
    };
    pastikan_periode_bulanan_dari_tz_tx(tx, tenant_id, &tz, 1).await?;

    let terbuka = tx
        .query_opt(
            "SELECT 1 FROM accounting_period
             WHERE tenant_id = $1 AND closed_at IS NULL
               AND $2::text::date BETWEEN start_date AND end_date",
            &[&tenant_id, &source_date],
        )
        .await?;
    if terbuka.is_some() {
        Ok(source_date.to_owned())
    } else {
        let bagian: Vec<&str> = hari_ini.split('-').collect();
        if bagian.len() == 3
            && let (Ok(tahun), Ok(bulan)) = (bagian[0].parse::<i32>(), bagian[1].parse::<u32>())
        {
            let _ = rentang_bulan(tahun, bulan)?;
        }
        Ok(hari_ini)
    }
}

/// Menyisipkan jurnal secara idempoten (`UNIQUE (tenant_id, source_type, source_id)`).
pub(super) async fn sisip_jurnal_idempoten_tx(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    input: &JurnalInput,
) -> Result<bool, ErrorAkuntansi> {
    validasi_jurnal_input(input)?;
    let ada = tx
        .query_opt(
            "SELECT 1 FROM journal_entry
             WHERE tenant_id = $1 AND source_type = $2 AND source_id = $3",
            &[&tenant_id, &input.source_type.trim(), &input.source_id],
        )
        .await?;
    if ada.is_some() {
        return Ok(false);
    }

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
    Ok(true)
}

pub(super) async fn ambil_sesi_store_date_tx(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    session_id: Uuid,
) -> Result<(Uuid, String), ErrorAkuntansi> {
    let row = tx
        .query_opt(
            "SELECT d.store_id, cs.business_date::text
             FROM cash_session cs
             JOIN device d ON d.tenant_id = cs.tenant_id AND d.device_id = cs.device_id
             WHERE cs.tenant_id = $1 AND cs.session_id = $2",
            &[&tenant_id, &session_id],
        )
        .await?;
    match row {
        Some(r) => Ok((r.get(0), r.get(1))),
        None => Err(ErrorAkuntansi::InputTidakValid(format!(
            "cash_session {session_id} tidak ditemukan"
        ))),
    }
}

/// Memetakan satu kategori kas keluar/masuk lama ke kode akun sesuai `ADR-0038`.
pub(super) fn akun_kategori_kas(kategori: &str) -> Result<&'static str, ErrorAkuntansi> {
    match kategori.trim().to_ascii_uppercase().as_str() {
        "LISTRIK_AIR" | "SEWA" | "PERLENGKAPAN" | "LAINNYA" => Ok("5210"),
        "GAJI" => Ok("5220"),
        "AMBIL_PRIBADI" => Ok("3130"),
        "SETOR_BANK" => Ok("1120"),
        lain => Err(ErrorAkuntansi::InputTidakValid(format!(
            "kategori cash_moved tidak dikenal: {lain}"
        ))),
    }
}

pub(super) struct RiwayatRetry<'a> {
    pub(super) tenant_id: Uuid,
    pub(super) event_id: Uuid,
    pub(super) event_type: &'a str,
    pub(super) state_baru: &'a str,
    pub(super) outcome: &'a str,
    pub(super) pesan_err: Option<&'a str>,
    pub(super) delay_detik: i64,
}

/// Memperbarui status di `journal_retry_queue` dan menambah riwayat *append-only* di `journal_retry_attempt`.
pub(super) async fn catat_riwayat_tx(
    tx: &Transaction<'_>,
    r: &RiwayatRetry<'_>,
) -> Result<(), ErrorAkuntansi> {
    let row = tx
        .query_one(
            "INSERT INTO journal_retry_queue
                (tenant_id, event_id, event_type, state, attempts, next_retry_at, last_error, updated_at)
             VALUES ($1, $2, $3, $4, 1, now() + ($5::bigint::text || ' seconds')::interval, $6, now())
             ON CONFLICT (tenant_id, event_id) DO UPDATE SET
                state = EXCLUDED.state,
                attempts = journal_retry_queue.attempts + 1,
                next_retry_at = EXCLUDED.next_retry_at,
                last_error = EXCLUDED.last_error,
                updated_at = now()
             RETURNING attempts",
            &[
                &r.tenant_id,
                &r.event_id,
                &r.event_type,
                &r.state_baru,
                &r.delay_detik,
                &r.pesan_err,
            ],
        )
        .await?;
    let attempt_no: i32 = row.get(0);
    tx.execute(
        "INSERT INTO journal_retry_attempt
            (tenant_id, event_id, attempt_no, outcome, error_message)
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &r.tenant_id,
            &r.event_id,
            &attempt_no,
            &r.outcome,
            &r.pesan_err,
        ],
    )
    .await?;
    Ok(())
}
