//! Tes integrasi PostgreSQL 19 untuk endpoint tanya status `GET /v1/devices/status`
//! dan alur ujung-ke-ujung `ata-core` <-> `ata-server` HTTPS (tugas 4.2, ADR-0022).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use ata_core::db::KunciDb;
use ata_core::perintah::hash_awal;
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, ErrorKirim, PemicuSinkron, PengirimSinkron, PerintahKirim,
    StatusBalasanServer, StatusPerangkatServer,
};
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam};
use ata_server::handler::buat_router;
use ata_server::proto_api::{
    BalasanPerintah, BalasanStatusPerangkat, KirimPerintahRequest, StatusBalasan, encode_hex,
};
use ata_server::store::StorePg;
use axum_server::tls_rustls::RustlsConfig;
use deadpool_postgres::{Config, Runtime};
use tokio::net::TcpListener;
use tokio_postgres::NoTls;
use uuid::Uuid;

async fn siapkan_server() -> Result<
    (
        String,
        reqwest::Client,
        deadpool_postgres::Pool,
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

    let store = Arc::new(StorePg::baru(app_pool.clone()));
    let app = buat_router(store);

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let addr: SocketAddr = listener.local_addr().map_err(|e| e.to_string())?;
    let std_listener = listener.into_std().map_err(|e| e.to_string())?;

    tokio::spawn(async move {
        if let Ok(server) = axum_server::from_tcp_rustls(std_listener, tls) {
            let _ = server.serve(app.into_make_service()).await;
        }
    });

    let req_cert =
        reqwest::Certificate::from_pem(cert_pem.as_bytes()).map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder()
        .add_root_certificate(req_cert)
        .build()
        .map_err(|e| e.to_string())?;

    Ok((
        format!("https://127.0.0.1:{}", addr.port()),
        client,
        admin_pool,
        app_pool,
    ))
}

async fn siapkan_tenant_toko_perangkat(
    admin_pool: &deadpool_postgres::Pool,
    kode: &str,
) -> Result<(Uuid, Uuid, Uuid), String> {
    let client = admin_pool.get().await.map_err(|e| e.to_string())?;
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    client
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
            &[&tenant_id, &format!("Toko {kode}")],
        )
        .await
        .map_err(|e| e.to_string())?;
    client
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &format!("TK-{kode}")],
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
    Ok((tenant_id, store_id, device_id))
}

#[tokio::test]
async fn get_device_status_dan_isolasi_tenant() {
    let (base_url, client, admin_pool, _) = siapkan_server().await.unwrap();
    let (tenant_a, _, device_a) = siapkan_tenant_toko_perangkat(&admin_pool, "ST-A")
        .await
        .unwrap();
    let (tenant_b, _, _device_b) = siapkan_tenant_toko_perangkat(&admin_pool, "ST-B")
        .await
        .unwrap();

    // Tenant A membaca perangkat miliknya -> 200 OK, last_seq=0, durable_seq=0.
    let res = client
        .get(format!(
            "{base_url}/v1/devices/status?tenant_id={tenant_a}&device_id={device_a}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: BalasanStatusPerangkat = res.json().await.unwrap();
    assert_eq!(body.device_id, device_a.to_string());
    assert_eq!(body.status, "active");
    assert_eq!(body.last_seq, 0);
    assert_eq!(body.durable_seq, 0);

    // Tenant B mencoba membaca perangkat Tenant A -> 404 (RLS fail-closed).
    let res_b = client
        .get(format!(
            "{base_url}/v1/devices/status?tenant_id={tenant_b}&device_id={device_a}"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(res_b.status(), reqwest::StatusCode::NOT_FOUND);
}

struct JamTest;
impl SumberJam for JamTest {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(1_700_000_000_000)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20_261_227)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdTest(Mutex<u64>);
impl PembuatId for IdTest {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        let mut g = self
            .0
            .lock()
            .map_err(|_| ata_core::id_uuid::ErrorUuid::KunciRusak)?;
        let n = *g;
        *g += 1;
        drop(g);
        let mut out = [0u8; 16];
        out[0..8].copy_from_slice(&0x0190_0000_0000_7000u64.to_be_bytes());
        out[8..16].copy_from_slice(&n.to_be_bytes());
        Ok(out)
    }
}

struct PengirimHttpsTes {
    rt: tokio::runtime::Handle,
    base_url: String,
    client: reqwest::Client,
}

impl PengirimSinkron for PengirimHttpsTes {
    fn tanya_status(
        &self,
        tenant_id: &[u8; 16],
        device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        let tid = Uuid::from_bytes(*tenant_id);
        let did = Uuid::from_bytes(*device_id);
        let url = format!(
            "{}/v1/devices/status?tenant_id={tid}&device_id={did}",
            self.base_url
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
        Ok(BalasanStatusServer {
            device_id: *device_id,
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
        let url = format!("{}/v1/commands", self.base_url);
        let client = self.client.clone();
        let fut = async move {
            let resp = client
                .post(url)
                .json(&req)
                .send()
                .await
                .map_err(|e| ErrorKirim::Jaringan(e.to_string()))?;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ujung_ke_ujung_ata_core_ke_server_https() {
    let (base_url, client, admin_pool, _) = siapkan_server().await.unwrap();
    let (tenant_id, store_id, device_id) = siapkan_tenant_toko_perangkat(&admin_pool, "E2E")
        .await
        .unwrap();
    let user_id = Uuid::now_v7();
    let product_id = Uuid::now_v7();

    let adm = admin_pool.get().await.unwrap();
    adm.execute(
        "INSERT INTO app_user (tenant_id, user_id, name, active) VALUES ($1, $2, 'Siti', true)",
        &[&tenant_id, &user_id],
    )
    .await
    .unwrap();
    adm.execute(
        "INSERT INTO product (tenant_id, product_id, sku, name, active) VALUES ($1, $2, 'SKU-E2E', 'Teh', true)",
        &[&tenant_id, &product_id],
    )
    .await
    .unwrap();

    let mesin = MesinKasir::buka_memori(
        &KunciDb::dari_bytes([5u8; 32]),
        Arc::new(JamTest),
        Arc::new(IdTest(Mutex::new(1))),
        1,
    )
    .unwrap();
    let tid = *tenant_id.as_bytes();
    let sid = *store_id.as_bytes();
    let did = *device_id.as_bytes();
    let uid = *user_id.as_bytes();
    let pid = *product_id.as_bytes();
    let hash_pin = ata_core::sesi::buat_hash_pin("123456").unwrap();

    mesin
        .dengan_db(|db| {
            let head = hash_awal(&tid, &did);
            db.conn()
                .execute(
                    "INSERT INTO device_state
                     (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                     VALUES (1, ?1, ?2, ?3, 'KSR-E2E', 'TK-E2E', 1, ?4, 0, 0, 0)",
                    (&tid[..], &sid[..], &did[..], &head[..]),
                )
                .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                     VALUES (?1, 'Siti', 'cashier', ?2, 1)",
                    (&uid[..], hash_pin),
                )
                .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO product (product_id, sku, name, active)
                     VALUES (?1, 'SKU-E2E', 'Teh', 1)",
                    [&pid[..]],
                )
                .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO price (product_id, valid_from, valid_to, amount)
                     VALUES (?1, 0, NULL, 5000)",
                    [&pid[..]],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();

    let pengirim = Arc::new(PengirimHttpsTes {
        rt: tokio::runtime::Handle::current(),
        base_url: base_url.clone(),
        client: client.clone(),
    });
    mesin.pasang_pengirim_sinkron(pengirim);

    mesin
        .dispatch(Action::Login {
            user_id: uid,
            pin: "123456".to_owned(),
        })
        .unwrap();
    mesin
        .dispatch(Action::OpenSession {
            opening_cash: 50_000,
        })
        .unwrap();
    let s_jual = mesin
        .dispatch(Action::AddItem {
            product_id: pid,
            qty_milli: 2_000,
        })
        .unwrap();
    let cart = s_jual.cart.unwrap();
    let s_bayar = mesin
        .dispatch(Action::PayCash {
            cart_id: cart.cart_id,
            revision: cart.revision,
            paid: 10_000,
        })
        .unwrap();
    assert_eq!(s_bayar.sync.durable_seq, 0);
    assert_eq!(s_bayar.sync.undurable_count, 2);
    assert!(
        mesin.tunggu_sinkron_selesai(std::time::Duration::from_secs(5)),
        "pekerja sinkron tidak selesai dalam 5 detik"
    );
    let s_setelah_sinkron = mesin.state_saat_ini().unwrap();
    assert_eq!(s_setelah_sinkron.sync.sent_seq, 2);
    assert_eq!(s_setelah_sinkron.sync.durable_seq, 0);
    assert_eq!(s_setelah_sinkron.sync.unsent_count, 0);
    assert_eq!(s_setelah_sinkron.sync.undurable_count, 2);

    let r = mesin.picu_sinkron(PemicuSinkron::Manual).unwrap();
    assert_eq!(r.sent_seq, 2);

    let status_resp: BalasanStatusPerangkat = client
        .get(format!(
            "{base_url}/v1/devices/status?tenant_id={tenant_id}&device_id={device_id}"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status_resp.last_seq, 2);
    assert_eq!(status_resp.durable_seq, 0);
}
