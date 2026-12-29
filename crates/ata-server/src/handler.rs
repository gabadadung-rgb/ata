//! Router dan handler HTTP/HTTPS untuk `ata-server`.

use crate::downlink::{DownlinkQuery, DownlinkRequestValid, ErrorDownlink, ErrorValidasiDownlink};
use crate::enroll::{DaftarPerangkatMasuk, DaftarPerangkatRequest};
use crate::proto_api::{KirimPerintahRequest, PerintahMasuk, StatusBalasan, StatusPerangkatQuery};
use crate::store::{ErrorDaftar, ErrorStore, StorePg};
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use prost::Message;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

/// Membuat router Axum untuk API penerima perintah, pendaftaran perangkat, status perangkat, dan unduh arah turun.
pub fn buat_router(store: Arc<StorePg>) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/commands", post(terima_perintah))
        .route("/v1/devices/enroll", post(daftar_perangkat))
        .route("/v1/devices/status", get(status_perangkat))
        .route("/v1/devices/trust-anchor", get(trust_anchor_perangkat))
        .route("/v1/sync/downlink", get(unduh_data_kasir))
        .with_state(store)
}

async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
}

/// Mengembalikan kunci verifikasi publik Ed25519 (32 byte, bukan kunci privat) untuk
/// HP lama yang sudah terdaftar (`ADR-0044`).
///
/// Catatan jujur: autentikasi perangkat (mTLS / tanda tangan Ed25519 per permintaan HTTP)
/// belum terpasang (`BUG-0002`, `BUG-0011`, `BUG-0026`) — wajib ditutup di tugas `5.4c`
/// sebelum server bisa dijangkau dari luar lokal.
async fn trust_anchor_perangkat(
    State(store): State<Arc<StorePg>>,
    Query(query): Query<StatusPerangkatQuery>,
) -> Response {
    let Ok(tenant_id) = Uuid::parse_str(query.tenant_id.trim()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_REQUEST", "detail": "tenant_id tidak valid" })),
        )
            .into_response();
    };
    let Ok(device_id) = Uuid::parse_str(query.device_id.trim()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_REQUEST", "detail": "device_id tidak valid" })),
        )
            .into_response();
    };
    let Some(verify_key) = store.trust_anchor_ed25519() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "TRUST_ANCHOR_NOT_CONFIGURED" })),
        )
            .into_response();
    };

    match store.status_perangkat(tenant_id, device_id).await {
        Ok(Some(_)) => (
            StatusCode::OK,
            Json(json!({
                "tenant_id": tenant_id.to_string(),
                "verify_key_ed25519_hex": crate::downlink::ke_hex(&verify_key),
            })),
        )
            .into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "DEVICE_NOT_FOUND" })),
        )
            .into_response(),
        Err(ErrorStore::MasukanTidakValid(pesan)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_REQUEST", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorStore::Sementara(pesan)) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "TEMPORARY_UNAVAILABLE", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorStore::Database(pesan)) => {
            eprintln!("kesalahan database pada /v1/devices/trust-anchor: {pesan}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "DATABASE_ERROR" })),
            )
                .into_response()
        }
    }
}

async fn status_perangkat(
    State(store): State<Arc<StorePg>>,
    Query(query): Query<StatusPerangkatQuery>,
) -> Response {
    let Ok(tenant_id) = Uuid::parse_str(query.tenant_id.trim()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_STATUS_REQUEST", "detail": "tenant_id tidak valid" })),
        )
            .into_response();
    };
    let Ok(device_id) = Uuid::parse_str(query.device_id.trim()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_STATUS_REQUEST", "detail": "device_id tidak valid" })),
        )
            .into_response();
    };

    match store.status_perangkat(tenant_id, device_id).await {
        Ok(Some(balasan)) => (StatusCode::OK, Json(balasan)).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "DEVICE_NOT_FOUND" })),
        )
            .into_response(),
        Err(ErrorStore::MasukanTidakValid(pesan)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_STATUS_REQUEST", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorStore::Sementara(pesan)) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "TEMPORARY_UNAVAILABLE", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorStore::Database(pesan)) => {
            eprintln!("kesalahan database pada /v1/devices/status: {pesan}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "DATABASE_ERROR" })),
            )
                .into_response()
        }
    }
}

async fn unduh_data_kasir(
    State(store): State<Arc<StorePg>>,
    Query(query): Query<DownlinkQuery>,
) -> Response {
    let req = match DownlinkRequestValid::dari_query(&query) {
        Ok(r) => r,
        Err(ErrorValidasiDownlink::MasukanTidakValid(pesan)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "INVALID_DOWNLINK_REQUEST", "detail": pesan })),
            )
                .into_response();
        }
        Err(ErrorValidasiDownlink::UpdateWajib(pesan)) => {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "code": "UPDATE_REQUIRED", "detail": pesan })),
            )
                .into_response();
        }
    };

    match store.ambil_paket_unduh_req(&req).await {
        Ok(amplop) => {
            let body = amplop.encode_to_vec();
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "application/x-protobuf")],
                body,
            )
                .into_response()
        }
        Err(ErrorDownlink::MasukanTidakValid(pesan)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_DOWNLINK_REQUEST", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorDownlink::UpdateWajib(pesan)) => (
            StatusCode::CONFLICT,
            Json(json!({ "code": "UPDATE_REQUIRED", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorDownlink::WajibUnduhUlang {
            alasan,
            server_epoch,
        }) => (
            StatusCode::CONFLICT,
            Json(json!({
                "code": "RESYNC_REQUIRED",
                "server_epoch": server_epoch.to_string(),
                "detail": alasan,
            })),
        )
            .into_response(),
        Err(ErrorDownlink::FormatPaket(pesan)) => {
            eprintln!("kesalahan format paket pada /v1/sync/downlink: {pesan}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "DOWNLINK_FORMAT_ERROR" })),
            )
                .into_response()
        }
        Err(ErrorDownlink::Database(pesan)) => {
            eprintln!("kesalahan database pada /v1/sync/downlink: {pesan}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "DATABASE_ERROR" })),
            )
                .into_response()
        }
    }
}

async fn daftar_perangkat(
    State(store): State<Arc<StorePg>>,
    Json(req): Json<DaftarPerangkatRequest>,
) -> Response {
    let masuk = match DaftarPerangkatMasuk::dari_request(&req) {
        Ok(p) => p,
        Err(pesan) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "INVALID_ENROLLMENT_REQUEST", "detail": pesan })),
            )
                .into_response();
        }
    };

    match store.tukar_kode_daftar(&masuk).await {
        Ok(balasan) => (StatusCode::CREATED, Json(balasan)).into_response(),
        Err(ErrorDaftar::MasukanTidakValid(pesan)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_ENROLLMENT_REQUEST", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorDaftar::BuktiKunciTidakValid(pesan)) => (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "INVALID_PROOF_SIGNATURE", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorDaftar::KodeTidakDitemukan) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "ENROLLMENT_CODE_NOT_FOUND" })),
        )
            .into_response(),
        Err(ErrorDaftar::KodeSudahDipakai) => (
            StatusCode::CONFLICT,
            Json(json!({ "error": "ENROLLMENT_CODE_ALREADY_USED" })),
        )
            .into_response(),
        Err(ErrorDaftar::KodeDicabut) => (
            StatusCode::GONE,
            Json(json!({ "error": "ENROLLMENT_CODE_REVOKED" })),
        )
            .into_response(),
        Err(ErrorDaftar::KodeKedaluwarsa) => (
            StatusCode::GONE,
            Json(json!({ "error": "ENROLLMENT_CODE_EXPIRED" })),
        )
            .into_response(),
        Err(ErrorDaftar::KonflikPerangkat(pesan)) => (
            StatusCode::CONFLICT,
            Json(json!({ "error": "DEVICE_CONFLICT", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorDaftar::TidakBerwenang(pesan)) => (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "FORBIDDEN", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorDaftar::Database(pesan)) => {
            eprintln!("kesalahan database pada /v1/devices/enroll: {pesan}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "DATABASE_ERROR" })),
            )
                .into_response()
        }
    }
}

async fn terima_perintah(
    State(store): State<Arc<StorePg>>,
    Json(req): Json<KirimPerintahRequest>,
) -> Response {
    let masuk = match PerintahMasuk::dari_request(&req) {
        Ok(p) => p,
        Err(pesan) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "INVALID_REQUEST", "detail": pesan })),
            )
                .into_response();
        }
    };

    match store.terima_perintah(&masuk).await {
        Ok(balasan) => {
            let status_http = match balasan.status {
                StatusBalasan::Accepted | StatusBalasan::Duplicate => StatusCode::OK,
                StatusBalasan::Gap => StatusCode::CONFLICT,
                StatusBalasan::HashMismatch | StatusBalasan::Quarantined => {
                    StatusCode::UNPROCESSABLE_ENTITY
                }
                StatusBalasan::DeviceRejected => StatusCode::FORBIDDEN,
                StatusBalasan::UnsupportedVersion => StatusCode::BAD_REQUEST,
            };
            (status_http, Json(balasan)).into_response()
        }
        Err(ErrorStore::MasukanTidakValid(pesan)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "INVALID_COMMAND", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorStore::Sementara(pesan)) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "TEMPORARY_UNAVAILABLE", "detail": pesan })),
        )
            .into_response(),
        Err(ErrorStore::Database(pesan)) => {
            eprintln!("kesalahan database pada /v1/commands: {pesan}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "DATABASE_ERROR" })),
            )
                .into_response()
        }
    }
}
