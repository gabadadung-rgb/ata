//! Pekerja jurnal otomatis `4B.2a` (`ADR-0040`, `RFC-0024`).
//!
//! Membaca `outbox` memakai peran `ata_outbox` dan menulis jurnal seimbang
//! memakai peran `ata_app` dengan RLS *fail-closed* (`app.tenant_id`).
//! `sale_cogs` (HPP) sengaja ditunda ke tugas `4B.3`.

use super::jurnal::{BarisJurnalInput, JurnalInput, validasi_jurnal_input};
use super::periode::{pastikan_periode_bulanan_dari_tz_tx, rentang_bulan};
use super::{ErrorAkuntansi, set_tenant_lokal};
use ata_core::uang::bagi_bulat_setengah_jauh_dari_nol;
use serde_json::Value;
use tokio_postgres::{Client, Transaction};
use uuid::Uuid;

/// Versi aturan jurnal `4B.2a`.
pub const RULE_VERSION_4B2A: i32 = 1;

/// Batas maksimum percobaan sebelum kejadian dipindah ke antrean periksa (`needs_review`).
pub const MAKS_PERCOBAAN_RETRY: i32 = 5;

/// Satu baris antrean `outbox` yang dibaca memakai peran `ata_outbox`.
#[derive(Debug, Clone)]
pub struct EventOutbox {
    pub tenant_id: Uuid,
    pub event_id: Uuid,
    pub event_type: String,
    pub payload: Value,
}

/// Ringkasan hasil satu putaran pekerja jurnal `4B.2a`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RingkasanBatchJurnal {
    pub diperiksa: usize,
    pub berhasil: usize,
    pub dilewati: usize,
    pub dijadwalkan_ulang: usize,
    pub perlu_periksa: usize,
}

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

fn ambil_uuid(payload: &Value, kunci: &str) -> Result<Uuid, ErrorAkuntansi> {
    let teks = payload.get(kunci).and_then(Value::as_str).ok_or_else(|| {
        ErrorAkuntansi::InputTidakValid(format!("payload kehilangan field string '{kunci}'"))
    })?;
    Uuid::parse_str(teks).map_err(|e| {
        ErrorAkuntansi::InputTidakValid(format!("field '{kunci}' bukan UUID valid: {e}"))
    })
}

fn ambil_str<'a>(payload: &'a Value, kunci: &str) -> Result<&'a str, ErrorAkuntansi> {
    payload
        .get(kunci)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ErrorAkuntansi::InputTidakValid(format!("payload kehilangan field string '{kunci}'"))
        })
}

fn ambil_i64(payload: &Value, kunci: &str) -> Result<i64, ErrorAkuntansi> {
    payload.get(kunci).and_then(Value::as_i64).ok_or_else(|| {
        ErrorAkuntansi::InputTidakValid(format!("payload kehilangan field angka '{kunci}'"))
    })
}

/// Menentukan `posting_date` sesuai `ADR-0038`:
/// - jika periode bulan `source_date` terbuka -> `source_date`
/// - selain itu -> tanggal hari ini menurut zona waktu toko (memastikan periode bulan berjalan terbuka).
async fn tentukan_posting_date_tx(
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
        // Pastikan bulan dari `hari_ini` juga punya rentang valid.
        let bagian: Vec<&str> = hari_ini.split('-').collect();
        if bagian.len() == 3
            && let (Ok(tahun), Ok(bulan)) = (bagian[0].parse::<i32>(), bagian[1].parse::<u32>())
        {
            let _ = rentang_bulan(tahun, bulan)?;
        }
        Ok(hari_ini)
    }
}

/// Menyisipkan jurnal secara idempoten (`ON CONFLICT (tenant_id, source_type, source_id) DO NOTHING`).
async fn sisip_jurnal_idempoten_tx(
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

async fn ambil_sesi_store_date_tx(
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
fn akun_kategori_kas(kategori: &str) -> Result<&'static str, ErrorAkuntansi> {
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

/// Memproses satu event `outbox` di dalam transaksi `ata_app` yang sudah diset `app.tenant_id`.
/// Mengembalikan `Ok(true)` jika membuat jurnal baru, `Ok(false)` jika dilewati/sudah ada.
async fn terapkan_event_ke_jurnal_tx(
    tx: &Transaction<'_>,
    event: &EventOutbox,
) -> Result<bool, ErrorAkuntansi> {
    let t = event.tenant_id;
    match event.event_type.as_str() {
        "checkpoint_recorded" => Ok(false),
        "opening_stock_recorded" => {
            let Some(cost_str) = event.payload.get("unit_cost").and_then(Value::as_str) else {
                // Modal belum diisi -> tidak boleh dijurnal Rp 0 (`Rancangan_Ata_akuntansi.md` bag. 4).
                return Ok(false);
            };
            let store_id = ambil_uuid(&event.payload, "store_id")?;
            let source_id = ambil_uuid(&event.payload, "source_id")?;
            let source_date = ambil_str(&event.payload, "business_date")?;
            let qty_str = ambil_str(&event.payload, "qty")?;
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
        "session_opened" => {
            let session_id = ambil_uuid(&event.payload, "session_id")?;
            let opening_cash = ambil_i64(&event.payload, "opening_cash")?;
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
        "sale_completed" => {
            let sale_id = ambil_uuid(&event.payload, "sale_id")?;
            let session_id = ambil_uuid(&event.payload, "session_id")?;
            let cart_discount = event
                .payload
                .get("cart_discount")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let change_due = event
                .payload
                .get("change_due")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let total = ambil_i64(&event.payload, "total")?;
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
            let tunai_bersih = cash_kotor.checked_sub(change_due).ok_or_else(|| {
                ErrorAkuntansi::InputTidakValid("overflow tunai_bersih".to_owned())
            })?;
            if tunai_bersih.saturating_add(non_tunai) != total {
                return Err(ErrorAkuntansi::InputTidakValid(format!(
                    "pembayaran tidak cocok dengan total sale {sale_id}: tunai={tunai_bersih}, non_tunai={non_tunai}, total={total}"
                )));
            }

            let baris =
                bangun_baris_penjualan(tunai_bersih, non_tunai, diskon_baris, cart_discount)?;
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
        "cash_moved" => {
            let movement_id = ambil_uuid(&event.payload, "movement_id")?;
            let session_id = ambil_uuid(&event.payload, "session_id")?;
            let amount = ambil_i64(&event.payload, "amount")?;
            let kategori = ambil_str(&event.payload, "category")?;
            if amount == 0 {
                return Ok(false);
            }
            let akun_lawan = akun_kategori_kas(kategori)?;
            let nilai = amount.abs();
            let (store_id, source_date) = ambil_sesi_store_date_tx(tx, t, session_id).await?;
            let posting_date = tentukan_posting_date_tx(tx, t, store_id, &source_date).await?;
            let baris = if amount < 0 {
                // Kas keluar dari laci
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
                // Kas masuk ke laci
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
        "session_closed" => {
            let session_id = ambil_uuid(&event.payload, "session_id")?;
            let difference = event
                .payload
                .get("difference")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let deposited_cash = event
                .payload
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
        lain => Err(ErrorAkuntansi::InputTidakValid(format!(
            "event_type outbox belum didukung di 4B.2a: {lain}"
        ))),
    }
}

struct RiwayatRetry<'a> {
    tenant_id: Uuid,
    event_id: Uuid,
    event_type: &'a str,
    state_baru: &'a str,
    outcome: &'a str,
    pesan_err: Option<&'a str>,
    delay_detik: i64,
}

async fn catat_riwayat_tx(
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

/// Memproses satu batch `outbox` yang belum `published_at` lintas semua tenant.
///
/// - `client_outbox` memakai peran `ata_outbox` (`SELECT`, `UPDATE (published_at)`).
/// - `client_app` memakai peran `ata_app` (RLS *fail-closed* per `app.tenant_id`).
pub async fn proses_batch_outbox(
    client_app: &mut Client,
    client_outbox: &mut Client,
    batas: i64,
) -> Result<RingkasanBatchJurnal, ErrorAkuntansi> {
    proses_batch_outbox_opsi(client_app, client_outbox, None, batas).await
}

/// Memproses satu batch `outbox` yang belum `published_at` khusus untuk satu `tenant_id`.
pub async fn proses_batch_outbox_tenant(
    client_app: &mut Client,
    client_outbox: &mut Client,
    tenant_id: Uuid,
    batas: i64,
) -> Result<RingkasanBatchJurnal, ErrorAkuntansi> {
    proses_batch_outbox_opsi(client_app, client_outbox, Some(tenant_id), batas).await
}

async fn proses_batch_outbox_opsi(
    client_app: &mut Client,
    client_outbox: &mut Client,
    filter_tenant: Option<Uuid>,
    batas: i64,
) -> Result<RingkasanBatchJurnal, ErrorAkuntansi> {
    let rows = match filter_tenant {
        Some(tid) => {
            client_outbox
                .query(
                    "SELECT tenant_id, event_id, event_type, payload
                     FROM outbox
                     WHERE tenant_id = $1 AND published_at IS NULL
                     ORDER BY created_at ASC, event_id ASC
                     LIMIT $2",
                    &[&tid, &batas],
                )
                .await?
        }
        None => {
            client_outbox
                .query(
                    "SELECT tenant_id, event_id, event_type, payload
                     FROM outbox
                     WHERE published_at IS NULL
                     ORDER BY created_at ASC, event_id ASC
                     LIMIT $1",
                    &[&batas],
                )
                .await?
        }
    };

    let mut ringkasan = RingkasanBatchJurnal::default();
    for row in rows {
        let event = EventOutbox {
            tenant_id: row.get(0),
            event_id: row.get(1),
            event_type: row.get(2),
            payload: row.get(3),
        };
        ringkasan.diperiksa += 1;

        // Periksa status antrean retry untuk event ini (lewat jika needs_review atau belum waktunya).
        let (skip_karena_retry, attempts_lama) = {
            let tx_cek = client_app.transaction().await?;
            set_tenant_lokal(&tx_cek, event.tenant_id).await?;
            let q = tx_cek
                .query_opt(
                    "SELECT state, attempts, (next_retry_at <= now())
                     FROM journal_retry_queue
                     WHERE tenant_id = $1 AND event_id = $2",
                    &[&event.tenant_id, &event.event_id],
                )
                .await?;
            tx_cek.commit().await?;
            match q {
                Some(r) => {
                    let st: String = r.get(0);
                    let att: i32 = r.get(1);
                    let jatuh_tempo: bool = r.get(2);
                    (
                        st == "needs_review" || (st == "pending_retry" && !jatuh_tempo),
                        att,
                    )
                }
                None => (false, 0),
            }
        };
        if skip_karena_retry {
            ringkasan.dilewati += 1;
            continue;
        }

        let tx_app = client_app.transaction().await?;
        set_tenant_lokal(&tx_app, event.tenant_id).await?;
        match terapkan_event_ke_jurnal_tx(&tx_app, &event).await {
            Ok(dibuat) => {
                let outcome = if dibuat { "succeeded" } else { "skipped" };
                catat_riwayat_tx(
                    &tx_app,
                    &RiwayatRetry {
                        tenant_id: event.tenant_id,
                        event_id: event.event_id,
                        event_type: &event.event_type,
                        state_baru: "resolved",
                        outcome,
                        pesan_err: None,
                        delay_detik: 0,
                    },
                )
                .await?;
                tx_app.commit().await?;
                client_outbox
                    .execute(
                        "UPDATE outbox SET published_at = now()
                         WHERE tenant_id = $1 AND event_id = $2 AND published_at IS NULL",
                        &[&event.tenant_id, &event.event_id],
                    )
                    .await?;
                if dibuat {
                    ringkasan.berhasil += 1;
                } else {
                    ringkasan.dilewati += 1;
                }
            }
            Err(err) => {
                let pesan = err.to_string();
                let att_baru = attempts_lama.saturating_add(1);
                let (state_baru, outcome, delay) = if att_baru >= MAKS_PERCOBAAN_RETRY {
                    ringkasan.perlu_periksa += 1;
                    ("needs_review", "needs_review", 0)
                } else {
                    ringkasan.dijadwalkan_ulang += 1;
                    ("pending_retry", "retry_scheduled", backoff_detik(att_baru))
                };
                // Rollback transaksi jurnal yang gagal, lalu catat riwayat gagal di transaksi baru.
                tx_app.rollback().await?;
                let tx_err = client_app.transaction().await?;
                set_tenant_lokal(&tx_err, event.tenant_id).await?;
                catat_riwayat_tx(
                    &tx_err,
                    &RiwayatRetry {
                        tenant_id: event.tenant_id,
                        event_id: event.event_id,
                        event_type: &event.event_type,
                        state_baru,
                        outcome,
                        pesan_err: Some(&pesan),
                        delay_detik: delay,
                    },
                )
                .await?;
                tx_err.commit().await?;
            }
        }
    }
    Ok(ringkasan)
}

#[cfg(test)]
mod tests {
    use super::{backoff_detik, bangun_baris_penjualan, hitung_nilai_stok_awal};

    #[test]
    fn hitung_nilai_stok_awal_pakai_pembulatan_setengah_jauh_dari_nol() {
        assert_eq!(
            hitung_nilai_stok_awal("1.500", "3333.0000").ok(),
            Some(5000)
        );
        assert_eq!(
            hitung_nilai_stok_awal("10.000", "5500.5000").ok(),
            Some(55005)
        );
    }

    #[test]
    fn bangun_baris_penjualan_seimbang_dengan_diskon() {
        let baris = bangun_baris_penjualan(15_000, 5_000, 2_000, 1_000)
            .ok()
            .unwrap_or_default();
        let d: i64 = baris.iter().map(|b| b.debit).sum();
        let c: i64 = baris.iter().map(|b| b.credit).sum();
        assert_eq!(d, 23_000);
        assert_eq!(c, 23_000);
    }

    #[test]
    fn backoff_meningkat_bertahap() {
        assert_eq!(backoff_detik(1), 10);
        assert_eq!(backoff_detik(2), 30);
        assert_eq!(backoff_detik(3), 120);
        assert_eq!(backoff_detik(4), 600);
        assert_eq!(backoff_detik(5), 3600);
    }
}
