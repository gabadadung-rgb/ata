//! Tes pembuktian dan regresi untuk BUG-0059:
//! Antrean berstatus tertahan (`Quarantined`, `DeviceRejected`, `HashMismatch`,
//! `UnsupportedVersion`) wajib dicoba ulang otomatis dengan jeda eksponensial
//! berbatas atas dan saat aplikasi dibuka, tanpa tombol manual dan tanpa
//! menghapus penjualan lokal.

use std::collections::VecDeque;
use std::sync::Mutex;

use ata_core::db::{KunciDb, buka_db_memori};
use ata_core::perintah::{CommandHeader, CommandType, SessionOpenBody, buat_perintah, hash_awal};
use ata_core::sinkron_naik::{
    BalasanKirim, BalasanStatusServer, ErrorKirim, PemicuSinkron, PengirimSinkron, PerintahKirim,
    StatusBalasanServer, StatusHasilSinkron, StatusPerangkatServer, StatusTahanSinkron,
    baca_status_sinkron_lokal, jalankan_sinkron,
};

const TENANT_ID: [u8; 16] = [1u8; 16];
const STORE_ID: [u8; 16] = [2u8; 16];
const DEVICE_ID: [u8; 16] = [3u8; 16];
const USER_ID: [u8; 16] = [4u8; 16];
const JEDA_MAKS_DENGAN_JITTER_MS: i64 = 375_000;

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
    let Ok(db) = buka_db_memori(&KunciDb::dari_bytes([9u8; 32])) else {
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
                        &perintah.header,
                        &perintah.body,
                        &perintah.prev_hash[..],
                        &perintah.hash[..],
                    ],
                )
                .is_ok()
        );
    }
    db
}

fn hitung_baris_command(db: &ata_core::db::Database) -> i64 {
    db.conn()
        .query_row("SELECT COUNT(*) FROM command", [], |r| r.get(0))
        .unwrap_or(-1)
}

#[test]
fn bug_0059_antrean_tertahan_jalan_sendiri_setelah_server_diperbaiki() {
    for (balasan_tahan, harap_tahan) in [
        (
            StatusBalasanServer::Quarantined,
            StatusTahanSinkron::Quarantined,
        ),
        (
            StatusBalasanServer::DeviceRejected,
            StatusTahanSinkron::DeviceRejected,
        ),
        (
            StatusBalasanServer::HashMismatch,
            StatusTahanSinkron::HashMismatch,
        ),
        (
            StatusBalasanServer::UnsupportedVersion,
            StatusTahanSinkron::UnsupportedVersion,
        ),
    ] {
        let mut db = siapkan_db_dengan_perintah(2);
        let pengirim = PengirimTiruan::baru();
        pengirim.antre_kirim(Ok(BalasanKirim {
            status: balasan_tahan,
            last_seq: 0,
            durable_seq: 0,
            detail: Some("gangguan server sementara".to_owned()),
        }));

        // 1) Percobaan pertama tertahan dan menjadwalkan backoff.
        let r1 = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, 1_000, 7).unwrap();
        assert_eq!(r1.status, StatusHasilSinkron::Tertahan);
        assert_eq!(r1.held_status, Some(harap_tahan));
        let jadwal = r1
            .next_retry_at_ms
            .expect("status tertahan wajib menjadwalkan next_retry_at_ms");
        assert!(jadwal > 1_000);
        assert!(jadwal - 1_000 <= JEDA_MAKS_DENGAN_JITTER_MS);
        assert_eq!(hitung_baris_command(&db), 2);
        assert_eq!(pengirim.daftar_kirim(), vec![1]);

        // 2) Sebelum jadwal tiba, pemicu Berkala tidak membanjiri server.
        let r_cepat =
            jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, 1_500, 7).unwrap();
        assert_eq!(r_cepat.status, StatusHasilSinkron::DilewatiBelumWaktunya);
        assert_eq!(pengirim.daftar_kirim(), vec![1]);

        // 3) Setelah server diperbaiki dan waktu jadwal tiba, pemicu Berkala
        //    mengirim ulang otomatis sampai seluruh antrean selesai.
        let r_pulih =
            jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, jadwal, 7).unwrap();
        assert_eq!(r_pulih.status, StatusHasilSinkron::Selesai);
        assert_eq!(r_pulih.held_status, None);
        assert_eq!(r_pulih.sent_seq, 2);
        assert_eq!(r_pulih.terkirim, 2);
        assert_eq!(pengirim.daftar_kirim(), vec![1, 1, 2]);
        // Penjualan tidak boleh terhapus selama durable_seq == 0.
        assert_eq!(hitung_baris_command(&db), 2);
    }
}

#[test]
fn bug_0059_jeda_backoff_makin_panjang_dan_saat_aplikasi_dibuka_langsung_coba() {
    let mut db = siapkan_db_dengan_perintah(2);
    let pengirim = PengirimTiruan::baru();
    let mut waktu = 1_000_i64;
    let mut jeda_sebelumnya = 0_i64;

    // 3x penolakan Quarantined berturut-turut: jeda harus makin panjang (tidak reset ke 2s).
    for i in 0..3 {
        pengirim.antre_kirim(Ok(BalasanKirim {
            status: StatusBalasanServer::Quarantined,
            last_seq: 0,
            durable_seq: 0,
            detail: Some("FK_PRODUCT_NOT_FOUND".to_owned()),
        }));
        let r = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, waktu, 42).unwrap();
        assert_eq!(r.status, StatusHasilSinkron::Tertahan);
        let jadwal = r.next_retry_at_ms.expect("wajib ada jadwal backoff");
        let jeda = jadwal - waktu;
        assert!(jeda <= JEDA_MAKS_DENGAN_JITTER_MS);
        if i > 0 {
            assert!(
                jeda > jeda_sebelumnya,
                "jeda ke-{i} ({jeda}ms) harus lebih panjang dari sebelumnya ({jeda_sebelumnya}ms)"
            );
        }
        jeda_sebelumnya = jeda;
        waktu = jadwal;
    }

    // Saat aplikasi dibuka ulang, boleh langsung mencoba melewati jeda backoff.
    let status_lokal = baca_status_sinkron_lokal(db.conn()).unwrap();
    assert_eq!(
        status_lokal.held_status,
        Some(StatusTahanSinkron::Quarantined)
    );
    let r_buka = jalankan_sinkron(
        &mut db,
        &pengirim,
        PemicuSinkron::SaatAplikasiDibuka,
        waktu - jeda_sebelumnya + 100,
        42,
    )
    .unwrap();
    assert_eq!(r_buka.status, StatusHasilSinkron::Selesai);
    assert_eq!(r_buka.held_status, None);
    assert_eq!(r_buka.sent_seq, 2);
    assert_eq!(hitung_baris_command(&db), 2);
}

#[test]
fn bug_0059_device_rejected_dari_tanya_status_pulih_otomatis_tanpa_banjiri() {
    let mut db = siapkan_db_dengan_perintah(1);
    let pengirim = PengirimTiruan::baru();
    pengirim.antre_status(Ok(BalasanStatusServer {
        device_id: DEVICE_ID,
        status: StatusPerangkatServer::Revoked,
        last_seq: 0,
        durable_seq: 0,
    }));

    let r1 = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, 1_000, 99).unwrap();
    assert_eq!(r1.status, StatusHasilSinkron::Tertahan);
    assert_eq!(r1.held_status, Some(StatusTahanSinkron::DeviceRejected));
    let jadwal = r1.next_retry_at_ms.expect("wajib menjadwalkan backoff");
    assert_eq!(pengirim.jumlah_tanya_status(), 1);

    // Sebelum waktunya -> tidak memanggil server lagi.
    let r_cepat = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, 1_100, 99).unwrap();
    assert_eq!(r_cepat.status, StatusHasilSinkron::DilewatiBelumWaktunya);
    assert_eq!(pengirim.jumlah_tanya_status(), 1);

    // Setelah perangkat dipulihkan jadi Active di server dan jadwal tiba -> jalan sendiri.
    let r_pulih = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, jadwal, 99).unwrap();
    assert_eq!(r_pulih.status, StatusHasilSinkron::Selesai);
    assert_eq!(r_pulih.held_status, None);
    assert_eq!(r_pulih.sent_seq, 1);
    assert_eq!(hitung_baris_command(&db), 1);
}

#[test]
fn bug_0059_device_rejected_antrean_kosong_dibersihkan_saat_aktif_lagi() {
    // Kasus 1: antrean kosong (0 perintah), perangkat sempat ditolak, lalu diaktifkan lagi.
    let mut db = siapkan_db_dengan_perintah(0);
    let pengirim = PengirimTiruan::baru();
    pengirim.antre_status(Ok(BalasanStatusServer {
        device_id: DEVICE_ID,
        status: StatusPerangkatServer::Revoked,
        last_seq: 0,
        durable_seq: 0,
    }));

    let r1 = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, 1_000, 11).unwrap();
    assert_eq!(r1.status, StatusHasilSinkron::Tertahan);
    assert_eq!(r1.held_status, Some(StatusTahanSinkron::DeviceRejected));
    let jadwal = r1.next_retry_at_ms.expect("wajib ada jadwal backoff");

    // Perangkat kembali Active; tidak ada perintah tersisa (batch kosong).
    let r2 = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, jadwal, 11).unwrap();
    assert_eq!(r2.status, StatusHasilSinkron::Selesai);
    assert_eq!(r2.held_status, None);
    assert!(pengirim.daftar_kirim().is_empty());

    let lokal = baca_status_sinkron_lokal(db.conn()).unwrap();
    assert_eq!(lokal.held_status, None);
    assert_eq!(lokal.last_error_code, None);
    assert_eq!(lokal.retry_count, 0);
    assert_eq!(lokal.next_retry_at_ms, None);
}

#[test]
fn bug_0059_perintah_tertahan_dilewati_server_batch_kosong_bersihkan_tanda() {
    // Kasus 2: perintah ke-1 sempat Quarantined, lalu dilewati di server (last_seq = 1)
    // sehingga tidak ada lagi yang perlu dikirim (batch kosong).
    let mut db = siapkan_db_dengan_perintah(1);
    let pengirim = PengirimTiruan::baru();
    pengirim.antre_kirim(Ok(BalasanKirim {
        status: StatusBalasanServer::Quarantined,
        last_seq: 0,
        durable_seq: 0,
        detail: Some("FK_PRODUCT_NOT_FOUND".to_owned()),
    }));

    let r1 = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, 1_000, 22).unwrap();
    assert_eq!(r1.status, StatusHasilSinkron::Tertahan);
    assert_eq!(r1.held_status, Some(StatusTahanSinkron::Quarantined));
    let jadwal = r1.next_retry_at_ms.expect("wajib ada jadwal backoff");

    // Server sudah melewati perintah ke-1 (tombstone), sehingga last_seq server == 1.
    pengirim.antre_status(Ok(BalasanStatusServer {
        device_id: DEVICE_ID,
        status: StatusPerangkatServer::Active,
        last_seq: 1,
        durable_seq: 0,
    }));
    // Pastikan sent_seq lokal juga sudah 1 agar batch yang dibaca benar-benar kosong.
    db.conn()
        .execute("UPDATE device_state SET sent_seq = 1 WHERE one = 1", [])
        .unwrap();

    let r2 = jalankan_sinkron(&mut db, &pengirim, PemicuSinkron::Berkala, jadwal, 22).unwrap();
    assert_eq!(r2.status, StatusHasilSinkron::Selesai);
    assert_eq!(r2.held_status, None);
    assert_eq!(pengirim.daftar_kirim(), vec![1]);

    let lokal = baca_status_sinkron_lokal(db.conn()).unwrap();
    assert_eq!(lokal.held_status, None);
    assert_eq!(lokal.last_error_code, None);
    assert_eq!(lokal.retry_count, 0);
    assert_eq!(lokal.next_retry_at_ms, None);
    // Penjualan lokal tetap aman karena durable_seq == 0.
    assert_eq!(hitung_baris_command(&db), 1);
}
