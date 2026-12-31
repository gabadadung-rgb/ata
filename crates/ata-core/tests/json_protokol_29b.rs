//! Tes `ata_core::json_protokol` (PR-2.9b).
//!
//! Acuan bentuk balasan dari `crates/ata-server`:
//! - `GET /v1/devices/trust-anchor`: `handler.rs:60,68-71`
//! - `GET /v1/sync/downlink` (409): `handler.rs:163,186,194-198`
//! - `GET /v1/devices/status`: `handler.rs:107,114,120,123,128` dan `proto_api.rs:55-60`
//! - `POST /v1/commands`: `handler.rs:297,314,318,323,330` dan `proto_api.rs:29-44`
//! - `POST /v1/devices/enroll`: `handler.rs:229-281` dan `enroll.rs:67-72,124-134`

use ata_core::db::{KunciDb, buka_db_memori};
use ata_core::json_protokol::{
    BalasanDownlink409, ErrorUraiKirim, StatusBalasanPerintahJson, StatusPerangkatJson,
    susun_json_daftar_perangkat, susun_json_kirim_perintah, urai_balasan_daftar_ok,
    urai_balasan_downlink_409, urai_balasan_kirim_perintah, urai_balasan_status_perangkat,
    urai_balasan_trust_anchor_ok, urai_error_sederhana_aman, urai_error_sederhana_ketat,
};
use ata_core::perintah::{CommandHeader, CommandType, SessionOpenBody, buat_perintah, hash_awal};
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, ErrorKirim, PemicuSinkron, PengirimSinkron, PerintahKirim,
    StatusHasilSinkron, StatusPerangkatServer, jalankan_sinkron,
};
use serde_json::Value;

const TENANT_UUID: &str = "11111111-1111-4111-8111-111111111111";
const DEVICE_UUID: &str = "41424344-4546-4748-494a-4b4c4d4e4f50";
const STORE_UUID: &str = "22222222-2222-4222-8222-222222222222";
const EPOCH_UUID: &str = "33333333-3333-4333-8333-333333333333";

fn key_hex_32() -> String {
    "ab".repeat(32)
}

#[test]
fn request_kirim_perintah_dan_daftar_perangkat_cocok_dengan_field_server() {
    let bytes = susun_json_kirim_perintah(&[0x0a, 0x0b], &[0xff], &[0x00], &[0x12, 0xab])
        .expect("susun kirim perintah gagal");
    let v: Value = serde_json::from_slice(&bytes).expect("JSON request harus valid");
    assert_eq!(v["header"], "0a0b");
    assert_eq!(v["body"], "ff");
    assert_eq!(v["prev_hash"], "00");
    assert_eq!(v["hash"], "12ab");
    assert_eq!(v.as_object().unwrap().len(), 4);

    let bytes_enroll = susun_json_daftar_perangkat(
        "  11111111-1111-4111-8111-111111111111  ",
        "  ABCD-EF12  ",
        &[0xaa, 0xbb],
        &[0xcc, 0xdd],
    )
    .expect("susun daftar perangkat gagal");
    let ve: Value = serde_json::from_slice(&bytes_enroll).expect("JSON enroll harus valid");
    assert_eq!(ve["tenant_id"], TENANT_UUID);
    assert_eq!(ve["enrollment_code"], "abcd-ef12");
    assert_eq!(ve["public_key"], "aabb");
    assert_eq!(ve["proof_signature"], "ccdd");
    assert_eq!(ve.as_object().unwrap().len(), 4);
}

#[test]
fn request_daftar_perangkat_dengan_karakter_khusus_tetap_valid_json() {
    let bytes = susun_json_daftar_perangkat("t/1\"\\x", "CODE", &[1], &[2]).unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["tenant_id"], "t/1\"\\x");
}

#[test]
fn trust_anchor_200_dan_503_sesuai_server() {
    let ok = format!(
        r#"{{"tenant_id":"{}","verify_key_ed25519_hex":"{}"}}"#,
        TENANT_UUID.to_uppercase(),
        key_hex_32()
    );
    let key = urai_balasan_trust_anchor_ok(&ok, TENANT_UUID).expect("trust anchor valid");
    assert_eq!(key, vec![0xabu8; 32]);

    // tenant_id beda atau hex rusak ditolak
    assert!(
        urai_balasan_trust_anchor_ok(
            &format!(
                r#"{{"tenant_id":"{STORE_UUID}","verify_key_ed25519_hex":"{}"}}"#,
                key_hex_32()
            ),
            TENANT_UUID
        )
        .is_err()
    );
    assert!(
        urai_balasan_trust_anchor_ok(
            &format!(r#"{{"tenant_id":"{TENANT_UUID}","verify_key_ed25519_hex":"bukan-hex"}}"#),
            TENANT_UUID
        )
        .is_err()
    );

    // 503 JSON dan halaman error HTML proxy
    assert_eq!(
        urai_error_sederhana_aman(r#"{"error":"TRUST_ANCHOR_NOT_CONFIGURED"}"#),
        "TRUST_ANCHOR_NOT_CONFIGURED"
    );
    assert_eq!(
        urai_error_sederhana_aman("<html>503 Service Unavailable</html>"),
        ""
    );
    assert_eq!(urai_error_sederhana_aman(r#"{"error":null}"#), "");
    assert_eq!(urai_error_sederhana_aman("{}"), "");
}

#[test]
fn downlink_409_sesuai_server_dan_proxy_non_json() {
    let expected_epoch = vec![
        0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x43, 0x33, 0x83, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33,
        0x33,
    ];
    let resync = format!(
        r#"{{"code":"RESYNC_REQUIRED","server_epoch":"{EPOCH_UUID}","detail":"EPOCH_MISMATCH"}}"#
    );
    assert_eq!(
        urai_balasan_downlink_409(&resync).unwrap(),
        BalasanDownlink409::ResyncRequired {
            server_epoch: expected_epoch.clone(),
            detail: "EPOCH_MISMATCH".to_owned(),
        }
    );

    // detail null / hilang memakai code
    let resync_tanpa_detail =
        format!(r#"{{"code":"RESYNC_REQUIRED","server_epoch":"{EPOCH_UUID}","detail":null}}"#);
    assert_eq!(
        urai_balasan_downlink_409(&resync_tanpa_detail).unwrap(),
        BalasanDownlink409::ResyncRequired {
            server_epoch: expected_epoch,
            detail: "RESYNC_REQUIRED".to_owned(),
        }
    );

    assert_eq!(
        urai_balasan_downlink_409(r#"{"code":"UPDATE_REQUIRED","detail":"aplikasi lama"}"#)
            .unwrap(),
        BalasanDownlink409::UpdateRequired {
            detail: "aplikasi lama".to_owned(),
        }
    );

    // server_epoch nol / rusak -> Err
    assert!(
        urai_balasan_downlink_409(
            r#"{"code":"RESYNC_REQUIRED","server_epoch":"00000000-0000-0000-0000-000000000000"}"#
        )
        .is_err()
    );
    assert!(
        urai_balasan_downlink_409(r#"{"code":"RESYNC_REQUIRED","server_epoch":"rusak"}"#).is_err()
    );

    // Proxy HTML / JSON rusak / kode tak dikenal -> Lainnya
    for body in [
        "<html>409 Conflict</html>",
        "{rusak",
        r#"{"code":"LAIN"}"#,
        "",
    ] {
        assert_eq!(
            urai_balasan_downlink_409(body).unwrap(),
            BalasanDownlink409::Lainnya
        );
    }
}

#[test]
fn status_perangkat_sesuai_server_dan_tolak_ketat() {
    let ok = format!(
        r#"{{"device_id":"{DEVICE_UUID}","status":"active","last_seq":7,"durable_seq":0}}"#
    );
    let parsed = urai_balasan_status_perangkat(&ok).unwrap();
    assert_eq!(parsed.device_id, DEVICE_UUID);
    assert_eq!(parsed.status, StatusPerangkatJson::Active);
    assert_eq!(parsed.last_seq, 7);
    assert_eq!(parsed.durable_seq, 0);

    // Batas maksimum u64 diterima
    let maks = format!(
        r#"{{"device_id":"{DEVICE_UUID}","status":"draining","last_seq":18446744073709551615,"durable_seq":18446744073709551615}}"#
    );
    let pm = urai_balasan_status_perangkat(&maks).unwrap();
    assert_eq!(pm.last_seq, u64::MAX);
    assert_eq!(pm.durable_seq, u64::MAX);

    // Key ganda, kutip tunggal, teks sisa, salah tipe, overflow, field hilang, null ditolak
    let rusak = [
        // key ganda
        format!(
            r#"{{"device_id":"{DEVICE_UUID}","status":"revoked","status":"active","last_seq":1,"durable_seq":0}}"#
        ),
        // kutip tunggal
        format!(
            r#"{{'device_id':'{DEVICE_UUID}','status':'active','last_seq':1,'durable_seq':0}}"#
        ),
        // teks sisa setelah '}'
        format!(
            r#"{{"device_id":"{DEVICE_UUID}","status":"active","last_seq":1,"durable_seq":0}}{{}}"#
        ),
        // salah tipe / negatif / float / overflow
        format!(
            r#"{{"device_id":"{DEVICE_UUID}","status":"active","last_seq":-1,"durable_seq":0}}"#
        ),
        format!(
            r#"{{"device_id":"{DEVICE_UUID}","status":"active","last_seq":1.0,"durable_seq":0}}"#
        ),
        format!(
            r#"{{"device_id":"{DEVICE_UUID}","status":"active","last_seq":"1","durable_seq":0}}"#
        ),
        format!(
            r#"{{"device_id":"{DEVICE_UUID}","status":"active","last_seq":18446744073709551616,"durable_seq":0}}"#
        ),
        r#"{"device_id":123,"status":"active","last_seq":1,"durable_seq":0}"#.to_owned(),
        format!(r#"{{"device_id":"{DEVICE_UUID}","status":"active","last_seq":1}}"#),
        r#"{"device_id":null,"status":"active","last_seq":1,"durable_seq":0}"#.to_owned(),
    ];
    for body in rusak {
        assert!(
            urai_balasan_status_perangkat(&body).is_err(),
            "seharusnya ditolak: {body}"
        );
    }
}

#[test]
fn kirim_perintah_sesuai_server_dan_400_error_null() {
    let kasus_sah = [
        (
            200,
            r#"{"status":"ACCEPTED","last_seq":1,"durable_seq":0}"#,
            StatusBalasanPerintahJson::Accepted,
            None,
        ),
        (
            200,
            r#"{"status":"DUPLICATE","last_seq":1,"durable_seq":0,"detail":null}"#,
            StatusBalasanPerintahJson::Duplicate,
            None,
        ),
        (
            409,
            r#"{"status":"GAP","last_seq":3,"durable_seq":0,"detail":"lompat"}"#,
            StatusBalasanPerintahJson::Gap,
            Some("lompat".to_owned()),
        ),
        (
            422,
            r#"{"status":"HASH_MISMATCH","last_seq":3,"durable_seq":0,"detail":"hash"}"#,
            StatusBalasanPerintahJson::HashMismatch,
            Some("hash".to_owned()),
        ),
        (
            422,
            r#"{"status":"QUARANTINED","last_seq":3,"durable_seq":0,"detail":"rusak"}"#,
            StatusBalasanPerintahJson::Quarantined,
            Some("rusak".to_owned()),
        ),
        (
            403,
            r#"{"status":"DEVICE_REJECTED","last_seq":3,"durable_seq":0,"detail":"revoked"}"#,
            StatusBalasanPerintahJson::DeviceRejected,
            Some("revoked".to_owned()),
        ),
        (
            400,
            r#"{"status":"UNSUPPORTED_VERSION","last_seq":3,"durable_seq":0,"detail":"v99"}"#,
            StatusBalasanPerintahJson::UnsupportedVersion,
            Some("v99".to_owned()),
        ),
    ];
    for (http, body, exp_status, exp_detail) in kasus_sah {
        let b = urai_balasan_kirim_perintah(http, body).unwrap();
        assert_eq!(b.status, exp_status);
        assert_eq!(b.detail, exp_detail);
    }

    // 400 dengan {"error": "INVALID_REQUEST", "detail": "..."}
    assert_eq!(
        urai_balasan_kirim_perintah(400, r#"{"error":"INVALID_REQUEST","detail":"hex rusak"}"#),
        Err(ErrorUraiKirim::PermintaanDitolak {
            pesan: "INVALID_REQUEST: hex rusak".to_owned(),
            kode_error: "INVALID_REQUEST".to_owned(),
        })
    );

    // 400 dengan {"error": null} tetap masuk jalur PermintaanDitolak INVALID_REQUEST
    assert_eq!(
        urai_balasan_kirim_perintah(400, r#"{"error":null}"#),
        Err(ErrorUraiKirim::PermintaanDitolak {
            pesan: "INVALID_REQUEST".to_owned(),
            kode_error: "INVALID_REQUEST".to_owned(),
        })
    );

    // Key ganda, kutip tunggal, teks sisa, salah tipe, mismatch HTTP -> BalasanRusak
    for (http, body) in [
        (
            200,
            r#"{"status":"GAP","status":"ACCEPTED","last_seq":1,"durable_seq":0}"#,
        ),
        (200, "{'status':'ACCEPTED','last_seq':1,'durable_seq':0}"),
        (
            200,
            r#"{"status":"ACCEPTED","last_seq":1,"durable_seq":0} sisa"#,
        ),
        (
            200,
            r#"{"status":"ACCEPTED","last_seq":"1","durable_seq":0}"#,
        ),
        (200, r#"{"status":"GAP","last_seq":1,"durable_seq":0}"#),
    ] {
        assert!(
            matches!(
                urai_balasan_kirim_perintah(http, body),
                Err(ErrorUraiKirim::BalasanRusak(_))
            ),
            "seharusnya BalasanRusak untuk HTTP {http} body={body}"
        );
    }
}

#[test]
fn enroll_201_dan_error_ketat_sesuai_server() {
    let tanpa_key = format!(
        r#"{{"device_id":"{DEVICE_UUID}","store_id":"{STORE_UUID}","store_code":"TK1","device_code":"KSR1","status":"active"}}"#
    );
    let b1 = urai_balasan_daftar_ok(&tanpa_key).unwrap();
    assert_eq!(b1.status, StatusPerangkatJson::Active);
    assert_eq!(b1.verify_key_ed25519, None);

    let dengan_key = format!(
        r#"{{"device_id":"{DEVICE_UUID}","store_id":"{STORE_UUID}","store_code":"TK1","device_code":"KSR1","status":"active","verify_key_ed25519_hex":"{}"}}"#,
        key_hex_32()
    );
    let b2 = urai_balasan_daftar_ok(&dengan_key).unwrap();
    assert_eq!(b2.verify_key_ed25519, Some(vec![0xabu8; 32]));

    let key_null = format!(
        r#"{{"device_id":"{DEVICE_UUID}","store_id":"{STORE_UUID}","store_code":"TK1","device_code":"KSR1","status":"active","verify_key_ed25519_hex":null}}"#
    );
    assert_eq!(
        urai_balasan_daftar_ok(&key_null)
            .unwrap()
            .verify_key_ed25519,
        None
    );

    // Error non-201 ketat: HTML proxy / JSON rusak / key ganda ditolak
    assert_eq!(
        urai_error_sederhana_ketat(r#"{"error":"ENROLLMENT_CODE_ALREADY_USED"}"#).unwrap(),
        "ENROLLMENT_CODE_ALREADY_USED"
    );
    assert!(urai_error_sederhana_ketat("<html>error</html>").is_err());
    assert!(urai_error_sederhana_ketat(r#"{"error":"A","error":"B"}"#).is_err());
}

struct PengirimBalasanRusak {
    body_rusak: &'static str,
}

impl PengirimSinkron for PengirimBalasanRusak {
    fn tanya_status(
        &self,
        _tenant_id: &[u8; 16],
        device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        Ok(BalasanStatusServer {
            device_id: *device_id,
            status: StatusPerangkatServer::Active,
            last_seq: 0,
            durable_seq: 0,
        })
    }

    fn kirim_perintah(&self, _perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        match urai_balasan_kirim_perintah(200, self.body_rusak) {
            Err(ErrorUraiKirim::BalasanRusak(p)) => Err(ErrorKirim::BalasanRusak(p)),
            other => Err(ErrorKirim::Jaringan(format!(
                "seharusnya BalasanRusak, dapat {other:?}"
            ))),
        }
    }
}

#[test]
fn balasan_rusak_tidak_menghapus_atau_menerima_perintah_dan_tetap_antre() {
    let tenant = [1u8; 16];
    let store = [2u8; 16];
    let device = [3u8; 16];
    let mut db = buka_db_memori(&KunciDb::dari_bytes([9u8; 32])).unwrap();
    let prev = hash_awal(&tenant, &device);
    let cmd_id = [8u8; 16];
    let hdr = CommandHeader {
        format_version: 1,
        tenant_id: tenant.to_vec(),
        store_id: store.to_vec(),
        device_id: device.to_vec(),
        device_seq: 1,
        command_id: cmd_id.to_vec(),
        command_type: CommandType::SessionOpen as i32,
        occurred_at_ms: 1_700_000_000_000,
        business_date: 20_261_231,
        catalog_version: 1,
        actor_user_id: [4u8; 16].to_vec(),
    };
    let body = SessionOpenBody {
        session_id: [7u8; 16].to_vec(),
        opening_cash: 100_000,
    };
    let env = buat_perintah(&hdr, &body, prev).unwrap();
    db.conn()
        .execute(
            "INSERT INTO device_state
             (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
             VALUES (1, ?1, ?2, ?3, 'KSR1', 'TK1', 2, ?4, 0, 0, 0)",
            rusqlite::params![&tenant[..], &store[..], &device[..], &env.hash[..]],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO command (device_seq, command_id, header, body, prev_hash, hash)
             VALUES (1, ?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                &cmd_id[..],
                &env.header[..],
                &env.body[..],
                &env.prev_hash[..],
                &env.hash[..]
            ],
        )
        .unwrap();

    for body_rusak in [
        r#"{"status":"GAP","status":"ACCEPTED","last_seq":1,"durable_seq":0}"#,
        "{'status':'ACCEPTED','last_seq':1,'durable_seq':0}",
        r#"{"status":"ACCEPTED","last_seq":1,"durable_seq":0}{}"#,
        r#"{"status":"ACCEPTED","last_seq":"1","durable_seq":0}"#,
    ] {
        let pengirim = PengirimBalasanRusak { body_rusak };
        let ringkasan = jalankan_sinkron(
            &mut db,
            &pengirim,
            PemicuSinkron::Manual,
            1_700_000_001_000,
            42,
        )
        .unwrap();
        assert_eq!(ringkasan.status, StatusHasilSinkron::GagalSementara);
        assert_eq!(
            ringkasan.last_error_code.as_deref(),
            Some("INVALID_SERVER_RESPONSE")
        );
        assert_eq!(ringkasan.held_status, None);
        assert_eq!(ringkasan.sent_seq, 0);
        assert_eq!(ringkasan.durable_seq, 0);
        assert_eq!(ringkasan.dibuang, 0);
        assert!(ringkasan.next_retry_at_ms.is_some());

        let sisa: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM command", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            sisa, 1,
            "perintah wajib tetap antre untuk body={body_rusak}"
        );
    }
}
