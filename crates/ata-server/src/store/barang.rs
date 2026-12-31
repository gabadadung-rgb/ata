//! Penerapan perintah `PRODUCT_CREATE = 23` di server (`4C.1 PR-4a`).
//!
//! Aturan penting:
//! - Idempoten terhadap pengiriman ulang (`ON CONFLICT (tenant_id, product_id) DO NOTHING`).
//! - Barang dibuat offline lalu langsung dijual: bila terjadi bentrok SKU atau barcode
//!   dengan barang LAIN dalam tenant yang sama, `product_id` tetap disimpan (dengan SKU aman
//!   `KONFLIK-<uuid>` dan `active = false`, serta barcode bentrok dilewati) sehingga
//!   `sale_line` yang menyusul tidak gagal FK dan penjualan TIDAK pernah hilang.
//! - Kolom 5-11 pada `sync_change_log` `'product'` ditulis **hanya bila bukan nilai bawaan**.
//! - Field `'allow_fraction'` pada `sync_change_log` `'product_unit'` ditulis **hanya bila `true`**.
//! - Payload tidak boleh mengandung `harga_beli` atau `harga_setor` (divalidasi oleh `ata-core`).

use ata_core::buat_barang::{BarangBaruValid, ErrorBuatBarang, validasi_product_create};
use ata_core::perintah::ProductCreateBody;
use deadpool_postgres::Transaction;
use prost::Message;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::ErrorDomain;
use super::error_pg::klasifikasi_error_pg;
use crate::proto_api::cek_id_16;

/// Mengambil `change_seq` berikutnya untuk tenant secara atomik di dalam transaksi.
async fn ambil_change_seq_berikutnya(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
) -> Result<i64, ErrorDomain> {
    let row = tx
        .query_one(
            "INSERT INTO sync_tenant_cursor (tenant_id, last_seq) \
             VALUES ($1, 1) \
             ON CONFLICT (tenant_id) DO UPDATE \
               SET last_seq = sync_tenant_cursor.last_seq + 1 \
             RETURNING last_seq",
            &[&tenant_id],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("ambil change_seq PRODUCT_CREATE", &e))?;
    Ok(row.get("last_seq"))
}

/// Membentuk payload JSON `sync_change_log` untuk `'product'`.
///
/// Kolom 5-11 ditulis **hanya bila bukan nilai bawaan**.
/// Karena `downlink.rs` selalu mengisi nilai bawaan saat key tidak ada dan
/// HP mengganti seluruh baris pada `upsert`, nilai yang dikembalikan ke bawaan
/// tetap sampai dengan benar di HP baru (`max_entity_tag >= 18`).
#[must_use]
pub fn bangun_payload_product_log(
    product_id: Uuid,
    sku: &str,
    name: &str,
    active: bool,
    valid: &BarangBaruValid<'_>,
) -> Value {
    let mut obj = Map::new();
    obj.insert("product_id".to_owned(), json!(product_id.to_string()));
    obj.insert("sku".to_owned(), json!(sku));
    obj.insert("name".to_owned(), json!(name));
    obj.insert("active".to_owned(), json!(active));
    if valid.ownership_kind != "milik_sendiri" {
        obj.insert("ownership_kind".to_owned(), json!(valid.ownership_kind));
    }
    if !valid.primary_location.is_empty() {
        obj.insert("primary_location".to_owned(), json!(valid.primary_location));
    }
    if !valid.backup_location.is_empty() {
        obj.insert("backup_location".to_owned(), json!(valid.backup_location));
    }
    if valid.track_expiry {
        obj.insert("track_expiry".to_owned(), json!(true));
    }
    if valid.expiry_alert_days != 30 {
        obj.insert(
            "expiry_alert_days".to_owned(),
            json!(valid.expiry_alert_days),
        );
    }
    if let Some(bps) = valid.max_shrink_bps {
        obj.insert("max_shrink_bps".to_owned(), json!(bps));
    }
    if valid.min_stock_milli != 0 {
        obj.insert("min_stock_milli".to_owned(), json!(valid.min_stock_milli));
    }
    Value::Object(obj)
}

/// Menerapkan perintah `PRODUCT_CREATE = 23` dalam transaksi database.
pub(super) async fn terapkan_product_create(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let body = ProductCreateBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("INVALID_PRODUCT_CREATE_PROTO: {e}")))?;
    let valid = validasi_product_create(&body).map_err(|e| match e {
        ErrorBuatBarang::MengandungDataModalTerlarang => {
            ErrorDomain::Permanen("FORBIDDEN_COST_FIELD: harga_beli/harga_setor ditolak".to_owned())
        }
        ErrorBuatBarang::PesanTidakValid(msg) => {
            ErrorDomain::Permanen(format!("INVALID_PRODUCT_CREATE: {msg}"))
        }
        ErrorBuatBarang::Otorisasi(err) => {
            ErrorDomain::Permanen(format!("UNAUTHORIZED_PRODUCT_CREATE: {err}"))
        }
        ErrorBuatBarang::Database(msg) => ErrorDomain::TidakDikenal(format!("DB_ERROR: {msg}")),
    })?;

    let (product_id, _) =
        cek_id_16(&body.product_id, "product_id").map_err(ErrorDomain::Permanen)?;

    // Cek idempotensi: jika product_id sudah ada di tenant ini, langsung selesai.
    let sudah_ada = tx
        .query_opt(
            "SELECT 1 FROM product WHERE tenant_id = $1 AND product_id = $2",
            &[&tenant_id, &product_id],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("cek product_id ada", &e))?;
    if sudah_ada.is_some() {
        return Ok((
            "product_created",
            json!({ "product_id": product_id.to_string(), "idempotent": true }),
        ));
    }

    // Cek bentrok SKU dengan barang lain di tenant yang sama.
    let sku_bentrok = tx
        .query_opt(
            "SELECT 1 FROM product WHERE tenant_id = $1 AND sku = $2",
            &[&tenant_id, &body.sku],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("cek bentrok sku", &e))?
        .is_some();

    let (sku_final, active_final) = if sku_bentrok {
        (format!("KONFLIK-{}", product_id.simple()), false)
    } else {
        (body.sku.clone(), body.active)
    };

    let inserted = tx
        .execute(
            "INSERT INTO product \
             (tenant_id, product_id, sku, name, active, ownership_kind, primary_location, \
              backup_location, track_expiry, expiry_alert_days, max_shrink_bps, min_stock_milli) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) \
             ON CONFLICT (tenant_id, product_id) DO NOTHING",
            &[
                &tenant_id,
                &product_id,
                &sku_final,
                &body.name,
                &active_final,
                &valid.ownership_kind,
                &valid.primary_location,
                &valid.backup_location,
                &valid.track_expiry,
                &valid.expiry_alert_days,
                &valid.max_shrink_bps,
                &valid.min_stock_milli,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("insert product", &e))?;
    if inserted == 0 {
        return Ok((
            "product_created",
            json!({ "product_id": product_id.to_string(), "idempotent": true }),
        ));
    }

    let seq_prod = ambil_change_seq_berikutnya(tx, tenant_id).await?;
    let payload_prod =
        bangun_payload_product_log(product_id, &sku_final, &body.name, active_final, &valid);
    tx.execute(
        "INSERT INTO sync_change_log (tenant_id, change_seq, entity_type, operation, entity_key, payload) \
         VALUES ($1, $2, 'product', 'upsert', $3, $4)",
        &[&tenant_id, &seq_prod, &product_id.to_string(), &payload_prod],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("log product create", &e))?;

    // Jika SKU bentrok, catat tanda periksa pemilik dan jangan pasangkan barcode/satuan
    // agar tidak merebut milik barang lama.
    if sku_bentrok {
        tx.execute(
            "INSERT INTO product_review_flag (tenant_id, product_id, reason, original_sku) \
             VALUES ($1, $2, 'SKU_CONFLICT', $3)",
            &[&tenant_id, &product_id, &body.sku],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("tulis product_review_flag SKU", &e))?;
        return Ok((
            "product_created",
            json!({
                "product_id": product_id.to_string(),
                "sku_conflict": true,
                "original_sku": body.sku,
            }),
        ));
    }

    let mut barcode_bentrok = 0usize;
    for code in &body.barcodes {
        let bentrok_bc = tx
            .query_opt(
                "SELECT 1 FROM product_barcode WHERE tenant_id = $1 AND code = $2",
                &[&tenant_id, code],
            )
            .await
            .map_err(|e| klasifikasi_error_pg("cek bentrok barcode", &e))?
            .is_some();
        let bentrok_unit = tx
            .query_opt(
                "SELECT 1 FROM product_unit \
                 WHERE tenant_id = $1 AND barcode = $2 AND active = true",
                &[&tenant_id, code],
            )
            .await
            .map_err(|e| klasifikasi_error_pg("cek bentrok barcode di unit", &e))?
            .is_some();
        if bentrok_bc || bentrok_unit {
            barcode_bentrok += 1;
            tx.execute(
                "INSERT INTO product_review_flag (tenant_id, product_id, reason, conflict_barcode) \
                 VALUES ($1, $2, 'BARCODE_CONFLICT', $3)",
                &[&tenant_id, &product_id, code],
            )
            .await
            .map_err(|e| klasifikasi_error_pg("tulis product_review_flag barcode", &e))?;
            continue;
        }
        tx.execute(
            "INSERT INTO product_barcode (tenant_id, code, product_id) \
             VALUES ($1, $2, $3) ON CONFLICT (tenant_id, code) DO NOTHING",
            &[&tenant_id, code, &product_id],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("insert product_barcode", &e))?;
        let seq_bc = ambil_change_seq_berikutnya(tx, tenant_id).await?;
        tx.execute(
            "INSERT INTO sync_change_log (tenant_id, change_seq, entity_type, operation, entity_key, payload) \
             VALUES ($1, $2, 'barcode', 'upsert', $3, $4)",
            &[
                &tenant_id,
                &seq_bc,
                code,
                &json!({ "code": code, "product_id": product_id.to_string() }),
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("log barcode create", &e))?;
    }

    for unit in &body.units {
        let (unit_id, _) = cek_id_16(&unit.unit_id, "unit_id").map_err(ErrorDomain::Permanen)?;
        let barcode_final: Option<String> = match unit.barcode {
            None => None,
            Some(ref code) => {
                let bentrok = tx
                    .query_opt(
                        "SELECT 1 FROM product_barcode \
                         WHERE tenant_id = $1 AND code = $2 AND (product_id <> $3 OR NOT $4)",
                        &[&tenant_id, code, &product_id, &unit.is_base],
                    )
                    .await
                    .map_err(|e| klasifikasi_error_pg("cek bentrok barcode unit", &e))?
                    .is_some()
                    || tx
                        .query_opt(
                            "SELECT 1 FROM product_unit \
                             WHERE tenant_id = $1 AND barcode = $2 AND active = true",
                            &[&tenant_id, code],
                        )
                        .await
                        .map_err(|e| klasifikasi_error_pg("cek bentrok unit barcode", &e))?
                        .is_some();
                if bentrok {
                    barcode_bentrok += 1;
                    tx.execute(
                        "INSERT INTO product_review_flag (tenant_id, product_id, reason, conflict_barcode) \
                         VALUES ($1, $2, 'BARCODE_CONFLICT', $3)",
                        &[&tenant_id, &product_id, code],
                    )
                    .await
                    .map_err(|e| klasifikasi_error_pg("tulis product_review_flag unit barcode", &e))?;
                    None
                } else {
                    Some(code.clone())
                }
            }
        };

        tx.execute(
            "INSERT INTO product_unit \
             (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, \
              sell_price_rp, is_base, active, allow_fraction) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             ON CONFLICT (tenant_id, unit_id) DO NOTHING",
            &[
                &tenant_id,
                &unit_id,
                &product_id,
                &unit.unit_name,
                &unit.conversion_milli,
                &barcode_final,
                &unit.sell_price_rp,
                &unit.is_base,
                &unit.active,
                &unit.allow_fraction,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("insert product_unit", &e))?;

        let seq_u = ambil_change_seq_berikutnya(tx, tenant_id).await?;
        let mut obj = Map::new();
        obj.insert("unit_id".to_owned(), json!(unit_id.to_string()));
        obj.insert("product_id".to_owned(), json!(product_id.to_string()));
        obj.insert("unit_name".to_owned(), json!(unit.unit_name));
        obj.insert("conversion_milli".to_owned(), json!(unit.conversion_milli));
        if let Some(ref bc) = barcode_final {
            obj.insert("barcode".to_owned(), json!(bc));
        }
        if let Some(harga) = unit.sell_price_rp {
            obj.insert("sell_price_rp".to_owned(), json!(harga));
        }
        obj.insert("is_base".to_owned(), json!(unit.is_base));
        obj.insert("active".to_owned(), json!(unit.active));
        if unit.allow_fraction {
            obj.insert("allow_fraction".to_owned(), json!(true));
        }
        tx.execute(
            "INSERT INTO sync_change_log (tenant_id, change_seq, entity_type, operation, entity_key, payload) \
             VALUES ($1, $2, 'product_unit', 'upsert', $3, $4)",
            &[&tenant_id, &seq_u, &unit_id.to_string(), &Value::Object(obj)],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("log product_unit create", &e))?;
    }

    Ok((
        "product_created",
        json!({
            "product_id": product_id.to_string(),
            "barcode_conflicts": barcode_bentrok,
        }),
    ))
}
