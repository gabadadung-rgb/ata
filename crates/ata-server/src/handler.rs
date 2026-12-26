//! Router dan handler HTTP/HTTPS untuk `ata-server`.

use crate::proto_api::{KirimPerintahRequest, PerintahMasuk, StatusBalasan};
use crate::store::{ErrorStore, StorePg};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use std::sync::Arc;

/// Membuat router Axum untuk API penerima perintah.
pub fn buat_router(store: Arc<StorePg>) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/commands", post(terima_perintah))
        .with_state(store)
}

async fn healthz() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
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
