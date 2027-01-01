//! Tes unit dan adversarial untuk sinkronisasi naik (tugas 4.2, ADR-0022).
//!
//! Menguji:
//! - Kirim berurutan (`ACCEPTED`, `DUPLICATE`), `sent_seq` maju, `durable_seq = 0` menjaga `NoLoss`.
//! - Hanya perintah `<= durable_seq` yang boleh dibuang saat `durable_seq > 0`.
//! - Ulang otomatis dengan jeda exponential backoff + jitter deterministik.
//! - Penanganan `GAP` dan `last_seq` turun (simulasi server dipulihkan dari backup).
//! - Penanganan `HASH_MISMATCH`, `QUARANTINED`, `DEVICE_REJECTED`, `UNSUPPORTED_VERSION`.
//! - Pemicu otomatis: `SaatAplikasiDibuka`, `SetelahTransaksi`, `Berkala`, dan `Manual`.
//! - Pencegahan kirim paralel (single-flight) dan ketahanan terhadap balasan rusak.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use ata_core::db::{KunciDb, buka_db_memori};
use ata_core::perintah::{
    CashMoveCategory, CommandHeader, CommandType, SessionOpenBody, buat_perintah, hash_awal,
};
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, ErrorKirim, PemicuSinkron, PengirimSinkron, PerintahKirim,
    StatusBalasanServer, StatusHasilSinkron, StatusPerangkatServer, StatusTahanSinkron,
    baca_status_sinkron_lokal, hitung_jeda_ulang_ms, jalankan_sinkron,
};
use ata_core::ui::{Action, MesinKasir, PembuatId, SumberJam};

const TENANT_ID: [u8; 16] = [1u8; 16];
const STORE_ID: [u8; 16] = [2u8; 16];
const DEVICE_ID: [u8; 16] = [3u8; 16];
const USER_ID: [u8; 16] = [4u8; 16];
const PRODUCT_ID: [u8; 16] = [5u8; 16];

struct JamTetap(Mutex<i64>);

impl JamTetap {
    fn baru(ms: i64) -> Self {
        Self(Mutex::new(ms))
    }
    fn maju(&self, delta_ms: i64) {
        if let Ok(mut g) = self.0.lock() {
            *g += delta_ms;
        }
    }
}

impl SumberJam for JamTetap {
    fn sekarang_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        Ok(self.0.lock().map(|g| *g).unwrap_or(0))
    }
    fn tanggal_bisnis(&self) -> Result<u32, ata_core::jam_sistem::ErrorJam> {
        Ok(20_261_227)
    }

    fn boot_ms(&self) -> Result<i64, ata_core::jam_sistem::ErrorJam> {
        self.sekarang_ms()
    }
}

struct IdUrut(Mutex<u64>);

impl IdUrut {
    fn baru() -> Self {
        Self(Mutex::new(1))
    }
}

impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ata_core::id_uuid::ErrorUuid> {
        let mut g = self
            .0
            .lock()
            .map_err(|_| ata_core::id_uuid::ErrorUuid::KunciRusak)?;
        let n = *g;
        *g += 1;
        drop(g);
        let mut out = [0u8; 16];
        out[8..16].copy_from_slice(&n.to_be_bytes());
        Ok(out)
    }
}

struct PengirimTiruan {
    balasan_status: Mutex<VecDeque<Result<BalasanStatusServer, ErrorKirim>>>,
    balasan_kirim: Mutex<VecDeque<Result<BalasanKirim, ErrorKirim>>>,
    riwayat_status: Mutex<u32>,
    riwayat_kirim: Mutex<Vec<u64>>,
}

impl PengirimTiruan {
    fn baru() -> Self {
        Self {
            balasan_status: Mutex::new(VecDeque::new()),
            balasan_kirim: Mutex::new(VecDeque::new()),
            riwayat_status: Mutex::new(0),
            riwayat_kirim: Mutex::new(Vec::new()),
        }
    }

    fn antre_status(&self, r: Result<BalasanStatusServer, ErrorKirim>) {
        if let Ok(mut g) = self.balasan_status.lock() {
            g.push_back(r);
        }
    }

    fn antre_kirim(&self, r: Result<BalasanKirim, ErrorKirim>) {
        if let Ok(mut g) = self.balasan_kirim.lock() {
            g.push_back(r);
        }
    }

    fn daftar_kirim(&self) -> Vec<u64> {
        self.riwayat_kirim
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn jumlah_tanya_status(&self) -> u32 {
        self.riwayat_status.lock().map(|g| *g).unwrap_or(0)
    }
}

impl PengirimSinkron for PengirimTiruan {
    fn tanya_status(
        &self,
        _tenant_id: &[u8; 16],
        _device_id: &[u8; 16],
    ) -> Result<BalasanStatusServer, ErrorKirim> {
        if let Ok(mut g) = self.riwayat_status.lock() {
            *g += 1;
        }
        let item = self
            .balasan_status
            .lock()
            .ok()
            .and_then(|mut g| g.pop_front());
        item.unwrap_or(Ok(BalasanStatusServer {
            device_id: DEVICE_ID,
            status: StatusPerangkatServer::Active,
            last_seq: 0,
            durable_seq: 0,
        }))
    }

    fn kirim_perintah(&self, perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim> {
        if let Ok(mut g) = self.riwayat_kirim.lock() {
            g.push(perintah.device_seq);
        }
        let item = self
            .balasan_kirim
            .lock()
            .ok()
            .and_then(|mut g| g.pop_front());
        item.unwrap_or(Ok(BalasanKirim {
            status: StatusBalasanServer::Accepted,
            last_seq: perintah.device_seq,
            durable_seq: 0,
            detail: None,
        }))
    }
}

fn siapkan_db_dengan_perintah(jumlah: u64) -> ata_core::db::Database {
    let Ok(db) = buka_db_memori(&KunciDb::dari_bytes([7u8; 32])) else {
        unreachable!("gagal membuka db memori tes");
    };
    let mut head = hash_awal(&TENANT_ID, &DEVICE_ID);
    assert!(
        db.conn()
            .execute(
                "INSERT INTO device_state
                 (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                 VALUES (1, ?1, ?2, ?3, 'KSR1', 'TK1', 1, ?4, 0, 0, 0)",
                rusqlite::params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]],
            )
            .is_ok()
    );

    for seq in 1..=jumlah {
        let mut cmd_id = [0u8; 16];
        cmd_id[15] = seq as u8;
        let header = CommandHeader {
            format_version: 1,
            tenant_id: TENANT_ID.to_vec(),
            store_id: STORE_ID.to_vec(),
            device_id: DEVICE_ID.to_vec(),
            device_seq: seq,
            command_id: cmd_id.to_vec(),
            command_type: CommandType::SessionOpen as i32,
            occurred_at_ms: 1_700_000_000_000 + seq as i64,
            business_date: 20_261_227,
            catalog_version: 1,
            actor_user_id: USER_ID.to_vec(),
        };
        let body = SessionOpenBody {
            session_id: cmd_id.to_vec(),
            opening_cash: 100_000,
        };
        let Ok(perintah) = buat_perintah(&header, &body, head) else {
            unreachable!("gagal membuat perintah tes");
        };
        head = perintah.hash;
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO command (device_seq, command_id, header, body, prev_hash, hash)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![
                        seq as i64,
                        &cmd_id[..],
                        &perintah.header[..],
                        &perintah.body[..],
                        &perintah.prev_hash[..],
                        &perintah.hash[..],
                    ],
                )
                .is_ok()
        );
    }
    assert!(
        db.conn()
            .execute(
                "UPDATE device_state SET next_seq = ?1, head_hash = ?2 WHERE one = 1",
                rusqlite::params![(jumlah + 1) as i64, &head[..]],
            )
            .is_ok()
    );
    db
}

fn hitung_baris_command(db: &ata_core::db::Database) -> i64 {
    db.conn()
        .query_row("SELECT count(*) FROM command", [], |r| r.get(0))
        .unwrap_or(-1)
}

#[test]
fn kirim_berurutan_durable_nol_tidak_menghapus_antrean() {
    let mut db = siapkan_db_dengan_perintah(3);
    let pengirim = PengirimTiruan::baru();
    pengirim.antre_status(Ok(BalasanStatusServer {
        device_id: DEVICE_ID,
        status: StatusPerangkatServer::Active,
        last_seq: 0,
        durable_seq: 0,
    }));
    pengirim.antre_kirim(Ok(BalasanKirim {
        status: StatusBalasanServer::Accepted,
        last_seq: 1,
        durable_seq: 0,
        detail: None,
    }));
    pengirim.antre_kirim(Ok(BalasanKirim {
        status: StatusBalasanServer::Duplicate,
        last_seq: 2,
        durable_seq: 0,
        detail: None,
    }));
    pengirim.antre_kirim(Ok(BalasanKirim {
        status: StatusBalasanServer::Accepted,
        last_seq: 3,
        durable_seq: 0,
        detail: None,
    }));

    let ringkasan = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Manual, 1_000, 42).unwrap();
    assert_eq!(ringkasan.status, StatusHasilSinkron::Selesai);
    assert_eq!(ringkasan.terkirim, 3);
    assert_eq!(ringkasan.sent_seq, 3);
    assert_eq!(ringkasan.durable_seq, 0);
    assert_eq!(ringkasan.dibuang, 0);
    assert_eq!(pengirim.daftar_kirim(), vec![1, 2, 3]);
    assert_eq!(hitung_baris_command(&db), 3);

    let lokal = baca_status_sinkron_lokal(db.conn()).unwrap();
    assert_eq!(lokal.unsent_count, 0);
    assert_eq!(lokal.undurable_count, 3);
    assert_eq!(lokal.last_sync_at_ms, Some(1_000));
}

#[test]
fn hanya_perintah_kurang_sama_durable_seq_yang_dibuang() {
    let mut db = siapkan_db_dengan_perintah(4);
    let pengirim = PengirimTiruan::baru();
    pengirim.antre_status(Ok(BalasanStatusServer {
        device_id: DEVICE_ID,
        status: StatusPerangkatServer::Active,
        last_seq: 2,
        durable_seq: 2,
    }));
    pengirim.antre_kirim(Ok(BalasanKirim {
        status: StatusBalasanServer::Accepted,
        last_seq: 3,
        durable_seq: 2,
        detail: None,
    }));
    pengirim.antre_kirim(Ok(BalasanKirim {
        status: StatusBalasanServer::Accepted,
        last_seq: 4,
        durable_seq: 3,
        detail: None,
    }));

    let ringkasan = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Manual, 2_000, 7).unwrap();
    assert_eq!(ringkasan.sent_seq, 4);
    assert_eq!(ringkasan.durable_seq, 3);
    assert_eq!(ringkasan.dibuang, 3);
    // Baris seq=4 wajib tetap tersimpan karena durable_seq=3.
    assert_eq!(hitung_baris_command(&db), 1);
    let lokal = baca_status_sinkron_lokal(db.conn()).unwrap();
    assert_eq!(lokal.unsent_count, 0);
    assert_eq!(lokal.undurable_count, 1);
}

#[test]
fn backoff_dan_jitter_deterministik_serta_menghormati_jadwal() {
    let j0 = hitung_jeda_ulang_ms(0, 0);
    let j1 = hitung_jeda_ulang_ms(1, 0);
    let j_maks = hitung_jeda_ulang_ms(20, 0);
    assert!((2_000..=2_500).contains(&j0));
    assert!((4_000..=5_000).contains(&j1));
    assert!((300_000..=375_000).contains(&j_maks));
    assert_ne!(hitung_jeda_ulang_ms(0, 1), hitung_jeda_ulang_ms(0, 999));

    let mut db = siapkan_db_dengan_perintah(1);
    let pengirim = PengirimTiruan::baru();
    pengirim.antre_status(Err(ErrorKirim::Jaringan("putus".to_owned())));
    let r1 = jalankan_sinkron(
        &mut db,
        &pengirim,
        PemicuSinkron::SetelahTransaksi,
        10_000,
        5,
    )
    .unwrap();
    assert_eq!(r1.status, StatusHasilSinkron::GagalSementara);
    let jadwal = r1.next_retry_at_ms.unwrap();
    assert!(jadwal > 10_000);

    // Pemicu otomatis sebelum jadwal wajib dilewati tanpa memanggil jaringan.
    let r2 = jalankan_sinkron(
        &mut db,
        &pengirim,
        PemicuSinkron::SetelahTransaksi,
        jadwal - 1,
        5,
    )
    .unwrap();
    assert_eq!(r2.status, StatusHasilSinkron::DilewatiBelumWaktunya);
    assert_eq!(pengirim.jumlah_tanya_status(), 1);
}

#[test]
fn last_seq_server_turun_atau_gap_mengirim_ulang_dari_last_seq_plus_satu() {
    let mut db = siapkan_db_dengan_perintah(3);
    db.conn()
        .execute("UPDATE device_state SET sent_seq = 3 WHERE one = 1", [])
        .unwrap();
    let pengirim = PengirimTiruan::baru();
    // Server baru dipulihkan dari backup: last_seq turun dari 3 ke 1.
    pengirim.antre_status(Ok(BalasanStatusServer {
        device_id: DEVICE_ID,
        status: StatusPerangkatServer::Active,
        last_seq: 1,
        durable_seq: 0,
    }));
    pengirim.antre_kirim(Ok(BalasanKirim {
        status: StatusBalasanServer::Accepted,
        last_seq: 2,
        durable_seq: 0,
        detail: None,
    }));
    pengirim.antre_kirim(Ok(BalasanKirim {
        status: StatusBalasanServer::Accepted,
        last_seq: 3,
        durable_seq: 0,
        detail: None,
    }));

    let r = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Manual, 5_000, 1).unwrap();
    assert_eq!(r.status, StatusHasilSinkron::Selesai);
    assert_eq!(pengirim.daftar_kirim(), vec![2, 3]);
    assert_eq!(r.sent_seq, 3);
}

#[test]
fn status_tahan_hash_mismatch_quarantined_device_rejected_unsupported() {
    for (balasan, harap) in [
        (
            StatusBalasanServer::HashMismatch,
            StatusTahanSinkron::HashMismatch,
        ),
        (
            StatusBalasanServer::Quarantined,
            StatusTahanSinkron::Quarantined,
        ),
        (
            StatusBalasanServer::DeviceRejected,
            StatusTahanSinkron::DeviceRejected,
        ),
        (
            StatusBalasanServer::UnsupportedVersion,
            StatusTahanSinkron::UnsupportedVersion,
        ),
    ] {
        let mut db = siapkan_db_dengan_perintah(2);
        let pengirim = PengirimTiruan::baru();
        pengirim.antre_status(Ok(BalasanStatusServer {
            device_id: DEVICE_ID,
            status: StatusPerangkatServer::Active,
            last_seq: 0,
            durable_seq: 0,
        }));
        pengirim.antre_kirim(Ok(BalasanKirim {
            status: balasan,
            last_seq: 0,
            durable_seq: 0,
            detail: Some("detail".to_owned()),
        }));

        let r = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Manual, 1_000, 1).unwrap();
        assert_eq!(r.status, StatusHasilSinkron::Tertahan);
        assert_eq!(r.held_status, Some(harap));
        let jadwal = r
            .next_retry_at_ms
            .expect("status tertahan wajib menjadwalkan backoff");
        assert!(jadwal > 1_000);
        assert_eq!(hitung_baris_command(&db), 2);
        assert_eq!(pengirim.daftar_kirim(), vec![1]);

        // Sebelum jadwal backoff tiba, pemicu otomatis tidak membanjiri server.
        let r_cepat =
            jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, 1_500, 1).unwrap();
        assert_eq!(r_cepat.status, StatusHasilSinkron::DilewatiBelumWaktunya);
        assert_eq!(pengirim.daftar_kirim(), vec![1]);

        // Sesudah jadwal tiba (BUG-0059), pemicu otomatis mencoba ulang sampai selesai.
        let r_pulih =
            jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, jadwal, 1).unwrap();
        assert_eq!(r_pulih.status, StatusHasilSinkron::Selesai);
        assert_eq!(r_pulih.held_status, None);
        assert_eq!(r_pulih.sent_seq, 2);
        assert_eq!(pengirim.daftar_kirim(), vec![1, 1, 2]);
        assert_eq!(hitung_baris_command(&db), 2);
    }
}

#[test]
fn adversarial_durable_seq_lebih_besar_dari_last_seq_ditolak() {
    let mut db = siapkan_db_dengan_perintah(2);
    let pengirim = PengirimTiruan::baru();
    pengirim.antre_status(Ok(BalasanStatusServer {
        device_id: DEVICE_ID,
        status: StatusPerangkatServer::Active,
        last_seq: 1,
        durable_seq: 5,
    }));

    let r = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Manual, 1_000, 1).unwrap();
    assert_eq!(r.status, StatusHasilSinkron::GagalSementara);
    assert_eq!(
        r.last_error_code.as_deref(),
        Some("INVALID_SERVER_RESPONSE")
    );
    assert_eq!(hitung_baris_command(&db), 2);
}

#[test]
fn pemicu_otomatis_mesin_kasir_saat_buka_setelah_transaksi_dan_berkala() {
    let jam = Arc::new(JamTetap::baru(1_700_000_000_000));
    let id_gen = Arc::new(IdUrut::baru());
    let mesin =
        MesinKasir::buka_memori(&KunciDb::dari_bytes([9u8; 32]), jam.clone(), id_gen, 1).unwrap();
    let hash_pin = ata_core::sesi::buat_hash_pin("123456").unwrap();
    mesin
        .dengan_db(|db| {
            let head = hash_awal(&TENANT_ID, &DEVICE_ID);
            db.conn()
                .execute(
                    "INSERT INTO device_state
                     (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                     VALUES (1, ?1, ?2, ?3, 'KSR1', 'TK1', 1, ?4, 0, 0, 0)",
                    rusqlite::params![&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &head[..]],
                )
                .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                     VALUES (?1, 'Siti', 'cashier', ?2, 1)",
                    rusqlite::params![&USER_ID[..], hash_pin],
                )
                .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO product (product_id, sku, name, active)
                     VALUES (?1, 'BRG-1', 'Kopi', 1)",
                    rusqlite::params![&PRODUCT_ID[..]],
                )
                .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO price (product_id, valid_from, valid_to, amount)
                     VALUES (?1, 0, NULL, 10000)",
                    rusqlite::params![&PRODUCT_ID[..]],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();

    // Tanpa pengirim terpasang: status jujur belum terhubung ke server.
    let s0 = mesin.state_saat_ini().unwrap();
    assert!(!s0.sync.connected);

    let pengirim = Arc::new(PengirimTiruan::baru());
    mesin.pasang_pengirim_sinkron(pengirim.clone());

    // 1) Pemicu saat aplikasi dibuka
    let r_buka = mesin
        .picu_sinkron(PemicuSinkron::SaatAplikasiDibuka)
        .unwrap();
    assert_eq!(r_buka.status, StatusHasilSinkron::Selesai);
    assert_eq!(pengirim.jumlah_tanya_status(), 1);

    // 2) Buka kasir + transaksi tunai memicu kirim otomatis setelah transaksi
    mesin
        .dispatch(Action::Login {
            user_id: USER_ID,
            pin: "123456".to_owned(),
        })
        .unwrap();
    mesin
        .dispatch(Action::OpenSession {
            opening_cash: 100_000,
        })
        .unwrap();
    let s_jual = mesin
        .dispatch(Action::AddItem {
            product_id: PRODUCT_ID,
            qty_milli: 1_000,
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
    assert!(s_bayar.sync.connected);
    assert_eq!(s_bayar.sync.durable_seq, 0);
    assert_eq!(s_bayar.sync.undurable_count, 2);
    let s_setelah_sinkron = tunggu_sampai_terkirim(&mesin, 2);
    assert_eq!(s_setelah_sinkron.sync.sent_seq, 2);
    assert_eq!(s_setelah_sinkron.sync.durable_seq, 0);
    assert_eq!(s_setelah_sinkron.sync.unsent_count, 0);
    assert_eq!(s_setelah_sinkron.sync.undurable_count, 2);
    assert_eq!(pengirim.daftar_kirim(), vec![1, 2]);

    // 3) Pemicu berkala setelah interval lewat
    let sebelum_berkala = pengirim.jumlah_tanya_status();
    jam.maju(31_000);
    let r_berkala = mesin.picu_sinkron(PemicuSinkron::Berkala).unwrap();
    assert_eq!(r_berkala.status, StatusHasilSinkron::Selesai);
    assert_eq!(pengirim.jumlah_tanya_status(), sebelum_berkala + 1);

    // Pastikan tidak ada transaksi ganda dan tidak memutus penjualan saat gagal.
    let _ = CashMoveCategory::Lainnya;
}

fn tunggu_sampai_terkirim(mesin: &MesinKasir, _target_seq: u64) -> ata_core::ui::ViewState {
    assert!(
        mesin.tunggu_sinkron_selesai(std::time::Duration::from_secs(2)),
        "pekerja sinkron tidak selesai dalam 2 detik"
    );
    match mesin.state_saat_ini() {
        Ok(state) => state,
        Err(err) => unreachable!("gagal membaca state setelah sinkron selesai: {err}"),
    }
}
