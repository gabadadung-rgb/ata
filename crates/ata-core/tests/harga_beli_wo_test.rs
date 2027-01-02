//! Tes keamanan dan kompatibilitas `4E.1` untuk amplop `harga_beli` write-only (`PR Barang`, Opsi A).

use std::error::Error;
use std::sync::{Arc, Mutex};

use ata_core::buat_barang::InputSimpanBarangBaru;
use ata_core::db::{Database, KunciDb};
use ata_core::enkripsi_offline::{
    ALG_SUITE_X25519_MLKEM768_AES256GCM, AmplopTerenkripsi, KonteksAad, KunciPrivatServer,
    dekripsi_nominal_rupiah,
};
use ata_core::harga_beli_wo::{ErrorHargaBeliWo, simpan_barang_dengan_harga_beli_wo};
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::kunci_server_lokal::{
    TabelKunciPublik, muat_trust_anchor, simpan_trust_anchor, terapkan_server_enc_key_tx,
};
use ata_core::otorisasi::terbitkan_tiket_tambah_barang;
use ata_core::perintah::{ProductCreateBody, ProductUnitDraft};
use ata_core::sesi::buat_hash_pin;
use ata_core::sinkron_turun::proto::{ChangeOperation, ServerEncKeyChange};
use ata_core::ui::{MesinKasir, PembuatId, SumberJam, UiError};
use ed25519_dalek::{Signer, SigningKey};

type HasilUji = Result<(), Box<dyn Error>>;

struct JamTetap;
impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ErrorJam> {
        Ok(1_767_225_600_000)
    }
    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        Ok(10_000)
    }
    fn tanggal_bisnis(&self) -> Result<u32, ErrorJam> {
        Ok(20270101)
    }
}

struct IdUrut(Mutex<u8>);
impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ErrorUuid> {
        let mut g = self.0.lock().map_err(|_| ErrorUuid::KunciRusak)?;
        *g = g.wrapping_add(1);
        Ok([*g; 16])
    }
}

const TENANT_ID: [u8; 16] = [0x11; 16];
const DEVICE_ID: [u8; 16] = [0x22; 16];
const STORE_ID: [u8; 16] = [0x33; 16];
const OWNER_ID: [u8; 16] = [0xA1; 16];
const PIN_OWNER: &str = "123456";
const NOMINAL_RAHASIA: i64 = 14_789;

fn buat_mesin_owner() -> Result<MesinKasir, Box<dyn Error>> {
    let mesin = MesinKasir::buka_memori(
        &KunciDb::dari_bytes([0x55; 32]),
        Arc::new(JamTetap),
        Arc::new(IdUrut(Mutex::new(0x10))),
        1,
    )?;
    let hash_owner = buat_hash_pin(PIN_OWNER)?;
    let genesis = [0u8; 32];
    let hasil_db: Result<(), String> = mesin.dengan_db(|db: &mut Database| -> Result<Result<(), String>, UiError> {
        if let Err(e) = db.conn().execute(
            "INSERT INTO device_state (one, tenant_id, device_id, store_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
             VALUES (1, ?1, ?2, ?3, 'TOKO1', 'HP1', 1, ?4, 1)",
            rusqlite::params![TENANT_ID.as_slice(), DEVICE_ID.as_slice(), STORE_ID.as_slice(), genesis.as_slice()],
        ) {
            return Ok(Err(format!("device_state: {e}")));
        }
        if let Err(e) = db.conn().execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash, active)
             VALUES (?1, 'Pemilik', 'owner', ?2, 1)",
            rusqlite::params![OWNER_ID.as_slice(), hash_owner],
        ) {
            return Ok(Err(format!("owner: {e}")));
        }
        Ok(Ok(()))
    })?;
    hasil_db.map_err(std::io::Error::other)?;
    let _ = mesin.dispatch(ata_core::ui::Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    Ok(mesin)
}

fn pasang_kunci_server_uji(db: &mut Database) -> Result<KunciPrivatServer, String> {
    let enc_key_id = [0x77; 16];
    let signing_key = SigningKey::from_bytes(&[0x42; 32]);
    let verify_key = signing_key.verifying_key().to_bytes();
    let (kunci_pub, kunci_priv) =
        KunciPrivatServer::buat_pasangan(enc_key_id).map_err(|e| format!("pasangan: {e}"))?;

    let alg = ALG_SUITE_X25519_MLKEM768_AES256GCM;
    let mut payload = Vec::new();
    payload.extend_from_slice(b"ata.server_enc_key.v2");
    payload.extend_from_slice(&TENANT_ID);
    payload.extend_from_slice(&enc_key_id);
    payload.extend_from_slice(&alg.to_le_bytes());
    payload.extend_from_slice(&kunci_pub.x25519_pub);
    let len_pub = u32::try_from(kunci_pub.mlkem768_pub.len()).map_err(|e| format!("len: {e}"))?;
    payload.extend_from_slice(&len_pub.to_le_bytes());
    payload.extend_from_slice(&kunci_pub.mlkem768_pub);
    let sig = signing_key.sign(&payload).to_bytes();

    let perubahan = ServerEncKeyChange {
        enc_key_id: enc_key_id.to_vec(),
        alg_suite: alg,
        x25519_pub: kunci_pub.x25519_pub.to_vec(),
        mlkem768_pub: kunci_pub.mlkem768_pub,
        signature_ed25519: sig.to_vec(),
    };

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| format!("tx: {e}"))?;
    simpan_trust_anchor(&tx, &TENANT_ID, &verify_key, 1000).map_err(|e| format!("anchor: {e}"))?;
    terapkan_server_enc_key_tx(
        &tx,
        ChangeOperation::ChangeOpUpsert,
        &perubahan,
        &TENANT_ID,
        TabelKunciPublik::Aktif,
    )
    .map_err(|e| format!("kunci aktif: {e}"))?;
    tx.commit().map_err(|e| format!("commit: {e}"))?;
    Ok(kunci_priv)
}

fn input_barang(cmd_id: [u8; 16], prod_id: [u8; 16], sku: &str) -> InputSimpanBarangBaru {
    InputSimpanBarangBaru {
        command_id: cmd_id,
        catalog_version: 1,
        body: ProductCreateBody {
            product_id: prod_id.to_vec(),
            sku: sku.to_owned(),
            name: "Minyak Goreng 1L".to_owned(),
            active: true,
            barcodes: vec!["8990001112223".to_owned()],
            ownership_kind: "milik_sendiri".to_owned(),
            primary_location: "Rak A".to_owned(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: Some(30),
            max_shrink_bps: None,
            min_stock_milli: 0,
            units: vec![ProductUnitDraft {
                unit_id: vec![0x88; 16],
                unit_name: "Botol".to_owned(),
                conversion_milli: 1_000,
                barcode: Some("8990001112223".to_owned()),
                sell_price_rp: Some(17_000),
                is_base: true,
                active: true,
                allow_fraction: false,
            }],
        },
    }
}

#[test]
fn tanpa_kunci_publik_server_ditolak_dan_db_bersih() -> HasilUji {
    let mesin = buat_mesin_owner()?;
    let pengguna = mesin.pengguna_login()?;
    let jam = mesin.jam();
    let req = input_barang([0x90; 16], [0x91; 16], "BRG-1");

    let hasil = mesin.dengan_db(|db| {
        let tiket =
            match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref()) {
                Ok(t) => t,
                Err(e) => return Ok(Err(ErrorHargaBeliWo::Otorisasi(e))),
            };
        Ok(simpan_barang_dengan_harga_beli_wo(
            db,
            tiket,
            jam.as_ref(),
            &req,
            Some(NOMINAL_RAHASIA),
        ))
    })?;
    let Err(err) = hasil else {
        return Err("wajib ditolak tanpa kunci server".into());
    };

    assert_eq!(err, ErrorHargaBeliWo::KunciServerBelumAda);
    let pesan_err = format!("{err} {err:?}");
    assert!(!pesan_err.contains(&NOMINAL_RAHASIA.to_string()));

    // Pastikan barang dan perintah tidak ikut tersimpan (rollback).
    let (jml_prod, jml_cmd) = mesin
        .dengan_db(|db| -> Result<Result<(i64, i64), String>, UiError> {
            let jp: i64 = match db
                .conn()
                .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0))
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("count product: {e}"))),
            };
            let jc: i64 = match db
                .conn()
                .query_row("SELECT COUNT(*) FROM command", [], |r| r.get(0))
            {
                Ok(v) => v,
                Err(e) => return Ok(Err(format!("count command: {e}"))),
            };
            Ok(Ok((jp, jc)))
        })?
        .map_err(std::io::Error::other)?;
    assert_eq!(jml_prod, 0);
    assert_eq!(jml_cmd, 0);
    Ok(())
}

#[test]
fn nominal_tidak_valid_ditolak_tanpa_bocor_nominal() -> HasilUji {
    let mesin = buat_mesin_owner()?;
    let pengguna = mesin.pengguna_login()?;
    let jam = mesin.jam();
    let req = input_barang([0x92; 16], [0x93; 16], "BRG-2");

    for buruk in [0, -500] {
        let hasil = mesin.dengan_db(|db| {
            let tiket =
                match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref())
                {
                    Ok(t) => t,
                    Err(e) => return Ok(Err(ErrorHargaBeliWo::Otorisasi(e))),
                };
            Ok(simpan_barang_dengan_harga_beli_wo(
                db,
                tiket,
                jam.as_ref(),
                &req,
                Some(buruk),
            ))
        })?;
        let Err(err) = hasil else {
            return Err("nominal <= 0 wajib ditolak".into());
        };
        assert_eq!(err, ErrorHargaBeliWo::NominalTidakValid);
    }
    Ok(())
}

#[test]
fn amplop_terenkripsi_tanpa_nominal_polos_immutable_dan_bisa_dibuka_server_4e1() -> HasilUji {
    let mesin = buat_mesin_owner()?;
    let pengguna = mesin.pengguna_login()?;
    let jam = mesin.jam();
    let cmd_id = [0x94; 16];
    let prod_id = [0x95; 16];
    let req = input_barang(cmd_id, prod_id, "BRG-3");

    let kunci_priv = mesin
        .dengan_db(|db| Ok(pasang_kunci_server_uji(db)))?
        .map_err(std::io::Error::other)?;

    let hasil = mesin.dengan_db(|db| {
        let tiket =
            match terbitkan_tiket_tambah_barang(db, pengguna.as_ref(), PIN_OWNER, jam.as_ref()) {
                Ok(t) => t,
                Err(e) => return Ok(Err(ErrorHargaBeliWo::Otorisasi(e))),
            };
        Ok(simpan_barang_dengan_harga_beli_wo(
            db,
            tiket,
            jam.as_ref(),
            &req,
            Some(NOMINAL_RAHASIA),
        ))
    })??;
    assert_eq!(hasil.product_id, prod_id);

    let cek: Result<(), String> = mesin.dengan_db(|db| -> Result<Result<(), String>, UiError> {
        let conn = db.conn();

        // 1. Nominal polos tidak boleh ada di antrean command.
        let payload_cmd: Vec<u8> = match conn.query_row("SELECT body FROM command LIMIT 1", [], |r| r.get(0)) {
            Ok(v) => v,
            Err(e) => return Ok(Err(format!("body command: {e}"))),
        };
        let le_bytes = NOMINAL_RAHASIA.to_le_bytes();
        let str_bytes = NOMINAL_RAHASIA.to_string();
        if payload_cmd.windows(le_bytes.len()).any(|w| w == le_bytes) {
            return Ok(Err("nominal polos i64 LE bocor di command".to_owned()));
        }
        if payload_cmd.windows(str_bytes.len()).any(|w| w == str_bytes.as_bytes()) {
            return Ok(Err("nominal polos teks bocor di command".to_owned()));
        }

        // 2. Baca amplop (simulasi server 4E.1) & cek nominal tidak polos di ciphertext.
        type BarisAmplop = (Vec<u8>, i64, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>);
        let row: BarisAmplop = match conn.query_row(
            "SELECT enc_key_id, alg_suite, x25519_ephemeral_pub, mlkem_ciphertext, nonce, ciphertext_and_tag
             FROM harga_beli_amplop_wo
             WHERE command_id = ?1 AND product_id = ?2 AND line_no = 1",
            rusqlite::params![cmd_id.as_slice(), prod_id.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        ) {
            Ok(v) => v,
            Err(e) => return Ok(Err(format!("baris amplop: {e}"))),
        };
        let (enc_key_id_v, alg_suite_i, eph_v, mlkem_ct, nonce_v, ct_tag) = row;

        if ct_tag.windows(le_bytes.len()).any(|w| w == le_bytes) {
            return Ok(Err("nominal polos bocor di ciphertext".to_owned()));
        }
        if ct_tag.windows(str_bytes.len()).any(|w| w == str_bytes.as_bytes()) {
            return Ok(Err("nominal polos teks bocor di ciphertext".to_owned()));
        }

        // 3. Simulasi dekripsi server 4E.1 memakai kunci privat sementara + KonteksAad yang sama.
        let Ok(enc_key_id) = <[u8; 16]>::try_from(enc_key_id_v) else {
            return Ok(Err("enc_key_id bukan 16 byte".to_owned()));
        };
        let Ok(alg_suite) = u32::try_from(alg_suite_i) else {
            return Ok(Err("alg_suite di luar rentang u32".to_owned()));
        };
        let Ok(x25519_ephemeral_pub) = <[u8; 32]>::try_from(eph_v) else {
            return Ok(Err("x25519_ephemeral_pub bukan 32 byte".to_owned()));
        };
        let Ok(nonce) = <[u8; 12]>::try_from(nonce_v) else {
            return Ok(Err("nonce bukan 12 byte".to_owned()));
        };
        let amplop = AmplopTerenkripsi {
            enc_key_id,
            alg_suite,
            x25519_ephemeral_pub,
            mlkem_ciphertext: mlkem_ct,
            nonce,
            ciphertext_and_tag: ct_tag,
        };
        let aad = KonteksAad {
            tenant_id: TENANT_ID,
            device_id: DEVICE_ID,
            command_id: cmd_id,
            enc_key_id,
            line_no: 1,
            product_id: prod_id,
        };
        let terbuka = match dekripsi_nominal_rupiah(&kunci_priv, &amplop, &aad) {
            Ok(v) => v,
            Err(e) => return Ok(Err(format!("dekripsi gagal: {e}"))),
        };
        if terbuka != NOMINAL_RAHASIA {
            return Ok(Err(format!("nominal tidak cocok: {terbuka}")));
        }

        // 4. UPDATE dan DELETE pada tabel amplop wajib ditolak trigger.
        let Err(err_upd) = conn.execute("UPDATE harga_beli_amplop_wo SET line_no = 2", []) else {
            return Ok(Err("UPDATE wajib ditolak".to_owned()));
        };
        if !err_upd.to_string().contains("immutable") {
            return Ok(Err(format!("pesan UPDATE tidak sesuai: {err_upd}")));
        }
        let Err(err_del) = conn.execute("DELETE FROM harga_beli_amplop_wo", []) else {
            return Ok(Err("DELETE wajib ditolak".to_owned()));
        };
        if !err_del.to_string().contains("immutable") {
            return Ok(Err(format!("pesan DELETE tidak sesuai: {err_del}")));
        }

        if let Err(e) = muat_trust_anchor(conn) {
            return Ok(Err(format!("baca anchor: {e}")));
        }
        Ok(Ok(()))
    })?;
    cek.map_err(std::io::Error::other)?;
    Ok(())
}

#[cfg(feature = "daftar-lokal")]
#[test]
fn kunci_uji_daftar_lokal_tidak_menimpa_trust_anchor_yang_sudah_ada() -> HasilUji {
    let mesin = buat_mesin_owner()?;
    let _ = mesin
        .dengan_db(|db| Ok(pasang_kunci_server_uji(db)))?
        .map_err(std::io::Error::other)?;
    let anchor_awal = mesin
        .dengan_db(|db| {
            Ok(muat_trust_anchor(db.conn()).map_err(|e| format!("baca anchor awal: {e}")))
        })?
        .map_err(std::io::Error::other)?;

    let tiket = ata_core::otorisasi::terbitkan_tiket_daftar_lokal();
    mesin.pasang_kunci_uji_daftar_lokal(tiket)?;

    let anchor_akhir = mesin
        .dengan_db(|db| {
            Ok(muat_trust_anchor(db.conn()).map_err(|e| format!("baca anchor akhir: {e}")))
        })?
        .map_err(std::io::Error::other)?;
    assert_eq!(anchor_awal, anchor_akhir);
    Ok(())
}
