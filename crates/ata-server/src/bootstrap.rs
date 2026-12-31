//! Bootstrap data induk toko di server (`tenant`, `store`, `app_user`, `role_assignment`).
//!
//! Acuan: `docs/rfc/RFC-0014-sambungan-android-ke-server.md` dan
//! `docs/adr/ADR-0024-sambungan-android-ke-server.md` (tugas `4.2b.0`).
//!
//! - Tidak membuka endpoint HTTP admin tanpa login.
//! - PIN selalu di-hash memakai Argon2id (`ata_core::sesi::buat_hash_pin`).
//! - Perubahan `app_user` dan `role_assignment` langsung dicatat ke `sync_change_log`
//!   di dalam transaksi yang sama agar HP kasir menerimanya saat unduhan awal.

use std::fmt;

use ata_core::sesi::buat_hash_pin;
use tokio_postgres::types::ToSql;
use uuid::Uuid;

use crate::downlink::{OperasiSync, PerubahanAmanKasir};
use crate::store::StorePg;

/// Daftar peran yang diizinkan sesuai `CHECK` pada tabel `role_assignment`.
const PERAN_SAH: &[&str] = &["owner", "manager", "supervisor", "cashier"];

/// Batas maksimum `shard_id` sesuai skema `tenant`.
const MAKS_SHARD_ID: i32 = 4095;

/// Batas panjang karakter input bootstrap (`ADR-0025`).
const MAKS_PANJANG_STORE_CODE: usize = 32;
const MAKS_PANJANG_NAMA: usize = 120;
const MAKS_PANJANG_TIMEZONE: usize = 64;

/// Batas panjang digit PIN bootstrap (`ADR-0025`, diperbarui oleh `ADR-0046`).
const MIN_PANJANG_PIN: usize = 6;
const MAKS_PANJANG_PIN: usize = 6;

/// Input untuk membuat tenant, toko, pengguna pertama, dan perannya.
#[derive(Clone)]
pub struct InputBootstrapToko {
    pub tenant_id: Option<Uuid>,
    pub shard_id: i32,
    pub tenant_name: String,
    pub store_code: String,
    pub timezone: String,
    pub user_name: String,
    pub pin: String,
    pub role: String,
    /// Jika `true`, `role_assignment.store_id` diisi `NULL` (berlaku untuk semua toko).
    pub semua_toko: bool,
}

impl fmt::Debug for InputBootstrapToko {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputBootstrapToko")
            .field("tenant_id", &self.tenant_id)
            .field("shard_id", &self.shard_id)
            .field("tenant_name", &self.tenant_name)
            .field("store_code", &self.store_code)
            .field("timezone", &self.timezone)
            .field("user_name", &self.user_name)
            .field("pin", &"***")
            .field("role", &self.role)
            .field("semua_toko", &self.semua_toko)
            .finish()
    }
}

/// Hasil validasi input beserta hash PIN Argon2id siap simpan.
#[derive(Debug, Clone)]
pub struct DataBootstrapTervalidasi {
    pub tenant_id: Uuid,
    pub shard_id: i32,
    pub tenant_name: String,
    pub store_code: String,
    pub timezone: String,
    pub user_name: String,
    pub pin_hash: String,
    pub role: String,
    pub semua_toko: bool,
}

/// Ringkasan data yang berhasil dibuat oleh `bootstrap_toko`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilBootstrapToko {
    pub tenant_id: Uuid,
    pub store_id: Uuid,
    pub user_id: Uuid,
    pub store_code: String,
    pub role: String,
    pub sync_seq_pengguna: i64,
    pub sync_seq_peran: i64,
}

/// Kesalahan validasi atau database saat menjalankan bootstrap toko.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorBootstrapToko {
    InputTidakValid(String),
    Database(String),
}

impl fmt::Display for ErrorBootstrapToko {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputTidakValid(pesan) => write!(f, "input bootstrap tidak valid: {pesan}"),
            Self::Database(pesan) => write!(f, "kesalahan database bootstrap: {pesan}"),
        }
    }
}

impl std::error::Error for ErrorBootstrapToko {}

fn validasi_teks_bersih(
    nama_field: &str,
    nilai: &str,
    maks_karakter: usize,
) -> Result<String, ErrorBootstrapToko> {
    let rapi = nilai.trim();
    if rapi.is_empty() {
        return Err(ErrorBootstrapToko::InputTidakValid(format!(
            "{nama_field} tidak boleh kosong"
        )));
    }
    if rapi.chars().any(char::is_control) {
        return Err(ErrorBootstrapToko::InputTidakValid(format!(
            "{nama_field} tidak boleh mengandung karakter kontrol"
        )));
    }
    if rapi.chars().count() > maks_karakter {
        return Err(ErrorBootstrapToko::InputTidakValid(format!(
            "{nama_field} maksimal {maks_karakter} karakter"
        )));
    }
    Ok(rapi.to_owned())
}

fn validasi_store_code(nilai: &str) -> Result<String, ErrorBootstrapToko> {
    let rapi = validasi_teks_bersih("store_code", nilai, MAKS_PANJANG_STORE_CODE)?;
    if !rapi.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(ErrorBootstrapToko::InputTidakValid(
            "store_code hanya boleh berisi huruf A-Z/a-z, angka 0-9, dan '-'".to_owned(),
        ));
    }
    Ok(rapi)
}

fn validasi_pin_bootstrap(pin: &str) -> Result<(), ErrorBootstrapToko> {
    let panjang = pin.len();
    if !(MIN_PANJANG_PIN..=MAKS_PANJANG_PIN).contains(&panjang) {
        return Err(ErrorBootstrapToko::InputTidakValid(format!(
            "pin harus tepat {MIN_PANJANG_PIN} digit angka"
        )));
    }
    if !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ErrorBootstrapToko::InputTidakValid(
            "pin hanya boleh berisi angka ASCII 0-9".to_owned(),
        ));
    }
    Ok(())
}

/// Memvalidasi seluruh input bootstrap dan menghasilkan `pin_hash` Argon2id.
pub fn validasi_dan_hash_bootstrap(
    input: &InputBootstrapToko,
) -> Result<DataBootstrapTervalidasi, ErrorBootstrapToko> {
    if !(0..=MAKS_SHARD_ID).contains(&input.shard_id) {
        return Err(ErrorBootstrapToko::InputTidakValid(format!(
            "shard_id harus di antara 0 dan {MAKS_SHARD_ID}"
        )));
    }

    let tenant_name = validasi_teks_bersih("tenant_name", &input.tenant_name, MAKS_PANJANG_NAMA)?;
    let store_code = validasi_store_code(&input.store_code)?;
    let timezone = validasi_teks_bersih("timezone", &input.timezone, MAKS_PANJANG_TIMEZONE)?;
    let user_name = validasi_teks_bersih("user_name", &input.user_name, MAKS_PANJANG_NAMA)?;
    let role = validasi_teks_bersih("role", &input.role, 16)?.to_ascii_lowercase();

    if !PERAN_SAH.contains(&role.as_str()) {
        return Err(ErrorBootstrapToko::InputTidakValid(format!(
            "role '{role}' tidak dikenal; pilih salah satu: owner, manager, supervisor, cashier"
        )));
    }

    validasi_pin_bootstrap(&input.pin)?;

    let pin_hash = buat_hash_pin(&input.pin).map_err(|e| {
        ErrorBootstrapToko::InputTidakValid(format!("pin gagal di-hash dengan Argon2id: {e:?}"))
    })?;

    Ok(DataBootstrapTervalidasi {
        tenant_id: input.tenant_id.unwrap_or_else(Uuid::now_v7),
        shard_id: input.shard_id,
        tenant_name,
        store_code,
        timezone,
        user_name,
        pin_hash,
        role,
        semua_toko: input.semua_toko,
    })
}

/// Memastikan koneksi database tidak memakai peran `superuser` atau `BYPASSRLS` (`ADR-0025`).
pub async fn pastikan_peran_bukan_admin(
    client: &tokio_postgres::Client,
) -> Result<(), ErrorBootstrapToko> {
    let row = client
        .query_one(
            "SELECT rolsuper, rolbypassrls FROM pg_roles WHERE rolname = current_user",
            &[],
        )
        .await
        .map_err(|e| {
            ErrorBootstrapToko::Database(format!("gagal memeriksa hak peran database: {e}"))
        })?;
    let rolsuper: bool = row
        .try_get(0)
        .map_err(|e| ErrorBootstrapToko::Database(format!("gagal membaca kolom rolsuper: {e}")))?;
    let rolbypassrls: bool = row.try_get(1).map_err(|e| {
        ErrorBootstrapToko::Database(format!("gagal membaca kolom rolbypassrls: {e}"))
    })?;
    if rolsuper || rolbypassrls {
        return Err(ErrorBootstrapToko::Database(
            "peran database superuser atau BYPASSRLS ditolak; wajib memakai peran ata_app"
                .to_owned(),
        ));
    }
    Ok(())
}

impl StorePg {
    /// Membuat `tenant`, `store`, `app_user`, `role_assignment`, serta dua entri
    /// `sync_change_log` (`app_user` dan `role_assignment`) dalam satu transaksi atomik.
    pub async fn bootstrap_toko(
        &self,
        input: &InputBootstrapToko,
    ) -> Result<HasilBootstrapToko, ErrorBootstrapToko> {
        let data = validasi_dan_hash_bootstrap(input)?;
        let store_id = Uuid::now_v7();
        let user_id = Uuid::now_v7();
        let role_store_id = if data.semua_toko {
            None
        } else {
            Some(store_id)
        };

        let mut client =
            self.pool().get().await.map_err(|e| {
                ErrorBootstrapToko::Database(format!("gagal mengambil koneksi: {e}"))
            })?;

        pastikan_peran_bukan_admin(&client).await?;

        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorBootstrapToko::Database(format!("gagal membuka transaksi: {e}")))?;

        // Cek timezone terhadap daftar resmi PostgreSQL (Pilihan A, ADR-0025).
        let tz_ada = tx
            .query_opt(
                "SELECT 1 FROM pg_timezone_names WHERE name = $1",
                &[&data.timezone],
            )
            .await
            .map_err(|e| {
                ErrorBootstrapToko::Database(format!("gagal memeriksa timezone di server: {e}"))
            })?;
        if tz_ada.is_none() {
            return Err(ErrorBootstrapToko::InputTidakValid(format!(
                "timezone '{}' tidak dikenal oleh PostgreSQL",
                data.timezone
            )));
        }

        // Set tenant_id pada transaksi agar kebijakan RLS fail-closed langsung aktif.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&data.tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorBootstrapToko::Database(format!("gagal menyetel app.tenant_id: {e}")))?;

        tx.execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, $2, $3)",
            &[
                &data.tenant_id as &(dyn ToSql + Sync),
                &data.shard_id,
                &data.tenant_name,
            ],
        )
        .await
        .map_err(|e| ErrorBootstrapToko::Database(format!("gagal menyimpan tenant: {e}")))?;

        tx.execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, $4)",
            &[
                &data.tenant_id as &(dyn ToSql + Sync),
                &store_id,
                &data.store_code,
                &data.timezone,
            ],
        )
        .await
        .map_err(|e| ErrorBootstrapToko::Database(format!("gagal menyimpan store: {e}")))?;

        // Siapkan 13 bagan akun awal dan 2 periode bulanan terbuka (bulan ini + bulan depan)
        // di dalam transaksi yang sama agar toko baru selalu siap mencatat jurnal.
        crate::akuntansi::seed_akun_mvp_tx(&tx, data.tenant_id)
            .await
            .map_err(|e| {
                ErrorBootstrapToko::Database(format!("gagal menanam bagan akun awal: {e}"))
            })?;
        crate::akuntansi::pastikan_periode_bulanan_dari_tz_tx(
            &tx,
            data.tenant_id,
            &data.timezone,
            2,
        )
        .await
        .map_err(|e| {
            ErrorBootstrapToko::Database(format!("gagal membuat periode akuntansi awal: {e}"))
        })?;

        tx.execute(
            "INSERT INTO app_user (tenant_id, user_id, name, pin_hash, active) \
             VALUES ($1, $2, $3, $4, true)",
            &[
                &data.tenant_id as &(dyn ToSql + Sync),
                &user_id,
                &data.user_name,
                &data.pin_hash,
            ],
        )
        .await
        .map_err(|e| ErrorBootstrapToko::Database(format!("gagal menyimpan app_user: {e}")))?;

        tx.execute(
            "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) \
             VALUES ($1, $2, $3, $4)",
            &[
                &data.tenant_id as &(dyn ToSql + Sync),
                &user_id,
                &data.role,
                &role_store_id,
            ],
        )
        .await
        .map_err(|e| {
            ErrorBootstrapToko::Database(format!("gagal menyimpan role_assignment: {e}"))
        })?;

        let sync_seq_pengguna = StorePg::catat_perubahan_sync_tx(
            &tx,
            data.tenant_id,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Pengguna {
                user_id,
                name: data.user_name.clone(),
                pin_hash: data.pin_hash,
                active: true,
            },
        )
        .await
        .map_err(|e| {
            ErrorBootstrapToko::Database(format!("gagal mencatat app_user ke sync_change_log: {e}"))
        })?;

        let sync_seq_peran = StorePg::catat_perubahan_sync_tx(
            &tx,
            data.tenant_id,
            OperasiSync::Upsert,
            &PerubahanAmanKasir::Peran {
                user_id,
                role: data.role.clone(),
                store_id: role_store_id,
            },
        )
        .await
        .map_err(|e| {
            ErrorBootstrapToko::Database(format!(
                "gagal mencatat role_assignment ke sync_change_log: {e}"
            ))
        })?;

        tx.commit().await.map_err(|e| {
            ErrorBootstrapToko::Database(format!("gagal menyimpan transaksi bootstrap: {e}"))
        })?;

        Ok(HasilBootstrapToko {
            tenant_id: data.tenant_id,
            store_id,
            user_id,
            store_code: data.store_code,
            role: data.role,
            sync_seq_pengguna,
            sync_seq_peran,
        })
    }
}
