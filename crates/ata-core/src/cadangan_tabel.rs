//! Cadangan dan pemulihan penuh **seluruh tabel toko** (`ATABKP02`).
//!
//! - Seluruh tabel bisnis, akun, izin, transaksi, audit, dan amplop terenkripsi dicadangkan.
//! - Hanya tabel internal SQLite dan staging sinkronisasi sementara yang dikecualikan.
//! - Saat dipulihkan ke HP baru, `device_state` diberi `device_id` baru, `restore_epoch`
//!   dinaikkan, dan `next_seq` dimulai dari `1` agar nomor urut perintah tidak pernah bentrok
//!   dengan HP lama.

use std::collections::BTreeMap;

use rusqlite::Transaction;
use rusqlite::types::{Value, ValueRef};
use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::id_uuid::buat_uuid_v7_baru;
use crate::kode_pemulihan::ErrorPemulihan;

/// Daftar resmi seluruh tabel toko yang **wajib** ikut dalam cadangan penuh.
pub const TABEL_CADANGAN_RESMI: &[&str] = &[
    "device_state",
    "store_setting",
    "server_enc_verify_key",
    "server_enc_public_key",
    "app_user",
    "role_assignment",
    "product",
    "product_unit",
    "barcode",
    "price",
    "stock_local",
    "stock_ledger",
    "product_price_history",
    "product_change_log",
    "harga_beli_amplop_wo",
    "owner_margin_key_state",
    "harga_beli_amplop_owner",
    "employee_permission_state",
    "employee_permission_log",
    "owner_review_queue",
    "cash_session",
    "cash_movement",
    "cart",
    "cart_line",
    "sale",
    "sale_line",
    "print_job",
    "bug_report",
    "command",
    "recovery_key_state",
    "recovery_audit_log",
];

/// Tabel sementara / internal yang sengaja **tidak** ikut cadangan penuh.
pub const TABEL_DIKECUALIKAN_CADANGAN: &[&str] = &[
    "sqlite_sequence",
    "sync_staging_product",
    "sync_staging_product_unit",
    "sync_staging_barcode",
    "sync_staging_price",
    "sync_staging_user",
    "sync_staging_role",
    "sync_staging_server_enc_key",
    "sync_staging_store_setting",
];

/// Representasi aman satu nilai kolom SQLite di dalam file cadangan JSON terenkripsi.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum NilaiSqlCadangan {
    Null,
    Int(i64),
    Text(String),
    Blob(Vec<u8>),
}

/// Snapshot satu tabel beserta nama kolom dan seluruh barisnya.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotTabel {
    pub kolom: Vec<String>,
    pub baris: Vec<Vec<NilaiSqlCadangan>>,
}

/// Mengambil snapshot seluruh tabel resmi dari database dalam urutan deterministik.
pub fn ambil_snapshot_semua_tabel(
    db: &Database,
) -> Result<BTreeMap<String, SnapshotTabel>, ErrorPemulihan> {
    let mut hasil = BTreeMap::new();
    for &nama in TABEL_CADANGAN_RESMI {
        let snap = ambil_satu_tabel(db, nama)?;
        hasil.insert(nama.to_owned(), snap);
    }
    Ok(hasil)
}

fn ambil_satu_tabel(db: &Database, nama_tabel: &str) -> Result<SnapshotTabel, ErrorPemulihan> {
    let sql = format!("SELECT * FROM \"{nama_tabel}\"");
    let mut stmt = db
        .conn()
        .prepare(&sql)
        .map_err(|e| ErrorPemulihan::Database(format!("gagal siapkan baca {nama_tabel}: {e}")))?;
    let kolom: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    let jml_kolom = kolom.len();
    let mut rows = stmt
        .query([])
        .map_err(|e| ErrorPemulihan::Database(format!("gagal baca {nama_tabel}: {e}")))?;
    let mut baris = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| ErrorPemulihan::Database(format!("gagal baca baris {nama_tabel}: {e}")))?
    {
        let mut satu_baris = Vec::with_capacity(jml_kolom);
        for i in 0..jml_kolom {
            let v = row.get_ref(i).map_err(|e| {
                ErrorPemulihan::Database(format!("gagal baca kolom {i} {nama_tabel}: {e}"))
            })?;
            let n = match v {
                ValueRef::Null => NilaiSqlCadangan::Null,
                ValueRef::Integer(x) => NilaiSqlCadangan::Int(x),
                ValueRef::Real(f) => NilaiSqlCadangan::Text(f.to_string()),
                ValueRef::Text(t) => {
                    NilaiSqlCadangan::Text(String::from_utf8_lossy(t).into_owned())
                }
                ValueRef::Blob(b) => NilaiSqlCadangan::Blob(b.to_vec()),
            };
            satu_baris.push(n);
        }
        baris.push(satu_baris);
    }
    Ok(SnapshotTabel { kolom, baris })
}

fn ke_rusqlite_value(n: &NilaiSqlCadangan) -> Value {
    match n {
        NilaiSqlCadangan::Null => Value::Null,
        NilaiSqlCadangan::Int(x) => Value::Integer(*x),
        NilaiSqlCadangan::Text(s) => Value::Text(s.clone()),
        NilaiSqlCadangan::Blob(b) => Value::Blob(b.clone()),
    }
}

/// Memulihkan seluruh tabel dari snapshot ke database kosong di dalam satu transaksi.
/// Khusus `device_state`, bila `ganti_identitas_perangkat = true`, `device_id` diganti UUID v7 baru,
/// `restore_epoch` dinaikkan 1, `next_seq` di-reset ke `1`, dan `durable_seq` (bila ada) ke `0`.
pub(crate) fn pulihkan_snapshot_semua_tabel_tx(
    tx: &Transaction<'_>,
    tabel: &BTreeMap<String, SnapshotTabel>,
    ganti_identitas_perangkat: bool,
    sekarang_ms: i64,
) -> Result<(), ErrorPemulihan> {
    tx.execute_batch("PRAGMA foreign_keys = OFF;")
        .map_err(|e| ErrorPemulihan::Database(format!("gagal nonaktifkan FK sementara: {e}")))?;

    for &nama in TABEL_CADANGAN_RESMI {
        let Some(snap) = tabel.get(nama) else {
            continue;
        };
        if snap.baris.is_empty() || snap.kolom.is_empty() {
            continue;
        }
        let daftar_kolom = snap
            .kolom
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let placeholders = (1..=snap.kolom.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let verb = if matches!(
            nama,
            "device_state" | "store_setting" | "recovery_key_state" | "owner_margin_key_state"
        ) {
            "INSERT OR REPLACE"
        } else {
            "INSERT"
        };
        let sql = format!("{verb} INTO \"{nama}\" ({daftar_kolom}) VALUES ({placeholders})");
        let mut stmt = tx
            .prepare(&sql)
            .map_err(|e| ErrorPemulihan::Database(format!("gagal siapkan insert {nama}: {e}")))?;

        for row in &snap.baris {
            let mut vals: Vec<Value> = row.iter().map(ke_rusqlite_value).collect();
            if nama == "device_state" && ganti_identitas_perangkat {
                let id_baru = buat_uuid_v7_baru(sekarang_ms).map_err(|e| {
                    ErrorPemulihan::Kripto(format!("gagal buat device_id baru: {e}"))
                })?;
                for (idx, col) in snap.kolom.iter().enumerate() {
                    match col.as_str() {
                        "device_id" => vals[idx] = Value::Blob(id_baru.to_vec()),
                        "next_seq" => vals[idx] = Value::Integer(1),
                        "durable_seq" => vals[idx] = Value::Integer(0),
                        "restore_epoch" => {
                            let lama = match vals[idx] {
                                Value::Integer(x) => x,
                                _ => 0,
                            };
                            vals[idx] = Value::Integer(lama.saturating_add(1));
                        }
                        "device_code" => {
                            if let Value::Text(ref lama) = vals[idx] {
                                let sufiks = format!("{:02X}{:02X}", id_baru[14], id_baru[15]);
                                vals[idx] = Value::Text(format!("{lama}-{sufiks}"));
                            }
                        }
                        _ => {}
                    }
                }
            }
            stmt.execute(rusqlite::params_from_iter(vals.iter()))
                .map_err(|e| ErrorPemulihan::Database(format!("gagal insert baris {nama}: {e}")))?;
        }
    }

    tx.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| ErrorPemulihan::Database(format!("gagal aktifkan FK kembali: {e}")))?;
    Ok(())
}
