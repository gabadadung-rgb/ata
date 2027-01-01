//! Tes integrasi PostgreSQL 19 untuk tugas 4.3 PR 1: Uji gangguan arah naik
//! (internet putus, balasan hilang, kiriman acak/ganda/GAP, perintah rusak/hash meleset,
//! isolasi lintas tenant, dan balasan server nakal) beserta rekonsiliasi jumlah dan total
//! rupiah bilangan bulat antara SQLite kasir (`ata-core`) dan PostgreSQL 19 (`ata-server`).
//!
//! Catatan cakupan:
//! - Pengirim HTTPS Android (`KlienSinkronHttps.kt`) belum ikut diuji di sini;
//!   pengujian di HP/server asli dilakukan pada tugas 5.5 dan 5.6 (lihat ADR-0032).
//! - Restore backup PG 19 (`pg_dump`/`pg_restore` versi 19) dan arah turun (`BUG-0057`)
//!   dikerjakan pada PR 2 sesudah RFC & perbaikan `BUG-0057` disetujui pemilik.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ata_core::db::KunciDb;
use ata_core::perintah::{
    CashMoveCategory, CommandHeader, CommandType, SessionOpenBody, buat_perintah, hash_awal,
};
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, ErrorKirim, PemicuSinkron, PengirimSinkron, PerintahKirim,
    StatusBalasanServer, StatusPerangkatServer,
};
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam, UiError, UiErrorCode};
use ata_server::handler::buat_router;
use ata_server::proto_api::{
    BalasanPerintah, BalasanStatusPerangkat, KirimPerintahRequest, StatusBalasan, decode_hex,
    encode_hex,
};
use ata_server::store::StorePg;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_server::tls_rustls::RustlsConfig;
use deadpool_postgres::{Config, Runtime};
use prost::Message;
use tokio::net::TcpListener;
use tokio_postgres::NoTls;
use uuid::Uuid;

/// Jam simulasi terkontrol agar jadwal backoff/retry deterministik tanpa `sleep` panjang.
struct JamTerkontrol {
    sekarang_ms: AtomicU64,
    tanggal_bisnis: u32,
}

impl JamTerkontrol {
    fn baru(awal_ms: i64, tanggal_bisnis: u32) -> Self {
        Self {
            sekarang_ms: AtomicU64::new(awal_ms.max(0) as u64),
            tanggal_bisnis,
        }
    }

    fn majukan_ms(&self, delta_ms: i64) {
        if delta_ms > 0 {
            self.sekarang_ms
                .fetch_add(delta_ms as u64, Ordering::SeqCst);
        }
    }
}

impl SumberJam for JamTerkontrol {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.sekarang_ms.load(Ordering::SeqCst) as i64)
    }

    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(self.tanggal_bisnis)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdUuidV7;

impl PembuatId for IdUuidV7 {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        Ok({ *Uuid::now_v7().as_bytes() })
    }
}

#[derive(Clone, Default)]
struct ModeProxy {
    /// Jika true, semua permintaan ke proxy gagal seperti internet putus.
    putus_total: bool,
    /// Sekali pakai: teruskan perintah ke server sampai tersimpan, lalu buang balasannya.
    buang_balasan_seq_sekali: Vec<u64>,
    /// Ubah 1 byte body perintah untuk nomor urut tertentu sebelum diteruskan ke server.
    rusak_body_seq: Vec<u64>,
    /// Sekali pakai: paksa balasan `GAP` palsu saat sedang mengirim batch untuk menguji
    /// perilaku siklus ulang `sinkron_naik.rs` (keputusan #2 A).
    paksa_gap_sekali_seq: Option<(u64, u64)>,
    /// Sekali pakai: kembalikan balasan nakal `durable_seq > last_seq` dari `/v1/devices/status`.
    nakal_durable_lebih_besar_status: bool,
    /// Sekali pakai: kembalikan `device_id` berbeda dari `/v1/devices/status`.
    nakal_device_id_beda_status: Option<Uuid>,
    /// Sekali pakai: kembalikan balasan nakal `durable_seq > last_seq` dari `/v1/commands`.
    nakal_durable_lebih_besar_cmd: bool,
    /// Log status balasan asli yang diterima dari `ata-server` untuk pembuktian tes.
    log_balasan_asli: Vec<(u64, StatusBalasan, u64)>,
    /// Jumlah total panggilan ke `/v1/commands`.
    jumlah_kirim_perintah: u64,
}

#[derive(Clone)]
struct StateProxy {
    upstream_url: String,
    upstream_client: reqwest::Client,
    mode: Arc<Mutex<ModeProxy>>,
}

/// Menyalakan server HTTPS `ata-server` asli + proxy pengganggu di loopback.
async fn siapkan_lingkungan() -> Result<
    (
        String,
        String,
        reqwest::Client,
        Arc<Mutex<ModeProxy>>,
        deadpool_postgres::Pool,
    ),
    String,
> {
    let admin_url = std::env::var("ATA_TEST_ADMIN_URL")
        .map_err(|_| "ATA_TEST_ADMIN_URL wajib ada".to_owned())?;
    let app_url =
        std::env::var("ATA_TEST_APP_URL").map_err(|_| "ATA_TEST_APP_URL wajib ada".to_owned())?;

    let mut admin_cfg = Config::new();
    admin_cfg.url = Some(admin_url);
    let admin_pool = admin_cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;

    let mut app_cfg = Config::new();
    app_cfg.url = Some(app_url);
    let app_pool = app_cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| e.to_string())?;

    let cert =
        rcgen::generate_simple_self_signed(vec!["localhost".to_owned(), "127.0.0.1".to_owned()])
            .map_err(|e| e.to_string())?;
    let cert_pem = cert.cert.pem();
    let key_pem = cert.signing_key.serialize_pem();
    let tls = RustlsConfig::from_pem(cert_pem.as_bytes().to_vec(), key_pem.as_bytes().to_vec())
        .await
        .map_err(|e| e.to_string())?;

    let store = Arc::new(StorePg::baru(app_pool));
    let upstream_app = buat_router(store);

    let upstream_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let upstream_addr: SocketAddr = upstream_listener.local_addr().map_err(|e| e.to_string())?;
    let upstream_std = upstream_listener.into_std().map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        if let Ok(server) = axum_server::from_tcp_rustls(upstream_std, tls) {
            let _ = server.serve(upstream_app.into_make_service()).await;
        }
    });

    let req_cert =
        reqwest::Certificate::from_pem(cert_pem.as_bytes()).map_err(|e| e.to_string())?;
    let upstream_client = reqwest::Client::builder()
        .add_root_certificate(req_cert)
        .build()
        .map_err(|e| e.to_string())?;

    let upstream_url = format!("https://127.0.0.1:{}", upstream_addr.port());
    let mode = Arc::new(Mutex::new(ModeProxy::default()));
    let state_proxy = StateProxy {
        upstream_url: upstream_url.clone(),
        upstream_client: upstream_client.clone(),
        mode: Arc::clone(&mode),
    };

    let proxy_app = Router::new()
        .route("/v1/devices/status", get(proxy_status))
        .route("/v1/commands", post(proxy_commands))
        .with_state(state_proxy);

    let proxy_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let proxy_addr: SocketAddr = proxy_listener.local_addr().map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = axum::serve(proxy_listener, proxy_app).await;
    });

    let proxy_url = format!("http://127.0.0.1:{}", proxy_addr.port());
    Ok((proxy_url, upstream_url, upstream_client, mode, admin_pool))
}

async fn proxy_status(
    State(state): State<StateProxy>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let (putus, nakal_durable, nakal_device) = {
        let mut g = match state.mode.lock() {
            Ok(g) => g,
            Err(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "lock mode proxy rusak" })),
                )
                    .into_response();
            }
        };
        let d = g.nakal_durable_lebih_besar_status;
        g.nakal_durable_lebih_besar_status = false;
        let dev = g.nakal_device_id_beda_status.take();
        (g.putus_total, d, dev)
    };

    if putus {
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": "internet putus (simulasi proxy)" })),
        )
            .into_response();
    }

    let tid = params.get("tenant_id").cloned().unwrap_or_default();
    let did = params.get("device_id").cloned().unwrap_or_default();
    let url = format!(
        "{}/v1/devices/status?tenant_id={tid}&device_id={did}",
        state.upstream_url
    );
    let resp = match state.upstream_client.get(url).send().await {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };
    let status_http = resp.status();
    let body_bytes = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    if status_http.is_success()
        && (nakal_durable || nakal_device.is_some())
        && let Ok(mut bal) = serde_json::from_slice::<BalasanStatusPerangkat>(&body_bytes)
    {
        if nakal_durable {
            bal.durable_seq = bal.last_seq.saturating_add(5);
        }
        if let Some(dev_palsu) = nakal_device {
            bal.device_id = dev_palsu.to_string();
        }
        return (status_http, Json(bal)).into_response();
    }

    (
        status_http,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body_bytes,
    )
        .into_response()
}

async fn proxy_commands(
    State(state): State<StateProxy>,
    Json(mut req): Json<KirimPerintahRequest>,
) -> impl IntoResponse {
    let device_seq = decode_hex(&req.header)
        .ok()
        .and_then(|b| CommandHeader::decode(&*b).ok())
        .map(|h| h.device_seq)
        .unwrap_or(0);

    let (putus, buang_balasan, rusak_body, paksa_gap, nakal_durable) = {
        let mut g = match state.mode.lock() {
            Ok(g) => g,
            Err(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "lock mode proxy rusak" })),
                )
                    .into_response();
            }
        };
        g.jumlah_kirim_perintah = g.jumlah_kirim_perintah.saturating_add(1);
        let buang = if let Some(pos) = g
            .buang_balasan_seq_sekali
            .iter()
            .position(|s| *s == device_seq)
        {
            g.buang_balasan_seq_sekali.remove(pos);
            true
        } else {
            false
        };
        let rusak = g.rusak_body_seq.contains(&device_seq);
        let gap = match g.paksa_gap_sekali_seq {
            Some((target_seq, last_seq_gap)) if target_seq == device_seq => {
                g.paksa_gap_sekali_seq = None;
                Some(last_seq_gap)
            }
            _ => None,
        };
        let nakal = g.nakal_durable_lebih_besar_cmd;
        g.nakal_durable_lebih_besar_cmd = false;
        (g.putus_total, buang, rusak, gap, nakal)
    };

    if putus {
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": "internet putus (simulasi proxy)" })),
        )
            .into_response();
    }

    if let Some(last_seq_gap) = paksa_gap {
        let bal_gap = BalasanPerintah::gap(last_seq_gap);
        return (StatusCode::OK, Json(bal_gap)).into_response();
    }

    if rusak_body && let Ok(mut body_bytes) = decode_hex(&req.body) {
        if let Some(b) = body_bytes.first_mut() {
            *b ^= 0x01;
        }
        req.body = encode_hex(&body_bytes);
    }

    let url = format!("{}/v1/commands", state.upstream_url);
    let resp = match state.upstream_client.post(url).json(&req).send().await {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };
    let status_http = resp.status();
    let body_bytes = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    if let Ok(bal) = serde_json::from_slice::<BalasanPerintah>(&body_bytes)
        && let Ok(mut g) = state.mode.lock()
    {
        g.log_balasan_asli
            .push((device_seq, bal.status, bal.last_seq));
    }

    if buang_balasan {
        // Server sudah menerima & commit perintah ini, tetapi balasan ke HP dibuang.
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": "balasan hilang setelah server menyimpan" })),
        )
            .into_response();
    }

    if nakal_durable && let Ok(mut bal) = serde_json::from_slice::<BalasanPerintah>(&body_bytes) {
        bal.durable_seq = bal.last_seq.saturating_add(9);
        return (status_http, Json(bal)).into_response();
    }

    (
        status_http,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body_bytes,
    )
        .into_response()
}

struct PengirimMelaluiProxy {
    rt: tokio::runtime::Handle,
    proxy_url: String,
    client: reqwest::Client,
}

impl PengirimSinkron for PengirimMelaluiProxy {
    fn tanya_status(
        &self,
        tenant_id: &[u8; 16],
        device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        let tid = Uuid::from_bytes(*tenant_id);
        let did = Uuid::from_bytes(*device_id);
        let url = format!(
            "{}/v1/devices/status?tenant_id={tid}&device_id={did}",
            self.proxy_url
        );
        let client = self.client.clone();
        let fut = async move {
            let resp = client
                .get(url)
                .send()
                .await
                .map_err(|e| ErrorKirim::Jaringan(e.to_string()))?;
            if !resp.status().is_success() {
                return Err(ErrorKirim::ServerSementara(format!(
                    "HTTP {}",
                    resp.status()
                )));
            }
            resp.json::<BalasanStatusPerangkat>()
                .await
                .map_err(|e| ErrorKirim::BalasanRusak(e.to_string()))
        };
        let res = if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| self.rt.block_on(fut))
        } else {
            self.rt.block_on(fut)
        }?;
        let status = match res.status.as_str() {
            "active" => StatusPerangkatServer::Active,
            "draining" => StatusPerangkatServer::Draining,
            "revoked" => StatusPerangkatServer::Revoked,
            "lost" => StatusPerangkatServer::Lost,
            lain => return Err(ErrorKirim::BalasanRusak(format!("status asing: {lain}"))),
        };
        let res_device_id = Uuid::parse_str(&res.device_id)
            .map_err(|e| ErrorKirim::BalasanRusak(format!("device_id tidak valid: {e}")))?;
        Ok(BalasanStatusServer {
            device_id: *res_device_id.as_bytes(),
            status,
            last_seq: res.last_seq,
            durable_seq: res.durable_seq,
        })
    }

    fn kirim_perintah(&self, perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        let req = KirimPerintahRequest {
            header: encode_hex(&perintah.header),
            body: encode_hex(&perintah.body),
            prev_hash: encode_hex(&perintah.prev_hash),
            hash: encode_hex(&perintah.hash),
        };
        let url = format!("{}/v1/commands", self.proxy_url);
        let client = self.client.clone();
        let fut = async move {
            let resp = client
                .post(url)
                .json(&req)
                .send()
                .await
                .map_err(|e| ErrorKirim::Jaringan(e.to_string()))?;
            if !resp.status().is_success() && resp.status() == StatusCode::BAD_GATEWAY {
                return Err(ErrorKirim::Jaringan("koneksi putus".to_owned()));
            }
            resp.json::<BalasanPerintah>()
                .await
                .map_err(|e| ErrorKirim::BalasanRusak(e.to_string()))
        };
        let bal = if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(|| self.rt.block_on(fut))
        } else {
            self.rt.block_on(fut)
        }?;
        let status = match bal.status {
            StatusBalasan::Accepted => StatusBalasanServer::Accepted,
            StatusBalasan::Duplicate => StatusBalasanServer::Duplicate,
            StatusBalasan::Gap => StatusBalasanServer::Gap,
            StatusBalasan::HashMismatch => StatusBalasanServer::HashMismatch,
            StatusBalasan::Quarantined => StatusBalasanServer::Quarantined,
            StatusBalasan::DeviceRejected => StatusBalasanServer::DeviceRejected,
            StatusBalasan::UnsupportedVersion => StatusBalasanServer::UnsupportedVersion,
        };
        Ok(BalasanKirim {
            status,
            last_seq: bal.last_seq,
            durable_seq: bal.durable_seq,
            detail: bal.detail,
        })
    }
}

struct FixtureToko {
    tenant_id: Uuid,
    store_id: Uuid,
    device_id: Uuid,
    user_id: Uuid,
    produk_teh_id: Uuid,
    produk_beras_id: Uuid,
    jam: Arc<JamTerkontrol>,
    mesin: MesinKasir,
}

async fn siapkan_fixture_toko(
    admin_pool: &deadpool_postgres::Pool,
    kode: &str,
    proxy_url: &str,
) -> Result<FixtureToko, String> {
    let client = admin_pool.get().await.map_err(|e| e.to_string())?;
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let user_id = Uuid::now_v7();
    let produk_teh_id = Uuid::now_v7();
    let produk_beras_id = Uuid::now_v7();

    client
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
            &[&tenant_id, &format!("Toko Gangguan {kode}")],
        )
        .await
        .map_err(|e| e.to_string())?;
    client
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &format!("TG-{kode}")],
        )
        .await
        .map_err(|e| e.to_string())?;
    client
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status, last_seq)
             VALUES ($1, $2, $3, $4, $5, 'active', 0)",
            &[&tenant_id, &device_id, &store_id, &format!("KSR-{kode}"), &vec![7u8; 32]],
        )
        .await
        .map_err(|e| e.to_string())?;
    client
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Siti', true)",
            &[&tenant_id, &user_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    client
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name, active)
             VALUES ($1, $2, $3, 'Teh Botol', true), ($1, $4, $5, 'Beras', true)",
            &[
                &tenant_id,
                &produk_teh_id,
                &format!("SKU-TEH-{kode}"),
                &produk_beras_id,
                &format!("SKU-BRS-{kode}"),
            ],
        )
        .await
        .map_err(|e| e.to_string())?;

    let jam = Arc::new(JamTerkontrol::baru(1_700_000_000_000, 20_261_227));
    let mesin = MesinKasir::buka_memori(
        &KunciDb::dari_bytes([9u8; 32]),
        Arc::clone(&jam) as Arc<dyn SumberJam>,
        Arc::new(IdUuidV7),
        1,
    )
    .map_err(|e| format!("gagal membuka DB memori: {e:?}"))?;

    let tid = *tenant_id.as_bytes();
    let sid = *store_id.as_bytes();
    let did = *device_id.as_bytes();
    let uid = *user_id.as_bytes();
    let p_teh = *produk_teh_id.as_bytes();
    let p_beras = *produk_beras_id.as_bytes();
    let hash_pin =
        ata_core::sesi::buat_hash_pin("123456").map_err(|e| format!("gagal hash PIN: {e:?}"))?;

    mesin
        .dengan_db(|db| {
            let head = hash_awal(&tid, &did);
            db.conn()
                .execute(
                    "INSERT INTO device_state
                     (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                     VALUES (1, ?1, ?2, ?3, ?4, ?5, 1, ?6, 0, 0, 0)",
                    (
                        &tid[..],
                        &sid[..],
                        &did[..],
                        format!("KSR-{kode}"),
                        format!("TG-{kode}"),
                        &head[..],
                    ),
                )
                .map_err(|e| UiError { code: UiErrorCode::DbError, detail: Some(e.to_string()), sisa_percobaan: None, locked_until_ms: None })?;
            db.conn()
                .execute(
                    "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                     VALUES (?1, 'Siti', 'cashier', ?2, 1)",
                    (&uid[..], hash_pin),
                )
                .map_err(|e| UiError { code: UiErrorCode::DbError, detail: Some(e.to_string()), sisa_percobaan: None, locked_until_ms: None })?;
            db.conn()
                .execute(
                    "INSERT INTO product (product_id, sku, name, active)
                     VALUES (?1, ?2, 'Teh Botol', 1), (?3, ?4, 'Beras', 1)",
                    (
                        &p_teh[..],
                        format!("SKU-TEH-{kode}"),
                        &p_beras[..],
                        format!("SKU-BRS-{kode}"),
                    ),
                )
                .map_err(|e| UiError { code: UiErrorCode::DbError, detail: Some(e.to_string()), sisa_percobaan: None, locked_until_ms: None })?;
            // Harga Beras 3.333 × 1,5 kg = 5.000 (pembulatan setengah ke atas).
            db.conn()
                .execute(
                    "INSERT INTO price (product_id, valid_from, valid_to, amount)
                     VALUES (?1, 0, NULL, 5000), (?2, 0, NULL, 3333)",
                    (&p_teh[..], &p_beras[..]),
                )
                .map_err(|e| UiError { code: UiErrorCode::DbError, detail: Some(e.to_string()), sisa_percobaan: None, locked_until_ms: None })?;
            Ok(())
        })
        .map_err(|e| format!("gagal isi fixture lokal: {e:?}"))?;

    let pengirim = Arc::new(PengirimMelaluiProxy {
        rt: tokio::runtime::Handle::current(),
        proxy_url: proxy_url.to_owned(),
        client: reqwest::Client::new(),
    });
    mesin.pasang_pengirim_sinkron(pengirim);

    Ok(FixtureToko {
        tenant_id,
        store_id,
        device_id,
        user_id,
        produk_teh_id,
        produk_beras_id,
        jam,
        mesin,
    })
}

/// Mengubah teks desimal PostgreSQL `numeric(18,3)` (contoh `"1.500"` atau `"-2.000"`)
/// menjadi bilangan bulat perseribu (`i64`) tanpa memakai `float`.
fn parse_numeric3_ke_milli(teks: &str) -> Result<i64, String> {
    let trimmed = teks.trim();
    let (negatif, sisa) = match trimmed.strip_prefix('-') {
        Some(x) => (true, x),
        None => (false, trimmed),
    };
    let (bulat_str, frac_str) = match sisa.split_once('.') {
        Some((b, f)) => (b, f),
        None => (sisa, ""),
    };
    let bulat: i64 = bulat_str
        .parse()
        .map_err(|e| format!("bagian bulat tidak valid '{teks}': {e}"))?;
    if frac_str.len() > 3 {
        return Err(format!("format numeric melebihi 3 angka desimal: {teks}"));
    }
    let mut frac_padded = frac_str.to_owned();
    while frac_padded.len() < 3 {
        frac_padded.push('0');
    }
    let frac: i64 = frac_padded
        .parse()
        .map_err(|e| format!("bagian pecahan tidak valid '{teks}': {e}"))?;
    let nilai = bulat
        .checked_mul(1_000)
        .and_then(|v| v.checked_add(frac))
        .ok_or_else(|| format!("overflow numeric: {teks}"))?;
    Ok(if negatif { -nilai } else { nilai })
}

/// Membuktikan jumlah transaksi, urutan, total rupiah, `qty_milli` per produk,
/// `stock_movement`, `cash_movement`, dan `cash_session` di SQLite kasir == PostgreSQL 19.
async fn verifikasi_rekonsiliasi_kasir_vs_server(
    fixture: &FixtureToko,
    admin_pool: &deadpool_postgres::Pool,
) -> Result<(), String> {
    let db_err = |msg: String| UiError {
        code: UiErrorCode::DbError,
        detail: Some(msg),
        sisa_percobaan: None,
        locked_until_ms: None,
    };

    // 1. Baca seluruh ringkasan dari SQLite lokal kasir.
    let (
        lokal_sales,
        lokal_paid_sum,
        lokal_change_sum,
        lokal_lines,
        lokal_cash_moves,
        lokal_sessions,
    ) = fixture
        .mesin
        .dengan_db(|db| {
            let mut stmt = db
                .conn()
                .prepare(
                    "SELECT device_seq, receipt_no, total, paid, change_due
                     FROM sale ORDER BY device_seq ASC",
                )
                .map_err(|e| db_err(e.to_string()))?;
            let iter_sales = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .map_err(|e| db_err(e.to_string()))?;
            let mut sales = Vec::new();
            for item in iter_sales {
                let (seq, receipt, total, paid, change) = item.map_err(|e| db_err(e.to_string()))?;
                if paid - change != total {
                    return Err(db_err(format!(
                        "invarian lokal paid - change_due == total gagal untuk {receipt}"
                    )));
                }
                sales.push((seq, receipt, total));
            }

            let (paid_sum, change_sum): (i64, i64) = db
                .conn()
                .query_row(
                    "SELECT COALESCE(SUM(paid), 0), COALESCE(SUM(change_due), 0) FROM sale",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| db_err(e.to_string()))?;

            let mut stmt_l = db
                .conn()
                .prepare(
                    "SELECT s.receipt_no, sl.line_no, sl.product_id, sl.qty_milli, sl.unit_price, sl.discount, sl.tax
                     FROM sale_line sl
                     JOIN sale s ON s.sale_id = sl.sale_id
                     ORDER BY s.device_seq ASC, sl.line_no ASC",
                )
                .map_err(|e| db_err(e.to_string()))?;
            let iter_lines = stmt_l
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                    ))
                })
                .map_err(|e| db_err(e.to_string()))?;
            let mut lines = Vec::new();
            for item in iter_lines {
                let (receipt, line_no, pid_blob, qty_milli, unit_price, discount, tax) =
                    item.map_err(|e| db_err(e.to_string()))?;
                let pid = Uuid::from_slice(&pid_blob).map_err(|e| db_err(e.to_string()))?;
                lines.push((receipt, line_no, pid, qty_milli, unit_price, discount, tax));
            }

            let mut stmt_cm = db
                .conn()
                .prepare("SELECT movement_id, amount FROM cash_movement ORDER BY movement_id ASC")
                .map_err(|e| db_err(e.to_string()))?;
            let iter_cm = stmt_cm
                .query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|e| db_err(e.to_string()))?;
            let mut cms = Vec::new();
            for item in iter_cm {
                let (mid_blob, amount) = item.map_err(|e| db_err(e.to_string()))?;
                let mid = Uuid::from_slice(&mid_blob).map_err(|e| db_err(e.to_string()))?;
                cms.push((mid, amount));
            }

            let mut stmt_cs = db
                .conn()
                .prepare(
                    "SELECT session_id, opening_cash, counted_cash, closed_at IS NOT NULL
                     FROM cash_session ORDER BY session_id ASC",
                )
                .map_err(|e| db_err(e.to_string()))?;
            let iter_cs = stmt_cs
                .query_map([], |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                        r.get::<_, bool>(3)?,
                    ))
                })
                .map_err(|e| db_err(e.to_string()))?;
            let mut css = Vec::new();
            for item in iter_cs {
                let (sid_blob, opening, counted, closed) =
                    item.map_err(|e| db_err(e.to_string()))?;
                let sid = Uuid::from_slice(&sid_blob).map_err(|e| db_err(e.to_string()))?;
                css.push((sid, opening, counted, closed));
            }

            Ok((sales, paid_sum, change_sum, lines, cms, css))
        })
        .map_err(|e| format!("gagal baca DB lokal: {e:?}"))?;

    // 2. Baca seluruh ringkasan dari PostgreSQL 19 (server).
    let adm = admin_pool.get().await.map_err(|e| e.to_string())?;
    let srv_sales_rows = adm
        .query(
            "SELECT device_seq, receipt_no, total
             FROM sale
             WHERE tenant_id = $1 AND device_id = $2
             ORDER BY device_seq ASC",
            &[&fixture.tenant_id, &fixture.device_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    let srv_sales: Vec<(i64, String, i64)> = srv_sales_rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();

    if lokal_sales != srv_sales {
        return Err(format!(
            "daftar (device_seq, receipt_no, total) kasir != server: lokal={lokal_sales:?} server={srv_sales:?}"
        ));
    }

    let lokal_total_sum: i64 = lokal_sales.iter().map(|(_, _, t)| *t).sum();
    let srv_total_sum: i64 = srv_sales.iter().map(|(_, _, t)| *t).sum();
    if lokal_total_sum != srv_total_sum {
        return Err(format!(
            "SUM(total) kasir ({lokal_total_sum}) != server ({srv_total_sum})"
        ));
    }
    if lokal_paid_sum - lokal_change_sum != srv_total_sum {
        return Err("SUM(paid - change_due) kasir != SUM(total) server".to_owned());
    }

    let srv_pay_row = adm
        .query_one(
            "SELECT COUNT(*)::bigint, COALESCE(SUM(amount), 0)::bigint
             FROM payment
             WHERE tenant_id = $1 AND session_id IN (
               SELECT session_id FROM cash_session WHERE tenant_id = $1 AND device_id = $2
             )",
            &[&fixture.tenant_id, &fixture.device_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    let srv_pay_count: i64 = srv_pay_row.get(0);
    let srv_pay_sum: i64 = srv_pay_row.get(1);
    if srv_pay_count != lokal_sales.len() as i64 {
        return Err(format!(
            "jumlah payment di server ({srv_pay_count}) != jumlah sale kasir ({})",
            lokal_sales.len()
        ));
    }
    if srv_pay_sum != lokal_total_sum {
        return Err(format!(
            "SUM(payment.amount) di server ({srv_pay_sum}) != SUM(total) kasir ({lokal_total_sum})"
        ));
    }

    let srv_line_rows = adm
        .query(
            "SELECT s.receipt_no, sl.line_no::bigint, sl.product_id, sl.qty::text,
                    sl.unit_price, sl.discount, sl.tax
             FROM sale_line sl
             JOIN sale s
               ON s.tenant_id = sl.tenant_id
              AND s.business_date = sl.business_date
              AND s.sale_id = sl.sale_id
             WHERE sl.tenant_id = $1 AND s.device_id = $2
             ORDER BY s.device_seq ASC, sl.line_no ASC",
            &[&fixture.tenant_id, &fixture.device_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    let mut srv_lines = Vec::with_capacity(srv_line_rows.len());
    for r in &srv_line_rows {
        let qty_text: String = r.get(3);
        srv_lines.push((
            r.get::<_, String>(0),
            r.get::<_, i64>(1),
            r.get::<_, Uuid>(2),
            parse_numeric3_ke_milli(&qty_text)?,
            r.get::<_, i64>(4),
            r.get::<_, i64>(5),
            r.get::<_, i64>(6),
        ));
    }
    if lokal_lines != srv_lines {
        return Err(format!(
            "baris sale_line kasir != server: lokal={lokal_lines:?} server={srv_lines:?}"
        ));
    }

    let mut lokal_qty_per_prod: BTreeMap<Uuid, i64> = BTreeMap::new();
    for (_, _, pid, q, _, _, _) in &lokal_lines {
        *lokal_qty_per_prod.entry(*pid).or_insert(0) += *q;
    }
    let mut srv_qty_per_prod: BTreeMap<Uuid, i64> = BTreeMap::new();
    for (_, _, pid, q, _, _, _) in &srv_lines {
        *srv_qty_per_prod.entry(*pid).or_insert(0) += *q;
    }
    if lokal_qty_per_prod != srv_qty_per_prod {
        return Err("SUM(qty_milli) per produk kasir != server".to_owned());
    }

    let srv_sm_count: i64 = adm
        .query_one(
            "SELECT COUNT(*)::bigint
             FROM stock_movement
             WHERE tenant_id = $1 AND store_id = $2 AND reason = 'sale'",
            &[&fixture.tenant_id, &fixture.store_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    if srv_sm_count != lokal_lines.len() as i64 {
        return Err(format!(
            "jumlah stock_movement sale ({srv_sm_count}) != jumlah baris sale_line kasir ({})",
            lokal_lines.len()
        ));
    }

    let srv_cm_rows = adm
        .query(
            "SELECT cm.movement_id, cm.amount
             FROM cash_movement cm
             JOIN cash_session cs
               ON cs.tenant_id = cm.tenant_id AND cs.session_id = cm.session_id
             WHERE cm.tenant_id = $1 AND cs.device_id = $2
             ORDER BY cm.movement_id ASC",
            &[&fixture.tenant_id, &fixture.device_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    let srv_cms: Vec<(Uuid, i64)> = srv_cm_rows.iter().map(|r| (r.get(0), r.get(1))).collect();
    if lokal_cash_moves != srv_cms {
        return Err("daftar cash_movement kasir != server".to_owned());
    }

    let srv_cs_rows = adm
        .query(
            "SELECT session_id, opening_cash, counted_cash, closed_at IS NOT NULL
             FROM cash_session
             WHERE tenant_id = $1 AND device_id = $2
             ORDER BY session_id ASC",
            &[&fixture.tenant_id, &fixture.device_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    let srv_css: Vec<(Uuid, i64, Option<i64>, bool)> = srv_cs_rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    if lokal_sessions != srv_css {
        return Err("daftar cash_session kasir != server".to_owned());
    }

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skenario_1_internet_putus_lalu_nyambung() {
    let (proxy_url, _, _, mode, admin_pool) = siapkan_lingkungan().await.unwrap();
    let f = siapkan_fixture_toko(&admin_pool, "S1", &proxy_url)
        .await
        .unwrap();

    // Putuskan internet sebelum transaksi dimulai.
    mode.lock().unwrap().putus_total = true;

    f.mesin
        .dispatch(Action::Login {
            user_id: *f.user_id.as_bytes(),
            pin: "123456".to_owned(),
        })
        .unwrap();
    f.mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .unwrap();

    // Penjualan 1: 1,5 kg Beras × 3.333 = 5.000 (pembulatan setengah ke atas).
    let s1 = f
        .mesin
        .dispatch(Action::AddItem {
            product_id: *f.produk_beras_id.as_bytes(),
            qty_milli: 1_500,
        })
        .unwrap();
    let c1 = s1.cart.unwrap();
    assert_eq!(c1.total, 5_000);
    f.mesin
        .dispatch(Action::PayCash {
            cart_id: c1.cart_id,
            revision: c1.revision,
            paid: 10_000,
        })
        .unwrap();

    // Penjualan 2: 2 Teh Botol × 5.000 = 10.000.
    let s2 = f
        .mesin
        .dispatch(Action::AddItem {
            product_id: *f.produk_teh_id.as_bytes(),
            qty_milli: 2_000,
        })
        .unwrap();
    let c2 = s2.cart.unwrap();
    f.mesin
        .dispatch(Action::PayCash {
            cart_id: c2.cart_id,
            revision: c2.revision,
            paid: 20_000,
        })
        .unwrap();

    // Kas keluar perlengkapan.
    f.mesin
        .dispatch(Action::CashMove {
            amount: -15_000,
            category: CashMoveCategory::Perlengkapan,
            reason: "beli plastik".to_owned(),
        })
        .unwrap();

    // Tutup kasir (modal 100.000 + jual 15.000 - kas keluar 15.000 = 100.000).
    f.mesin
        .dispatch(Action::CloseSession {
            counted_cash: 100_000,
            deposited_cash: 50_000,
            pin: "123456".to_owned(),
        })
        .unwrap();

    assert!(f.mesin.tunggu_sinkron_selesai(Duration::from_secs(5)));
    let state_offline = f.mesin.state_saat_ini().unwrap();
    assert_eq!(state_offline.sync.sent_seq, 0);
    assert_eq!(state_offline.sync.unsent_count, 5);
    assert_eq!(state_offline.sync.durable_seq, 0);
    assert_eq!(state_offline.sync.undurable_count, 5);
    assert!(state_offline.sync.last_error_code.is_some());

    // Pulihkan internet dan majukan jam melewati jadwal backoff.
    mode.lock().unwrap().putus_total = false;
    f.jam.majukan_ms(600_000);
    let hasil = f.mesin.picu_sinkron(PemicuSinkron::Berkala).unwrap();
    assert_eq!(hasil.sent_seq, 5);
    assert_eq!(hasil.durable_seq, 0);

    let state_pulih = f.mesin.state_saat_ini().unwrap();
    assert_eq!(state_pulih.sync.unsent_count, 0);
    assert_eq!(state_pulih.sync.undurable_count, 5);
    assert!(state_pulih.sync.last_error_code.is_none());

    verifikasi_rekonsiliasi_kasir_vs_server(&f, &admin_pool)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skenario_2_balasan_hilang_menjadi_duplikat() {
    let (proxy_url, _, _, mode, admin_pool) = siapkan_lingkungan().await.unwrap();
    let f = siapkan_fixture_toko(&admin_pool, "S2", &proxy_url)
        .await
        .unwrap();

    // Server menyimpan perintah 2 & 3, tetapi balasannya dibuang oleh proxy pada percobaan pertama.
    mode.lock().unwrap().buang_balasan_seq_sekali = vec![2, 3];

    f.mesin
        .dispatch(Action::Login {
            user_id: *f.user_id.as_bytes(),
            pin: "123456".to_owned(),
        })
        .unwrap();
    f.mesin
        .dispatch(Action::OpenSession {
            opening_cash: 50_000,
        })
        .unwrap();
    assert!(f.mesin.tunggu_sinkron_selesai(Duration::from_secs(5)));

    for _ in 0..2 {
        let s = f
            .mesin
            .dispatch(Action::AddItem {
                product_id: *f.produk_teh_id.as_bytes(),
                qty_milli: 1_000,
            })
            .unwrap();
        let c = s.cart.unwrap();
        f.mesin
            .dispatch(Action::PayCash {
                cart_id: c.cart_id,
                revision: c.revision,
                paid: 5_000,
            })
            .unwrap();
        assert!(f.mesin.tunggu_sinkron_selesai(Duration::from_secs(5)));
    }

    // Kirim ulang sesudah jeda backoff: seq 3 dikirim dan disimpan server,
    // tetapi balasan pertamanya dibuang oleh proxy sehingga sent_seq masih 2.
    f.jam.majukan_ms(600_000);
    let r1 = f.mesin.picu_sinkron(PemicuSinkron::Berkala).unwrap();
    assert_eq!(r1.sent_seq, 2);

    // Siklus retry berikutnya: kasir mengirim ulang seq 3 -> server membalas DUPLICATE dan sent_seq maju ke 3.
    f.jam.majukan_ms(600_000);
    let r2 = f.mesin.picu_sinkron(PemicuSinkron::Berkala).unwrap();
    assert_eq!(r2.sent_seq, 3);

    // Pastikan server memang pernah menerima dan membalas DUPLICATE untuk seq 2 dan 3.
    let log = mode.lock().unwrap().log_balasan_asli.clone();
    assert!(
        log.iter()
            .any(|(seq, st, _)| *seq == 2 && *st == StatusBalasan::Accepted),
        "seq 2 harus pernah ACCEPTED di server"
    );
    assert!(
        log.iter()
            .any(|(seq, st, _)| *seq == 3 && *st == StatusBalasan::Accepted),
        "seq 3 harus pernah ACCEPTED di server"
    );

    // Kirim ulang seq 2 sekali lagi langsung ke server (simulasi replay) -> harus DUPLICATE.
    let cmd2 = f
        .mesin
        .dengan_db(|db| {
            let row = db
                .conn()
                .query_row(
                    "SELECT header, body, prev_hash, hash FROM command WHERE device_seq = 2",
                    [],
                    |r| {
                        Ok(KirimPerintahRequest {
                            header: encode_hex(&r.get::<_, Vec<u8>>(0)?),
                            body: encode_hex(&r.get::<_, Vec<u8>>(1)?),
                            prev_hash: encode_hex(&r.get::<_, Vec<u8>>(2)?),
                            hash: encode_hex(&r.get::<_, Vec<u8>>(3)?),
                        })
                    },
                )
                .unwrap();
            Ok(row)
        })
        .unwrap();
    let bal_dup: BalasanPerintah = reqwest::Client::new()
        .post(format!("{proxy_url}/v1/commands"))
        .json(&cmd2)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bal_dup.status, StatusBalasan::Duplicate);
    assert_eq!(bal_dup.last_seq, 3);

    verifikasi_rekonsiliasi_kasir_vs_server(&f, &admin_pool)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skenario_3_kiriman_acak_ganda_dan_gap_selesai_siklus_berikutnya() {
    let (proxy_url, _, _, mode, admin_pool) = siapkan_lingkungan().await.unwrap();
    let f = siapkan_fixture_toko(&admin_pool, "S3", &proxy_url)
        .await
        .unwrap();

    // Tahan koneksi agar semua 4 perintah terkumpul lokal dulu.
    mode.lock().unwrap().putus_total = true;

    f.mesin
        .dispatch(Action::Login {
            user_id: *f.user_id.as_bytes(),
            pin: "123456".to_owned(),
        })
        .unwrap();
    f.mesin
        .dispatch(Action::OpenSession {
            opening_cash: 50_000,
        })
        .unwrap();
    for qty in [1_000_i64, 2_000_i64, 3_000_i64] {
        let s = f
            .mesin
            .dispatch(Action::AddItem {
                product_id: *f.produk_teh_id.as_bytes(),
                qty_milli: qty,
            })
            .unwrap();
        let c = s.cart.unwrap();
        f.mesin
            .dispatch(Action::PayCash {
                cart_id: c.cart_id,
                revision: c.revision,
                paid: qty * 5,
            })
            .unwrap();
    }
    assert!(f.mesin.tunggu_sinkron_selesai(Duration::from_secs(5)));

    let semua_cmd: Vec<(u64, KirimPerintahRequest)> = f
        .mesin
        .dengan_db(|db| {
            let mut stmt = db
                .conn()
                .prepare(
                    "SELECT device_seq, header, body, prev_hash, hash FROM command ORDER BY device_seq ASC",
                )
                .unwrap();
            let list = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)? as u64,
                        KirimPerintahRequest {
                            header: encode_hex(&r.get::<_, Vec<u8>>(1)?),
                            body: encode_hex(&r.get::<_, Vec<u8>>(2)?),
                            prev_hash: encode_hex(&r.get::<_, Vec<u8>>(3)?),
                            hash: encode_hex(&r.get::<_, Vec<u8>>(4)?),
                        },
                    ))
                })
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            Ok(list)
        })
        .unwrap();
    assert_eq!(semua_cmd.len(), 4);

    // Pulihkan koneksi dan kirim urutan acak & ganda langsung ke proxy: [1, 1, 3, 4].
    mode.lock().unwrap().putus_total = false;
    let hc = reqwest::Client::new();
    let kirim = |idx: usize| {
        let hc = hc.clone();
        let url = format!("{proxy_url}/v1/commands");
        let body = semua_cmd[idx].1.clone();
        async move {
            hc.post(url)
                .json(&body)
                .send()
                .await
                .unwrap()
                .json::<BalasanPerintah>()
                .await
                .unwrap()
        }
    };

    let b1 = kirim(0).await;
    assert_eq!(b1.status, StatusBalasan::Accepted);
    assert_eq!(b1.last_seq, 1);

    let b1_dup = kirim(0).await;
    assert_eq!(b1_dup.status, StatusBalasan::Duplicate);
    assert_eq!(b1_dup.last_seq, 1);

    let b3_gap = kirim(2).await;
    assert_eq!(b3_gap.status, StatusBalasan::Gap);
    assert_eq!(b3_gap.last_seq, 1);

    let b4_gap = kirim(3).await;
    assert_eq!(b4_gap.status, StatusBalasan::Gap);
    assert_eq!(b4_gap.last_seq, 1);

    // Uji keputusan #2 (A): GAP di tengah batch membuat siklus saat ini berhenti,
    // lalu siklus berikutnya (Berkala/Manual) mengirim ulang mulai last_seq + 1 sampai lengkap.
    mode.lock().unwrap().paksa_gap_sekali_seq = Some((2, 1));
    f.jam.majukan_ms(600_000);
    let r_gap = f.mesin.picu_sinkron(PemicuSinkron::Berkala).unwrap();
    assert_eq!(r_gap.sent_seq, 1);

    let r_lengkap = f.mesin.picu_sinkron(PemicuSinkron::Manual).unwrap();
    assert_eq!(r_lengkap.sent_seq, 4);

    verifikasi_rekonsiliasi_kasir_vs_server(&f, &admin_pool)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skenario_5_perintah_rusak_hash_meleset_ditahan_kasir_tetap_jualan() {
    let (proxy_url, _, _, mode, admin_pool) = siapkan_lingkungan().await.unwrap();
    let f = siapkan_fixture_toko(&admin_pool, "S5", &proxy_url)
        .await
        .unwrap();

    // Ubah 1 byte body perintah seq 2.
    mode.lock().unwrap().rusak_body_seq = vec![2];

    f.mesin
        .dispatch(Action::Login {
            user_id: *f.user_id.as_bytes(),
            pin: "123456".to_owned(),
        })
        .unwrap();
    f.mesin
        .dispatch(Action::OpenSession {
            opening_cash: 50_000,
        })
        .unwrap();
    assert!(f.mesin.tunggu_sinkron_selesai(Duration::from_secs(5)));

    let s1 = f
        .mesin
        .dispatch(Action::AddItem {
            product_id: *f.produk_teh_id.as_bytes(),
            qty_milli: 1_000,
        })
        .unwrap();
    let c1 = s1.cart.unwrap();
    f.mesin
        .dispatch(Action::PayCash {
            cart_id: c1.cart_id,
            revision: c1.revision,
            paid: 5_000,
        })
        .unwrap();
    assert!(f.mesin.tunggu_sinkron_selesai(Duration::from_secs(5)));

    let state_tahan = f.mesin.state_saat_ini().unwrap();
    assert_eq!(state_tahan.sync.sent_seq, 1);
    assert_eq!(
        state_tahan.sync.held_status.as_deref(),
        Some("HASH_MISMATCH")
    );

    // Kasir tetap bisa melayani pembeli baru walaupun antrean tertahan di seq 2.
    let s2 = f
        .mesin
        .dispatch(Action::AddItem {
            product_id: *f.produk_beras_id.as_bytes(),
            qty_milli: 1_500,
        })
        .unwrap();
    let c2 = s2.cart.unwrap();
    f.mesin
        .dispatch(Action::PayCash {
            cart_id: c2.cart_id,
            revision: c2.revision,
            paid: 5_000,
        })
        .unwrap();
    assert!(f.mesin.tunggu_sinkron_selesai(Duration::from_secs(5)));

    let adm = admin_pool.get().await.unwrap();
    let srv_last_seq: i64 = adm
        .query_one(
            "SELECT last_seq FROM device WHERE tenant_id = $1 AND device_id = $2",
            &[&f.tenant_id, &f.device_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(srv_last_seq, 1);

    let srv_sale_count: i64 = adm
        .query_one(
            "SELECT COUNT(*)::bigint FROM sale WHERE tenant_id = $1",
            &[&f.tenant_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(srv_sale_count, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skenario_6_isolasi_lintas_tenant_dan_balasan_server_nakal() {
    let (proxy_url, _, _, mode, admin_pool) = siapkan_lingkungan().await.unwrap();
    let fa = siapkan_fixture_toko(&admin_pool, "S6A", &proxy_url)
        .await
        .unwrap();
    let fb = siapkan_fixture_toko(&admin_pool, "S6B", &proxy_url)
        .await
        .unwrap();

    // (a) Perintah milik Tenant B mencoba memakai device_id milik Tenant A.
    let perintah_palsu = {
        let h = CommandHeader {
            format_version: 1,
            tenant_id: fb.tenant_id.as_bytes().to_vec(),
            store_id: fb.store_id.as_bytes().to_vec(),
            device_id: fa.device_id.as_bytes().to_vec(),
            device_seq: 1,
            command_id: Uuid::now_v7().as_bytes().to_vec(),
            command_type: CommandType::SessionOpen as i32,
            occurred_at_ms: 1_700_000_000_000,
            business_date: 20_261_227,
            catalog_version: 1,
            actor_user_id: fb.user_id.as_bytes().to_vec(),
        };
        let body = SessionOpenBody {
            session_id: Uuid::now_v7().as_bytes().to_vec(),
            opening_cash: 10_000,
        };
        let prev = hash_awal(fb.tenant_id.as_bytes(), fa.device_id.as_bytes());
        let p = buat_perintah(&h, &body, prev).unwrap();
        KirimPerintahRequest {
            header: encode_hex(&p.header),
            body: encode_hex(&p.body),
            prev_hash: encode_hex(&p.prev_hash),
            hash: encode_hex(&p.hash),
        }
    };
    let bal_lintas: BalasanPerintah = reqwest::Client::new()
        .post(format!("{proxy_url}/v1/commands"))
        .json(&perintah_palsu)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bal_lintas.status, StatusBalasan::DeviceRejected);

    let adm = admin_pool.get().await.unwrap();
    let seq_a: i64 = adm
        .query_one(
            "SELECT last_seq FROM device WHERE tenant_id = $1 AND device_id = $2",
            &[&fa.tenant_id, &fa.device_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(seq_a, 0);

    // (b) Balasan server nakal: durable_seq > last_seq dan device_id berbeda.
    mode.lock().unwrap().putus_total = false;
    fa.mesin
        .dispatch(Action::Login {
            user_id: *fa.user_id.as_bytes(),
            pin: "123456".to_owned(),
        })
        .unwrap();

    mode.lock().unwrap().nakal_durable_lebih_besar_status = true;
    fa.mesin
        .dispatch(Action::OpenSession {
            opening_cash: 50_000,
        })
        .unwrap();
    // OpenSession tidak memicu sinkron latar (hanya PayCash yang memicu), jadi picu Manual.
    let r_nakal1 = fa.mesin.picu_sinkron(PemicuSinkron::Manual).unwrap();
    assert_eq!(
        r_nakal1.last_error_code.as_deref(),
        Some("INVALID_SERVER_RESPONSE")
    );
    let s_nakal1 = fa.mesin.state_saat_ini().unwrap();
    assert_eq!(
        s_nakal1.sync.last_error_code.as_deref(),
        Some("INVALID_SERVER_RESPONSE")
    );
    assert_eq!(s_nakal1.sync.durable_seq, 0);

    mode.lock().unwrap().nakal_device_id_beda_status = Some(Uuid::now_v7());
    fa.jam.majukan_ms(600_000);
    let r_nakal2 = fa.mesin.picu_sinkron(PemicuSinkron::Berkala).unwrap();
    assert_eq!(
        r_nakal2.last_error_code.as_deref(),
        Some("INVALID_SERVER_RESPONSE")
    );

    mode.lock().unwrap().nakal_durable_lebih_besar_cmd = true;
    let r_nakal3 = fa.mesin.picu_sinkron(PemicuSinkron::Manual).unwrap();
    assert_eq!(
        r_nakal3.last_error_code.as_deref(),
        Some("INVALID_SERVER_RESPONSE")
    );

    // Pastikan tidak ada satu pun baris antrean lokal yang terhapus.
    let jumlah_cmd_lokal: i64 = fa
        .mesin
        .dengan_db(|db| {
            Ok(db
                .conn()
                .query_row("SELECT COUNT(*) FROM command", [], |r| r.get(0))
                .unwrap())
        })
        .unwrap();
    assert_eq!(jumlah_cmd_lokal, 1);
}
