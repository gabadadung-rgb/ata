//! Tes integrasi PostgreSQL 19 untuk tugas `4.4` Karantina:
//! - Alat operator (`lihat`, `lewati`, `tindak-lanjut`, `review-sesi`).
//! - Persetujuan ganda (`executed_by_operator` + `approved_by` + `approval_note`).
//! - Rekonsiliasi uang: `total_HP == total_server + total_dilewati`.
//! - Penolakan bawaan untuk `FK_PRODUCT_NOT_FOUND` dan `SESSION_OPEN`.
//! - Antrean HP asli dari `ata-core` (`sinkron_naik`): lanjut kirim sendiri
//!   sesudah dilewati dan rantai hash tersambung.
//! - Kasus `chain_broken = true` dan hash karantina yang sudah basi (`ON CONFLICT DO NOTHING`).
//! - Isolasi tenant RLS *fail-closed* dan pengujian paralel dua `lewati` serentak.
//! - Bukti bahwa akun yang dicabut + dicatat di `sync_change_log` ditolak login di HP
//!   setelah unduh ulang (`ambil_paket_unduh`).
//!
//! Dijalankan dengan:
//!   `cargo test -p ata-server --test karantina_operator_pg --features pg-tests -- --test-threads=1`

use ata_core::db::{Database, KunciDb, buka_db_memori};
use ata_core::perintah::{
    CommandHeader, CommandType, PaymentMethod, PerintahTersandi, SaleCompleteBody, SaleLine,
    SalePayment, SessionCloseBody, SessionOpenBody, VERSI_FORMAT_V1, buat_perintah, hash_awal,
};
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, HasilSiapkanTanya, HasilTerapkanPerintah,
    HasilTerapkanStatus, PemicuSinkron, StatusBalasanServer, StatusHasilSinkron,
    StatusTahanSinkron, siapkan_tanya_status, terapkan_balasan_perintah,
    terapkan_status_server_dan_ambil_batch,
};
use ata_server::handler::buat_router;
use ata_server::karantina::{
    ErrorKarantina, ParameterLewati, ParameterSelesaikanReviewSesi, ParameterTindakLanjut,
    StatusTindakLanjut, daftar_karantina, daftar_review_sesi, daftar_tindak_lanjut,
    lewati_karantina, selesaikan_review_sesi, tambah_tindak_lanjut,
};
use ata_server::proto_api::{BalasanPerintah, KirimPerintahRequest, StatusBalasan, encode_hex};
use ata_server::store::StorePg;
use axum_server::tls_rustls::RustlsConfig;
use deadpool_postgres::{Config, Runtime};
use reqwest::StatusCode;
use std::env;
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_postgres::NoTls;
use uuid::Uuid;

struct ServerUji {
    base_url: String,
    client_http: reqwest::Client,
    admin: tokio_postgres::Client,
    store: Arc<StorePg>,
    handle: axum_server::Handle<SocketAddr>,
    _tmpdir: TempDir,
}

async fn jalankan_server_uji() -> ServerUji {
    let admin_url = env::var("ATA_TEST_ADMIN_URL")
        .expect("ATA_TEST_ADMIN_URL wajib diset untuk tes integrasi PG 19");
    let app_url = env::var("ATA_TEST_APP_URL")
        .expect("ATA_TEST_APP_URL wajib diset untuk tes integrasi PG 19");

    let (admin, admin_conn) = tokio_postgres::connect(&admin_url, NoTls)
        .await
        .expect("gagal konek admin ke PostgreSQL 19");
    tokio::spawn(async move {
        if let Err(err) = admin_conn.await {
            eprintln!("koneksi admin terputus: {err}");
        }
    });

    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])
        .expect("gagal membuat sertifikat TLS uji");
    let cert_pem = cert.cert.pem();
    let key_pem = cert.signing_key.serialize_pem();
    let cert_der = cert.cert.der().to_vec();

    let tmpdir = tempfile::tempdir().expect("gagal membuat tempdir TLS");
    let cert_path = tmpdir.path().join("cert.pem");
    let key_path = tmpdir.path().join("key.pem");
    std::fs::write(&cert_path, &cert_pem).expect("gagal menulis cert.pem");
    std::fs::write(&key_path, &key_pem).expect("gagal menulis key.pem");

    let mut cfg = Config::new();
    cfg.url = Some(app_url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .expect("gagal membuat pool ata_app");

    let tls_config = RustlsConfig::from_pem_file(&cert_path, &key_path)
        .await
        .expect("gagal memuat RustlsConfig");

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("gagal bind port acak");
    let std_listener = listener
        .into_std()
        .expect("gagal konversi listener ke std::net::TcpListener");
    let addr = std_listener
        .local_addr()
        .expect("gagal membaca alamat lokal listener");

    let store = Arc::new(StorePg::baru(pool));
    let app = buat_router(Arc::clone(&store));
    let handle = axum_server::Handle::new();
    let handle_srv = handle.clone();

    tokio::spawn(async move {
        if let Err(err) = axum_server::from_tcp_rustls(std_listener, tls_config)
            .expect("gagal membuat server TLS")
            .handle(handle_srv)
            .serve(app.into_make_service())
            .await
        {
            eprintln!("server HTTPS uji berhenti: {err}");
        }
    });

    let req_cert =
        reqwest::Certificate::from_der(&cert_der).expect("gagal membuat reqwest::Certificate");
    let client_http = reqwest::Client::builder()
        .add_root_certificate(req_cert)
        .build()
        .expect("gagal membuat HTTP client TLS");

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    ServerUji {
        base_url: format!("https://{addr}"),
        client_http,
        admin,
        store,
        handle,
        _tmpdir: tmpdir,
    }
}

struct Fixture {
    tenant_id: Uuid,
    store_id: Uuid,
    device_id: Uuid,
    owner_id: Uuid,
    manager_id: Uuid,
    cashier_id: Uuid,
    product_id: Uuid,
}

async fn siapkan_fixture(admin: &tokio_postgres::Client, suffix: &str) -> Fixture {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let device_id = Uuid::now_v7();
    let owner_id = Uuid::now_v7();
    let manager_id = Uuid::now_v7();
    let cashier_id = Uuid::now_v7();
    let product_id = Uuid::now_v7();

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
            &[&tenant_id, &format!("Toko Uji Karantina {suffix}")],
        )
        .await
        .expect("insert tenant");
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &format!("TK-{suffix}")],
        )
        .await
        .expect("insert store");
    admin
        .execute(
            "INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status) \
             VALUES ($1, $2, $3, $4, $5, 'active')",
            &[
                &tenant_id,
                &device_id,
                &store_id,
                &format!("DEV-{suffix}"),
                &[1u8; 32].as_slice(),
            ],
        )
        .await
        .expect("insert device");

    for (uid, name, role) in [
        (owner_id, "Pemilik Toko", "owner"),
        (manager_id, "Manajer Toko", "manager"),
        (cashier_id, "Kasir Satu", "cashier"),
    ] {
        admin
            .execute(
                "INSERT INTO app_user (tenant_id, user_id, name, active) \
                 VALUES ($1, $2, $3, true)",
                &[&tenant_id, &uid, &name],
            )
            .await
            .expect("insert app_user");
        admin
            .execute(
                "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) \
                 VALUES ($1, $2, $3, NULL)",
                &[&tenant_id, &uid, &role],
            )
            .await
            .expect("insert role_assignment");
    }

    admin
        .execute(
            "INSERT INTO product (tenant_id, product_id, sku, name, active) \
             VALUES ($1, $2, $3, 'Kopi Hitam', true)",
            &[&tenant_id, &product_id, &format!("SKU-{suffix}")],
        )
        .await
        .expect("insert product");

    Fixture {
        tenant_id,
        store_id,
        device_id,
        owner_id,
        manager_id,
        cashier_id,
        product_id,
    }
}

fn header_cmd(
    fx: &Fixture,
    seq: u64,
    command_id: Uuid,
    cmd_type: CommandType,
    business_date: u32,
) -> CommandHeader {
    CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: fx.tenant_id.as_bytes().to_vec(),
        store_id: fx.store_id.as_bytes().to_vec(),
        device_id: fx.device_id.as_bytes().to_vec(),
        device_seq: seq,
        command_id: command_id.as_bytes().to_vec(),
        command_type: cmd_type as i32,
        occurred_at_ms: 1_798_000_000_000 + i64::try_from(seq).expect("seq") * 1000,
        business_date,
        catalog_version: 1,
        actor_user_id: fx.cashier_id.as_bytes().to_vec(),
    }
}

fn cmd_buka_sesi(
    fx: &Fixture,
    seq: u64,
    session_id: Uuid,
    business_date: u32,
    opening_cash: i64,
    prev_hash: [u8; 32],
) -> PerintahTersandi {
    buat_perintah(
        &header_cmd(
            fx,
            seq,
            Uuid::now_v7(),
            CommandType::SessionOpen,
            business_date,
        ),
        &SessionOpenBody {
            session_id: session_id.as_bytes().to_vec(),
            opening_cash,
        },
        prev_hash,
    )
    .expect("buat SESSION_OPEN")
}

fn cmd_jual(
    fx: &Fixture,
    seq: u64,
    session_id: Uuid,
    business_date: u32,
    total: i64,
    provider_ref: &str,
    prev_hash: [u8; 32],
) -> PerintahTersandi {
    buat_perintah(
        &header_cmd(
            fx,
            seq,
            Uuid::now_v7(),
            CommandType::SaleComplete,
            business_date,
        ),
        &SaleCompleteBody {
            sale_id: Uuid::now_v7().as_bytes().to_vec(),
            session_id: session_id.as_bytes().to_vec(),
            receipt_no: format!("R-{seq:04}"),
            lines: vec![SaleLine {
                line_no: 1,
                product_id: fx.product_id.as_bytes().to_vec(),
                name: "Kopi Hitam".to_owned(),
                qty_milli: 1000,
                unit_price: total,
                discount: 0,
                tax: 0,
                locked_subtotal_rp: None,
                unit_id: None,
                unit_name: None,
                conversion_milli: None,
            }],
            payments: vec![SalePayment {
                payment_id: Uuid::now_v7().as_bytes().to_vec(),
                method: PaymentMethod::Qris as i32,
                amount: total,
                provider: "QRIS".to_owned(),
                provider_ref: provider_ref.to_owned(),
            }],
            total,
            paid: total,
            change_due: 0,
            cart_discount: 0,
        },
        prev_hash,
    )
    .expect("buat SALE_COMPLETE")
}

fn cmd_tutup_sesi(
    fx: &Fixture,
    seq: u64,
    session_id: Uuid,
    business_date: u32,
    counted_cash: i64,
    prev_hash: [u8; 32],
) -> PerintahTersandi {
    buat_perintah(
        &header_cmd(
            fx,
            seq,
            Uuid::now_v7(),
            CommandType::SessionClose,
            business_date,
        ),
        &SessionCloseBody {
            session_id: session_id.as_bytes().to_vec(),
            counted_cash,
            difference: 0,
            deposited_cash: 0,
        },
        prev_hash,
    )
    .expect("buat SESSION_CLOSE")
}

async fn kirim_cmd(srv: &ServerUji, perintah: &PerintahTersandi) -> (StatusCode, BalasanPerintah) {
    let body = KirimPerintahRequest {
        header: encode_hex(&perintah.header),
        body: encode_hex(&perintah.body),
        prev_hash: encode_hex(&perintah.prev_hash),
        hash: encode_hex(&perintah.hash),
    };
    let resp = srv
        .client_http
        .post(format!("{}/v1/commands", srv.base_url))
        .json(&body)
        .send()
        .await
        .expect("kirim HTTP /v1/commands");
    let st = resp.status();
    let v: serde_json::Value = resp.json().await.expect("parse JSON balasan");
    let bal: BalasanPerintah = serde_json::from_value(v).expect("decode BalasanPerintah");
    (st, bal)
}

async fn tanya_status_server(srv: &ServerUji, fx: &Fixture) -> BalasanStatusServer {
    let st = srv
        .store
        .status_perangkat(fx.tenant_id, fx.device_id)
        .await
        .expect("query status_perangkat")
        .expect("perangkat harus ditemukan");
    let status = match st.status.as_str() {
        "active" => ata_core::sinkron_naik::StatusPerangkatServer::Active,
        "draining" => ata_core::sinkron_naik::StatusPerangkatServer::Draining,
        "revoked" => ata_core::sinkron_naik::StatusPerangkatServer::Revoked,
        "lost" => ata_core::sinkron_naik::StatusPerangkatServer::Lost,
        lain => panic!("status perangkat tak dikenal: {lain}"),
    };
    BalasanStatusServer {
        device_id: *fx.device_id.as_bytes(),
        status,
        last_seq: st.last_seq,
        durable_seq: st.durable_seq,
    }
}

fn ke_balasan_kirim(bal: &BalasanPerintah) -> BalasanKirim {
    let status = match bal.status {
        StatusBalasan::Accepted => StatusBalasanServer::Accepted,
        StatusBalasan::Duplicate => StatusBalasanServer::Duplicate,
        StatusBalasan::Gap => StatusBalasanServer::Gap,
        StatusBalasan::HashMismatch => StatusBalasanServer::HashMismatch,
        StatusBalasan::Quarantined => StatusBalasanServer::Quarantined,
        StatusBalasan::DeviceRejected => StatusBalasanServer::DeviceRejected,
        StatusBalasan::UnsupportedVersion => StatusBalasanServer::UnsupportedVersion,
    };
    BalasanKirim {
        status,
        last_seq: bal.last_seq,
        durable_seq: bal.durable_seq,
        detail: bal.detail.clone(),
    }
}

fn buka_db_hp(fx: &Fixture) -> Database {
    let kunci = KunciDb::dari_bytes([7u8; 32]);
    let db = buka_db_memori(&kunci).expect("buka SQLite memori terenkripsi HP");
    db.conn()
        .execute(
            "INSERT OR REPLACE INTO device_state \
             (one, tenant_id, store_id, device_id, device_code, next_seq, head_hash, sent_seq, durable_seq) \
             VALUES (1, ?1, ?2, ?3, 'DEV-HP-1', 1, ?4, 0, 0)",
            (
                fx.tenant_id.as_bytes().as_slice(),
                fx.store_id.as_bytes().as_slice(),
                fx.device_id.as_bytes().as_slice(),
                hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes()).as_slice(),
            ),
        )
        .expect("inisialisasi device_state");
    db
}

fn masukkan_ke_antrean_hp(db: &Database, seq: u64, p: &PerintahTersandi) {
    let cmd_id = Uuid::now_v7();
    db.conn()
        .execute(
            "INSERT INTO command (device_seq, command_id, header, body, prev_hash, hash) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            (
                i64::try_from(seq).expect("seq"),
                cmd_id.as_bytes().as_slice(),
                p.header.as_slice(),
                p.body.as_slice(),
                p.prev_hash.as_slice(),
                p.hash.as_slice(),
            ),
        )
        .expect("insert antrean command HP");
    db.conn()
        .execute(
            "UPDATE device_state SET next_seq = ?1, head_hash = ?2 WHERE one = 1",
            (i64::try_from(seq + 1).expect("next_seq"), p.hash.as_slice()),
        )
        .expect("update next_seq HP");
}

async fn jalankan_siklus_sinkron_hp(
    srv: &ServerUji,
    fx: &Fixture,
    hp: &Database,
    sekarang_ms: i64,
) -> ata_core::sinkron_naik::RingkasanSinkron {
    let rencana = match siapkan_tanya_status(hp.conn(), PemicuSinkron::Manual, sekarang_ms)
        .expect("siapkan tanya status")
    {
        HasilSiapkanTanya::Lanjut(r) => r,
        HasilSiapkanTanya::Berhenti(ringkasan) => return ringkasan,
    };
    let status_srv = tanya_status_server(srv, fx).await;
    let (mut kemajuan, batch) = match terapkan_status_server_dan_ambil_batch(
        hp.conn(),
        &rencana,
        Ok(status_srv),
        sekarang_ms,
        42,
    )
    .expect("terapkan status server")
    {
        HasilTerapkanStatus::Lanjut { kemajuan, batch } => (kemajuan, batch),
        HasilTerapkanStatus::Berhenti(ringkasan) => return ringkasan,
    };

    for item in batch {
        let req = KirimPerintahRequest {
            header: encode_hex(&item.header),
            body: encode_hex(&item.body),
            prev_hash: encode_hex(&item.prev_hash),
            hash: encode_hex(&item.hash),
        };
        let resp = srv
            .client_http
            .post(format!("{}/v1/commands", srv.base_url))
            .json(&req)
            .send()
            .await
            .expect("kirim HTTP batch");
        let v: serde_json::Value = resp.json().await.expect("parse JSON");
        let bal: BalasanPerintah = serde_json::from_value(v).expect("decode BalasanPerintah");
        match terapkan_balasan_perintah(
            hp.conn(),
            item.device_seq,
            kemajuan,
            Ok(ke_balasan_kirim(&bal)),
            sekarang_ms,
            42,
        )
        .expect("terapkan balasan perintah")
        {
            HasilTerapkanPerintah::Lanjut(k) => kemajuan = k,
            HasilTerapkanPerintah::Berhenti(ringkasan) => return ringkasan,
        }
    }

    ata_core::sinkron_naik::RingkasanSinkron {
        status: StatusHasilSinkron::Selesai,
        terkirim: kemajuan.terkirim,
        sent_seq: kemajuan.sent_seq,
        durable_seq: kemajuan.durable_seq,
        dibuang: kemajuan.dibuang,
        held_status: None,
        last_error_code: None,
        next_retry_at_ms: None,
    }
}

#[tokio::test]
async fn alur_utama_antrean_hp_lanjut_dan_rekonsiliasi_uang() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "utama").await;
    let hp = buka_db_hp(&fx);
    let session_id = Uuid::now_v7();
    let tgl = 20_261_229;

    // 1) Masukkan 4 perintah ke antrean HP asli ata-core:
    //    seq=1: SESSION_OPEN (100_000)
    //    seq=2: SALE_COMPLETE (25_000, ref="REF-OK-1")
    //    seq=3: SALE_COMPLETE (15_000, ref="REF-OK-1") -> dikarantina karena provider_ref ganda!
    //    seq=4: SALE_COMPLETE (40_000, ref="REF-OK-2")
    let h0 = hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes());
    let p1 = cmd_buka_sesi(&fx, 1, session_id, tgl, 100_000, h0);
    let p2 = cmd_jual(&fx, 2, session_id, tgl, 25_000, "REF-OK-1", p1.hash);
    let p3 = cmd_jual(&fx, 3, session_id, tgl, 15_000, "REF-OK-1", p2.hash);
    let p4 = cmd_jual(&fx, 4, session_id, tgl, 40_000, "REF-OK-2", p3.hash);
    masukkan_ke_antrean_hp(&hp, 1, &p1);
    masukkan_ke_antrean_hp(&hp, 2, &p2);
    masukkan_ke_antrean_hp(&hp, 3, &p3);
    masukkan_ke_antrean_hp(&hp, 4, &p4);

    let total_hp: i64 = 25_000 + 15_000 + 40_000;

    // 2) Siklus sinkron pertama: p1 & p2 diterima, p3 -> QUARANTINED -> HP berhenti.
    let ring1 = jalankan_siklus_sinkron_hp(&srv, &fx, &hp, 1_798_000_010_000).await;
    assert_eq!(ring1.held_status, Some(StatusTahanSinkron::Quarantined));
    assert_eq!(ring1.sent_seq, 2);

    // 3) Operator memeriksa daftar karantina: rupiah 15_000 tampil jelas!
    let daftar = daftar_karantina(&srv.store, fx.tenant_id, false)
        .await
        .expect("daftar karantina");
    assert_eq!(daftar.len(), 1);
    assert_eq!(daftar[0].device_seq, 3);
    assert_eq!(daftar[0].ringkasan_uang.nominal_utama, Some(15_000));
    assert_eq!(daftar[0].ringkasan_uang.jenis_perintah, "SALE_COMPLETE");

    // 4) Operator melewati seq=3 dengan persetujuan ganda (tim Ata + owner toko + approval_note).
    let hasil_lewati = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 3,
            executed_by_operator: "budi.ops@ata".to_owned(),
            approved_by: fx.owner_id,
            approval_note: "Disetujui lewat WhatsApp 2026-12-29 08:15 WIB".to_owned(),
            skip_reason: "provider_ref QRIS ganda dari retry HP".to_owned(),
            chain_broken: false,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: false,
            izinkan_lewat_byte_rusak: false,
        },
    )
    .await
    .expect("lewati seq 3");
    assert_eq!(hasil_lewati.nominal_utama, Some(15_000));
    assert_eq!(hasil_lewati.last_seq_baru, 3);

    // Catat tindak lanjut uang di tabel append-only.
    let tl1 = tambah_tindak_lanjut(
        &srv.store,
        ParameterTindakLanjut {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 3,
            status: StatusTindakLanjut::MenungguRekonsiliasi,
            amount_rupiah: Some(15_000),
            note: "Periksa mutasi QRIS bersama kasir".to_owned(),
            recorded_by_operator: "budi.ops@ata".to_owned(),
            approved_by: fx.owner_id,
            approval_note: "Disetujui lewat telepon 2026-12-29 08:20 WIB".to_owned(),
        },
    )
    .await
    .expect("tambah tindak lanjut 1");
    let tl2 = tambah_tindak_lanjut(
        &srv.store,
        ParameterTindakLanjut {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 3,
            status: StatusTindakLanjut::DicatatUlangManual,
            amount_rupiah: Some(15_000),
            note: "Dikonfirmasi tidak ada pembayaran dobel, disesuaikan manual".to_owned(),
            recorded_by_operator: "budi.ops@ata".to_owned(),
            approved_by: fx.owner_id,
            approval_note: "Disetujui lewat WhatsApp 2026-12-29 09:00 WIB".to_owned(),
        },
    )
    .await
    .expect("tambah tindak lanjut 2");
    assert_ne!(tl1.followup_id, tl2.followup_id);

    let riwayat_tl = daftar_tindak_lanjut(&srv.store, fx.tenant_id, fx.device_id, 3)
        .await
        .expect("daftar tindak lanjut");
    assert_eq!(riwayat_tl.len(), 2);

    // 5) Siklus sinkron kedua: HP lanjut kirim sendiri (p3 -> 200 DUPLICATE, lalu p4 -> 200 ACCEPTED)
    //    dengan rantai hash tersambung!
    let ring2 = jalankan_siklus_sinkron_hp(&srv, &fx, &hp, 1_798_000_020_000).await;
    assert_eq!(ring2.status, StatusHasilSinkron::Selesai);
    assert_eq!(ring2.held_status, None);
    assert_eq!(ring2.sent_seq, 4);

    // 6) Rekonsiliasi eksak: total_HP == total_server + total_dilewati
    let total_server: i64 = srv
        .admin
        .query_one(
            "SELECT COALESCE(sum(total), 0)::bigint FROM sale WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect("hitung total server")
        .get(0);
    let daftar_semua = daftar_karantina(&srv.store, fx.tenant_id, true)
        .await
        .expect("daftar semua karantina");
    let total_dilewati: i64 = daftar_semua
        .iter()
        .filter(|b| b.skipped_at.is_some() && b.ringkasan_uang.jenis_perintah == "SALE_COMPLETE")
        .filter_map(|b| b.ringkasan_uang.nominal_utama)
        .sum();
    assert_eq!(total_server, 65_000);
    assert_eq!(total_dilewati, 15_000);
    assert_eq!(total_hp, total_server + total_dilewati);

    srv.handle.shutdown();
}

#[tokio::test]
async fn tolak_bawaan_fk_produk_dan_session_open_serta_izin_operator() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "tolak").await;
    let tgl = 20_261_229;

    // 1) SESSION_OPEN rusak (business_date < 2020-01-01) -> dikarantina INVALID_BUSINESS_DATE.
    let session_id = Uuid::now_v7();
    let p_open = cmd_buka_sesi(
        &fx,
        1,
        session_id,
        2019_12_31,
        0,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes()),
    );
    let (st, bal) = kirim_cmd(&srv, &p_open).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bal.status, StatusBalasan::Quarantined);

    // 2) Validasi approval_note kosong ditolak.
    let err = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 1,
            executed_by_operator: "siti.ops@ata".to_owned(),
            approved_by: fx.owner_id,
            approval_note: "   ".to_owned(),
            skip_reason: "alasan uji".to_owned(),
            chain_broken: false,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: true,
            izinkan_lewat_byte_rusak: false,
        },
    )
    .await
    .expect_err("approval_note kosong harus ditolak");
    assert!(matches!(err, ErrorKarantina::MasukanTidakValid(_)));

    // 3) Validasi peran: kasir tidak boleh menyetujui.
    let err = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 1,
            executed_by_operator: "siti.ops@ata".to_owned(),
            approved_by: fx.cashier_id,
            approval_note: "WA 2026-12-29".to_owned(),
            skip_reason: "alasan uji".to_owned(),
            chain_broken: false,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: true,
            izinkan_lewat_byte_rusak: false,
        },
    )
    .await
    .expect_err("kasir tidak boleh menyetujui");
    assert!(matches!(err, ErrorKarantina::TidakBerhak(_)));

    // 4) SESSION_OPEN ditolak secara bawaan tanpa flag khusus!
    let err = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 1,
            executed_by_operator: "siti.ops@ata".to_owned(),
            approved_by: fx.owner_id,
            approval_note: "WA 2026-12-29".to_owned(),
            skip_reason: "buka kasir negatif".to_owned(),
            chain_broken: false,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: false,
            izinkan_lewat_byte_rusak: false,
        },
    )
    .await
    .expect_err("SESSION_OPEN wajib ditolak secara bawaan");
    assert!(matches!(err, ErrorKarantina::DitolakBawaan(_)));

    // Manager tidak boleh memaksa flag SESSION_OPEN (hanya owner).
    let err = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 1,
            executed_by_operator: "siti.ops@ata".to_owned(),
            approved_by: fx.manager_id,
            approval_note: "WA 2026-12-29".to_owned(),
            skip_reason: "buka kasir negatif".to_owned(),
            chain_broken: false,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: true,
            izinkan_lewat_byte_rusak: false,
        },
    )
    .await
    .expect_err("manager tidak boleh memaksa lewati SESSION_OPEN");
    assert!(matches!(err, ErrorKarantina::TidakBerhak(_)));

    // 5) FK_PRODUCT_NOT_FOUND ditolak secara bawaan.
    let fx2 = siapkan_fixture(&srv.admin, "fkprod").await;
    let sid2 = Uuid::now_v7();
    let open2 = cmd_buka_sesi(
        &fx2,
        1,
        sid2,
        tgl,
        0,
        hash_awal(fx2.tenant_id.as_bytes(), fx2.device_id.as_bytes()),
    );
    let (st, bal) = kirim_cmd(&srv, &open2).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bal.status, StatusBalasan::Accepted);

    let fx_prod_hilang = Fixture {
        product_id: Uuid::now_v7(),
        tenant_id: fx2.tenant_id,
        store_id: fx2.store_id,
        device_id: fx2.device_id,
        owner_id: fx2.owner_id,
        manager_id: fx2.manager_id,
        cashier_id: fx2.cashier_id,
    };
    let sale_fk = cmd_jual(&fx_prod_hilang, 2, sid2, tgl, 10_000, "FK-1", open2.hash);
    let (st, bal) = kirim_cmd(&srv, &sale_fk).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bal.status, StatusBalasan::Quarantined);

    let err = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx2.tenant_id,
            device_id: fx2.device_id,
            device_seq: 2,
            executed_by_operator: "siti.ops@ata".to_owned(),
            approved_by: fx2.owner_id,
            approval_note: "WA 2026-12-29".to_owned(),
            skip_reason: "coba lewati produk hilang".to_owned(),
            chain_broken: false,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: false,
            izinkan_lewat_byte_rusak: false,
        },
    )
    .await
    .expect_err("FK_PRODUCT_NOT_FOUND wajib ditolak secara bawaan");
    assert!(matches!(err, ErrorKarantina::DitolakBawaan(_)));

    srv.handle.shutdown();
}

#[tokio::test]
async fn chain_broken_hash_karantina_basi_paralel_dan_isolasi_tenant() {
    let srv = jalankan_server_uji().await;
    let fx_a = siapkan_fixture(&srv.admin, "tokoa").await;
    let fx_b = siapkan_fixture(&srv.admin, "tokob").await;
    let tgl = 20_261_229;
    let sid_a = Uuid::now_v7();

    let p1 = cmd_buka_sesi(
        &fx_a,
        1,
        sid_a,
        tgl,
        0,
        hash_awal(fx_a.tenant_id.as_bytes(), fx_a.device_id.as_bytes()),
    );
    let (st, _) = kirim_cmd(&srv, &p1).await;
    assert_eq!(st, StatusCode::OK);

    // Kiriman pertama seq=2 dengan hash H1 -> dikarantina.
    let p2_h1 = cmd_jual(&fx_a, 2, sid_a, tgl, -1000, "H1", p1.hash);
    let (st, b2) = kirim_cmd(&srv, &p2_h1).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b2.status, StatusBalasan::Quarantined);

    // Kiriman kedua seq=2 dengan hash berbeda H2 -> ON CONFLICT DO NOTHING, H1 tetap di karantina.
    let mut p2_h2 = p2_h1.clone();
    p2_h2.hash[0] ^= 0xaa;
    let (st, b2_kedua) = kirim_cmd(&srv, &p2_h2).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b2_kedua.status, StatusBalasan::HashMismatch);

    // Isolasi tenant: owner Toko B tidak boleh melihat atau melewati karantina Toko A.
    let daftar_b = daftar_karantina(&srv.store, fx_b.tenant_id, true)
        .await
        .expect("daftar karantina toko B");
    assert!(daftar_b.is_empty());

    let err_lintas = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx_a.tenant_id,
            device_id: fx_a.device_id,
            device_seq: 2,
            executed_by_operator: "ops@ata".to_owned(),
            approved_by: fx_b.owner_id,
            approval_note: "coba lintas toko".to_owned(),
            skip_reason: "alasan".to_owned(),
            chain_broken: true,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: false,
            izinkan_lewat_byte_rusak: false,
        },
    )
    .await
    .expect_err("penyetuju toko lain wajib ditolak");
    assert!(matches!(err_lintas, ErrorKarantina::TidakBerhak(_)));

    // Uji paralel: dua panggilan lewati serentak pada nomor yang sama, tepat 1 berhasil.
    let s1 = Arc::clone(&srv.store);
    let s2 = Arc::clone(&srv.store);
    let param = ParameterLewati {
        tenant_id: fx_a.tenant_id,
        device_id: fx_a.device_id,
        device_seq: 2,
        executed_by_operator: "ops@ata".to_owned(),
        approved_by: fx_a.owner_id,
        approval_note: "WA 2026-12-29 10:00 WIB".to_owned(),
        skip_reason: "nominal negatif korup".to_owned(),
        chain_broken: true,
        izinkan_lewat_fk_produk: false,
        izinkan_lewat_session_open: false,
        izinkan_lewat_byte_rusak: false,
    };
    let p_clone = param.clone();
    let (h1, h2) = tokio::join!(lewati_karantina(&s1, param), lewati_karantina(&s2, p_clone));
    let sukses = [h1.is_ok(), h2.is_ok()].into_iter().filter(|x| *x).count();
    assert_eq!(
        sukses, 1,
        "tepat satu panggilan lewati paralel yang boleh sukses"
    );

    // Pastikan chain_broken = true tersimpan.
    let daftar_a = daftar_karantina(&srv.store, fx_a.tenant_id, true)
        .await
        .expect("daftar karantina toko A");
    assert_eq!(daftar_a.len(), 1);
    assert!(daftar_a[0].chain_broken);

    // Hash basi: H1 -> 200 DUPLICATE, H2 -> 422 HASH_MISMATCH.
    let (st_h1, bal_h1) = kirim_cmd(&srv, &p2_h1).await;
    assert_eq!(st_h1, StatusCode::OK);
    assert_eq!(bal_h1.status, StatusBalasan::Duplicate);

    let (st_h2, bal_h2) = kirim_cmd(&srv, &p2_h2).await;
    assert_eq!(st_h2, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bal_h2.status, StatusBalasan::HashMismatch);

    srv.handle.shutdown();
}

#[tokio::test]
async fn review_sesi_lihat_dan_selesaikan_append_only() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "reviewsesi").await;
    let tgl = 20_261_229;
    let sid = Uuid::now_v7();

    let p1 = cmd_buka_sesi(
        &fx,
        1,
        sid,
        tgl,
        50_000,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes()),
    );
    let (st, _) = kirim_cmd(&srv, &p1).await;
    assert_eq!(st, StatusCode::OK);

    let p2 = cmd_tutup_sesi(&fx, 2, sid, tgl, 50_000, p1.hash);
    let (st, _) = kirim_cmd(&srv, &p2).await;
    assert_eq!(st, StatusCode::OK);

    // Penjualan terlambat setelah sesi ditutup -> 200 ACCEPTED + masuk session_review_flag.
    let p3 = cmd_jual(&fx, 3, sid, tgl, 12_000, "LATE-1", p2.hash);
    let (st, bal) = kirim_cmd(&srv, &p3).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(bal.status, StatusBalasan::Accepted);

    let belum = daftar_review_sesi(&srv.store, fx.tenant_id, false)
        .await
        .expect("daftar review belum selesai");
    assert_eq!(belum.len(), 1);
    assert_eq!(belum[0].device_seq, 3);
    assert_eq!(belum[0].amount, 12_000);
    assert!(belum[0].resolved_at.is_none());

    selesaikan_review_sesi(
        &srv.store,
        ParameterSelesaikanReviewSesi {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 3,
            executed_by_operator: "budi.ops@ata".to_owned(),
            approved_by: fx.manager_id,
            approval_note: "Dikonfirmasi langsung 2026-12-29 10:30 WIB".to_owned(),
            resolution_note: "Penjualan offline sah sebelum HP tersambung".to_owned(),
        },
    )
    .await
    .expect("selesaikan review sesi");

    // Selesai kedua kali wajib ditolak.
    let err_ganda = selesaikan_review_sesi(
        &srv.store,
        ParameterSelesaikanReviewSesi {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 3,
            executed_by_operator: "budi.ops@ata".to_owned(),
            approved_by: fx.manager_id,
            approval_note: "Ulang".to_owned(),
            resolution_note: "Ulang".to_owned(),
        },
    )
    .await
    .expect_err("penyelesaian ganda harus ditolak");
    assert!(matches!(err_ganda, ErrorKarantina::SudahSelesai(_)));

    // Tidak muncul di daftar belum selesai, tetap muncul di --semua.
    let belum_lagi = daftar_review_sesi(&srv.store, fx.tenant_id, false)
        .await
        .expect("daftar review belum selesai lagi");
    assert!(belum_lagi.is_empty());

    let semua = daftar_review_sesi(&srv.store, fx.tenant_id, true)
        .await
        .expect("daftar semua review");
    assert_eq!(semua.len(), 1);
    assert!(semua[0].resolved_at.is_some());
    assert_eq!(
        semua[0].approval_note.as_deref(),
        Some("Dikonfirmasi langsung 2026-12-29 10:30 WIB")
    );

    srv.handle.shutdown();
}

#[tokio::test]
async fn pencabutan_akun_dengan_sync_change_log_menolak_login_hp_setelah_unduh_ulang() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "cabut").await;
    let mut hp = buka_db_hp(&fx);

    // 1) Akun kasir awal aktif di HP.
    let pin_hash = ata_core::sesi::buat_hash_pin("123456").expect("hash PIN uji");
    hp.conn()
        .execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active) VALUES (?1, 'Kasir Satu', 'cashier', ?2, 1)",
            (fx.cashier_id.as_bytes().as_slice(), &pin_hash),
        )
        .expect("insert kasir lokal HP");
    hp.conn()
        .execute(
            "INSERT INTO role_assignment (user_id, role, store_id) VALUES (?1, 'cashier', ?2)",
            (
                fx.cashier_id.as_bytes().as_slice(),
                fx.store_id.as_bytes().as_slice(),
            ),
        )
        .expect("insert role lokal HP");

    // Pastikan awalnya login berhasil.
    let login_awal = ata_core::sesi::login_pin(
        &mut hp,
        fx.cashier_id.as_bytes(),
        "123456",
        1_798_000_000_000,
    );
    assert!(login_awal.is_ok(), "kasir aktif harus bisa login");

    // 2) Di server: cabut akun app_user + tulis sync_change_log dalam SATU transaksi.
    srv.admin
        .execute(
            "UPDATE app_user SET active = false WHERE tenant_id = $1 AND user_id = $2",
            &[&fx.tenant_id, &fx.cashier_id],
        )
        .await
        .expect("nonaktifkan app_user");
    srv.admin
        .execute(
            "INSERT INTO sync_tenant_cursor (tenant_id, last_seq) VALUES ($1, 1) \
             ON CONFLICT (tenant_id) DO UPDATE SET last_seq = sync_tenant_cursor.last_seq + 1",
            &[&fx.tenant_id],
        )
        .await
        .expect("naikkan sync_tenant_cursor");
    let seq_baru: i64 = srv
        .admin
        .query_one(
            "SELECT last_seq FROM sync_tenant_cursor WHERE tenant_id = $1",
            &[&fx.tenant_id],
        )
        .await
        .expect("baca last_seq")
        .get(0);
    let payload_user = serde_json::json!({
        "user_id": fx.cashier_id.to_string(),
        "name": "Kasir Satu",
        "pin_hash": pin_hash,
        "active": false,
    });
    srv.admin
        .execute(
            "INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload) \
             VALUES ($1, $2, NULL, 'user', 'upsert', $3, $4)",
            &[
                &fx.tenant_id,
                &seq_baru,
                &fx.cashier_id.to_string(),
                &payload_user,
            ],
        )
        .await
        .expect("tulis sync_change_log pencabutan user");

    // Pastikan tabel global sync_restore_epoch sudah terisi UUID v4.
    srv.admin
        .execute(
            "INSERT INTO sync_restore_epoch (one, restore_epoch) VALUES (1, gen_random_uuid()) \
             ON CONFLICT (one) DO NOTHING",
            &[],
        )
        .await
        .expect("seed sync_restore_epoch");

    // 3) HP memanggil unduh turun lewat StorePg::ambil_paket_unduh lalu menerapkannya
    //    memakai ata_core::sinkron_turun::terapkan_paket_unduh.
    let paket = srv
        .store
        .ambil_paket_unduh(fx.tenant_id, fx.store_id, 0, 100, None, None)
        .await
        .expect("ambil paket unduh");
    let hasil_terap = ata_core::sinkron_turun::terapkan_paket_unduh(
        hp.conn_mut(),
        &paket,
        ata_core::sinkron_turun::SumberPaket::Online,
        None,
    )
    .expect("terapkan paket unduh ke HP");
    assert!(matches!(
        hasil_terap,
        ata_core::sinkron_turun::HasilTerapUnduh::Diterapkan {
            jumlah_perubahan: 1,
            ..
        }
    ));

    // 4) Setelah unduh ulang, akun menjadi active = 0 dan ditolak login di HP!
    let login_setelah = ata_core::sesi::login_pin(
        &mut hp,
        fx.cashier_id.as_bytes(),
        "123456",
        1_798_000_005_000,
    );
    assert!(
        login_setelah.is_err(),
        "akun yang dicabut harus ditolak login di HP setelah unduh ulang"
    );

    srv.handle.shutdown();
}

#[tokio::test]
async fn byte_rusak_ditolak_bawaan_dan_hanya_owner_dengan_flag_khusus() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "byterusak").await;
    let declared_hash = [9u8; 32];
    let payload_rusak: &[u8] = b"\x00\x01\xff";

    srv.admin
        .execute(
            "INSERT INTO quarantined_command \
             (tenant_id, device_id, device_seq, payload, declared_hash, reason) \
             VALUES ($1, $2, 1, $3, $4, 'PAYLOAD_CORRUPT')",
            &[
                &fx.tenant_id,
                &fx.device_id,
                &payload_rusak,
                &declared_hash.as_slice(),
            ],
        )
        .await
        .expect("insert karantina byte rusak");

    // 1) Ditolak secara bawaan tanpa flag --izinkan-lewat-byte-rusak.
    let err_bawaan = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 1,
            executed_by_operator: "budi.ops@ata".to_owned(),
            approved_by: fx.owner_id,
            approval_note: "WA 2026-12-29 11:00 WIB".to_owned(),
            skip_reason: "payload tidak terbaca".to_owned(),
            chain_broken: true,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: false,
            izinkan_lewat_byte_rusak: false,
        },
    )
    .await
    .expect_err("byte rusak wajib ditolak secara bawaan");
    assert!(matches!(err_bawaan, ErrorKarantina::DitolakBawaan(_)));

    // 2) Manager tidak boleh memaksa flag --izinkan-lewat-byte-rusak.
    let err_mgr = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 1,
            executed_by_operator: "budi.ops@ata".to_owned(),
            approved_by: fx.manager_id,
            approval_note: "WA 2026-12-29 11:05 WIB".to_owned(),
            skip_reason: "payload tidak terbaca".to_owned(),
            chain_broken: true,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: false,
            izinkan_lewat_byte_rusak: true,
        },
    )
    .await
    .expect_err("manager tidak boleh memaksa byte rusak");
    assert!(matches!(err_mgr, ErrorKarantina::TidakBerhak(_)));

    // 3) Owner dengan flag khusus berhasil melewati.
    let hasil = lewati_karantina(
        &srv.store,
        ParameterLewati {
            tenant_id: fx.tenant_id,
            device_id: fx.device_id,
            device_seq: 1,
            executed_by_operator: "budi.ops@ata".to_owned(),
            approved_by: fx.owner_id,
            approval_note: "WA 2026-12-29 11:10 WIB".to_owned(),
            skip_reason: "payload rusak dikonfirmasi dari struk fisik".to_owned(),
            chain_broken: true,
            izinkan_lewat_fk_produk: false,
            izinkan_lewat_session_open: false,
            izinkan_lewat_byte_rusak: true,
        },
    )
    .await
    .expect("owner dengan flag khusus harus berhasil");
    assert_eq!(hasil.last_seq_baru, 1);
    assert!(hasil.chain_broken);
    assert!(hasil.peringatan.is_some());

    srv.handle.shutdown();
}

#[tokio::test]
async fn cli_ata_karantina_pratinjau_tanpa_ya_dan_eksekusi_dengan_ya() {
    let srv = jalankan_server_uji().await;
    let fx = siapkan_fixture(&srv.admin, "clibin").await;
    let tgl = 20_261_229;
    let sid = Uuid::now_v7();

    let p1 = cmd_buka_sesi(
        &fx,
        1,
        sid,
        tgl,
        0,
        hash_awal(fx.tenant_id.as_bytes(), fx.device_id.as_bytes()),
    );
    let (st, _) = kirim_cmd(&srv, &p1).await;
    assert_eq!(st, StatusCode::OK);

    let p2 = cmd_jual(&fx, 2, sid, tgl, -25_000, "CLI-BAD-1", p1.hash);
    let (st, b2) = kirim_cmd(&srv, &p2).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b2.status, StatusBalasan::Quarantined);

    let app_url = env::var("ATA_TEST_APP_URL").expect("ATA_TEST_APP_URL wajib diset");
    let bin = env!("CARGO_BIN_EXE_ata-karantina");
    let tid = fx.tenant_id.to_string();
    let did = fx.device_id.to_string();
    let oid = fx.owner_id.to_string();

    // 1) Jalankan tanpa --ya -> hanya pratinjau, DB tidak berubah!
    let out_prev = std::process::Command::new(bin)
        .env("ATA_DATABASE_URL", &app_url)
        .args([
            "lewati",
            "--tenant-id",
            &tid,
            "--device-id",
            &did,
            "--seq",
            "2",
            "--operator",
            "sari.ops@ata",
            "--approved-by",
            &oid,
            "--approval-note",
            "WhatsApp 2026-12-29 12:00 WIB",
            "--skip-reason",
            "nominal negatif rusak uji CLI",
        ])
        .output()
        .expect("jalankan binary ata-karantina pratinjau");
    assert!(
        out_prev.status.success(),
        "pratinjau gagal: stderr={}",
        String::from_utf8_lossy(&out_prev.stderr)
    );
    let stdout_prev = String::from_utf8_lossy(&out_prev.stdout);
    assert!(stdout_prev.contains("PRATINJAU"));
    assert!(stdout_prev.contains(&tid));
    assert!(stdout_prev.contains(&did));
    assert!(stdout_prev.contains("seq=2"));
    assert!(stdout_prev.contains("SALE_COMPLETE"));
    assert!(stdout_prev.contains("-25000"));
    assert!(stdout_prev.contains("nominal negatif rusak uji CLI"));

    let (skipped_null, last_seq_before): (bool, i64) = {
        let r = srv
            .admin
            .query_one(
                "SELECT (q.skipped_at IS NULL), d.last_seq \
                 FROM quarantined_command q \
                 JOIN device d ON d.tenant_id = q.tenant_id AND d.device_id = q.device_id \
                 WHERE q.tenant_id = $1 AND q.device_id = $2 AND q.device_seq = 2",
                &[&fx.tenant_id, &fx.device_id],
            )
            .await
            .expect("cek DB setelah pratinjau");
        (r.get(0), r.get(1))
    };
    assert!(
        skipped_null,
        "pratinjau tanpa --ya tidak boleh menulis skipped_at"
    );
    assert_eq!(
        last_seq_before, 1,
        "pratinjau tanpa --ya tidak boleh memajukan last_seq"
    );

    // 2) Jalankan dengan --ya -> menulis tombstone dan memajukan device.last_seq!
    let out_ya = std::process::Command::new(bin)
        .env("ATA_DATABASE_URL", &app_url)
        .args([
            "lewati",
            "--tenant-id",
            &tid,
            "--device-id",
            &did,
            "--seq",
            "2",
            "--operator",
            "sari.ops@ata",
            "--approved-by",
            &oid,
            "--approval-note",
            "WhatsApp 2026-12-29 12:00 WIB",
            "--skip-reason",
            "nominal negatif rusak uji CLI",
            "--ya",
        ])
        .output()
        .expect("jalankan binary ata-karantina dengan --ya");
    assert!(
        out_ya.status.success(),
        "eksekusi --ya gagal: stderr={}",
        String::from_utf8_lossy(&out_ya.stderr)
    );

    let (skipped_after, last_seq_after): (bool, i64) = {
        let r = srv
            .admin
            .query_one(
                "SELECT (q.skipped_at IS NOT NULL), d.last_seq \
                 FROM quarantined_command q \
                 JOIN device d ON d.tenant_id = q.tenant_id AND d.device_id = q.device_id \
                 WHERE q.tenant_id = $1 AND q.device_id = $2 AND q.device_seq = 2",
                &[&fx.tenant_id, &fx.device_id],
            )
            .await
            .expect("cek DB setelah --ya");
        (r.get(0), r.get(1))
    };
    assert!(skipped_after, "--ya wajib mengisi skipped_at");
    assert_eq!(last_seq_after, 2, "--ya wajib memajukan last_seq ke 2");

    srv.handle.shutdown();
}
