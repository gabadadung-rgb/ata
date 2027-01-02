//! PR 1d: Buku stok *append-only* berantai hash (`blake3`), tampil bertingkat
//! (contoh: `3 slop + 5 bungkus`), stok awal, stok minimum, dan peringatan stok minus.
//!
//! Seluruh hitungan bilangan bulat *fixed-point* (`i64` perseribu, tanpa *float*),
//! aturan izin (`TiketAksi<TambahBarang>`), dan pesan peringatan berada di `ata-core`.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::barang_katalog::ErrorBarangKatalog;
use crate::buat_barang::cek_teks_aman;
use crate::db::Database;
use crate::otorisasi::{TambahBarang, TiketAksi};
use crate::perintah::PANJANG_ID;
use crate::uang::SKALA_MILLI;

const HASH_GENESIS: [u8; 32] = [0u8; 32];

/// Jenis alasan mutasi stok resmi yang diizinkan di `stock_ledger`.
pub const ALASAN_STOK_RESMI: &[&str] = &["opening", "receive", "sale", "adjust", "return"];

/// Ringkasan stok satu barang siap dirender oleh UI Android.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingkasanStokBarang {
    pub product_id: [u8; PANJANG_ID],
    pub saldo_milli: i64,
    pub stok_tampil: String,
    pub min_stock_milli: i64,
    pub peringatan_minus: bool,
    pub peringatan_menipis: bool,
    pub pesan_peringatan: String,
}

/// Satu baris catatan mutasi stok *append-only*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarisMutasiStok {
    pub id: i64,
    pub product_id: [u8; PANJANG_ID],
    pub delta_milli: i64,
    pub reason_kind: String,
    pub note: String,
    pub actor_user_id: [u8; PANJANG_ID],
    pub created_at_ms: i64,
}

/// Memformat angka `milli` dasar (tanpa float) menjadi tampilan bertingkat.
///
/// Contoh: `35_000` dengan `("Slop", 10_000)` dan dasar `"Bungkus"` -> `"3 slop + 5 bungkus"`.
#[must_use]
pub fn format_stok_bertingkat(
    saldo_milli: i64,
    satuan_tambahan: &[(String, i64)],
    satuan_dasar: &str,
) -> String {
    let dasar_kecil = satuan_dasar.trim().to_ascii_lowercase();
    let negatif = saldo_milli < 0;
    let mut sisa = i128::from(saldo_milli).abs();

    let mut urut: Vec<(&str, i128)> = satuan_tambahan
        .iter()
        .filter(|(nama, konv)| !nama.trim().is_empty() && *konv > SKALA_MILLI)
        .map(|(nama, konv)| (nama.trim(), i128::from(*konv)))
        .collect();
    urut.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut bagian: Vec<String> = Vec::new();
    for (nama, konv_milli) in urut {
        if konv_milli <= 0 {
            continue;
        }
        let jumlah = sisa / konv_milli;
        if jumlah > 0 {
            sisa %= konv_milli;
            bagian.push(format!("{jumlah} {}", nama.to_ascii_lowercase()));
        }
    }

    if sisa > 0 || bagian.is_empty() {
        let bulat = sisa / i128::from(SKALA_MILLI);
        let pecah = sisa % i128::from(SKALA_MILLI);
        let label = if dasar_kecil.is_empty() {
            "unit"
        } else {
            dasar_kecil.as_str()
        };
        if pecah == 0 {
            bagian.push(format!("{bulat} {label}"));
        } else {
            let mut frac = format!("{pecah:03}");
            while frac.ends_with('0') {
                frac.pop();
            }
            bagian.push(format!("{bulat},{frac} {label}"));
        }
    }

    let teks = bagian.join(" + ");
    if negatif && saldo_milli != 0 {
        format!("-{teks}")
    } else {
        teks
    }
}

fn hitung_hash_stok(
    prev_hash: &[u8; 32],
    product_id: &[u8; PANJANG_ID],
    delta_milli: i64,
    reason_kind: &str,
    note: &str,
    actor_user_id: &[u8; PANJANG_ID],
    created_at_ms: i64,
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ata-stock-ledger-v1");
    h.update(prev_hash);
    h.update(product_id);
    h.update(&delta_milli.to_le_bytes());
    h.update(&(reason_kind.len() as u32).to_le_bytes());
    h.update(reason_kind.as_bytes());
    h.update(&(note.len() as u32).to_le_bytes());
    h.update(note.as_bytes());
    h.update(actor_user_id);
    h.update(&created_at_ms.to_le_bytes());
    *h.finalize().as_bytes()
}

fn ambil_prev_hash_stok(tx: &Transaction<'_>) -> Result<[u8; 32], ErrorBarangKatalog> {
    let opt: Option<Vec<u8>> = tx
        .query_row(
            "SELECT row_hash FROM stock_ledger ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca prev_hash stok: {e}")))?;
    match opt {
        None => Ok(HASH_GENESIS),
        Some(bytes) => bytes
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang prev_hash stok rusak".to_owned())),
    }
}

fn ke_id16(bytes: Vec<u8>, label: &str) -> Result<[u8; PANJANG_ID], ErrorBarangKatalog> {
    bytes
        .try_into()
        .map_err(|_| ErrorBarangKatalog::Database(format!("panjang {label} tidak valid")))
}

/// Masukan satu mutasi stok *append-only*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputMutasiStok<'a> {
    pub product_id: [u8; PANJANG_ID],
    pub delta_milli: i64,
    pub reason_kind: &'a str,
    pub note: &'a str,
    pub actor_user_id: [u8; PANJANG_ID],
    pub created_at_ms: i64,
}

/// Mencatat satu mutasi stok ke `stock_ledger` (*append-only*, ikut rantai hash `blake3`).
pub fn catat_mutasi_stok(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    input: &InputMutasiStok<'_>,
) -> Result<RingkasanStokBarang, ErrorBarangKatalog> {
    let _ = tiket;
    if input.delta_milli == 0 {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Jumlah mutasi stok tidak boleh 0.".to_owned(),
        ));
    }
    let alasan = input.reason_kind.trim();
    if !ALASAN_STOK_RESMI.contains(&alasan) {
        return Err(ErrorBarangKatalog::MasukanTidakValid(format!(
            "Alasan mutasi stok tidak dikenal: {alasan}"
        )));
    }
    let catatan = input.note.trim();
    cek_teks_aman(catatan, "catatan stok", 200, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal mulai transaksi stok: {e}")))?;

    let ada: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM product WHERE product_id = ?1)",
            params![input.product_id.as_slice()],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek barang: {e}")))?;
    if !ada {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Barang tidak ditemukan.".to_owned(),
        ));
    }

    let prev = ambil_prev_hash_stok(&tx)?;
    let row_hash = hitung_hash_stok(
        &prev,
        &input.product_id,
        input.delta_milli,
        alasan,
        catatan,
        &input.actor_user_id,
        input.created_at_ms,
    );
    tx.execute(
        "INSERT INTO stock_ledger (
            product_id, delta_milli, reason_kind, note, actor_user_id, created_at_ms, prev_hash, row_hash
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            input.product_id.as_slice(),
            input.delta_milli,
            alasan,
            catatan,
            input.actor_user_id.as_slice(),
            input.created_at_ms,
            prev.as_slice(),
            row_hash.as_slice(),
        ],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal catat mutasi stok: {e}")))?;

    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal commit mutasi stok: {e}")))?;

    ringkasan_stok_barang(db, input.product_id)
}

/// Mengatur batas stok minimum satu barang (`min_stock_milli >= 0`).
pub fn atur_stok_minimum(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    product_id: [u8; PANJANG_ID],
    min_stock_milli: i64,
) -> Result<RingkasanStokBarang, ErrorBarangKatalog> {
    let _ = tiket;
    if min_stock_milli < 0 {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Stok minimum tidak boleh negatif.".to_owned(),
        ));
    }
    let diubah = db
        .conn()
        .execute(
            "UPDATE product SET min_stock_milli = ?1, local_pending_sync = 1 WHERE product_id = ?2",
            params![min_stock_milli, product_id.as_slice()],
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal atur stok minimum: {e}")))?;
    if diubah == 0 {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Barang tidak ditemukan.".to_owned(),
        ));
    }
    ringkasan_stok_barang(db, product_id)
}

/// Menghitung saldo stok dasar (`SUM(delta_milli)`) dari `stock_ledger`.
pub fn saldo_stok_milli(
    db: &Database,
    product_id: [u8; PANJANG_ID],
) -> Result<i64, ErrorBarangKatalog> {
    db.conn()
        .query_row(
            "SELECT COALESCE(SUM(delta_milli), 0) FROM stock_ledger WHERE product_id = ?1",
            params![product_id.as_slice()],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal hitung saldo stok: {e}")))
}

/// Menghasilkan ringkasan stok bertingkat lengkap dengan peringatan minus/menipis dari Rust.
pub fn ringkasan_stok_barang(
    db: &Database,
    product_id: [u8; PANJANG_ID],
) -> Result<RingkasanStokBarang, ErrorBarangKatalog> {
    let min_stock_milli: i64 = db
        .conn()
        .query_row(
            "SELECT min_stock_milli FROM product WHERE product_id = ?1",
            params![product_id.as_slice()],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca min_stock_milli: {e}")))?
        .ok_or_else(|| {
            ErrorBarangKatalog::MasukanTidakValid("Barang tidak ditemukan.".to_owned())
        })?;

    let saldo = saldo_stok_milli(db, product_id)?;

    let mut stmt = db
        .conn()
        .prepare(
            "SELECT unit_name, conversion_milli, is_base
             FROM product_unit
             WHERE product_id = ?1 AND active = 1
             ORDER BY conversion_milli DESC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca satuan stok: {e}")))?;
    let rows = stmt
        .query_map(params![product_id.as_slice()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query satuan stok: {e}")))?;

    let mut satuan_dasar = "Pcs".to_owned();
    let mut satuan_tambahan: Vec<(String, i64)> = Vec::new();
    for row in rows {
        let (nama, konv, is_base) =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris satuan rusak: {e}")))?;
        if is_base == 1 {
            satuan_dasar = nama;
        } else {
            satuan_tambahan.push((nama, konv));
        }
    }

    let stok_tampil = format_stok_bertingkat(saldo, &satuan_tambahan, &satuan_dasar);
    let peringatan_minus = saldo < 0;
    let peringatan_menipis = !peringatan_minus && min_stock_milli > 0 && saldo <= min_stock_milli;
    let pesan_peringatan = if peringatan_minus {
        format!("Peringatan: stok minus ({stok_tampil}). Segera cek fisik atau terima barang.")
    } else if peringatan_menipis {
        format!("Peringatan: stok menipis ({stok_tampil}).")
    } else {
        String::new()
    };

    Ok(RingkasanStokBarang {
        product_id,
        saldo_milli: saldo,
        stok_tampil,
        min_stock_milli,
        peringatan_minus,
        peringatan_menipis,
        pesan_peringatan,
    })
}

/// Mengambil riwayat mutasi stok satu barang (urut terbaru dulu).
pub fn daftar_mutasi_stok(
    db: &Database,
    product_id: [u8; PANJANG_ID],
) -> Result<Vec<BarisMutasiStok>, ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT id, product_id, delta_milli, reason_kind, note, actor_user_id, created_at_ms
             FROM stock_ledger
             WHERE product_id = ?1
             ORDER BY id DESC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca stock_ledger: {e}")))?;
    let rows = stmt
        .query_map(params![product_id.as_slice()], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Vec<u8>>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query stock_ledger: {e}")))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, pid, delta, reason, note, actor, ts) =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris stok rusak: {e}")))?;
        out.push(BarisMutasiStok {
            id,
            product_id: ke_id16(pid, "product_id")?,
            delta_milli: delta,
            reason_kind: reason,
            note,
            actor_user_id: ke_id16(actor, "actor_user_id")?,
            created_at_ms: ts,
        });
    }
    Ok(out)
}

/// Memverifikasi keutuhan seluruh rantai hash `stock_ledger`.
pub fn verifikasi_rantai_stok(db: &Database) -> Result<(), ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT product_id, delta_milli, reason_kind, note, actor_user_id,
                    created_at_ms, prev_hash, row_hash
             FROM stock_ledger
             ORDER BY id ASC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal verifikasi stok: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Vec<u8>>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Vec<u8>>(6)?,
                r.get::<_, Vec<u8>>(7)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query verifikasi stok: {e}")))?;
    let mut diharapkan = HASH_GENESIS;
    for row in rows {
        let (pid, delta, reason, note, actor, ts, prev_v, hash_v) =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris stok rusak: {e}")))?;
        let pid16 = ke_id16(pid, "product_id")?;
        let actor16 = ke_id16(actor, "actor_user_id")?;
        let prev: [u8; 32] = prev_v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang prev_hash stok rusak".to_owned()))?;
        let row_hash: [u8; 32] = hash_v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang row_hash stok rusak".to_owned()))?;
        if prev != diharapkan {
            return Err(ErrorBarangKatalog::Database(
                "Rantai hash stock_ledger putus (prev_hash tidak cocok).".to_owned(),
            ));
        }
        let hitung = hitung_hash_stok(&prev, &pid16, delta, &reason, &note, &actor16, ts);
        if hitung != row_hash {
            return Err(ErrorBarangKatalog::Database(
                "Rantai hash stock_ledger tidak cocok (data diubah).".to_owned(),
            ));
        }
        diharapkan = row_hash;
    }
    Ok(())
}
