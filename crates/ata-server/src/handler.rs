//! Router dan handler HTTP/HTTPS untuk `ata-server`.

use crate::enroll::{DaftarPerangkatMasuk, DaftarPerangkatRequest};
use crate::proto_api::{KirimPerintahRequest, PerintahMasuk, StatusBalasan};
use crate::store::{ErrorDaftar, ErrorStore, StorePg};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use std::sync::Arc;

/// Membuat router Axum untuk API penerima perintah dan pendaftaran perangkat.
pub fn buat_router(store: Arc<StorePg>) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/commands", post(terima_perintah))
        .route("/v1/devices/enroll", post(daftar_perangkat))
        .with_state(store)
}

async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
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
