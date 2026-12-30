use super::ErrorDomain;
use super::error_pg::klasifikasi_error_pg;
use super::sesi::{
    HasilCekSesiTransaksi, KonteksTandaPeriksa, kunci_sesi, tulis_tanda_periksa_sesi,
    validasi_sesi_transaksi,
};
use crate::proto_api::{PerintahMasuk, cek_id_16, format_qty_milli};
use ata_core::perintah::{PaymentMethod, SaleCompleteBody};
use ata_core::uang::{
    BarisKeranjang, Diskon, ErrorUang, JumlahMilli, Rupiah, hitung_kembalian,
    hitung_total_keranjang,
};
use deadpool_postgres::Transaction;
use prost::Message;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Hasil validasi angka uang `SALE_COMPLETE` (Keputusan 2C & 3B pada `BUG-0015`).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct HasilValidasiUang {
    expected_total: i64,
    sum_payments: i64,
    expected_change_due: Option<i64>,
    alasan_selisih: Option<String>,
}

/// Menghitung ulang total, pembayaran, dan kembalian memakai fungsi resmi `ata-core`.
/// - Data rusak/mustahil -> `Err(ErrorDomain::Permanen)` (karantina `422 QUARANTINED`).
/// - Selisih angka akhir -> `Ok` dengan `alasan_selisih = Some(...)` (`200 ACCEPTED`
///   disertai baris `sale_amount_review_flag` dalam transaksi yang sama).
pub(super) fn validasi_uang_penjualan(
    body: &SaleCompleteBody,
    format_version: u32,
) -> Result<HasilValidasiUang, ErrorDomain> {
    if body.lines.is_empty() {
        return Err(ErrorDomain::Permanen(
            "INVALID_SALE_LINES: penjualan tidak memiliki baris barang".to_owned(),
        ));
    }
    if body.cart_discount < 0 {
        return Err(ErrorDomain::Permanen(format!(
            "INVALID_CART_DISCOUNT: cart_discount negatif ({})",
            body.cart_discount
        )));
    }
    if body.total < 0 {
        return Err(ErrorDomain::Permanen(format!(
            "INVALID_SALE_TOTAL: total negatif ({})",
            body.total
        )));
    }
    if body.paid < 0 {
        return Err(ErrorDomain::Permanen(format!(
            "INVALID_SALE_PAID: paid negatif ({})",
            body.paid
        )));
    }

    let mut baris_keranjang = Vec::with_capacity(body.lines.len());
    let mut total_pajak: i64 = 0;
    let mut locked_tidak_cocok = false;

    for line in &body.lines {
        if line.tax < 0 {
            return Err(ErrorDomain::Permanen(format!(
                "INVALID_SALE_TAX: pajak baris negatif ({})",
                line.tax
            )));
        }
        total_pajak = total_pajak
            .checked_add(line.tax)
            .ok_or_else(|| ErrorDomain::Permanen("OVERFLOW_SALE_TAX: pajak overflow".to_owned()))?;

        if let Some(locked) = line.locked_subtotal_rp {
            if format_version != ata_core::perintah::VERSI_FORMAT_V2 {
                return Err(ErrorDomain::Permanen(format!(
                    "INVALID_LOCKED_SUBTOTAL: locked_subtotal_rp hanya boleh pada format v2 (dapat v{format_version})"
                )));
            }
            if locked < 0 {
                return Err(ErrorDomain::Permanen(format!(
                    "INVALID_LOCKED_SUBTOTAL: locked_subtotal_rp negatif ({locked})"
                )));
            }
            // Cocokkan ulang qty_milli terhadap (locked_subtotal_rp, unit_price) sesuai ADR-0043.
            // Bila tidak cocok, penjualan tetap disimpan tetapi diberi tanda periksa pemilik.
            let cocok = if locked > 0 && line.unit_price > 0 {
                i128::from(locked)
                    .checked_mul(i128::from(ata_core::uang::SKALA_MILLI))
                    .and_then(|num| {
                        ata_core::uang::bagi_bulat_setengah_jauh_dari_nol(
                            num,
                            i128::from(line.unit_price),
                        )
                        .ok()
                    })
                    .is_some_and(|qty_harapan| qty_harapan == line.qty_milli)
            } else {
                false
            };
            if !cocok {
                locked_tidak_cocok = true;
            }
            // Untuk baris beli per nominal, subtotal dikunci persis = locked_subtotal_rp.
            baris_keranjang.push(BarisKeranjang {
                jumlah: JumlahMilli::dari_i64(ata_core::uang::SKALA_MILLI),
                harga_satuan: Rupiah::dari_i64(locked),
                diskon: Diskon::Nominal(Rupiah::dari_i64(line.discount)),
            });
        } else {
            baris_keranjang.push(BarisKeranjang {
                jumlah: JumlahMilli::dari_i64(line.qty_milli),
                harga_satuan: Rupiah::dari_i64(line.unit_price),
                diskon: Diskon::Nominal(Rupiah::dari_i64(line.discount)),
            });
        }
    }

    let ringkasan = hitung_total_keranjang(
        &baris_keranjang,
        Diskon::Nominal(Rupiah::dari_i64(body.cart_discount)),
    )
    .map_err(|e| ErrorDomain::Permanen(format!("INVALID_SALE_AMOUNT: {e}")))?;

    let expected_total = ringkasan
        .total
        .nilai()
        .checked_add(total_pajak)
        .ok_or_else(|| ErrorDomain::Permanen("OVERFLOW_SALE_TOTAL: total overflow".to_owned()))?;

    let mut sum_payments: i64 = 0;
    for payment in &body.payments {
        if payment.amount < 0 {
            return Err(ErrorDomain::Permanen(format!(
                "INVALID_PAYMENT_AMOUNT: payment.amount negatif ({})",
                payment.amount
            )));
        }
        sum_payments = sum_payments.checked_add(payment.amount).ok_or_else(|| {
            ErrorDomain::Permanen("OVERFLOW_PAYMENT_SUM: jumlah pembayaran overflow".to_owned())
        })?;
    }

    let mut daftar_alasan: Vec<&'static str> = Vec::new();
    if locked_tidak_cocok {
        daftar_alasan.push("LOCKED_SUBTOTAL_MISMATCH");
    }
    if expected_total != body.total {
        daftar_alasan.push("TOTAL_MISMATCH");
    }
    if sum_payments != body.total {
        daftar_alasan.push("PAYMENT_SUM_MISMATCH");
    }

    let expected_change_due =
        match hitung_kembalian(Rupiah::dari_i64(body.total), Rupiah::dari_i64(body.paid)) {
            Ok(kembalian) => {
                if kembalian.nilai() != body.change_due {
                    daftar_alasan.push("CHANGE_DUE_MISMATCH");
                }
                Some(kembalian.nilai())
            }
            Err(ErrorUang::UangKurang { .. }) => {
                // Keputusan pemilik: paid < total (keduanya >= 0) diterima + tanda periksa.
                daftar_alasan.push("PAID_LESS_THAN_TOTAL");
                None
            }
            Err(e) => {
                return Err(ErrorDomain::Permanen(format!("INVALID_SALE_CHANGE: {e}")));
            }
        };

    let alasan_selisih = if daftar_alasan.is_empty() {
        None
    } else {
        Some(daftar_alasan.join(","))
    };

    Ok(HasilValidasiUang {
        expected_total,
        sum_payments,
        expected_change_due,
        alasan_selisih,
    })
}

pub(super) struct KonteksTandaPeriksaUang<'a> {
    tenant_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
    session_id: Uuid,
    sale_id: Uuid,
    tgl_bisnis: &'a str,
    reported_total: i64,
    expected_total: i64,
    cart_discount: i64,
    sum_payments: i64,
    reported_paid: i64,
    reported_change_due: i64,
    expected_change_due: Option<i64>,
    reason: &'a str,
}

/// Mencatat tanda periksa selisih angka penjualan dalam transaksi yang sama dengan `sale`.
pub(super) async fn tulis_tanda_periksa_uang(
    tx: &Transaction<'_>,
    p: &KonteksTandaPeriksaUang<'_>,
) -> Result<(), ErrorDomain> {
    let terdampak = tx
        .execute(
            "INSERT INTO sale_amount_review_flag \
             (tenant_id, device_id, device_seq, session_id, sale_id, business_date, \
              reported_total, expected_total, cart_discount, sum_payments, \
              reported_paid, reported_change_due, expected_change_due, reason) \
             VALUES ($1, $2, $3, $4, $5, $6::text::date, $7, $8, $9, $10, $11, $12, $13, $14)",
            &[
                &p.tenant_id,
                &p.device_id,
                &p.device_seq,
                &p.session_id,
                &p.sale_id,
                &p.tgl_bisnis,
                &p.reported_total,
                &p.expected_total,
                &p.cart_discount,
                &p.sum_payments,
                &p.reported_paid,
                &p.reported_change_due,
                &p.expected_change_due,
                &p.reason,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis sale_amount_review_flag", &e))?;

    if terdampak != 1 {
        return Err(ErrorDomain::TidakDikenal(
            "gagal mencatat sale_amount_review_flag: jumlah baris terdampak bukan 1".to_owned(),
        ));
    }
    Ok(())
}

pub(super) struct KonteksSale<'a> {
    pub(super) tenant_id: Uuid,
    pub(super) store_id: Uuid,
    pub(super) device_id: Uuid,
    pub(super) device_seq: i64,
    pub(super) cashier_id: Uuid,
    pub(super) tgl_bisnis: &'a str,
    pub(super) occurred_at_ms: i64,
    pub(super) format_version: u32,
}

pub(super) async fn proses_sale_complete(
    tx: &Transaction<'_>,
    k: &KonteksSale<'_>,
    perintah: &PerintahMasuk,
) -> Result<(&'static str, Value), ErrorDomain> {
    let tenant_id = k.tenant_id;
    let store_id = k.store_id;
    let device_id = k.device_id;
    let device_seq = k.device_seq;
    let cashier_id = k.cashier_id;
    let tgl_bisnis = k.tgl_bisnis;
    let occurred_at_ms = k.occurred_at_ms;
    let body = SaleCompleteBody::decode(perintah.body.as_slice())
        .map_err(|e| ErrorDomain::Permanen(format!("decode SaleCompleteBody gagal: {e}")))?;
    let (sale_id, _) = cek_id_16(&body.sale_id, "sale_id").map_err(ErrorDomain::Permanen)?;
    let (session_id, _) =
        cek_id_16(&body.session_id, "session_id").map_err(ErrorDomain::Permanen)?;

    let sesi = kunci_sesi(
        tx,
        tenant_id,
        session_id,
        "FK_SESSION_NOT_FOUND: session_id untuk SALE_COMPLETE tidak ditemukan",
    )
    .await?;
    let status_sesi = validasi_sesi_transaksi(&sesi, device_id, tgl_bisnis)?;
    let hasil_uang = validasi_uang_penjualan(&body, k.format_version)?;

    let prev_hash = perintah.prev_hash.as_slice();
    let hash = perintah.hash.as_slice();

    tx.execute(
        "INSERT INTO sale \
         (tenant_id, business_date, sale_id, store_id, device_id, device_seq, \
          session_id, receipt_no, sale_type, cashier_id, total, cart_discount, \
          occurred_at, prev_hash, hash) \
         VALUES ($1, $2::text::date, $3, $4, $5, $6, $7, $8, 'sale', $9, $10, $11, \
                 to_timestamp(($12::bigint)::numeric / 1000), $13, $14)",
        &[
            &tenant_id,
            &tgl_bisnis,
            &sale_id,
            &store_id,
            &device_id,
            &device_seq,
            &session_id,
            &body.receipt_no,
            &cashier_id,
            &body.total,
            &body.cart_discount,
            &occurred_at_ms,
            &prev_hash,
            &hash,
        ],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis sale", &e))?;

    // Kumpulkan delta stok agar pembaruan stock_balance diurutkan (store_id, product_id).
    let mut delta_stok: BTreeMap<(Uuid, Uuid), i64> = BTreeMap::new();
    let mut alasan_satuan_tidak_cocok: Option<String> = None;

    for line in &body.lines {
        let (product_id, _) =
            cek_id_16(&line.product_id, "product_id").map_err(ErrorDomain::Permanen)?;
        let line_no = i32::try_from(line.line_no)
            .map_err(|_| ErrorDomain::Permanen("line_no melebihi i32".to_owned()))?;
        let qty_str = format_qty_milli(line.qty_milli);

        let unit_id_uuid: Option<Uuid> = match (
            &line.unit_id,
            &line.unit_name,
            line.conversion_milli,
        ) {
            (None, None, None) => None,
            (Some(uid_bytes), Some(uname), Some(konv)) => {
                if uname.trim().is_empty() || uname.chars().any(char::is_control) {
                    return Err(ErrorDomain::Permanen(
                        "INVALID_UNIT_NAME: unit_name kosong atau mengandung karakter kontrol"
                            .to_owned(),
                    ));
                }
                if konv <= 0 {
                    return Err(ErrorDomain::Permanen(format!(
                        "INVALID_CONVERSION_MILLI: conversion_milli wajib > 0 (dapat {konv})"
                    )));
                }
                let (uid, _) = cek_id_16(uid_bytes, "unit_id").map_err(ErrorDomain::Permanen)?;
                // Periksa kepemilikan unit_id dan kecocokan conversion_milli dengan katalog.
                // Bila tidak cocok, penjualan TETAP disimpan dan diberi tanda periksa pemilik.
                let katalog_unit = tx
                    .query_opt(
                        "SELECT product_id, conversion_milli FROM product_unit \
                         WHERE tenant_id = $1 AND unit_id = $2",
                        &[&tenant_id, &uid],
                    )
                    .await
                    .map_err(|e| klasifikasi_error_pg("gagal baca product_unit", &e))?;
                match katalog_unit {
                    None => {
                        if alasan_satuan_tidak_cocok.is_none() {
                            alasan_satuan_tidak_cocok = Some("UNIT_NOT_FOUND".to_owned());
                        }
                    }
                    Some(row) => {
                        let owner_pid: Uuid = row.get(0);
                        let katalog_konv: i64 = row.get(1);
                        if owner_pid != product_id {
                            if alasan_satuan_tidak_cocok.is_none() {
                                alasan_satuan_tidak_cocok =
                                    Some("UNIT_PRODUCT_MISMATCH".to_owned());
                            }
                        } else if katalog_konv != konv && alasan_satuan_tidak_cocok.is_none() {
                            alasan_satuan_tidak_cocok = Some("UNIT_CONVERSION_MISMATCH".to_owned());
                        }
                    }
                }
                Some(uid)
            }
            _ => {
                return Err(ErrorDomain::Permanen(
                    "INVALID_UNIT_SNAPSHOT: unit_id, unit_name, dan conversion_milli wajib diisi semua atau kosong semua".to_owned(),
                ));
            }
        };

        tx.execute(
            "INSERT INTO sale_line \
             (tenant_id, business_date, sale_id, line_no, product_id, qty, unit_price, discount, tax, \
              locked_subtotal_rp, unit_id, unit_name, conversion_milli) \
             VALUES ($1, $2::text::date, $3, $4, $5, $6::text::numeric(18,3), $7, $8, $9, \
                     $10, $11, $12, $13)",
            &[
                &tenant_id,
                &tgl_bisnis,
                &sale_id,
                &line_no,
                &product_id,
                &qty_str,
                &line.unit_price,
                &line.discount,
                &line.tax,
                &line.locked_subtotal_rp,
                &unit_id_uuid,
                &line.unit_name,
                &line.conversion_milli,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis sale_line", &e))?;

        let stok_dasar =
            ata_core::hitung_satuan::hitung_stok_dasar_milli(line.qty_milli, line.conversion_milli)
                .map_err(|e| ErrorDomain::Permanen(format!("INVALID_STOCK_QTY: {e}")))?;
        let qty_keluar = stok_dasar
            .checked_neg()
            .ok_or_else(|| ErrorDomain::Permanen("qty_milli overflow".to_owned()))?;
        let qty_delta_str = format_qty_milli(qty_keluar);
        let movement_id = Uuid::now_v7();

        tx.execute(
            "INSERT INTO stock_movement \
             (tenant_id, business_date, movement_id, store_id, product_id, qty_delta, reason, source_id) \
             VALUES ($1, $2::text::date, $3, $4, $5, $6::text::numeric(18,3), 'sale', $7)",
            &[
                &tenant_id,
                &tgl_bisnis,
                &movement_id,
                &store_id,
                &product_id,
                &qty_delta_str,
                &sale_id,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis stock_movement", &e))?;

        let entri = delta_stok.entry((store_id, product_id)).or_insert(0);
        *entri = entri
            .checked_add(qty_keluar)
            .ok_or_else(|| ErrorDomain::Permanen("akumulasi stok overflow".to_owned()))?;
    }

    for payment in &body.payments {
        let (payment_id, _) =
            cek_id_16(&payment.payment_id, "payment_id").map_err(ErrorDomain::Permanen)?;
        let metode = match PaymentMethod::try_from(payment.method) {
            Ok(PaymentMethod::Cash) => "cash",
            Ok(PaymentMethod::Edc) => "edc",
            Ok(PaymentMethod::Qris) => "qris",
            _ => {
                return Err(ErrorDomain::Permanen(format!(
                    "metode pembayaran tidak dikenal: {}",
                    payment.method
                )));
            }
        };
        let provider = if payment.provider.is_empty() {
            None
        } else {
            Some(payment.provider.as_str())
        };
        let provider_ref = if payment.provider_ref.is_empty() {
            None
        } else {
            Some(payment.provider_ref.as_str())
        };

        tx.execute(
            "INSERT INTO payment \
             (tenant_id, business_date, payment_id, session_id, sale_id, method, amount, provider, provider_ref) \
             VALUES ($1, $2::text::date, $3, $4, $5, $6, $7, $8, $9)",
            &[
                &tenant_id,
                &tgl_bisnis,
                &payment_id,
                &session_id,
                &sale_id,
                &metode,
                &payment.amount,
                &provider,
                &provider_ref,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis payment", &e))?;

        if metode != "cash"
            && let (Some(prov), Some(pref)) = (provider, provider_ref)
        {
            tx.execute(
                "INSERT INTO payment_ref (tenant_id, provider, provider_ref, business_date, payment_id) \
                 VALUES ($1, $2, $3, $4::text::date, $5)",
                &[&tenant_id, &prov, &pref, &tgl_bisnis, &payment_id],
            )
            .await
            .map_err(|e| klasifikasi_error_pg("gagal menulis payment_ref", &e))?;
        }

        let event_id = Uuid::now_v7();
        tx.execute(
            "INSERT INTO payment_event \
             (tenant_id, business_date, event_id, payment_id, status, occurred_at) \
             VALUES ($1, $2::text::date, $3, $4, 'paid', to_timestamp(($5::bigint)::numeric / 1000))",
            &[
                &tenant_id,
                &tgl_bisnis,
                &event_id,
                &payment_id,
                &occurred_at_ms,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis payment_event", &e))?;
    }

    // 3) Perbarui stock_balance berurutan menurut (store_id, product_id) dari BTreeMap.
    for ((sid, pid), delta) in delta_stok {
        let delta_str = format_qty_milli(delta);
        tx.execute(
            "INSERT INTO stock_balance (tenant_id, store_id, product_id, on_hand, avg_cost, version) \
             VALUES ($1, $2, $3, $4::text::numeric(18,3), 0, 1) \
             ON CONFLICT (tenant_id, store_id, product_id) DO UPDATE \
             SET on_hand = stock_balance.on_hand + EXCLUDED.on_hand, \
                 version = stock_balance.version + 1",
            &[&tenant_id, &sid, &pid, &delta_str],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal memperbarui stock_balance", &e))?;
    }

    let perlu_periksa = status_sesi == HasilCekSesiTransaksi::SudahDitutup;
    if perlu_periksa {
        tulis_tanda_periksa_sesi(
            tx,
            &KonteksTandaPeriksa {
                tenant_id,
                device_id,
                device_seq,
                session_id,
                sale_id: Some(sale_id),
                movement_id: None,
                tgl_bisnis,
                amount: body.total,
                reason: "SESSION_ALREADY_CLOSED",
            },
        )
        .await?;
    }

    let alasan_periksa_gabung: Option<String> = match (
        hasil_uang.alasan_selisih.as_deref(),
        alasan_satuan_tidak_cocok.as_deref(),
    ) {
        (Some(a), Some(b)) => Some(format!("{a}|{b}")),
        (Some(a), None) => Some(a.to_owned()),
        (None, Some(b)) => Some(b.to_owned()),
        (None, None) => None,
    };
    let perlu_periksa_uang = alasan_periksa_gabung.is_some();
    if let Some(ref alasan_uang) = alasan_periksa_gabung {
        tulis_tanda_periksa_uang(
            tx,
            &KonteksTandaPeriksaUang {
                tenant_id,
                device_id,
                device_seq,
                session_id,
                sale_id,
                tgl_bisnis,
                reported_total: body.total,
                expected_total: hasil_uang.expected_total,
                cart_discount: body.cart_discount,
                sum_payments: hasil_uang.sum_payments,
                reported_paid: body.paid,
                reported_change_due: body.change_due,
                expected_change_due: hasil_uang.expected_change_due,
                reason: alasan_uang,
            },
        )
        .await?;
    }

    let mut payload = json!({
        "sale_id": sale_id.to_string(),
        "session_id": session_id.to_string(),
        "receipt_no": body.receipt_no,
        "business_date": tgl_bisnis,
        "total": body.total,
        "cart_discount": body.cart_discount,
        "paid": body.paid,
        "change_due": body.change_due,
        "needs_review": perlu_periksa,
        "needs_amount_review": perlu_periksa_uang,
    });
    if let Some(ref alasan_uang) = hasil_uang.alasan_selisih
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(
            "expected_total".to_owned(),
            json!(hasil_uang.expected_total),
        );
        obj.insert("sum_payments".to_owned(), json!(hasil_uang.sum_payments));
        obj.insert(
            "expected_change_due".to_owned(),
            json!(hasil_uang.expected_change_due),
        );
        obj.insert("amount_review_reason".to_owned(), json!(alasan_uang));
    }

    Ok(("sale_completed", payload))
}

#[cfg(test)]
mod tests {
    use super::super::error_pg::klasifikasi_constraint_permanen;
    use super::*;

    #[test]
    fn validasi_uang_penjualan_bug0015() {
        use ata_core::perintah::{SaleLine, SalePayment};

        let contoh =
            |qty_milli, unit_price, disc_baris, cart_discount, total, paid, change_due, pay_amt| {
                SaleCompleteBody {
                    sale_id: vec![1; 16],
                    session_id: vec![2; 16],
                    receipt_no: "R-1".to_owned(),
                    lines: vec![SaleLine {
                        line_no: 1,
                        product_id: vec![3; 16],
                        name: "Barang".to_owned(),
                        qty_milli,
                        unit_price,
                        discount: disc_baris,
                        tax: 0,
                        locked_subtotal_rp: None,
                        unit_id: None,
                        unit_name: None,
                        conversion_milli: None,
                    }],
                    payments: vec![SalePayment {
                        payment_id: vec![4; 16],
                        method: PaymentMethod::Cash as i32,
                        amount: pay_amt,
                        provider: String::new(),
                        provider_ref: String::new(),
                    }],
                    total,
                    paid,
                    change_due,
                    cart_discount,
                }
            };

        // 1) Normal dengan pembulatan 1,5 x 3.333 = 5.000, tanpa tanda periksa.
        let ok_bulat = validasi_uang_penjualan(
            &contoh(1_500, 3_333, 0, 0, 5_000, 10_000, 5_000, 5_000),
            ata_core::perintah::VERSI_FORMAT_V1,
        );
        assert_eq!(
            ok_bulat.ok(),
            Some(HasilValidasiUang {
                expected_total: 5_000,
                sum_payments: 5_000,
                expected_change_due: Some(5_000),
                alasan_selisih: None,
            })
        );

        // 2) Diskon baris + diskon keranjang (2 x 12.000 - 4.000 - 2.000 = 18.000).
        let ok_diskon = validasi_uang_penjualan(
            &contoh(2_000, 12_000, 4_000, 2_000, 18_000, 20_000, 2_000, 18_000),
            ata_core::perintah::VERSI_FORMAT_V1,
        );
        assert_eq!(ok_diskon.ok().and_then(|h| h.alasan_selisih), None);

        // 3) Total tidak cocok -> diterima + TOTAL_MISMATCH.
        let beda_total = validasi_uang_penjualan(
            &contoh(1_000, 10_000, 0, 0, 9_000, 9_000, 0, 9_000),
            ata_core::perintah::VERSI_FORMAT_V1,
        );
        assert_eq!(
            beda_total.ok().and_then(|h| h.alasan_selisih),
            Some("TOTAL_MISMATCH".to_owned())
        );

        // 4) Jumlah pembayaran != total -> diterima + PAYMENT_SUM_MISMATCH.
        let beda_bayar = validasi_uang_penjualan(
            &contoh(1_000, 10_000, 0, 0, 10_000, 10_000, 0, 8_000),
            ata_core::perintah::VERSI_FORMAT_V1,
        );
        assert_eq!(
            beda_bayar.ok().and_then(|h| h.alasan_selisih),
            Some("PAYMENT_SUM_MISMATCH".to_owned())
        );

        // 5) paid < total (keduanya >= 0) -> diterima + PAID_LESS_THAN_TOTAL.
        let kurang_bayar = validasi_uang_penjualan(
            &contoh(1_000, 10_000, 0, 0, 10_000, 7_000, 0, 10_000),
            ata_core::perintah::VERSI_FORMAT_V1,
        );
        assert_eq!(
            kurang_bayar.ok(),
            Some(HasilValidasiUang {
                expected_total: 10_000,
                sum_payments: 10_000,
                expected_change_due: None,
                alasan_selisih: Some("PAID_LESS_THAN_TOTAL".to_owned()),
            })
        );

        // 6) change_due salah -> diterima + CHANGE_DUE_MISMATCH.
        let beda_kembali = validasi_uang_penjualan(
            &contoh(1_000, 10_000, 0, 0, 10_000, 15_000, 4_000, 10_000),
            ata_core::perintah::VERSI_FORMAT_V1,
        );
        assert_eq!(
            beda_kembali.ok().and_then(|h| h.alasan_selisih),
            Some("CHANGE_DUE_MISMATCH".to_owned())
        );

        // 7) Data mustahil/negatif -> karantina (Err Permanen).
        assert!(matches!(
            validasi_uang_penjualan(
                &contoh(0, 10_000, 0, 0, 0, 0, 0, 0),
                ata_core::perintah::VERSI_FORMAT_V1,
            ),
            Err(ErrorDomain::Permanen(_))
        ));
        assert!(matches!(
            validasi_uang_penjualan(
                &contoh(1_000, 10_000, 0, -1, 10_000, 10_000, 0, 10_000),
                ata_core::perintah::VERSI_FORMAT_V1,
            ),
            Err(ErrorDomain::Permanen(_))
        ));
        assert!(matches!(
            validasi_uang_penjualan(
                &contoh(1_000, 10_000, 0, 0, 10_000, -1, 0, 10_000),
                ata_core::perintah::VERSI_FORMAT_V1,
            ),
            Err(ErrorDomain::Permanen(_))
        ));
        assert!(matches!(
            validasi_uang_penjualan(
                &contoh(1_000, 10_000, 0, 0, 10_000, 10_000, 0, -1),
                ata_core::perintah::VERSI_FORMAT_V1,
            ),
            Err(ErrorDomain::Permanen(_))
        ));

        // 7b) Format v2 beli per nominal: gula 278g @ Rp 18.000/kg, locked_subtotal_rp = 5.000.
        //     Diterima TANPA tanda periksa palsu (alasan_selisih = None).
        let mut gula = contoh(278, 18_000, 0, 0, 5_000, 5_000, 0, 5_000);
        gula.lines[0].locked_subtotal_rp = Some(5_000);
        let ok_nominal = validasi_uang_penjualan(&gula, ata_core::perintah::VERSI_FORMAT_V2);
        assert_eq!(
            ok_nominal.ok(),
            Some(HasilValidasiUang {
                expected_total: 5_000,
                sum_payments: 5_000,
                expected_change_due: Some(0),
                alasan_selisih: None,
            })
        );
        // locked_subtotal_rp jauh lebih kecil dari seharusnya (1 kg @ 18.000 dikunci 1.000)
        // -> tetap disimpan tetapi diberi tanda periksa LOCKED_SUBTOTAL_MISMATCH.
        let mut terlalu_kecil = contoh(1_000, 18_000, 0, 0, 1_000, 1_000, 0, 1_000);
        terlalu_kecil.lines[0].locked_subtotal_rp = Some(1_000);
        assert_eq!(
            validasi_uang_penjualan(&terlalu_kecil, ata_core::perintah::VERSI_FORMAT_V2)
                .ok()
                .and_then(|h| h.alasan_selisih),
            Some("LOCKED_SUBTOTAL_MISMATCH".to_owned())
        );
        // locked_subtotal_rp jauh lebih besar dari seharusnya (278g @ 18.000 dikunci 50.000)
        // -> tetap disimpan tetapi diberi tanda periksa LOCKED_SUBTOTAL_MISMATCH.
        let mut terlalu_besar = contoh(278, 18_000, 0, 0, 50_000, 50_000, 0, 50_000);
        terlalu_besar.lines[0].locked_subtotal_rp = Some(50_000);
        assert_eq!(
            validasi_uang_penjualan(&terlalu_besar, ata_core::perintah::VERSI_FORMAT_V2)
                .ok()
                .and_then(|h| h.alasan_selisih),
            Some("LOCKED_SUBTOTAL_MISMATCH".to_owned())
        );
        // locked_subtotal_rp pada format v1 ditolak.
        assert!(matches!(
            validasi_uang_penjualan(&gula, ata_core::perintah::VERSI_FORMAT_V1),
            Err(ErrorDomain::Permanen(_))
        ));
        // locked_subtotal_rp negatif pada format v2 ditolak.
        gula.lines[0].locked_subtotal_rp = Some(-1);
        assert!(matches!(
            validasi_uang_penjualan(&gula, ata_core::perintah::VERSI_FORMAT_V2),
            Err(ErrorDomain::Permanen(_))
        ));

        // 8) Allowlist constraint sale_amount_review_flag.
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "sale_amount_review_flag_pkey"),
            Some("DUPLICATE_DOMAIN_KEY")
        );
        assert_eq!(
            klasifikasi_constraint_permanen(
                "23503",
                "sale_amount_review_flag_tenant_id_session_id_fkey"
            ),
            Some("FK_SESSION_NOT_FOUND")
        );
    }
}
