//! Layanan arah turun (pusat ke kasir) di `ata-server`.
//!
//! Acuan: `docs/Rancangan_Ata_teknis.md` bagian 2.5, `docs/rfc/RFC-0011-unduh-data-kasir.md`,
//! dan `docs/adr/ADR-0020-unduh-data-kasir.md`.
//!
//! Prinsip:
//! - Secara struktural TIDAK ada field harga beli (`unit_cost`/`avg_cost`) di seluruh tipe unduh (`BUG-0007`).
//! - Paginasi berbasis `cursor` dengan batas default 200, maks 1.000 perubahan, dan maks 1 MiB (`BUG-0010`).
//! - Verifikasi dan penandatanganan Ed25519 untuk paket USB memakai `aws-lc-rs = "=1.20.0"` yang sudah ada.

use std::collections::HashMap;
use std::fmt;

use ata_core::sinkron_turun::proto::downlink_change::Entity;
use ata_core::sinkron_turun::proto::{
    BarcodeChange, ChangeOperation, DownlinkChange, DownlinkEnvelope, DownlinkPacket, PriceChange,
    ProductChange, ProductUnitChange, RoleChange, ServerEncKeyChange, StoreSettingChange,
    UserChange, UserRole,
};

/// Tag Protobuf `oneof entity` untuk `ServerEncKeyChange` (`RFC-0021`, `ADR-0044`).
pub const TAG_SERVER_ENC_KEY: i32 = 16;

/// Tag Protobuf `oneof entity` untuk `ProductUnitChange` (`4C.1 PR-2`).
pub const TAG_PRODUCT_UNIT: i32 = 17;

/// Tag Protobuf `oneof entity` untuk `StoreSettingChange` (`4C.1 PR-2`).
pub const TAG_STORE_SETTING: i32 = 18;

/// Batas minimum `max_entity_tag` untuk HP yang sudah mengenal `ProductUnitChange.allow_fraction` (`4C.1 PR-4a`).
pub const TAG_ALLOW_FRACTION_MIN: i32 = 19;
use ata_core::sinkron_turun::{
    ALG_ED25519, BATAS_DEFAULT_PERUBAHAN_PAKET, BATAS_MAKS_BYTE_PAKET, BATAS_MAKS_PERUBAHAN_PAKET,
    ErrorUnduh, PemverifikasiTandaTangan, VERSI_FORMAT_UNDUH, hitung_hash_paket,
};
use aws_lc_rs::signature::Ed25519KeyPair;
use ed25519_dalek::{Signature, VerifyingKey};
use prost::Message;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::csv_import::ItemKatalogKasir;

/// Kesalahan layanan unduh arah turun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorDownlink {
    MasukanTidakValid(String),
    UpdateWajib(&'static str),
    WajibUnduhUlang {
        alasan: &'static str,
        server_epoch: Uuid,
    },
    FormatPaket(String),
    Database(String),
}

impl fmt::Display for ErrorDownlink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MasukanTidakValid(pesan) => write!(f, "masukan unduh tidak valid: {pesan}"),
            Self::UpdateWajib(pesan) => write!(f, "aplikasi perlu diperbarui: {pesan}"),
            Self::WajibUnduhUlang {
                alasan,
                server_epoch,
            } => write!(
                f,
                "wajib unduh ulang ({alasan}, server_epoch={server_epoch})"
            ),
            Self::FormatPaket(pesan) => write!(f, "format paket unduh gagal: {pesan}"),
            Self::Database(pesan) => write!(f, "kesalahan database unduh: {pesan}"),
        }
    }
}

impl std::error::Error for ErrorDownlink {}

/// Kesalahan validasi query parameter `GET /v1/sync/downlink`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorValidasiDownlink {
    MasukanTidakValid(String),
    UpdateWajib(&'static str),
}

/// Query parameter untuk `GET /v1/sync/downlink`.
#[derive(Debug, Deserialize)]
pub struct DownlinkQuery {
    pub tenant_id: String,
    pub store_id: String,
    #[serde(default)]
    pub cursor: i64,
    pub limit: Option<usize>,
    pub epoch: Option<String>,
    pub cursor_token: Option<String>,
    pub max_entity_tag: Option<i32>,
}

/// Parameter `GET /v1/sync/downlink` yang sudah divalidasi ketat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownlinkRequestValid {
    pub tenant_id: Uuid,
    pub store_id: Uuid,
    pub cursor: i64,
    pub limit: usize,
    pub epoch: Option<Uuid>,
    pub cursor_token: Option<Uuid>,
    pub max_entity_tag: Option<i32>,
}

impl DownlinkRequestValid {
    /// Memvalidasi query parameter unduh arah turun sesuai `RFC-0017` dan `ADR-0034`:
    /// - `cursor == 0`: `epoch` dan `cursor_token` boleh kosong agar HP baru bisa
    ///   mempelajari `restore_epoch` pada balasan unduh pertama. Bila dikirim, format
    ///   tetap wajib UUID valid bukan nil.
    /// - `cursor > 0`: `epoch` dan `cursor_token` wajib dikirim (tanpa itu -> `UpdateWajib`
    ///   / HTTP `409 UPDATE_REQUIRED`).
    pub fn dari_query(q: &DownlinkQuery) -> Result<Self, ErrorValidasiDownlink> {
        let tenant_id = Uuid::parse_str(q.tenant_id.trim()).map_err(|e| {
            ErrorValidasiDownlink::MasukanTidakValid(format!("tenant_id tidak valid: {e}"))
        })?;
        let store_id = Uuid::parse_str(q.store_id.trim()).map_err(|e| {
            ErrorValidasiDownlink::MasukanTidakValid(format!("store_id tidak valid: {e}"))
        })?;
        if q.cursor < 0 {
            return Err(ErrorValidasiDownlink::MasukanTidakValid(
                "cursor tidak boleh negatif".to_owned(),
            ));
        }
        if let Some(tag) = q.max_entity_tag
            && tag < 0
        {
            return Err(ErrorValidasiDownlink::MasukanTidakValid(
                "max_entity_tag tidak boleh negatif".to_owned(),
            ));
        }
        let limit = q.limit.unwrap_or(BATAS_DEFAULT_PERUBAHAN_PAKET);
        if limit == 0 || limit > BATAS_MAKS_PERUBAHAN_PAKET {
            return Err(ErrorValidasiDownlink::MasukanTidakValid(format!(
                "limit wajib antara 1 dan {BATAS_MAKS_PERUBAHAN_PAKET}"
            )));
        }

        let epoch = parse_uuid_opsional(q.epoch.as_deref(), "epoch")?;
        let cursor_token = parse_uuid_opsional(q.cursor_token.as_deref(), "cursor_token")?;

        if q.cursor > 0 {
            if epoch.is_none() {
                return Err(ErrorValidasiDownlink::UpdateWajib(
                    "parameter epoch wajib dikirim saat cursor > 0",
                ));
            }
            if cursor_token.is_none() {
                return Err(ErrorValidasiDownlink::UpdateWajib(
                    "parameter cursor_token wajib dikirim saat cursor > 0",
                ));
            }
        }

        Ok(Self {
            tenant_id,
            store_id,
            cursor: q.cursor,
            limit,
            epoch,
            cursor_token,
            max_entity_tag: q.max_entity_tag,
        })
    }
}

fn parse_uuid_opsional(
    raw: Option<&str>,
    nama: &str,
) -> Result<Option<Uuid>, ErrorValidasiDownlink> {
    let Some(nilai) = raw else {
        return Ok(None);
    };
    if nilai.chars().any(char::is_control) {
        return Err(ErrorValidasiDownlink::MasukanTidakValid(format!(
            "{nama} mengandung karakter kontrol tidak valid"
        )));
    }
    let rapi = nilai.trim();
    if rapi.is_empty() {
        return Err(ErrorValidasiDownlink::MasukanTidakValid(format!(
            "{nama} tidak boleh kosong"
        )));
    }
    let uuid = Uuid::parse_str(rapi).map_err(|e| {
        ErrorValidasiDownlink::MasukanTidakValid(format!("{nama} tidak valid: {e}"))
    })?;
    if uuid.is_nil() {
        return Err(ErrorValidasiDownlink::MasukanTidakValid(format!(
            "{nama} tidak boleh berupa UUID nol"
        )));
    }
    Ok(Some(uuid))
}

/// Hasil satu halaman pembacaan katalog kasir berpaginasi (`BUG-0010`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HalamanKatalogKasir {
    pub items: Vec<ItemKatalogKasir>,
    pub next_after_sku: Option<String>,
    pub has_more: bool,
}

/// Operasi perubahan log arah turun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperasiSync {
    Upsert,
    Delete,
}

impl OperasiSync {
    #[must_use]
    pub const fn ke_sql(self) -> &'static str {
        match self {
            Self::Upsert => "upsert",
            Self::Delete => "delete",
        }
    }
}

/// Data perubahan arah turun yang aman dikirim ke kasir.
/// Secara struktural TIDAK memiliki field harga beli (`unit_cost`/`avg_cost`/`opening_unit_cost`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PerubahanAmanKasir {
    Produk {
        product_id: Uuid,
        sku: String,
        name: String,
        active: bool,
    },
    Barcode {
        code: String,
        product_id: Uuid,
    },
    Harga {
        store_id: Uuid,
        product_id: Uuid,
        valid_from_ms: i64,
        valid_to_ms: Option<i64>,
        amount_rp: i64,
    },
    Pengguna {
        user_id: Uuid,
        name: String,
        pin_hash: String,
        active: bool,
    },
    Peran {
        user_id: Uuid,
        role: String,
        store_id: Option<Uuid>,
    },
    /// Kunci publik enkripsi server bertanda tangan Ed25519 v2 (`RFC-0021` 2.1, `ADR-0044`).
    /// Tanpa field `status` dan tanpa kunci privat.
    ServerEncKey {
        enc_key_id: Uuid,
        alg_suite: u32,
        x25519_pub: [u8; 32],
        mlkem768_pub: Vec<u8>,
        signature_ed25519: [u8; 64],
    },
}

impl PerubahanAmanKasir {
    /// Mengubah data perubahan aman menjadi tuple kolom untuk `sync_change_log`.
    pub fn ke_baris_log(
        &self,
    ) -> Result<(Option<Uuid>, &'static str, String, serde_json::Value), ErrorDownlink> {
        match self {
            Self::Produk {
                product_id,
                sku,
                name,
                active,
            } => Ok((
                None,
                "product",
                product_id.to_string(),
                json!({
                    "product_id": product_id.to_string(),
                    "sku": sku,
                    "name": name,
                    "active": active,
                }),
            )),
            Self::Barcode { code, product_id } => Ok((
                None,
                "barcode",
                code.clone(),
                json!({
                    "code": code,
                    "product_id": product_id.to_string(),
                }),
            )),
            Self::Harga {
                store_id,
                product_id,
                valid_from_ms,
                valid_to_ms,
                amount_rp,
            } => {
                if *amount_rp < 0 {
                    return Err(ErrorDownlink::MasukanTidakValid(
                        "amount_rp tidak boleh negatif".to_owned(),
                    ));
                }
                Ok((
                    Some(*store_id),
                    "price",
                    format!("{store_id}:{product_id}:{valid_from_ms}"),
                    json!({
                        "product_id": product_id.to_string(),
                        "valid_from_ms": valid_from_ms,
                        "valid_to_ms": valid_to_ms,
                        "amount_rp": amount_rp,
                    }),
                ))
            }
            Self::Pengguna {
                user_id,
                name,
                pin_hash,
                active,
            } => Ok((
                None,
                "user",
                user_id.to_string(),
                json!({
                    "user_id": user_id.to_string(),
                    "name": name,
                    "pin_hash": pin_hash,
                    "active": active,
                }),
            )),
            Self::Peran {
                user_id,
                role,
                store_id,
            } => {
                let role_ok = matches!(
                    role.as_str(),
                    "cashier" | "supervisor" | "manager" | "owner"
                );
                if !role_ok {
                    return Err(ErrorDownlink::MasukanTidakValid(format!(
                        "peran tidak valid: {role}"
                    )));
                }
                let store_str = store_id.map_or_else(String::new, |id| id.to_string());
                Ok((
                    *store_id,
                    "role",
                    format!("{user_id}:{role}:{store_str}"),
                    json!({
                        "user_id": user_id.to_string(),
                        "role": role,
                        "store_id": store_str,
                    }),
                ))
            }
            Self::ServerEncKey {
                enc_key_id,
                alg_suite,
                x25519_pub,
                mlkem768_pub,
                signature_ed25519,
            } => {
                if !matches!(*alg_suite, 1 | 2) {
                    return Err(ErrorDownlink::MasukanTidakValid(format!(
                        "alg_suite tidak valid: {alg_suite}"
                    )));
                }
                if mlkem768_pub.is_empty() {
                    return Err(ErrorDownlink::MasukanTidakValid(
                        "mlkem768_pub tidak boleh kosong".to_owned(),
                    ));
                }
                Ok((
                    None,
                    "server_enc_key",
                    enc_key_id.to_string(),
                    json!({
                        "enc_key_id": enc_key_id.to_string(),
                        "alg_suite": alg_suite,
                        "x25519_pub_hex": ke_hex(x25519_pub),
                        "mlkem768_pub_hex": ke_hex(mlkem768_pub),
                        "signature_ed25519_hex": ke_hex(signature_ed25519),
                    }),
                ))
            }
        }
    }
}

/// Mengurai satu baris `sync_change_log` dari PostgreSQL menjadi pesan Protobuf `DownlinkChange`.
pub fn bangun_downlink_change(
    change_seq: i64,
    entity_type: &str,
    operation_raw: &str,
    payload: &serde_json::Value,
) -> Result<DownlinkChange, ErrorDownlink> {
    let operation = match operation_raw {
        "upsert" => ChangeOperation::ChangeOpUpsert as i32,
        "delete" => ChangeOperation::ChangeOpDelete as i32,
        other => {
            return Err(ErrorDownlink::FormatPaket(format!(
                "operasi sync_change_log tidak dikenal: {other}"
            )));
        }
    };

    let entity = match entity_type {
        "product" => {
            let pid = ambil_uuid(payload, "product_id")?;
            let sku = ambil_string(payload, "sku")?;
            let name = ambil_string(payload, "name")?;
            let active = payload
                .get("active")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true);
            let ownership_kind = payload
                .get("ownership_kind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("milik_sendiri")
                .to_owned();
            let primary_location = payload
                .get("primary_location")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let backup_location = payload
                .get("backup_location")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let track_expiry = payload
                .get("track_expiry")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let expiry_alert_days = match payload.get("expiry_alert_days") {
                None | Some(serde_json::Value::Null) => 30,
                Some(v) => {
                    let n = v.as_i64().ok_or_else(|| {
                        ErrorDownlink::FormatPaket("expiry_alert_days bukan angka".to_owned())
                    })?;
                    i32::try_from(n).map_err(|_| {
                        ErrorDownlink::FormatPaket(
                            "expiry_alert_days di luar rentang i32".to_owned(),
                        )
                    })?
                }
            };
            let max_shrink_bps = match payload.get("max_shrink_bps") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => {
                    let n = v.as_i64().ok_or_else(|| {
                        ErrorDownlink::FormatPaket("max_shrink_bps bukan angka".to_owned())
                    })?;
                    Some(i32::try_from(n).map_err(|_| {
                        ErrorDownlink::FormatPaket("max_shrink_bps di luar rentang i32".to_owned())
                    })?)
                }
            };
            let min_stock_milli = match payload.get("min_stock_milli") {
                None | Some(serde_json::Value::Null) => 0,
                Some(v) => v.as_i64().ok_or_else(|| {
                    ErrorDownlink::FormatPaket("min_stock_milli bukan angka".to_owned())
                })?,
            };
            Entity::Product(ProductChange {
                product_id: pid.as_bytes().to_vec(),
                sku,
                name,
                active,
                ownership_kind,
                primary_location,
                backup_location,
                track_expiry,
                expiry_alert_days,
                max_shrink_bps,
                min_stock_milli,
            })
        }
        "barcode" => {
            let code = ambil_string(payload, "code")?;
            let pid = ambil_uuid(payload, "product_id")?;
            Entity::Barcode(BarcodeChange {
                code,
                product_id: pid.as_bytes().to_vec(),
            })
        }
        "price" => {
            let pid = ambil_uuid(payload, "product_id")?;
            let valid_from_ms = ambil_i64(payload, "valid_from_ms")?;
            let valid_to_ms = match payload.get("valid_to_ms") {
                Some(serde_json::Value::Null) | None => None,
                Some(v) => Some(v.as_i64().ok_or_else(|| {
                    ErrorDownlink::FormatPaket("kolom valid_to_ms bukan i64".to_owned())
                })?),
            };
            let amount_rp = ambil_i64(payload, "amount_rp")?;
            if amount_rp < 0 {
                return Err(ErrorDownlink::FormatPaket(
                    "kolom amount_rp negatif di sync_change_log".to_owned(),
                ));
            }
            Entity::Price(PriceChange {
                product_id: pid.as_bytes().to_vec(),
                valid_from_ms,
                valid_to_ms,
                amount_rp,
            })
        }
        "user" => {
            let uid = ambil_uuid(payload, "user_id")?;
            let name = ambil_string(payload, "name")?;
            let pin_hash = payload
                .get("pin_hash")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let active = payload
                .get("active")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            Entity::User(UserChange {
                user_id: uid.as_bytes().to_vec(),
                name,
                pin_hash,
                active,
            })
        }
        "role" => {
            let uid = ambil_uuid(payload, "user_id")?;
            let role_str = ambil_string(payload, "role")?;
            let role = match role_str.as_str() {
                "cashier" => UserRole::Cashier as i32,
                "supervisor" => UserRole::Supervisor as i32,
                "manager" => UserRole::Manager as i32,
                "owner" => UserRole::Owner as i32,
                other => {
                    return Err(ErrorDownlink::FormatPaket(format!(
                        "peran tidak dikenal di sync_change_log: {other}"
                    )));
                }
            };
            let store_id = match payload
                .get("store_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
            {
                "" => Vec::new(),
                s => Uuid::parse_str(s)
                    .map_err(|e| {
                        ErrorDownlink::FormatPaket(format!("store_id peran tidak valid: {e}"))
                    })?
                    .as_bytes()
                    .to_vec(),
            };
            Entity::Role(RoleChange {
                user_id: uid.as_bytes().to_vec(),
                role,
                store_id,
            })
        }
        "server_enc_key" => {
            let enc_key_id = ambil_uuid(payload, "enc_key_id")?;
            let alg_raw = ambil_i64(payload, "alg_suite")?;
            let alg_suite = u32::try_from(alg_raw).map_err(|_| {
                ErrorDownlink::FormatPaket(format!("alg_suite tidak valid: {alg_raw}"))
            })?;
            if !matches!(alg_suite, 1 | 2) {
                return Err(ErrorDownlink::FormatPaket(format!(
                    "alg_suite tidak didukung: {alg_suite}"
                )));
            }
            let x25519_pub = dari_hex(&ambil_string(payload, "x25519_pub_hex")?)?;
            if x25519_pub.len() != 32 {
                return Err(ErrorDownlink::FormatPaket(
                    "x25519_pub wajib 32 byte".to_owned(),
                ));
            }
            let mlkem768_pub = dari_hex(&ambil_string(payload, "mlkem768_pub_hex")?)?;
            if mlkem768_pub.is_empty() {
                return Err(ErrorDownlink::FormatPaket(
                    "mlkem768_pub tidak boleh kosong".to_owned(),
                ));
            }
            let signature_ed25519 = dari_hex(&ambil_string(payload, "signature_ed25519_hex")?)?;
            if signature_ed25519.len() != 64 {
                return Err(ErrorDownlink::FormatPaket(
                    "signature_ed25519 wajib 64 byte".to_owned(),
                ));
            }
            Entity::ServerEncKey(ServerEncKeyChange {
                enc_key_id: enc_key_id.as_bytes().to_vec(),
                alg_suite,
                x25519_pub,
                mlkem768_pub,
                signature_ed25519,
            })
        }
        "product_unit" => {
            let unit_id = ambil_uuid(payload, "unit_id")?;
            let product_id = ambil_uuid(payload, "product_id")?;
            let unit_name = ambil_string(payload, "unit_name")?;
            let conversion_milli = ambil_i64(payload, "conversion_milli")?;
            let is_base = payload
                .get("is_base")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let active = payload
                .get("active")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true);
            let allow_fraction = payload
                .get("allow_fraction")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            if conversion_milli <= 0 {
                return Err(ErrorDownlink::FormatPaket(format!(
                    "conversion_milli wajib > 0: {conversion_milli}"
                )));
            }
            if is_base && conversion_milli != 1000 {
                return Err(ErrorDownlink::FormatPaket(format!(
                    "satuan dasar wajib conversion_milli = 1000: {conversion_milli}"
                )));
            }
            let barcode = match payload.get("barcode") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => Some(
                    v.as_str()
                        .ok_or_else(|| {
                            ErrorDownlink::FormatPaket(
                                "barcode product_unit bukan string".to_owned(),
                            )
                        })?
                        .to_owned(),
                ),
            };
            let sell_price_rp = match payload.get("sell_price_rp") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => {
                    let h = v.as_i64().ok_or_else(|| {
                        ErrorDownlink::FormatPaket("sell_price_rp bukan angka".to_owned())
                    })?;
                    if h < 0 {
                        return Err(ErrorDownlink::FormatPaket(format!(
                            "sell_price_rp tidak boleh negatif: {h}"
                        )));
                    }
                    Some(h)
                }
            };
            Entity::ProductUnit(ProductUnitChange {
                unit_id: unit_id.as_bytes().to_vec(),
                product_id: product_id.as_bytes().to_vec(),
                unit_name,
                conversion_milli,
                barcode,
                sell_price_rp,
                is_base,
                active,
                allow_fraction,
            })
        }
        "store_setting" => {
            let store_id = ambil_uuid(payload, "store_id")?;
            let shrink_raw = ambil_i64(payload, "default_max_shrink_bps")?;
            let default_max_shrink_bps = i32::try_from(shrink_raw).map_err(|_| {
                ErrorDownlink::FormatPaket("default_max_shrink_bps di luar rentang i32".to_owned())
            })?;
            if !(0..=10_000).contains(&default_max_shrink_bps) {
                return Err(ErrorDownlink::FormatPaket(format!(
                    "default_max_shrink_bps di luar batas 0..=10000: {default_max_shrink_bps}"
                )));
            }
            let receipt_print_mode = ambil_string(payload, "receipt_print_mode")?;
            if !matches!(
                receipt_print_mode.as_str(),
                "otomatis" | "tanya" | "diminta"
            ) {
                return Err(ErrorDownlink::FormatPaket(format!(
                    "receipt_print_mode tidak dikenal: {receipt_print_mode}"
                )));
            }
            Entity::StoreSetting(StoreSettingChange {
                store_id: store_id.as_bytes().to_vec(),
                default_max_shrink_bps,
                receipt_print_mode,
            })
        }
        other => {
            return Err(ErrorDownlink::FormatPaket(format!(
                "entity_type tidak dikenal di sync_change_log: {other}"
            )));
        }
    };

    Ok(DownlinkChange {
        change_seq,
        operation,
        entity: Some(entity),
    })
}

/// Menandatangani `DownlinkPacket` menjadi `DownlinkEnvelope` Ed25519 untuk paket USB.
pub fn tanda_tangani_paket_unduh(
    paket: &DownlinkPacket,
    key_id: Uuid,
    pkcs8_ed25519: &[u8],
) -> Result<DownlinkEnvelope, ErrorUnduh> {
    let payload = paket.encode_to_vec();
    if payload.len() > BATAS_MAKS_BYTE_PAKET {
        return Err(ErrorUnduh::UkuranMelebihiBatas {
            ukuran: payload.len(),
            batas: BATAS_MAKS_BYTE_PAKET,
        });
    }
    let payload_hash = hitung_hash_paket(VERSI_FORMAT_UNDUH, &payload);
    let key_pair = Ed25519KeyPair::from_pkcs8(pkcs8_ed25519).map_err(|_| {
        ErrorUnduh::FormatRusak("kunci privat Ed25519 PKCS#8 tidak valid".to_owned())
    })?;
    let sig = key_pair.sign(&payload_hash);

    Ok(DownlinkEnvelope {
        format_version: VERSI_FORMAT_UNDUH,
        payload,
        payload_hash: payload_hash.to_vec(),
        alg_suite: ALG_ED25519,
        key_id: key_id.as_bytes().to_vec(),
        signature: sig.as_ref().to_vec(),
    })
}

/// Implementasi `PemverifikasiTandaTangan` berbasis `aws-lc-rs` Ed25519 (`Pilihan 4A`).
#[derive(Debug, Default)]
pub struct VerifierEd25519Map {
    kunci: HashMap<[u8; 16], [u8; 32]>,
}

impl VerifierEd25519Map {
    #[must_use]
    pub fn baru() -> Self {
        Self {
            kunci: HashMap::new(),
        }
    }

    /// Mendaftarkan kunci publik Ed25519 tepercaya (32 byte) untuk `key_id`.
    pub fn tambah_kunci(&mut self, key_id: Uuid, public_key: [u8; 32]) {
        self.kunci.insert(*key_id.as_bytes(), public_key);
    }
}

impl PemverifikasiTandaTangan for VerifierEd25519Map {
    fn verifikasi_ed25519(
        &self,
        key_id: &[u8; 16],
        pesan_hash: &[u8; 32],
        signature: &[u8; 64],
    ) -> bool {
        let Some(pk) = self.kunci.get(key_id) else {
            return false;
        };
        let Ok(kunci) = VerifyingKey::from_bytes(pk) else {
            return false;
        };
        let sig = Signature::from_bytes(signature);
        kunci.verify_strict(pesan_hash.as_slice(), &sig).is_ok()
    }
}

fn ambil_string(v: &serde_json::Value, key: &str) -> Result<String, ErrorDownlink> {
    v.get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ErrorDownlink::FormatPaket(format!("kolom '{key}' wajib bertipe string")))
}

fn ambil_i64(v: &serde_json::Value, key: &str) -> Result<i64, ErrorDownlink> {
    v.get(key)
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(|| ErrorDownlink::FormatPaket(format!("kolom '{key}' wajib bertipe i64")))
}

fn ambil_uuid(v: &serde_json::Value, key: &str) -> Result<Uuid, ErrorDownlink> {
    let s = ambil_string(v, key)?;
    Uuid::parse_str(&s)
        .map_err(|e| ErrorDownlink::FormatPaket(format!("kolom '{key}' bukan UUID valid: {e}")))
}

/// Mengubah irisan byte menjadi teks heksadesimal huruf kecil.
#[must_use]
pub fn ke_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn dari_hex(s: &str) -> Result<Vec<u8>, ErrorDownlink> {
    if !s.len().is_multiple_of(2) {
        return Err(ErrorDownlink::FormatPaket(
            "panjang string hex harus genap".to_owned(),
        ));
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hi = nilai_hex(b[i])?;
        let lo = nilai_hex(b[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

fn nilai_hex(ch: u8) -> Result<u8, ErrorDownlink> {
    match ch {
        b'0'..=b'9' => Ok(ch - b'0'),
        b'a'..=b'f' => Ok(ch - b'a' + 10),
        b'A'..=b'F' => Ok(ch - b'A' + 10),
        _ => Err(ErrorDownlink::FormatPaket(
            "karakter hex tidak valid".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buat_query_dasar(
        cursor: i64,
        epoch: Option<&str>,
        cursor_token: Option<&str>,
    ) -> DownlinkQuery {
        DownlinkQuery {
            tenant_id: "11111111-1111-4111-8111-111111111111".to_owned(),
            store_id: "22222222-2222-4222-8222-222222222222".to_owned(),
            cursor,
            limit: Some(10),
            epoch: epoch.map(str::to_owned),
            cursor_token: cursor_token.map(str::to_owned),
            max_entity_tag: None,
        }
    }

    #[test]
    fn cursor_nol_tanpa_epoch_dan_token_diterima_untuk_hp_baru() {
        let q = buat_query_dasar(0, None, None);
        let req = DownlinkRequestValid::dari_query(&q).unwrap();
        assert_eq!(req.cursor, 0);
        assert_eq!(req.epoch, None);
        assert_eq!(req.cursor_token, None);
    }

    #[test]
    fn cursor_nol_dengan_epoch_valid_diterima() {
        let ep = "33333333-3333-4333-8333-333333333333";
        let q = buat_query_dasar(0, Some(ep), None);
        let req = DownlinkRequestValid::dari_query(&q).unwrap();
        assert_eq!(req.epoch, Some(Uuid::parse_str(ep).unwrap()));
    }

    #[test]
    fn cursor_nol_dengan_epoch_atau_token_rusak_ditolak_400() {
        for bad in [
            "",
            "   ",
            "bukan-uuid",
            "33333333-3333-4333-8333-333333333333\n",
        ] {
            let q_ep = buat_query_dasar(0, Some(bad), None);
            assert!(matches!(
                DownlinkRequestValid::dari_query(&q_ep),
                Err(ErrorValidasiDownlink::MasukanTidakValid(_))
            ));
            let q_tok = buat_query_dasar(0, None, Some(bad));
            assert!(matches!(
                DownlinkRequestValid::dari_query(&q_tok),
                Err(ErrorValidasiDownlink::MasukanTidakValid(_))
            ));
        }
    }

    #[test]
    fn cursor_positif_tanpa_epoch_atau_token_meminta_update() {
        let tok = "44444444-4444-4444-8444-444444444444";
        let ep = "33333333-3333-4333-8333-333333333333";

        assert!(matches!(
            DownlinkRequestValid::dari_query(&buat_query_dasar(5, None, Some(tok))),
            Err(ErrorValidasiDownlink::UpdateWajib(_))
        ));
        assert!(matches!(
            DownlinkRequestValid::dari_query(&buat_query_dasar(5, Some(ep), None)),
            Err(ErrorValidasiDownlink::UpdateWajib(_))
        ));
        assert!(matches!(
            DownlinkRequestValid::dari_query(&buat_query_dasar(5, None, None)),
            Err(ErrorValidasiDownlink::UpdateWajib(_))
        ));
    }

    #[test]
    fn cursor_positif_dengan_epoch_dan_token_valid_diterima() {
        let ep = "33333333-3333-4333-8333-333333333333";
        let tok = "44444444-4444-4444-8444-444444444444";
        let req =
            DownlinkRequestValid::dari_query(&buat_query_dasar(5, Some(ep), Some(tok))).unwrap();
        assert_eq!(req.cursor, 5);
        assert_eq!(req.epoch, Some(Uuid::parse_str(ep).unwrap()));
        assert_eq!(req.cursor_token, Some(Uuid::parse_str(tok).unwrap()));
    }

    #[test]
    fn cursor_positif_dengan_format_rusak_ditolak_400() {
        let ep = "33333333-3333-4333-8333-333333333333";
        let tok = "44444444-4444-4444-8444-444444444444";
        assert!(matches!(
            DownlinkRequestValid::dari_query(&buat_query_dasar(
                5,
                Some("00000000-0000-0000-0000-000000000000"),
                Some(tok)
            )),
            Err(ErrorValidasiDownlink::MasukanTidakValid(_))
        ));
        assert!(matches!(
            DownlinkRequestValid::dari_query(&buat_query_dasar(5, Some(ep), Some("rusak"))),
            Err(ErrorValidasiDownlink::MasukanTidakValid(_))
        ));
    }
}
