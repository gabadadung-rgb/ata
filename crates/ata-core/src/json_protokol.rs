//! Serialisasi request dan parsing ketat response JSON protokol untuk `KlienSinkronHttps` (PR-2.9b).
//!
//! Seluruh parsing memakai `serde_json` dengan struct ketat sehingga key ganda,
//! tanda kutip tunggal, key tanpa kutip, teks sisa setelah `}`, dan salah tipe pada
//! field wajib ditolak sebagai balasan rusak.
//!
//! Acuan bentuk balasan server:
//! - `GET /v1/devices/trust-anchor`: `crates/ata-server/src/handler.rs:60,68-71`
//! - `GET /v1/sync/downlink` (409): `crates/ata-server/src/handler.rs:163,186,194-198`
//! - `GET /v1/devices/status`: `crates/ata-server/src/handler.rs:107,114,120,123,128` dan `proto_api.rs:55-60`
//! - `POST /v1/commands`: `crates/ata-server/src/handler.rs:297,314,318,323,330` dan `proto_api.rs:29-44`
//! - `POST /v1/devices/enroll`: `crates/ata-server/src/handler.rs:229-281` dan `enroll.rs:67-72,124-134`

use serde::{Deserialize, Deserializer, Serialize};

use crate::qr_dan_status_daftar::parse_uuid_ke_bytes;
use crate::url_uuid_hex::{ke_hex_kecil, parse_hex_32_bytes};

/// Status perangkat sesuai `crates/ata-server/src/enroll.rs:34-39`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusPerangkatJson {
    Active,
    Draining,
    Revoked,
    Lost,
}

/// Status balasan `POST /v1/commands` sesuai `crates/ata-server/src/proto_api.rs:16-24`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBalasanPerintahJson {
    Accepted,
    Duplicate,
    Gap,
    HashMismatch,
    Quarantined,
    DeviceRejected,
    UnsupportedVersion,
}

impl StatusBalasanPerintahJson {
    const fn nama(self) -> &'static str {
        match self {
            Self::Accepted => "ACCEPTED",
            Self::Duplicate => "DUPLICATE",
            Self::Gap => "GAP",
            Self::HashMismatch => "HASH_MISMATCH",
            Self::Quarantined => "QUARANTINED",
            Self::DeviceRejected => "DEVICE_REJECTED",
            Self::UnsupportedVersion => "UNSUPPORTED_VERSION",
        }
    }
}

/// Hasil parsing error HTTP 409 dari `GET /v1/sync/downlink`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BalasanDownlink409 {
    ResyncRequired {
        server_epoch: Vec<u8>,
        detail: String,
    },
    UpdateRequired {
        detail: String,
    },
    Lainnya,
}

/// Balasan sukses `GET /v1/devices/status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalasanStatusPerangkatJson {
    pub device_id: String,
    pub status: StatusPerangkatJson,
    pub last_seq: u64,
    pub durable_seq: u64,
}

/// Balasan perintah `POST /v1/commands`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalasanKirimPerintahJson {
    pub status: StatusBalasanPerintahJson,
    pub last_seq: u64,
    pub durable_seq: u64,
    pub detail: Option<String>,
}

/// Error parsing balasan `POST /v1/commands`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorUraiKirim {
    BalasanRusak(String),
    PermintaanDitolak { pesan: String, kode_error: String },
}

/// Balasan sukses HTTP 201 `POST /v1/devices/enroll`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalasanDaftarOkJson {
    pub device_id: String,
    pub store_id: String,
    pub store_code: String,
    pub device_code: String,
    pub status: StatusPerangkatJson,
    pub verify_key_ed25519: Option<Vec<u8>>,
}

#[derive(Serialize)]
struct PayloadKirimPerintah {
    header: String,
    body: String,
    prev_hash: String,
    hash: String,
}

#[derive(Serialize)]
struct PayloadDaftarPerangkat {
    tenant_id: String,
    enrollment_code: String,
    public_key: String,
    proof_signature: String,
}

#[derive(Deserialize)]
struct TrustAnchorOkMentah {
    tenant_id: String,
    verify_key_ed25519_hex: String,
}

#[derive(Deserialize)]
struct ErrorSederhanaMentah {
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct Downlink409Mentah {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    server_epoch: Option<String>,
}

#[derive(Deserialize)]
struct StatusPerangkatMentah {
    device_id: String,
    status: String,
    last_seq: u64,
    durable_seq: u64,
}

/// Membedakan field yang hilang (`None`) dari field bernilai `null` (`Some(None)`)
/// serta tetap menolak nilai selain string atau null.
fn deser_ada_string_atau_null<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Some(Option::<String>::deserialize(deserializer)?))
}

#[derive(Deserialize)]
struct BalasanKirimMentah {
    #[serde(default, deserialize_with = "deser_ada_string_atau_null")]
    error: Option<Option<String>>,
    #[serde(default, deserialize_with = "deser_ada_string_atau_null")]
    status: Option<Option<String>>,
    #[serde(default)]
    last_seq: Option<u64>,
    #[serde(default)]
    durable_seq: Option<u64>,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Deserialize)]
struct DaftarOkMentah {
    device_id: String,
    store_id: String,
    store_code: String,
    device_code: String,
    status: String,
    #[serde(default)]
    verify_key_ed25519_hex: Option<String>,
}

fn pastikan_objek_json(teks: &str) -> Result<&str, &'static str> {
    let bersih = teks.trim();
    if !bersih.starts_with('{') || !bersih.ends_with('}') {
        return Err("balasan bukan objek JSON valid");
    }
    Ok(bersih)
}

fn pastikan_tidak_kosong(nilai: &str, nama: &str) -> Result<String, String> {
    if nilai.trim().is_empty() {
        return Err(format!("field '{nama}' wajib string tidak kosong"));
    }
    Ok(nilai.to_owned())
}

fn parse_status_perangkat(nilai: &str) -> Result<StatusPerangkatJson, &'static str> {
    match nilai {
        "active" => Ok(StatusPerangkatJson::Active),
        "draining" => Ok(StatusPerangkatJson::Draining),
        "revoked" => Ok(StatusPerangkatJson::Revoked),
        "lost" => Ok(StatusPerangkatJson::Lost),
        _ => Err("status perangkat tidak dikenali"),
    }
}

fn parse_status_balasan(nilai: &str) -> Result<StatusBalasanPerintahJson, &'static str> {
    match nilai {
        "ACCEPTED" => Ok(StatusBalasanPerintahJson::Accepted),
        "DUPLICATE" => Ok(StatusBalasanPerintahJson::Duplicate),
        "GAP" => Ok(StatusBalasanPerintahJson::Gap),
        "HASH_MISMATCH" => Ok(StatusBalasanPerintahJson::HashMismatch),
        "QUARANTINED" => Ok(StatusBalasanPerintahJson::Quarantined),
        "DEVICE_REJECTED" => Ok(StatusBalasanPerintahJson::DeviceRejected),
        "UNSUPPORTED_VERSION" => Ok(StatusBalasanPerintahJson::UnsupportedVersion),
        _ => Err("status balasan tidak dikenali"),
    }
}

const fn status_cocok_dengan_http(code: u16, status: StatusBalasanPerintahJson) -> bool {
    match code {
        200 => matches!(
            status,
            StatusBalasanPerintahJson::Accepted | StatusBalasanPerintahJson::Duplicate
        ),
        409 => matches!(status, StatusBalasanPerintahJson::Gap),
        422 => matches!(
            status,
            StatusBalasanPerintahJson::HashMismatch | StatusBalasanPerintahJson::Quarantined
        ),
        403 => matches!(status, StatusBalasanPerintahJson::DeviceRejected),
        400 => matches!(status, StatusBalasanPerintahJson::UnsupportedVersion),
        _ => false,
    }
}

/// Menyusun byte JSON UTF-8 untuk `POST /v1/commands`.
pub fn susun_json_kirim_perintah(
    header: &[u8],
    body: &[u8],
    prev_hash: &[u8],
    hash: &[u8],
) -> Result<Vec<u8>, &'static str> {
    let payload = PayloadKirimPerintah {
        header: ke_hex_kecil(header),
        body: ke_hex_kecil(body),
        prev_hash: ke_hex_kecil(prev_hash),
        hash: ke_hex_kecil(hash),
    };
    serde_json::to_vec(&payload).map_err(|_| "gagal menyusun JSON kirim perintah")
}

/// Menyusun byte JSON UTF-8 untuk `POST /v1/devices/enroll`.
pub fn susun_json_daftar_perangkat(
    tenant_id: &str,
    enrollment_code: &str,
    public_key: &[u8],
    proof_signature: &[u8],
) -> Result<Vec<u8>, &'static str> {
    let payload = PayloadDaftarPerangkat {
        tenant_id: tenant_id.trim().to_owned(),
        enrollment_code: enrollment_code.trim().to_ascii_lowercase(),
        public_key: ke_hex_kecil(public_key),
        proof_signature: ke_hex_kecil(proof_signature),
    };
    serde_json::to_vec(&payload).map_err(|_| "gagal menyusun JSON daftar perangkat")
}

/// Mengurai balasan HTTP 200 `GET /v1/devices/trust-anchor`.
pub fn urai_balasan_trust_anchor_ok(
    teks: &str,
    tenant_uuid_harapan: &str,
) -> Result<Vec<u8>, String> {
    let bersih = pastikan_objek_json(teks).map_err(str::to_owned)?;
    let mentah: TrustAnchorOkMentah =
        serde_json::from_str(bersih).map_err(|_| "format JSON balasan rusak".to_owned())?;
    let tenant_balasan = mentah.tenant_id.trim().to_ascii_lowercase();
    if tenant_balasan != tenant_uuid_harapan.to_ascii_lowercase() {
        return Err("tenant_id balasan trust-anchor tidak cocok".to_owned());
    }
    let key = parse_hex_32_bytes(mentah.verify_key_ed25519_hex.trim())
        .ok_or_else(|| "verify_key_ed25519_hex pada balasan tidak valid".to_owned())?;
    Ok(key.to_vec())
}

/// Mengurai field `error` opsional secara aman (untuk halaman error non-JSON seperti proxy).
/// Mengembalikan string kosong bila isi bukan JSON objek valid atau field `error` tidak ada/null.
#[must_use]
pub fn urai_error_sederhana_aman(teks: &str) -> String {
    let Ok(bersih) = pastikan_objek_json(teks) else {
        return String::new();
    };
    let Ok(mentah) = serde_json::from_str::<ErrorSederhanaMentah>(bersih) else {
        return String::new();
    };
    mentah.error.unwrap_or_default().trim().to_owned()
}

/// Mengurai field `error` opsional secara ketat (untuk error non-201 `POST /v1/devices/enroll`).
pub fn urai_error_sederhana_ketat(teks: &str) -> Result<String, &'static str> {
    let bersih = pastikan_objek_json(teks)?;
    let mentah: ErrorSederhanaMentah =
        serde_json::from_str(bersih).map_err(|_| "format JSON balasan rusak")?;
    Ok(mentah.error.unwrap_or_default().trim().to_owned())
}

/// Mengurai balasan HTTP 409 `GET /v1/sync/downlink`.
/// Jika JSON rusak atau bukan objek (mis. halaman HTML dari proxy), mengembalikan `Lainnya`.
pub fn urai_balasan_downlink_409(teks: &str) -> Result<BalasanDownlink409, String> {
    let Ok(bersih) = pastikan_objek_json(teks) else {
        return Ok(BalasanDownlink409::Lainnya);
    };
    let Ok(mentah) = serde_json::from_str::<Downlink409Mentah>(bersih) else {
        return Ok(BalasanDownlink409::Lainnya);
    };
    let code = mentah.code.unwrap_or_default().trim().to_owned();
    let detail_raw = mentah.detail.unwrap_or_default().trim().to_owned();
    let detail = if detail_raw.is_empty() {
        code.clone()
    } else {
        detail_raw
    };
    match code.as_str() {
        "RESYNC_REQUIRED" => {
            let epoch_str = mentah.server_epoch.unwrap_or_default();
            let epoch_bytes = parse_uuid_ke_bytes(epoch_str.trim())
                .filter(|b| b.iter().any(|x| *x != 0))
                .ok_or_else(|| "server_epoch pada 409 RESYNC_REQUIRED tidak valid".to_owned())?;
            Ok(BalasanDownlink409::ResyncRequired {
                server_epoch: epoch_bytes.to_vec(),
                detail,
            })
        }
        "UPDATE_REQUIRED" => Ok(BalasanDownlink409::UpdateRequired { detail }),
        _ => Ok(BalasanDownlink409::Lainnya),
    }
}

/// Mengurai balasan HTTP 200 `GET /v1/devices/status`.
pub fn urai_balasan_status_perangkat(teks: &str) -> Result<BalasanStatusPerangkatJson, String> {
    let bersih = pastikan_objek_json(teks).map_err(str::to_owned)?;
    let mentah: StatusPerangkatMentah =
        serde_json::from_str(bersih).map_err(|_| "format JSON balasan rusak".to_owned())?;
    let device_id = pastikan_tidak_kosong(&mentah.device_id, "device_id")?;
    let status_str = pastikan_tidak_kosong(&mentah.status, "status")?;
    let status = parse_status_perangkat(&status_str).map_err(str::to_owned)?;
    Ok(BalasanStatusPerangkatJson {
        device_id,
        status,
        last_seq: mentah.last_seq,
        durable_seq: mentah.durable_seq,
    })
}

/// Mengurai balasan `POST /v1/commands` dan memvalidasi kecocokan status vs kode HTTP.
pub fn urai_balasan_kirim_perintah(
    http_code: u16,
    teks: &str,
) -> Result<BalasanKirimPerintahJson, ErrorUraiKirim> {
    let bersih =
        pastikan_objek_json(teks).map_err(|p| ErrorUraiKirim::BalasanRusak(p.to_owned()))?;
    let mentah: BalasanKirimMentah = serde_json::from_str(bersih)
        .map_err(|_| ErrorUraiKirim::BalasanRusak("format JSON balasan rusak".to_owned()))?;

    let punya_error = mentah.error.is_some();
    let punya_status = mentah.status.is_some();

    // Pada HTTP 400, respons dengan field "error" (termasuk {"error": null}) tanpa "status"
    // bukan balasan perintah.
    if http_code == 400 && punya_error && !punya_status {
        let raw_err = mentah.error.flatten().unwrap_or_default();
        let kode_error = if raw_err.trim().is_empty() {
            "INVALID_REQUEST".to_owned()
        } else {
            raw_err
        };
        let detail = mentah.detail.unwrap_or_default();
        let pesan = if !detail.trim().is_empty() {
            format!("{kode_error}: {detail}")
        } else {
            kode_error.clone()
        };
        return Err(ErrorUraiKirim::PermintaanDitolak { pesan, kode_error });
    }

    let status_str = match mentah.status {
        Some(Some(s)) if !s.trim().is_empty() => s,
        Some(Some(_)) => {
            return Err(ErrorUraiKirim::BalasanRusak(
                "field 'status' wajib string tidak kosong".to_owned(),
            ));
        }
        _ => {
            return Err(ErrorUraiKirim::BalasanRusak(
                "field 'status' hilang atau null".to_owned(),
            ));
        }
    };
    let status = parse_status_balasan(&status_str)
        .map_err(|p| ErrorUraiKirim::BalasanRusak(p.to_owned()))?;
    if !status_cocok_dengan_http(http_code, status) {
        return Err(ErrorUraiKirim::BalasanRusak(format!(
            "status balasan {} tidak cocok dengan HTTP {http_code}",
            status.nama()
        )));
    }
    let last_seq = mentah.last_seq.ok_or_else(|| {
        ErrorUraiKirim::BalasanRusak("field 'last_seq' hilang atau null".to_owned())
    })?;
    let durable_seq = mentah.durable_seq.ok_or_else(|| {
        ErrorUraiKirim::BalasanRusak("field 'durable_seq' hilang atau null".to_owned())
    })?;
    let detail = mentah.detail.filter(|s| !s.is_empty());

    Ok(BalasanKirimPerintahJson {
        status,
        last_seq,
        durable_seq,
        detail,
    })
}

/// Mengurai balasan sukses HTTP 201 `POST /v1/devices/enroll`.
pub fn urai_balasan_daftar_ok(teks: &str) -> Result<BalasanDaftarOkJson, String> {
    let bersih = pastikan_objek_json(teks).map_err(str::to_owned)?;
    let mentah: DaftarOkMentah =
        serde_json::from_str(bersih).map_err(|_| "format JSON balasan rusak".to_owned())?;
    let device_id = pastikan_tidak_kosong(&mentah.device_id, "device_id")?;
    let store_id = pastikan_tidak_kosong(&mentah.store_id, "store_id")?;
    let store_code = pastikan_tidak_kosong(&mentah.store_code, "store_code")?;
    let device_code = pastikan_tidak_kosong(&mentah.device_code, "device_code")?;
    let status_str = pastikan_tidak_kosong(&mentah.status, "status")?;
    let status = parse_status_perangkat(&status_str).map_err(str::to_owned)?;

    let verify_key_ed25519 = match mentah.verify_key_ed25519_hex {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                let bytes = parse_hex_32_bytes(trimmed)
                    .ok_or_else(|| "verify_key_ed25519_hex pada enroll tidak valid".to_owned())?;
                Some(bytes.to_vec())
            }
        }
        None => None,
    };

    Ok(BalasanDaftarOkJson {
        device_id,
        store_id,
        store_code,
        device_code,
        status,
        verify_key_ed25519,
    })
}
