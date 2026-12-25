//! Tes ketahanan mati mendadak (`SIGKILL`) saat menyimpan transaksi `PayCash`.
//!
//! Mengikuti `docs/Rancangan_Ata_revisi.md` bagian 3 (`< 2 detik`), bagian 14.1
//! (`PRAGMA quick_check`), bagian 17.1–17.2, `docs/Rancangan_Ata_teknis.md` bagian 3,
//! serta keputusan pemilik di `docs/adr/ADR-0006-tes-mati-mendadak.md` (A1, B1, C1, D1).

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ata_core::db::{Database, KunciDb, buka_db};
use ata_core::penjualan::{
    InputBayarTunai, InputBuatKeranjang, InputTambahBarang, bayar_tunai, buat_keranjang,
    tambah_barang,
};
use ata_core::perintah::{
    CommandHeader, CommandType, PANJANG_HASH, PANJANG_ID, PerintahTersandi, hash_awal,
    verifikasi_rantai,
};
use ata_core::sesi::{InputBukaKasir, buat_hash_pin, buka_kasir};
use prost::Message;
use tempfile::tempdir;

const ENV_WORKER: &str = "ATA_CRASH_WORKER";
const ENV_DB: &str = "ATA_CRASH_DB";
const ENV_ITER_IDX: &str = "ATA_CRASH_ITER_IDX";
const ENV_ITER: &str = "ATA_CRASH_ITER";

/// Jumlah iterasi bawaan untuk PR dan `./gate.sh penuh` (keputusan A1).
const ITERASI_BAWAAN: usize = 30;

/// Database dirotasi tiap 50 iterasi agar rantai tetap realistis panjang namun
/// waktu verifikasi penuh tiap iterasi (keputusan C1) tetap terkendali saat 1.000 kali.
const ITERASI_PER_DB: usize = 50;

/// Batas waktu buka ulang sesuai `docs/Rancangan_Ata_revisi.md` bagian 3 (keputusan D1).
const BATAS_BUKA_ULANG: Duration = Duration::from_secs(2);

const TENANT_ID: [u8; PANJANG_ID] = [0x11; PANJANG_ID];
const STORE_ID: [u8; PANJANG_ID] = [0x22; PANJANG_ID];
const DEVICE_ID: [u8; PANJANG_ID] = [0x33; PANJANG_ID];
const USER_ID: [u8; PANJANG_ID] = [0x44; PANJANG_ID];
const SESSION_ID: [u8; PANJANG_ID] = [0x55; PANJANG_ID];
const PRODUCT_1_ID: [u8; PANJANG_ID] = [0x61; PANJANG_ID];
const PRODUCT_2_ID: [u8; PANJANG_ID] = [0x62; PANJANG_ID];

const BUSINESS_DATE: u32 = 20261225;
const WAKTU_DASAR_MS: i64 = 1_766_620_800_000;
const STOK_AWAL_MILLI: i64 = 10_000_000; // 10.000 unit
const QTY_P1_MILLI: i64 = 1_000; // 1 x 10.000 = 10.000
const QTY_P2_MILLI: i64 = 1_500; // 1,5 x 3.333 = 5.000 (setengah ke atas)
const TOTAL_STRUK: i64 = 15_000;
const BAYAR_STRUK: i64 = 20_000;
const KEMBALIAN_STRUK: i64 = 5_000;

fn kunci_uji() -> KunciDb {
    KunciDb::dari_bytes([0x5A; 32])
}

/// Membentuk ID unik 16 byte deterministik dari kategori, indeks iterasi, dan penghitung.
fn id_unik(jenis: u8, iter_idx: u64, counter: u64) -> [u8; PANJANG_ID] {
    let mut id = [0u8; PANJANG_ID];
    id[0] = jenis;
    id[1..8].copy_from_slice(&iter_idx.to_be_bytes()[1..8]);
    id[8..16].copy_from_slice(&counter.to_be_bytes());
    id
}

/// Generator angka acak semu sederhana (xorshift64) agar urutan jeda dapat diulang.
fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn ke_err<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

fn vec_ke_array<const N: usize>(data: Vec<u8>, nama: &str) -> Result<[u8; N], String> {
    data.try_into()
        .map_err(|_| format!("panjang {nama} tidak sesuai ({N} byte)"))
}

fn siapkan_db_awal(jalur: &Path, kunci: &KunciDb) -> Result<Database, String> {
    let mut db = buka_db(jalur, kunci).map_err(ke_err)?;
    let genesis = hash_awal(&TENANT_ID, &DEVICE_ID);
    let pin_hash = buat_hash_pin("123456").map_err(ke_err)?;

    db.conn()
        .execute(
            "INSERT INTO device_state
             (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash)
             VALUES (1, ?1, ?2, ?3, 'D01', 'T01', 1, ?4)",
            (&TENANT_ID[..], &STORE_ID[..], &DEVICE_ID[..], &genesis[..]),
        )
        .map_err(ke_err)?;

    db.conn()
        .execute(
            "INSERT INTO app_user (user_id, name, role, pin_hash)
             VALUES (?1, 'Kasir Uji', 'cashier', ?2)",
            (&USER_ID[..], &pin_hash),
        )
        .map_err(ke_err)?;

    db.conn()
        .execute(
            "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'SKU-1', 'Kopi', 1)",
            [&PRODUCT_1_ID[..]],
        )
        .map_err(ke_err)?;
    db.conn()
        .execute(
            "INSERT INTO product (product_id, sku, name, active) VALUES (?1, 'SKU-2', 'Gula', 1)",
            [&PRODUCT_2_ID[..]],
        )
        .map_err(ke_err)?;

    db.conn()
        .execute(
            "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 0, NULL, 10000)",
            [&PRODUCT_1_ID[..]],
        )
        .map_err(ke_err)?;
    db.conn()
        .execute(
            "INSERT INTO price (product_id, valid_from, valid_to, amount) VALUES (?1, 0, NULL, 3333)",
            [&PRODUCT_2_ID[..]],
        )
        .map_err(ke_err)?;

    db.conn()
        .execute(
            "INSERT INTO stock_local (product_id, qty_milli) VALUES (?1, ?2)",
            (&PRODUCT_1_ID[..], STOK_AWAL_MILLI),
        )
        .map_err(ke_err)?;
    db.conn()
        .execute(
            "INSERT INTO stock_local (product_id, qty_milli) VALUES (?1, ?2)",
            (&PRODUCT_2_ID[..], STOK_AWAL_MILLI),
        )
        .map_err(ke_err)?;

    buka_kasir(
        &mut db,
        &InputBukaKasir {
            command_id: id_unik(1, 0, 1),
            session_id: SESSION_ID,
            actor_user_id: USER_ID,
            business_date: BUSINESS_DATE,
            occurred_at_ms: WAKTU_DASAR_MS,
            catalog_version: 1,
            opening_cash: 100_000,
        },
    )
    .map_err(ke_err)?;

    Ok(db)
}

fn siapkan_keranjang(
    db: &mut Database,
    iter_idx: u64,
    ctr: u64,
) -> Result<([u8; PANJANG_ID], i64, i64), String> {
    let cart_id = id_unik(0xC0, iter_idx, ctr);
    let sale_id = id_unik(0x50, iter_idx, ctr);
    let offset = i64::try_from(iter_idx.saturating_mul(10_000).saturating_add(ctr))
        .map_err(|_| "offset waktu melebihi i64".to_owned())?;
    let ts = WAKTU_DASAR_MS.saturating_add(offset);

    let keranjang = buat_keranjang(db, &InputBuatKeranjang { cart_id, sale_id }).map_err(ke_err)?;
    let keranjang = tambah_barang(
        db,
        &InputTambahBarang {
            cart_id,
            expected_revision: keranjang.revision,
            product_id: PRODUCT_1_ID,
            qty_milli: QTY_P1_MILLI,
            sekarang_ms: ts,
        },
    )
    .map_err(ke_err)?;
    let keranjang = tambah_barang(
        db,
        &InputTambahBarang {
            cart_id,
            expected_revision: keranjang.revision,
            product_id: PRODUCT_2_ID,
            qty_milli: QTY_P2_MILLI,
            sekarang_ms: ts,
        },
    )
    .map_err(ke_err)?;
    Ok((cart_id, keranjang.revision, ts))
}

fn jalankan_pekerja(jalur_db: &Path, iter_idx: u64) -> Result<(), String> {
    let mut db = buka_db(jalur_db, &kunci_uji()).map_err(ke_err)?;

    let mut counter: u64 = 1;
    // Siapkan keranjang pertama agar tepat setelah penanda SIAP dikirim,
    // pekerja langsung masuk ke transaksi tulis PayCash.
    let (mut cart_id, mut revision, mut ts) = siapkan_keranjang(&mut db, iter_idx, counter)?;

    println!("SIAP");
    let _ = std::io::Write::flush(&mut std::io::stdout());

    loop {
        let cmd_id = id_unik(0x10, iter_idx, counter);
        let pay_id = id_unik(0x20, iter_idx, counter);
        let print_id = id_unik(0x30, iter_idx, counter);

        let _ = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: cmd_id,
                payment_id: pay_id,
                print_job_id: print_id,
                cart_id,
                expected_revision: revision,
                actor_user_id: USER_ID,
                occurred_at_ms: ts,
                catalog_version: 1,
                paid: BAYAR_STRUK,
            },
        )
        .map_err(ke_err)?;

        counter = counter.saturating_add(1);
        let berikutnya = siapkan_keranjang(&mut db, iter_idx, counter)?;
        cart_id = berikutnya.0;
        revision = berikutnya.1;
        ts = berikutnya.2;
    }
}

/// Fungsi tes khusus pekerja: ketika dipanggil langsung oleh `cargo test` tanpa
/// variabel `ATA_CRASH_WORKER=1`, langsung selesai tanpa melakukan apa pun.
#[test]
fn pekerja_mati_mendadak() {
    if std::env::var(ENV_WORKER).as_deref() != Ok("1") {
        return;
    }
    let db_path = std::env::var(ENV_DB).unwrap();
    let iter_idx: u64 = std::env::var(ENV_ITER_IDX).unwrap().parse().unwrap();
    jalankan_pekerja(Path::new(&db_path), iter_idx).unwrap();
}

fn jalankan_quick_check(db: &Database) -> Result<String, String> {
    db.conn()
        .pragma_query_value(None, "quick_check", |r| r.get(0))
        .map_err(ke_err)
}

fn verifikasi_integritas_penuh(db: &mut Database, iter_label: usize) -> Result<usize, String> {
    // 1. PRAGMA quick_check
    let hasil_qc = jalankan_quick_check(db)?;
    if hasil_qc != "ok" {
        return Err(format!(
            "iterasi {iter_label}: quick_check gagal: {hasil_qc}"
        ));
    }

    // 2. PRAGMA foreign_key_check harus kosong
    let fk_error: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .map_err(ke_err)?;
    if fk_error != 0 {
        return Err(format!(
            "iterasi {iter_label}: ditemukan {fk_error} pelanggaran foreign key"
        ));
    }

    // 3. Bandingkan jumlah sale, print_job, cart(paid), dan command(SALE_COMPLETE)
    let jml_sale: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM sale", [], |r| r.get(0))
        .map_err(ke_err)?;
    let jml_print: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM print_job", [], |r| r.get(0))
        .map_err(ke_err)?;
    let jml_cart_paid: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM cart WHERE state = 'paid'", [], |r| {
            r.get(0)
        })
        .map_err(ke_err)?;

    if jml_sale != jml_print {
        return Err(format!(
            "iterasi {iter_label}: jumlah sale ({jml_sale}) != print_job ({jml_print})"
        ));
    }
    if jml_sale != jml_cart_paid {
        return Err(format!(
            "iterasi {iter_label}: jumlah sale ({jml_sale}) != cart paid ({jml_cart_paid})"
        ));
    }

    // 4. Setiap sale memiliki tepat 2 sale_line dan hitungan uang cocok
    let sale_rusak: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM sale s
             WHERE s.paid - s.change_due <> s.total
                OR s.total <> ?1
                OR s.paid <> ?2
                OR s.change_due <> ?3
                OR (SELECT count(*) FROM sale_line sl WHERE sl.sale_id = s.sale_id) <> 2",
            (TOTAL_STRUK, BAYAR_STRUK, KEMBALIAN_STRUK),
            |r| r.get(0),
        )
        .map_err(ke_err)?;
    if sale_rusak != 0 {
        return Err(format!(
            "iterasi {iter_label}: ada {sale_rusak} struk setengah jadi atau angkanya salah"
        ));
    }

    let total_sale_line: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM sale_line", [], |r| r.get(0))
        .map_err(ke_err)?;
    if total_sale_line != jml_sale.saturating_mul(2) {
        return Err(format!("iterasi {iter_label}: ada sale_line yatim/ganda"));
    }

    // 5. receipt_no & device_seq unik serta berurutan 2..=(1 + jml_sale)
    let jml_receipt_unik: i64 = db
        .conn()
        .query_row("SELECT count(DISTINCT receipt_no) FROM sale", [], |r| {
            r.get(0)
        })
        .map_err(ke_err)?;
    if jml_receipt_unik != jml_sale {
        return Err(format!("iterasi {iter_label}: ditemukan receipt_no ganda"));
    }

    {
        let mut stmt_seq = db
            .conn()
            .prepare("SELECT device_seq FROM sale ORDER BY device_seq ASC")
            .map_err(ke_err)?;
        let iter_seq = stmt_seq
            .query_map([], |r| r.get::<_, i64>(0))
            .map_err(ke_err)?;
        for (idx, item) in iter_seq.enumerate() {
            let seq = item.map_err(ke_err)?;
            let diharapkan =
                i64::try_from(idx.saturating_add(2)).map_err(|_| "indeks meluap".to_owned())?;
            if seq != diharapkan {
                return Err(format!(
                    "iterasi {iter_label}: urutan device_seq sale lompat/ganda (diharapkan {diharapkan}, dapat {seq})"
                ));
            }
        }
    }

    // 6 & 7. Rantai hash BLAKE3 dan kecocokan device_state
    let mut rantai: Vec<PerintahTersandi> = Vec::new();
    let mut jml_cmd_sale: i64 = 0;

    {
        let mut stmt_cmd = db
            .conn()
            .prepare("SELECT header, body, prev_hash, hash FROM command ORDER BY device_seq ASC")
            .map_err(ke_err)?;

        let baris_cmd = stmt_cmd
            .query_map([], |r| {
                let header: Vec<u8> = r.get(0)?;
                let body: Vec<u8> = r.get(1)?;
                let prev_vec: Vec<u8> = r.get(2)?;
                let hash_vec: Vec<u8> = r.get(3)?;
                Ok((header, body, prev_vec, hash_vec))
            })
            .map_err(ke_err)?;

        for item in baris_cmd {
            let (header_bytes, body_bytes, prev_vec, hash_vec) = item.map_err(ke_err)?;
            let prev_hash: [u8; PANJANG_HASH] = vec_ke_array(prev_vec, "prev_hash")?;
            let hash: [u8; PANJANG_HASH] = vec_ke_array(hash_vec, "hash")?;
            let hdr = CommandHeader::decode(header_bytes.as_slice()).map_err(ke_err)?;
            if hdr.command_type == CommandType::SaleComplete as i32 {
                jml_cmd_sale = jml_cmd_sale.saturating_add(1);
            }
            rantai.push(PerintahTersandi {
                header: header_bytes,
                body: body_bytes,
                prev_hash,
                hash,
            });
        }
    }

    if jml_cmd_sale != jml_sale {
        return Err(format!(
            "iterasi {iter_label}: jumlah command SALE_COMPLETE ({jml_cmd_sale}) != sale ({jml_sale})"
        ));
    }
    verifikasi_rantai(&TENANT_ID, &DEVICE_ID, &rantai)
        .map_err(|e| format!("iterasi {iter_label}: rantai hash rusak: {e}"))?;

    let (next_seq, head_hash_vec): (i64, Vec<u8>) = db
        .conn()
        .query_row(
            "SELECT next_seq, head_hash FROM device_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(ke_err)?;
    let expected_next_seq = i64::try_from(rantai.len().saturating_add(1))
        .map_err(|_| "panjang rantai meluap".to_owned())?;
    if next_seq != expected_next_seq {
        return Err(format!(
            "iterasi {iter_label}: next_seq tidak cocok dengan panjang command"
        ));
    }
    let head_hash: [u8; PANJANG_HASH] = vec_ke_array(head_hash_vec, "head_hash")?;
    let ujung_hash = rantai
        .last()
        .map(|p| p.hash)
        .ok_or_else(|| format!("iterasi {iter_label}: rantai perintah kosong"))?;
    if head_hash != ujung_hash {
        return Err(format!(
            "iterasi {iter_label}: head_hash tidak cocok dengan ujung rantai"
        ));
    }

    // 8. Stok lokal harus sama persis dengan stok awal dikurangi total sale_line
    let stok_p1: i64 = db
        .conn()
        .query_row(
            "SELECT qty_milli FROM stock_local WHERE product_id = ?1",
            [&PRODUCT_1_ID[..]],
            |r| r.get(0),
        )
        .map_err(ke_err)?;
    let stok_p2: i64 = db
        .conn()
        .query_row(
            "SELECT qty_milli FROM stock_local WHERE product_id = ?1",
            [&PRODUCT_2_ID[..]],
            |r| r.get(0),
        )
        .map_err(ke_err)?;
    if stok_p1 != STOK_AWAL_MILLI - jml_sale.saturating_mul(QTY_P1_MILLI) {
        return Err(format!("iterasi {iter_label}: stok P1 tidak cocok"));
    }
    if stok_p2 != STOK_AWAL_MILLI - jml_sale.saturating_mul(QTY_P2_MILLI) {
        return Err(format!("iterasi {iter_label}: stok P2 tidak cocok"));
    }

    // 9. Ketuk ganda pada keranjang paid terakhir harus idempoten
    if jml_sale > 0 {
        let (cart_vec, receipt_lama): (Vec<u8>, String) = db
            .conn()
            .query_row(
                "SELECT c.cart_id, s.receipt_no
                 FROM cart c
                 JOIN sale s ON s.sale_id = c.sale_id
                 WHERE c.state = 'paid'
                 ORDER BY s.device_seq DESC
                 LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(ke_err)?;
        let cart_id: [u8; PANJANG_ID] = vec_ke_array(cart_vec, "cart_id")?;
        let iter_u64 = u64::try_from(iter_label).map_err(|_| "iter_label meluap".to_owned())?;
        let ulang = bayar_tunai(
            db,
            &InputBayarTunai {
                command_id: id_unik(0x99, iter_u64, 1),
                payment_id: id_unik(0x98, iter_u64, 1),
                print_job_id: id_unik(0x97, iter_u64, 1),
                cart_id,
                expected_revision: 1, // sengaja revisi lama
                actor_user_id: USER_ID,
                occurred_at_ms: WAKTU_DASAR_MS + 999_999,
                catalog_version: 1,
                paid: BAYAR_STRUK,
            },
        )
        .map_err(ke_err)?;
        if !ulang.sudah_dibayar || ulang.receipt_no != receipt_lama {
            return Err(format!(
                "iterasi {iter_label}: ketuk ganda tidak mengembalikan struk lama"
            ));
        }

        let jml_sale_sesudah: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM sale", [], |r| r.get(0))
            .map_err(ke_err)?;
        if jml_sale_sesudah != jml_sale {
            return Err(format!(
                "iterasi {iter_label}: ketuk ganda menambah baris sale baru"
            ));
        }
    }

    usize::try_from(jml_sale).map_err(|_| "jumlah sale negatif".to_owned())
}

fn persentil(terurut: &[Duration], p_num: usize, p_den: usize) -> Duration {
    let n = terurut.len();
    let idx = (n.saturating_mul(p_num)).saturating_sub(1) / p_den;
    terurut[idx.min(n - 1)]
}

#[test]
fn mati_mendadak_sigkill_tidak_merusak_struk_dan_cepat_buka_ulang() {
    let total_iter: usize = match std::env::var(ENV_ITER) {
        Ok(val) => val
            .trim()
            .parse()
            .expect("ATA_CRASH_ITER harus berupa angka bulat positif"),
        Err(_) => ITERASI_BAWAAN,
    };
    assert!(total_iter > 0, "ATA_CRASH_ITER minimal 1");

    let exe = std::env::current_exe().unwrap();
    let dir = tempdir().unwrap();
    let kunci = kunci_uji();
    let mut rng_state: u64 = 0xA7A1_0006_2026_1225;
    let mut waktu_buka: Vec<Duration> = Vec::with_capacity(total_iter);
    let mut total_struk_terverifikasi: usize = 0;
    let mut jalur_aktif = dir.path().join("kasir_seg_0.db");
    let mut struk_seg_sebelumnya: usize = 0;

    for i in 1..=total_iter {
        if (i - 1) % ITERASI_PER_DB == 0 {
            total_struk_terverifikasi += struk_seg_sebelumnya;
            let seg = (i - 1) / ITERASI_PER_DB;
            jalur_aktif = dir.path().join(format!("kasir_seg_{seg}.db"));
            let db_awal = siapkan_db_awal(&jalur_aktif, &kunci).unwrap();
            drop(db_awal);
        }

        let mut child = Command::new(&exe)
            .args(["--exact", "pekerja_mati_mendadak", "--nocapture"])
            .env(ENV_WORKER, "1")
            .env(ENV_DB, &jalur_aktif)
            .env(ENV_ITER_IDX, i.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();

        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut siap = false;
        let mut baris = String::new();
        loop {
            baris.clear();
            let terbaca = reader.read_line(&mut baris).unwrap();
            if terbaca == 0 {
                break;
            }
            if baris.trim() == "SIAP" {
                siap = true;
                break;
            }
        }
        if !siap {
            let _ = child.kill();
            let _ = child.wait();
            panic!("iterasi {i}: pekerja gagal mengirim penanda SIAP");
        }

        // Jeda acak deterministik 0..=20 ms agar SIGKILL mengenai berbagai titik tulis.
        let jeda_ms = xorshift64(&mut rng_state) % 21;
        std::thread::sleep(Duration::from_millis(jeda_ms));

        let _ = child.kill();
        let _ = child.wait();

        // Ukur waktu buka ulang + PRAGMA quick_check sesuai D1.
        let mulai = Instant::now();
        let mut db = buka_db(&jalur_aktif, &kunci).unwrap();
        let qc = jalankan_quick_check(&db).unwrap();
        let durasi = mulai.elapsed();
        assert_eq!(qc, "ok", "iterasi {i}: quick_check gagal: {qc}");
        waktu_buka.push(durasi);

        struk_seg_sebelumnya = verifikasi_integritas_penuh(&mut db, i).unwrap();
    }
    total_struk_terverifikasi += struk_seg_sebelumnya;

    waktu_buka.sort();
    let min = waktu_buka[0];
    let p50 = persentil(&waktu_buka, 50, 100);
    let p95 = persentil(&waktu_buka, 95, 100);
    let p99 = persentil(&waktu_buka, 99, 100);
    let maks = waktu_buka[waktu_buka.len() - 1];
    let cpu = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(0);

    println!(
        "HASIL MATI MENDADAK: iterasi={total_iter}, total_struk_terverifikasi={total_struk_terverifikasi}, os={}, arch={}, cpu={cpu}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    assert!(
        total_struk_terverifikasi > 0,
        "tes tidak boleh lolos tanpa satu pun struk yang berhasil tersimpan"
    );
    println!(
        "WAKTU BUKA ULANG (buka_db + quick_check): min={:.2}ms, p50={:.2}ms, p95={:.2}ms, p99={:.2}ms, maks={:.2}ms (target < 2000.00ms)",
        min.as_secs_f64() * 1000.0,
        p50.as_secs_f64() * 1000.0,
        p95.as_secs_f64() * 1000.0,
        p99.as_secs_f64() * 1000.0,
        maks.as_secs_f64() * 1000.0
    );

    assert!(
        maks < BATAS_BUKA_ULANG,
        "waktu buka ulang maksimum ({:.2}ms) melewati target 2.000 ms",
        maks.as_secs_f64() * 1000.0
    );
}

#[test]
fn file_db_rusak_terdeteksi_saat_buka_ulang() {
    let dir = tempdir().unwrap();
    let jalur = dir.path().join("rusak_tengah.db");
    let kunci = kunci_uji();

    {
        let db = siapkan_db_awal(&jalur, &kunci).unwrap();
        db.conn()
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
    }

    // Rusak satu blok di tengah halaman terenkripsi SQLCipher.
    let mut isi = std::fs::read(&jalur).unwrap();
    assert!(isi.len() > 8192);
    for byte in &mut isi[4096..4128] {
        *byte ^= 0xFF;
    }
    std::fs::write(&jalur, &isi).unwrap();

    // Pembukaan atau PRAGMA quick_check wajib mendeteksi kerusakan (tidak boleh dianggap "ok").
    match buka_db(&jalur, &kunci) {
        Err(_) => {}
        Ok(db) => {
            let hasil: Result<String, _> = db
                .conn()
                .pragma_query_value(None, "quick_check", |r| r.get(0));
            assert!(
                !matches!(hasil.as_deref(), Ok("ok")),
                "file rusak seharusnya tidak lolos quick_check"
            );
        }
    }
}
