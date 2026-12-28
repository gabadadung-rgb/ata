//! Penyimpanan PostgreSQL 19 untuk menerima perintah kasir.
//!
//! Mengikuti `docs/Rancangan_Ata_revisi.md` bagian 10, 10.1, 10.2,
//! `docs/Rancangan_Ata_teknis.md` bagian 2.1–2.4, `ADR-0014`, dan `ADR-0016`.
//!
//! Catatan keamanan:
//! - Koneksi wajib memakai peran `ata_app` (bukan superuser, tanpa `BYPASSRLS`).
//! - Setiap transaksi wajib menjalankan `set_config('app.tenant_id', $1, true)`
//!   (setara `SET LOCAL app.tenant_id`) sebelum menyentuh tabel mana pun.

use crate::csv_import::{
    ErrorParseCsv, HasilImporCsv, ItemKatalogKasir, format_cost_e4, id_sumber_stok_awal,
    parse_csv_produk,
};
use crate::downlink::{
    ErrorDownlink, HalamanKatalogKasir, OperasiSync, PerubahanAmanKasir, bangun_downlink_change,
};
use crate::enroll::{
    BalasanDaftarPerangkat, DaftarPerangkatMasuk, KodeDaftarBaru, StatusPerangkat,
    buat_kode_daftar_acak, validasi_masa_berlaku_detik, verifikasi_bukti_kunci,
};
use crate::partisi::{SQL_LOCK_TIMEOUT, apakah_lock_timeout};
use crate::proto_api::{
    BalasanPerintah, PerintahMasuk, cek_id_16, format_qty_milli, format_tanggal_bisnis,
};
use ata_core::perintah::{
    CashMoveBody, CashMoveCategory, CheckpointBody, CheckpointKind, CommandHeader, CommandType,
    ErrorPerintah, PANJANG_HASH, PaymentMethod, PerintahTersandi, SaleCompleteBody,
    SessionCloseBody, SessionOpenBody, VERSI_FORMAT_V1, hash_awal, verifikasi_perintah,
};
use ata_core::sinkron_turun::proto::{DownlinkEnvelope, DownlinkPacket};
use ata_core::sinkron_turun::{
    BATAS_MAKS_BYTE_PAKET, BATAS_MAKS_PERUBAHAN_PAKET, bungkus_paket_online,
};
use ata_core::uang::{
    BarisKeranjang, Diskon, ErrorUang, JumlahMilli, Rupiah, hitung_kembalian,
    hitung_total_keranjang,
};
use core::fmt;
use deadpool_postgres::{Pool, Transaction};
use prost::Message;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Kesalahan saat memproses perintah pada lapisan penyimpanan.
#[derive(Debug)]
pub enum ErrorStore {
    /// Permintaan rusak secara struktural (header Protobuf tidak terbaca, dll.).
    MasukanTidakValid(String),
    /// Gangguan sementara (mis. `lock_timeout` saat membuat partisi); aman dikirim ulang.
    Sementara(String),
    /// Kesalahan pool atau query PostgreSQL.
    Database(String),
}

impl fmt::Display for ErrorStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MasukanTidakValid(pesan) => write!(f, "masukan tidak valid: {pesan}"),
            Self::Sementara(pesan) => write!(f, "sementara tidak tersedia: {pesan}"),
            Self::Database(pesan) => write!(f, "kesalahan database: {pesan}"),
        }
    }
}

impl std::error::Error for ErrorStore {}

/// Kesalahan saat membuat atau menukar kode pendaftaran perangkat.
#[derive(Debug)]
pub enum ErrorDaftar {
    /// Masukan tidak valid (kode perangkat kosong, masa berlaku di luar batas).
    MasukanTidakValid(String),
    /// Pembuat kode tidak punya peran `owner` atau `manager` aktif.
    TidakBerwenang(String),
    /// Tanda tangan bukti kepemilikan kunci publik Ed25519 tidak valid.
    BuktiKunciTidakValid(String),
    /// Kode daftar tidak ditemukan untuk tenant tersebut.
    KodeTidakDitemukan,
    /// Kode daftar sudah pernah digunakan.
    KodeSudahDipakai,
    /// Kode daftar sudah dicabut.
    KodeDicabut,
    /// Kode daftar sudah kedaluwarsa.
    KodeKedaluwarsa,
    /// `device_code` atau `public_key` sudah terpakai.
    KonflikPerangkat(String),
    /// Kesalahan pool atau query PostgreSQL.
    Database(String),
}

impl fmt::Display for ErrorDaftar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MasukanTidakValid(p) => write!(f, "masukan pendaftaran tidak valid: {p}"),
            Self::TidakBerwenang(p) => write!(f, "tidak berwenang membuat kode daftar: {p}"),
            Self::BuktiKunciTidakValid(p) => write!(f, "bukti kunci tidak valid: {p}"),
            Self::KodeTidakDitemukan => write!(f, "kode daftar tidak ditemukan"),
            Self::KodeSudahDipakai => write!(f, "kode daftar sudah pernah dipakai"),
            Self::KodeDicabut => write!(f, "kode daftar sudah dicabut"),
            Self::KodeKedaluwarsa => write!(f, "kode daftar sudah kedaluwarsa"),
            Self::KonflikPerangkat(p) => write!(f, "konflik data perangkat: {p}"),
            Self::Database(p) => write!(f, "kesalahan database: {p}"),
        }
    }
}

impl std::error::Error for ErrorDaftar {}

/// Pembungkus pool koneksi PostgreSQL dengan peran `ata_app`.
#[derive(Clone)]
pub struct StorePg {
    pool: Pool,
}

impl StorePg {
    #[must_use]
    pub fn baru(pool: Pool) -> Self {
        Self { pool }
    }

    pub(crate) fn pool(&self) -> &Pool {
        &self.pool
    }

    /// Membaca status perangkat (`status`, `last_seq`, `durable_seq`) secara baca-saja
    /// di bawah peran `ata_app` dan `set_config('app.tenant_id', $1, true)` (*fail-closed*).
    pub async fn status_perangkat(
        &self,
        tenant_id: Uuid,
        device_id: Uuid,
    ) -> Result<Option<crate::proto_api::BalasanStatusPerangkat>, ErrorStore> {
        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal mengambil koneksi pool: {e}")))?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal memulai transaksi: {e}")))?;

        let tenant_str = tenant_id.to_string();
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_str],
        )
        .await
        .map_err(|e| ErrorStore::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let row = tx
            .query_opt(
                "SELECT status, last_seq
                 FROM device
                 WHERE tenant_id = $1 AND device_id = $2",
                &[&tenant_id, &device_id],
            )
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal membaca status perangkat: {e}")))?;

        tx.commit().await.map_err(|e| {
            ErrorStore::Database(format!("gagal commit transaksi baca status: {e}"))
        })?;

        let Some(r) = row else {
            return Ok(None);
        };
        let status: String = r.get(0);
        let last_seq_i64: i64 = r.get(1);
        let last_seq = u64::try_from(last_seq_i64)
            .map_err(|_| ErrorStore::Database("last_seq perangkat negatif".to_owned()))?;

        Ok(Some(crate::proto_api::BalasanStatusPerangkat {
            device_id: device_id.to_string(),
            status,
            last_seq,
            durable_seq: crate::proto_api::DURABLE_SEQ_AWAL,
        }))
    }

    /// Memproses satu perintah sesuai alur `revisi 10.2`, `teknis 2.4`, dan `BUG-0013`.
    pub async fn terima_perintah(
        &self,
        perintah: &PerintahMasuk,
    ) -> Result<BalasanPerintah, ErrorStore> {
        let header = CommandHeader::decode(perintah.header.as_slice())
            .map_err(|e| ErrorStore::MasukanTidakValid(format!("decode header gagal: {e}")))?;

        let (tenant_id, tenant_bytes) =
            cek_id_16(&header.tenant_id, "tenant_id").map_err(ErrorStore::MasukanTidakValid)?;
        let (store_id, _) =
            cek_id_16(&header.store_id, "store_id").map_err(ErrorStore::MasukanTidakValid)?;
        let (device_id, device_bytes) =
            cek_id_16(&header.device_id, "device_id").map_err(ErrorStore::MasukanTidakValid)?;

        // Format tanggal mentah (YYYY-MM-DD) bila memenuhi rentang dasar; None bila di luar format.
        let tgl_bisnis_awal = format_tanggal_bisnis(header.business_date).ok();
        let kalender_valid = tanggal_kalender_valid(header.business_date);

        // Pra-cek ringan (tanpa kunci berat pada tabel induk):
        // - Perangkat wajib terdaftar, cocok store_id, dan berstatus 'active' sebelum
        //   boleh memicu pembuatan partisi bulan lama.
        // - Mengambil last_seq asli perangkat agar balasan UNSUPPORTED_VERSION juga akurat.
        // - Mengambil batas atas business_date dari jam UTC PostgreSQL.
        let (perlu_buat_partisi, batas_atas_utc) = {
            let mut cek_client =
                self.pool.get().await.map_err(|e| {
                    ErrorStore::Sementara(format!("gagal mengambil koneksi pool: {e}"))
                })?;
            let cek_tx = cek_client.transaction().await.map_err(|e| {
                ErrorStore::Database(format!("gagal membuka transaksi pra-cek: {e}"))
            })?;
            cek_tx
                .execute(
                    "SELECT set_config('app.tenant_id', $1, true)",
                    &[&tenant_id.to_string()],
                )
                .await
                .map_err(|e| ErrorStore::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

            let cek_dev = cek_tx
                .query_opt(
                    "SELECT store_id, status, last_seq \
                     FROM device \
                     WHERE tenant_id = $1 AND device_id = $2",
                    &[&tenant_id, &device_id],
                )
                .await
                .map_err(|e| map_err_store("gagal memeriksa device", &e))?;

            let Some(drow) = cek_dev else {
                return Ok(BalasanPerintah::device_rejected(
                    0,
                    "perangkat tidak terdaftar untuk tenant ini",
                ));
            };
            let db_store_id: Uuid = drow.get(0);
            let status: String = drow.get(1);
            let db_last_seq: i64 = drow.get(2);
            let last_seq_awal = u64::try_from(db_last_seq).map_err(|_| {
                ErrorStore::Database(format!("last_seq negatif di DB: {db_last_seq}"))
            })?;

            if db_store_id != store_id {
                return Ok(BalasanPerintah::device_rejected(
                    last_seq_awal,
                    "store_id perintah tidak cocok dengan perangkat",
                ));
            }
            if status != "active" {
                return Ok(BalasanPerintah::device_rejected(
                    last_seq_awal,
                    format!("status perangkat adalah '{status}'"),
                ));
            }

            // Koreksi #2: UNSUPPORTED_VERSION wajib membawa last_seq perangkat yang asli.
            if header.format_version != VERSI_FORMAT_V1 {
                return Ok(BalasanPerintah::unsupported_version(
                    last_seq_awal,
                    header.format_version,
                ));
            }

            let batas_row = cek_tx
                .query_one(
                    "SELECT to_char((now() AT TIME ZONE 'UTC')::date + 31, 'YYYY-MM-DD')",
                    &[],
                )
                .await
                .map_err(|e| map_err_store("gagal membaca batas business_date UTC", &e))?;
            let batas_atas: String = batas_row.get(0);

            let perlu = if header.device_seq > last_seq_awal
                && header.device_seq == last_seq_awal.saturating_add(1)
                && kalender_valid
                && let Some(ref tgl_iso) = tgl_bisnis_awal
                && dalam_batas_business_date(tgl_iso, &batas_atas)
            {
                let lengkap = partisi_bulanan_lengkap(&cek_tx, tgl_iso)
                    .await
                    .map_err(ErrorStore::Database)?;
                !lengkap
            } else {
                false
            };

            cek_tx.commit().await.map_err(|e| {
                ErrorStore::Database(format!("gagal commit transaksi pra-cek: {e}"))
            })?;
            (perlu, batas_atas)
        };

        if header.device_seq == 0 {
            return Err(ErrorStore::MasukanTidakValid(
                "device_seq wajib mulai dari 1".to_owned(),
            ));
        }

        if perlu_buat_partisi && let Some(ref tgl_iso) = tgl_bisnis_awal {
            self.pastikan_partisi_bulan_terpisah(tenant_id, tgl_iso)
                .await?;
        }

        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorStore::Sementara(format!("gagal mengambil koneksi pool: {e}")))?;

        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal membuka transaksi: {e}")))?;

        // Pilihan A (fail-closed): set tenant_id di awal transaksi sebelum SAVEPOINT pertama.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorStore::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        // 1) Kunci baris perangkat (FOR UPDATE) agar urutan per perangkat selalu terjaga.
        let baris_perangkat = tx
            .query_opt(
                "SELECT store_id, status, last_seq, last_hash \
                 FROM device \
                 WHERE tenant_id = $1 AND device_id = $2 \
                 FOR UPDATE",
                &[&tenant_id, &device_id],
            )
            .await
            .map_err(|e| map_err_store("gagal mengunci baris device", &e))?;

        let Some(row) = baris_perangkat else {
            return Ok(BalasanPerintah::device_rejected(
                0,
                "perangkat tidak terdaftar untuk tenant ini",
            ));
        };

        let db_store_id: Uuid = row.get(0);
        let status: String = row.get(1);
        let db_last_seq: i64 = row.get(2);
        let db_last_hash: Option<Vec<u8>> = row.get(3);

        let last_seq = u64::try_from(db_last_seq)
            .map_err(|_| ErrorStore::Database(format!("last_seq negatif di DB: {db_last_seq}")))?;

        if db_store_id != store_id {
            return Ok(BalasanPerintah::device_rejected(
                last_seq,
                "store_id perintah tidak cocok dengan perangkat",
            ));
        }

        if status != "active" {
            return Ok(BalasanPerintah::device_rejected(
                last_seq,
                format!("status perangkat adalah '{status}'"),
            ));
        }

        if header.format_version != VERSI_FORMAT_V1 {
            return Ok(BalasanPerintah::unsupported_version(
                last_seq,
                header.format_version,
            ));
        }

        // 2) Kiriman ulang: device_seq <= last_seq.
        if header.device_seq <= last_seq {
            let seq_i64 = i64::try_from(header.device_seq)
                .map_err(|_| ErrorStore::MasukanTidakValid("device_seq melebihi i64".to_owned()))?;

            let log_row = tx
                .query_opt(
                    "SELECT payload_hash \
                     FROM command_log \
                     WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3 \
                     ORDER BY received_at DESC \
                     LIMIT 1",
                    &[&tenant_id, &device_id, &seq_i64],
                )
                .await
                .map_err(|e| map_err_store("gagal membaca command_log", &e))?;

            if let Some(log) = log_row {
                let hash_lama: Vec<u8> = log.get(0);
                if hash_lama.as_slice() == perintah.hash.as_slice() {
                    return Ok(BalasanPerintah::duplicate(last_seq));
                }
                simpan_karantina(
                    &tx,
                    tenant_id,
                    device_id,
                    seq_i64,
                    perintah,
                    "hash berbeda pada nomor urut yang sudah tercatat",
                )
                .await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina duplikat: {e}"))
                })?;
                return Ok(BalasanPerintah::hash_mismatch(
                    last_seq,
                    "hash berbeda pada nomor urut yang sudah tercatat",
                ));
            }

            // Cek apakah nomor urut lama ini sudah dikarantina / dilewati lewat tombstone.
            let q_row = tx
                .query_opt(
                    "SELECT declared_hash, reason, (skipped_at IS NOT NULL) \
                     FROM quarantined_command \
                     WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3",
                    &[&tenant_id, &device_id, &seq_i64],
                )
                .await
                .map_err(|e| map_err_store("gagal membaca quarantined_command", &e))?;

            if let Some(q) = q_row {
                let q_hash: Option<Vec<u8>> = q.get(0);
                let q_reason: String = q.get(1);
                let sudah_dilewati: bool = q.get(2);
                if sudah_dilewati {
                    if q_hash.as_deref() == Some(perintah.hash.as_slice()) {
                        return Ok(BalasanPerintah::duplicate(last_seq));
                    }
                    return Ok(BalasanPerintah::hash_mismatch(
                        last_seq,
                        "hash berbeda pada nomor urut yang sudah dilewati",
                    ));
                }
                return Ok(BalasanPerintah::quarantined(last_seq, q_reason));
            }

            simpan_karantina(
                &tx,
                tenant_id,
                device_id,
                seq_i64,
                perintah,
                "nomor urut lama tidak ditemukan di command_log",
            )
            .await?;
            tx.commit().await.map_err(|e| {
                ErrorStore::Database(format!("gagal commit karantina nomor lama: {e}"))
            })?;
            return Ok(BalasanPerintah::hash_mismatch(
                last_seq,
                "nomor urut lama tidak ditemukan di command_log",
            ));
        }

        // 3) Nomor melompat: device_seq > last_seq + 1.
        let diharapkan = last_seq.saturating_add(1);
        if header.device_seq > diharapkan {
            return Ok(BalasanPerintah::gap(last_seq));
        }

        let seq_i64 = i64::try_from(header.device_seq)
            .map_err(|_| ErrorStore::MasukanTidakValid("device_seq melebihi i64".to_owned()))?;

        // 4) Periksa sambungan prev_hash dan hash perintah memakai ata-core.
        let prev_diharapkan: [u8; PANJANG_HASH] = if last_seq == 0 {
            hash_awal(&tenant_bytes, &device_bytes)
        } else {
            let Some(ref h) = db_last_hash else {
                simpan_karantina(
                    &tx,
                    tenant_id,
                    device_id,
                    seq_i64,
                    perintah,
                    "last_hash perangkat kosong padahal last_seq > 0",
                )
                .await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina last_hash: {e}"))
                })?;
                return Ok(BalasanPerintah::hash_mismatch(
                    last_seq,
                    "last_hash perangkat tidak konsisten",
                ));
            };
            match h.as_slice().try_into() {
                Ok(arr) => arr,
                Err(_) => {
                    simpan_karantina(
                        &tx,
                        tenant_id,
                        device_id,
                        seq_i64,
                        perintah,
                        "panjang last_hash perangkat bukan 32 byte",
                    )
                    .await?;
                    tx.commit().await.map_err(|e| {
                        ErrorStore::Database(format!("gagal commit karantina last_hash: {e}"))
                    })?;
                    return Ok(BalasanPerintah::hash_mismatch(
                        last_seq,
                        "panjang last_hash perangkat tidak valid",
                    ));
                }
            }
        };

        if perintah.prev_hash != prev_diharapkan {
            simpan_karantina(
                &tx,
                tenant_id,
                device_id,
                seq_i64,
                perintah,
                "prev_hash tidak tersambung dengan ujung rantai",
            )
            .await?;
            tx.commit().await.map_err(|e| {
                ErrorStore::Database(format!("gagal commit karantina prev_hash: {e}"))
            })?;
            return Ok(BalasanPerintah::hash_mismatch(
                last_seq,
                "prev_hash tidak tersambung dengan ujung rantai",
            ));
        }

        let perintah_tersandi = PerintahTersandi {
            header: perintah.header.clone(),
            body: perintah.body.clone(),
            prev_hash: perintah.prev_hash,
            hash: perintah.hash,
        };

        // Koreksi #1: Pisahkan jenis kegagalan verifikasi_perintah:
        // - Hash/rantai rusak -> HASH_MISMATCH (karantina)
        // - Jenis 6-11 (hanya bila hash sah) -> UNSUPPORTED_VERSION (tanpa karantina)
        // - Jenis tak dikenal / body rusak / tanggal format salah -> QUARANTINED (karantina)
        if let Err(err) = verifikasi_perintah(&perintah_tersandi) {
            return match err {
                ErrorPerintah::HashTidakCocok
                | ErrorPerintah::RantaiPutus { .. }
                | ErrorPerintah::UrutanTidakSesuai { .. } => {
                    let alasan = format!("verifikasi perintah gagal: {err}");
                    simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                    tx.commit().await.map_err(|e| {
                        ErrorStore::Database(format!("gagal commit karantina verifikasi: {e}"))
                    })?;
                    Ok(BalasanPerintah::hash_mismatch(last_seq, alasan))
                }
                ErrorPerintah::JenisPerintahBelumDidukung(kode) => {
                    Ok(BalasanPerintah::unsupported_command_type(last_seq, kode))
                }
                ErrorPerintah::VersiTidakDidukung(versi) => {
                    Ok(BalasanPerintah::unsupported_version(last_seq, versi))
                }
                lainnya => {
                    let alasan = format!("PERMANENT_INVALID_COMMAND: {lainnya}");
                    simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                    tx.commit().await.map_err(|e| {
                        ErrorStore::Database(format!("gagal commit karantina body/jenis: {e}"))
                    })?;
                    Ok(BalasanPerintah::quarantined(last_seq, alasan))
                }
            };
        }

        // Cek batas business_date setelah rantai hash terbukti sah.
        let tgl_bisnis = match tgl_bisnis_awal {
            Some(ref tgl) if kalender_valid && dalam_batas_business_date(tgl, &batas_atas_utc) => {
                tgl.as_str()
            }
            Some(ref tgl) => {
                let alasan = format!(
                    "INVALID_BUSINESS_DATE: business_date {tgl} di luar batas valid ({BATAS_BAWAH_BUSINESS_DATE} s.d. {batas_atas_utc})"
                );
                simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina business_date: {e}"))
                })?;
                return Ok(BalasanPerintah::quarantined(last_seq, alasan));
            }
            None => {
                let alasan = format!(
                    "INVALID_BUSINESS_DATE: business_date {} tidak valid",
                    header.business_date
                );
                simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina business_date: {e}"))
                })?;
                return Ok(BalasanPerintah::quarantined(last_seq, alasan));
            }
        };

        // 5) Buat SAVEPOINT sebelum menulis command_log dan tabel domain.
        //    Bila gagal error permanen, ROLLBACK TO SAVEPOINT membersihkan seluruh data
        //    setengah jadi sambil mempertahankan app.tenant_id dan kunci FOR UPDATE device.
        tx.batch_execute("SAVEPOINT sebelum_terapkan;")
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal membuat SAVEPOINT: {e}")))?;

        let konteks = KonteksTerapkan {
            tenant_id,
            store_id,
            device_id,
            device_seq: seq_i64,
            actor_user_id: cek_id_16(&header.actor_user_id, "actor_user_id")
                .map_err(ErrorStore::MasukanTidakValid)?
                .0,
            command_id: cek_id_16(&header.command_id, "command_id")
                .map_err(ErrorStore::MasukanTidakValid)?
                .0,
            command_type: header.command_type,
            occurred_at_ms: header.occurred_at_ms,
            tgl_bisnis,
        };

        match terapkan_perintah_domain(&tx, &konteks, perintah).await {
            Ok(()) => {
                tx.batch_execute("RELEASE SAVEPOINT sebelum_terapkan;")
                    .await
                    .map_err(|e| ErrorStore::Database(format!("gagal melepas SAVEPOINT: {e}")))?;
                tx.commit()
                    .await
                    .map_err(|e| ErrorStore::Database(format!("gagal commit transaksi: {e}")))?;
                Ok(BalasanPerintah::accepted(header.device_seq))
            }
            Err(ErrorDomain::Permanen(alasan)) => {
                tx.batch_execute("ROLLBACK TO SAVEPOINT sebelum_terapkan;")
                    .await
                    .map_err(|e| {
                        ErrorStore::Database(format!("gagal rollback ke SAVEPOINT: {e}"))
                    })?;
                simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina error permanen: {e}"))
                })?;
                Ok(BalasanPerintah::quarantined(last_seq, alasan))
            }
            Err(ErrorDomain::Sementara(pesan)) => Err(ErrorStore::Sementara(pesan)),
            Err(ErrorDomain::TidakDikenal(pesan)) => Err(ErrorStore::Database(pesan)),
        }
    }

    /// Membuat kode daftar sekali pakai (fungsi internal; belum dibuka sebagai endpoint HTTP).
    /// Hanya menyimpan `code_hash` BLAKE3 32 byte, bukan teks kode asli.
    pub async fn buat_kode_daftar(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
        device_code: &str,
        created_by: Uuid,
        masa_berlaku_detik: i64,
    ) -> Result<KodeDaftarBaru, ErrorDaftar> {
        let kode_perangkat = crate::enroll::validasi_device_code(device_code)
            .map_err(ErrorDaftar::MasukanTidakValid)?;
        let masa_berlaku = validasi_masa_berlaku_detik(masa_berlaku_detik)
            .map_err(ErrorDaftar::MasukanTidakValid)?;

        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal mengambil koneksi pool: {e}")))?;

        crate::bootstrap::pastikan_peran_bukan_admin(&client)
            .await
            .map_err(|e| ErrorDaftar::Database(e.to_string()))?;

        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal membuka transaksi: {e}")))?;

        // Pilihan A (fail-closed): set tenant_id di awal transaksi sebelum query pertama.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDaftar::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        // Pastikan pembuat kode aktif dan memiliki peran owner atau manager untuk toko ini.
        let berwenang = tx
            .query_opt(
                "SELECT 1 \
                 FROM app_user u \
                 JOIN role_assignment r \
                   ON r.tenant_id = u.tenant_id AND r.user_id = u.user_id \
                 WHERE u.tenant_id = $1 \
                   AND u.user_id = $2 \
                   AND u.active = true \
                   AND r.role IN ('owner', 'manager') \
                   AND (r.store_id IS NULL OR r.store_id = $3) \
                 LIMIT 1",
                &[&tenant_id, &created_by, &store_id],
            )
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal memeriksa peran pembuat: {e}")))?;

        if berwenang.is_none() {
            return Err(ErrorDaftar::TidakBerwenang(
                "pengguna bukan owner atau manager aktif untuk toko ini".to_owned(),
            ));
        }

        // Pastikan device_code belum terpakai di tabel device (kode perangkat tidak dipakai ulang).
        let sudah_ada = tx
            .query_opt(
                "SELECT 1 FROM device \
                 WHERE tenant_id = $1 AND store_id = $2 AND device_code = $3 \
                 LIMIT 1",
                &[&tenant_id, &store_id, &kode_perangkat],
            )
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal memeriksa device_code: {e}")))?;

        if sudah_ada.is_some() {
            return Err(ErrorDaftar::KonflikPerangkat(
                "device_code sudah dipakai perangkat lain di toko ini".to_owned(),
            ));
        }

        let (enrollment_code, code_hash) =
            buat_kode_daftar_acak().map_err(ErrorDaftar::Database)?;
        let code_id = Uuid::now_v7();
        let hash_bytes = code_hash.as_slice();

        let hasil_insert = tx
            .execute(
                "INSERT INTO device_enrollment_code \
                   (tenant_id, code_id, store_id, device_code, code_hash, expires_at, created_by) \
                 VALUES ($1, $2, $3, $4, $5, now() + ($6::bigint * interval '1 second'), $7)",
                &[
                    &tenant_id,
                    &code_id,
                    &store_id,
                    &kode_perangkat,
                    &hash_bytes,
                    &masa_berlaku,
                    &created_by,
                ],
            )
            .await;

        if let Err(e) = hasil_insert {
            if let Some(db_err) = e.as_db_error()
                && db_err.code().code() == "23505"
            {
                return Err(ErrorDaftar::KonflikPerangkat(
                    "kode daftar aktif untuk device_code ini sudah ada".to_owned(),
                ));
            }
            return Err(ErrorDaftar::Database(format!(
                "gagal menyimpan kode daftar: {e}"
            )));
        }

        tx.commit()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal commit kode daftar: {e}")))?;

        Ok(KodeDaftarBaru {
            code_id,
            enrollment_code,
            code_hash,
        })
    }

    /// Menukar kode daftar sekali pakai dengan baris `device` baru secara atomik.
    /// Memakai `FOR UPDATE` pada baris kode daftar sehingga dua request paralel
    /// tidak pernah bisa memakai kode yang sama.
    pub async fn tukar_kode_daftar(
        &self,
        masuk: &DaftarPerangkatMasuk,
    ) -> Result<BalasanDaftarPerangkat, ErrorDaftar> {
        // Verifikasi bukti kepemilikan kunci Ed25519 sebelum menyentuh database.
        verifikasi_bukti_kunci(masuk).map_err(ErrorDaftar::BuktiKunciTidakValid)?;

        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal mengambil koneksi pool: {e}")))?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal membuka transaksi: {e}")))?;

        // Pilihan A (fail-closed): set tenant_id di awal transaksi sebelum query pertama.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&masuk.tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDaftar::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let hash_bytes = masuk.code_hash.as_slice();
        let baris = tx
            .query_opt(
                "SELECT code_id, store_id, device_code, \
                        (used_at IS NOT NULL), \
                        (revoked_at IS NOT NULL), \
                        (expires_at <= now()) \
                 FROM device_enrollment_code \
                 WHERE tenant_id = $1 AND code_hash = $2 \
                 FOR UPDATE",
                &[&masuk.tenant_id, &hash_bytes],
            )
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal mengunci kode daftar: {e}")))?;

        let Some(row) = baris else {
            return Err(ErrorDaftar::KodeTidakDitemukan);
        };

        let code_id: Uuid = row.get(0);
        let store_id: Uuid = row.get(1);
        let device_code: String = row.get(2);
        let sudah_dipakai: bool = row.get(3);
        let sudah_dicabut: bool = row.get(4);
        let kedaluwarsa: bool = row.get(5);

        if sudah_dipakai {
            return Err(ErrorDaftar::KodeSudahDipakai);
        }
        if sudah_dicabut {
            return Err(ErrorDaftar::KodeDicabut);
        }
        if kedaluwarsa {
            return Err(ErrorDaftar::KodeKedaluwarsa);
        }

        let device_id = Uuid::now_v7();
        let pub_bytes = masuk.public_key.as_slice();

        let insert_device = tx
            .execute(
                "INSERT INTO device \
                   (tenant_id, device_id, store_id, device_code, public_key, status, last_seq, last_hash) \
                 VALUES ($1, $2, $3, $4, $5, $6, 0, NULL)",
                &[
                    &masuk.tenant_id,
                    &device_id,
                    &store_id,
                    &device_code,
                    &pub_bytes,
                    &StatusPerangkat::Active.sebagai_teks(),
                ],
            )
            .await;

        if let Err(e) = insert_device {
            if let Some(db_err) = e.as_db_error()
                && db_err.code().code() == "23505"
            {
                return Err(ErrorDaftar::KonflikPerangkat(
                    "device_code atau public_key sudah dipakai perangkat lain".to_owned(),
                ));
            }
            return Err(ErrorDaftar::Database(format!(
                "gagal menyimpan perangkat baru: {e}"
            )));
        }

        let updated = tx
            .execute(
                "UPDATE device_enrollment_code \
                 SET used_at = now(), used_by_device_id = $3 \
                 WHERE tenant_id = $1 AND code_id = $2 AND used_at IS NULL",
                &[&masuk.tenant_id, &code_id, &device_id],
            )
            .await
            .map_err(|e| {
                ErrorDaftar::Database(format!("gagal menandai kode daftar terpakai: {e}"))
            })?;

        if updated != 1 {
            return Err(ErrorDaftar::KodeSudahDipakai);
        }

        let row_store = tx
            .query_one(
                "SELECT store_code FROM store WHERE tenant_id = $1 AND store_id = $2",
                &[&masuk.tenant_id, &store_id],
            )
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal membaca store_code: {e}")))?;
        let store_code: String = row_store
            .try_get(0)
            .map_err(|e| ErrorDaftar::Database(format!("kolom store_code tidak terbaca: {e}")))?;

        tx.commit().await.map_err(|e| {
            ErrorDaftar::Database(format!("gagal commit pendaftaran perangkat: {e}"))
        })?;

        Ok(BalasanDaftarPerangkat {
            device_id: device_id.to_string(),
            store_id: store_id.to_string(),
            store_code,
            device_code,
            status: StatusPerangkat::Active,
        })
    }
}

async fn simpan_karantina(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
    perintah: &PerintahMasuk,
    alasan: &str,
) -> Result<(), ErrorStore> {
    let mut payload = Vec::with_capacity(
        perintah
            .prev_hash
            .len()
            .saturating_add(perintah.hash.len())
            .saturating_add(perintah.header.len())
            .saturating_add(perintah.body.len())
            .saturating_add(8),
    );
    payload.extend_from_slice(&perintah.prev_hash);
    payload.extend_from_slice(&perintah.hash);
    let len_header = u32::try_from(perintah.header.len())
        .map_err(|_| ErrorStore::MasukanTidakValid("header terlalu besar".to_owned()))?;
    let len_body = u32::try_from(perintah.body.len())
        .map_err(|_| ErrorStore::MasukanTidakValid("body terlalu besar".to_owned()))?;
    payload.extend_from_slice(&len_header.to_le_bytes());
    payload.extend_from_slice(&perintah.header);
    payload.extend_from_slice(&len_body.to_le_bytes());
    payload.extend_from_slice(&perintah.body);

    let declared_hash = perintah.hash.as_slice();
    tx.execute(
        "INSERT INTO quarantined_command \
         (tenant_id, device_id, device_seq, payload, declared_hash, reason) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (tenant_id, device_id, device_seq) DO NOTHING",
        &[
            &tenant_id,
            &device_id,
            &device_seq,
            &payload,
            &declared_hash,
            &alasan,
        ],
    )
    .await
    .map_err(|e| ErrorStore::Database(format!("gagal menyimpan quarantined_command: {e}")))?;

    Ok(())
}

/// Batas bawah `business_date` selaras dengan `ata_ensure_business_date_partition`.
const BATAS_BAWAH_BUSINESS_DATE: &str = "2020-01-01";

/// Hasil klasifikasi kesalahan saat menerapkan perintah di dalam `SAVEPOINT`.
enum ErrorDomain {
    /// Kesalahan permanen yang terpetakan jelas -> dikarantina (`422 QUARANTINED`).
    Permanen(String),
    /// Kesalahan sementara (mis. partisi hilang, `lock_timeout`, deadlock) -> `503`.
    Sementara(String),
    /// Kesalahan tidak dikenal -> `500`, TIDAK otomatis dikarantina.
    TidakDikenal(String),
}

struct KonteksTerapkan<'a> {
    tenant_id: Uuid,
    store_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
    actor_user_id: Uuid,
    command_id: Uuid,
    command_type: i32,
    occurred_at_ms: i64,
    tgl_bisnis: &'a str,
}

async fn terapkan_perintah_domain(
    tx: &Transaction<'_>,
    k: &KonteksTerapkan<'_>,
    perintah: &PerintahMasuk,
) -> Result<(), ErrorDomain> {
    let hash_bytes = perintah.hash.as_slice();
    tx.execute(
        "INSERT INTO command_log (tenant_id, device_id, device_seq, command_id, payload_hash) \
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &k.tenant_id,
            &k.device_id,
            &k.device_seq,
            &k.command_id,
            &hash_bytes,
        ],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis command_log", &e))?;

    let jenis = CommandType::try_from(k.command_type).map_err(|_| {
        ErrorDomain::Permanen(format!("command_type tidak dikenal: {}", k.command_type))
    })?;

    let (event_type, event_payload) = match jenis {
        CommandType::SessionOpen => {
            proses_session_open(
                tx,
                k.tenant_id,
                k.device_id,
                k.tgl_bisnis,
                k.occurred_at_ms,
                &perintah.body,
            )
            .await?
        }
        CommandType::SaleComplete => {
            let ks = KonteksSale {
                tenant_id: k.tenant_id,
                store_id: k.store_id,
                device_id: k.device_id,
                device_seq: k.device_seq,
                cashier_id: k.actor_user_id,
                tgl_bisnis: k.tgl_bisnis,
                occurred_at_ms: k.occurred_at_ms,
            };
            proses_sale_complete(tx, &ks, perintah).await?
        }
        CommandType::CashMove => {
            let km = KonteksCashMove {
                tenant_id: k.tenant_id,
                device_id: k.device_id,
                device_seq: k.device_seq,
                tgl_bisnis: k.tgl_bisnis,
            };
            proses_cash_move(tx, &km, &perintah.body).await?
        }
        CommandType::SessionClose => {
            proses_session_close(
                tx,
                k.tenant_id,
                k.device_id,
                k.tgl_bisnis,
                k.occurred_at_ms,
                &perintah.body,
            )
            .await?
        }
        CommandType::Checkpoint => {
            proses_checkpoint(tx, k.tenant_id, k.device_id, k.tgl_bisnis, &perintah.body).await?
        }
        _ => {
            return Err(ErrorDomain::Permanen(format!(
                "command_type tidak dikenal atau tidak dapat diterapkan: {}",
                k.command_type
            )));
        }
    };

    tx.execute(
        "INSERT INTO outbox (tenant_id, event_type, payload) VALUES ($1, $2, $3)",
        &[&k.tenant_id, &event_type, &event_payload],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis outbox", &e))?;

    tx.execute(
        "UPDATE device SET last_seq = $3, last_hash = $4 \
         WHERE tenant_id = $1 AND device_id = $2",
        &[&k.tenant_id, &k.device_id, &k.device_seq, &hash_bytes],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal memperbarui last_seq device", &e))?;

    Ok(())
}

/// Memeriksa apakah error PostgreSQL adalah ketiadaan partisi (`23514` tanpa nama
/// constraint dan berasal dari routine `ExecFindPartition`). Tidak bergantung pada
/// bahasa/terjemahan pesan (`lc_messages`).
fn apakah_partisi_hilang_pg(err: &tokio_postgres::Error) -> bool {
    let Some(db_err) = err.as_db_error() else {
        return false;
    };
    db_err.code().code() == "23514"
        && db_err.constraint().is_none()
        && db_err.routine() == Some("ExecFindPartition")
}

/// Memeriksa apakah kode SQLSTATE termasuk gangguan sementara yang aman dikirim ulang.
fn apakah_error_sementara_sqlstate(code: &str) -> bool {
    matches!(
        code,
        "55P03" | "40P01" | "40001" | "53300" | "53100" | "53200" | "57P01" | "57P02" | "57P03"
    ) || code.starts_with("08")
}

/// Memetakan error PostgreSQL di luar jalur `SAVEPOINT` menjadi `Sementara` atau `Database`.
fn map_err_store(konteks: &str, err: &tokio_postgres::Error) -> ErrorStore {
    if apakah_partisi_hilang_pg(err)
        || err
            .code()
            .is_some_and(|c| apakah_error_sementara_sqlstate(c.code()))
    {
        return ErrorStore::Sementara(format!("{konteks}: {err}"));
    }
    ErrorStore::Database(format!("{konteks}: {err}"))
}

/// Mengklasifikasikan error PostgreSQL di dalam `SAVEPOINT` menjadi `Sementara`,
/// `Permanen` (khusus allowlist constraint domain yang terverifikasi di PG 19),
/// atau `TidakDikenal` (default aman: HTTP 500, tidak dikarantina).
fn klasifikasi_error_pg(konteks: &str, err: &tokio_postgres::Error) -> ErrorDomain {
    if apakah_partisi_hilang_pg(err) {
        return ErrorDomain::Sementara(format!(
            "{konteks}: partisi tabel belum tersedia (ExecFindPartition)"
        ));
    }

    let Some(db_err) = err.as_db_error() else {
        return ErrorDomain::TidakDikenal(format!("{konteks}: {err}"));
    };

    let code = db_err.code().code();
    if apakah_error_sementara_sqlstate(code) {
        return ErrorDomain::Sementara(format!("{konteks}: gangguan sementara ({code}): {err}"));
    }

    if let Some(nama_constraint) = db_err.constraint()
        && let Some(kode_alasan) = klasifikasi_constraint_permanen(code, nama_constraint)
    {
        return ErrorDomain::Permanen(format!(
            "{kode_alasan}: {konteks} (constraint {nama_constraint}, SQLSTATE {code})"
        ));
    }

    if matches!(code, "22P02" | "22003" | "22007" | "22008") {
        return ErrorDomain::Permanen(format!("INVALID_DATA_FORMAT: {konteks} (SQLSTATE {code})"));
    }

    ErrorDomain::TidakDikenal(format!("{konteks}: {err}"))
}

/// Daftar putih (allowlist) constraint domain permanen hasil verifikasi `pg_constraint` PG 19.
/// Constraint di luar daftar ini WAJIB dianggap `TidakDikenal` (`500 DATABASE_ERROR`).
fn klasifikasi_constraint_permanen(code: &str, nama: &str) -> Option<&'static str> {
    match code {
        "23505" => {
            if nama == "payment_ref_pkey" {
                return Some("DUPLICATE_PROVIDER_REF");
            }
            if matches!(
                nama,
                "cash_session_pkey"
                    | "cash_movement_pkey"
                    | "session_review_flag_pkey"
                    | "sale_amount_review_flag_pkey"
            ) {
                return Some("DUPLICATE_DOMAIN_KEY");
            }
            if cocok_constraint_partisi_bulanan(nama, "sale", "pkey")
                || cocok_constraint_partisi_bulanan(
                    nama,
                    "sale",
                    "tenant_id_business_date_receipt_no_key",
                )
                || cocok_constraint_partisi_bulanan(nama, "sale_line", "pkey")
                || cocok_constraint_partisi_bulanan(nama, "payment", "pkey")
                || cocok_constraint_partisi_bulanan(nama, "payment_event", "pkey")
                || cocok_constraint_partisi_bulanan(nama, "stock_movement", "pkey")
                || cocok_constraint_partisi_bulanan(nama, "chain_checkpoint", "pkey")
            {
                return Some("DUPLICATE_DOMAIN_KEY");
            }
            None
        }
        "23503" => match nama {
            "sale_tenant_id_session_id_fkey"
            | "payment_tenant_id_session_id_fkey"
            | "cash_movement_tenant_id_session_id_fkey"
            | "session_review_flag_tenant_id_session_id_fkey"
            | "sale_amount_review_flag_tenant_id_session_id_fkey" => Some("FK_SESSION_NOT_FOUND"),
            "sale_line_tenant_id_product_id_fkey" => Some("FK_PRODUCT_NOT_FOUND"),
            _ => None,
        },
        "23514" => match nama {
            "sale_line_qty_check" => Some("CHECK_SALE_QTY_INVALID"),
            "payment_method_check" => Some("CHECK_PAYMENT_METHOD_INVALID"),
            "chain_checkpoint_kind_check"
            | "chain_checkpoint_check"
            | "chain_checkpoint_check1" => Some("CHECK_CHECKPOINT_INVALID"),
            _ => None,
        },
        _ => None,
    }
}

/// Mencocokkan nama constraint pada tabel induk (`<tabel>_<suffix>`) maupun
/// partisi anak bulanan (`<tabel>_YYYY_MM_<suffix>`).
fn cocok_constraint_partisi_bulanan(nama: &str, tabel: &str, suffix: &str) -> bool {
    let Some(sisa) = nama.strip_prefix(tabel).and_then(|s| s.strip_prefix('_')) else {
        return false;
    };
    if sisa == suffix {
        return true;
    }
    let Some(tanpa_suffix) = sisa.strip_suffix(suffix).and_then(|s| s.strip_suffix('_')) else {
        return false;
    };
    let b = tanpa_suffix.as_bytes();
    if b.len() != 7 || b[4] != b'_' {
        return false;
    }
    let tahun_ok = b[0..4].iter().all(u8::is_ascii_digit);
    let bulan_ok = b[5].is_ascii_digit() && b[6].is_ascii_digit();
    if !tahun_ok || !bulan_ok {
        return false;
    }
    let bulan = (b[5] - b'0') * 10 + (b[6] - b'0');
    (1..=12).contains(&bulan)
}

/// Memeriksa validitas tanggal kalender Gregorian `YYYYMMDD` (termasuk tahun kabisat).
fn tanggal_kalender_valid(tanggal: u32) -> bool {
    let tahun = tanggal / 10_000;
    let bulan = (tanggal / 100) % 100;
    let hari = tanggal % 100;
    if tahun < 2000 || !(1..=12).contains(&bulan) || hari == 0 {
        return false;
    }
    let kabisat =
        (tahun.is_multiple_of(4) && !tahun.is_multiple_of(100)) || tahun.is_multiple_of(400);
    let maks_hari = match bulan {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if kabisat => 29,
        2 => 28,
        _ => return false,
    };
    hari <= maks_hari
}

/// Membandingkan tanggal ISO `YYYY-MM-DD` terhadap `[2020-01-01 .. batas_atas_utc]`.
fn dalam_batas_business_date(tgl_iso: &str, batas_atas_utc: &str) -> bool {
    tgl_iso >= BATAS_BAWAH_BUSINESS_DATE && tgl_iso <= batas_atas_utc
}

async fn proses_session_open(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    device_id: Uuid,
    tgl_bisnis: &str,
    occurred_at_ms: i64,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let body = SessionOpenBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("decode SessionOpenBody gagal: {e}")))?;
    let (session_id, _) =
        cek_id_16(&body.session_id, "session_id").map_err(ErrorDomain::Permanen)?;

    tx.execute(
        "INSERT INTO cash_session \
         (tenant_id, session_id, device_id, business_date, opened_at, opening_cash) \
         VALUES ($1, $2, $3, $4::text::date, to_timestamp(($5::bigint)::numeric / 1000), $6)",
        &[
            &tenant_id,
            &session_id,
            &device_id,
            &tgl_bisnis,
            &occurred_at_ms,
            &body.opening_cash,
        ],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis cash_session", &e))?;

    Ok((
        "session_opened",
        json!({
            "session_id": session_id.to_string(),
            "device_id": device_id.to_string(),
            "business_date": tgl_bisnis,
            "opening_cash": body.opening_cash,
        }),
    ))
}

/// Snapshot baris `cash_session` yang sudah dikunci dengan `FOR UPDATE`.
struct InfoSesi {
    device_id: Uuid,
    business_date: String,
    sudah_ditutup: bool,
}

/// Hasil validasi `cash_session` untuk `SALE_COMPLETE` dan `CASH_MOVE`.
#[derive(Debug, PartialEq, Eq)]
enum HasilCekSesiTransaksi {
    /// Sesi masih terbuka dan cocok: simpan tanpa tanda periksa.
    Terbuka,
    /// Sesi sudah ditutup: tetap simpan transaksi sah beserta tanda periksa.
    SudahDitutup,
}

/// Mengunci baris `cash_session` dengan `FOR UPDATE`.
/// Urutan kunci baku (anti-deadlock): `device` -> `cash_session` -> `stock_balance`.
async fn kunci_sesi(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    session_id: Uuid,
    alasan_tidak_ada: &'static str,
) -> Result<InfoSesi, ErrorDomain> {
    let baris = tx
        .query_opt(
            "SELECT device_id, business_date::text, (closed_at IS NOT NULL) \
             FROM cash_session \
             WHERE tenant_id = $1 AND session_id = $2 \
             FOR UPDATE",
            &[&tenant_id, &session_id],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal mengunci cash_session", &e))?;

    let Some(row) = baris else {
        return Err(ErrorDomain::Permanen(alasan_tidak_ada.to_owned()));
    };

    Ok(InfoSesi {
        device_id: row.get(0),
        business_date: row.get(1),
        sudah_ditutup: row.get(2),
    })
}

/// Validasi kepemilikan perangkat, `business_date`, dan status buka/tutup sesi
/// untuk perintah transaksi (`SALE_COMPLETE` dan `CASH_MOVE`).
fn validasi_sesi_transaksi(
    sesi: &InfoSesi,
    device_id: Uuid,
    tgl_bisnis: &str,
) -> Result<HasilCekSesiTransaksi, ErrorDomain> {
    if sesi.device_id != device_id {
        return Err(ErrorDomain::Permanen(
            "SESSION_DEVICE_MISMATCH: session_id dimiliki perangkat lain".to_owned(),
        ));
    }
    if sesi.business_date != tgl_bisnis {
        return Err(ErrorDomain::Permanen(format!(
            "BUSINESS_DATE_MISMATCH: business_date {tgl_bisnis} berbeda dari cash_session ({})",
            sesi.business_date
        )));
    }
    if sesi.sudah_ditutup {
        Ok(HasilCekSesiTransaksi::SudahDitutup)
    } else {
        Ok(HasilCekSesiTransaksi::Terbuka)
    }
}

/// Validasi kepemilikan perangkat, `business_date`, dan status belum ditutup
/// untuk perintah `SESSION_CLOSE`.
fn validasi_sesi_tutup(
    sesi: &InfoSesi,
    device_id: Uuid,
    tgl_bisnis: &str,
) -> Result<(), ErrorDomain> {
    if sesi.device_id != device_id {
        return Err(ErrorDomain::Permanen(
            "SESSION_DEVICE_MISMATCH: session_id dimiliki perangkat lain".to_owned(),
        ));
    }
    if sesi.business_date != tgl_bisnis {
        return Err(ErrorDomain::Permanen(format!(
            "BUSINESS_DATE_MISMATCH: business_date {tgl_bisnis} berbeda dari cash_session ({})",
            sesi.business_date
        )));
    }
    if sesi.sudah_ditutup {
        return Err(ErrorDomain::Permanen(
            "SESSION_ALREADY_CLOSED: session_id sudah ditutup sebelumnya".to_owned(),
        ));
    }
    Ok(())
}

struct KonteksTandaPeriksa<'a> {
    tenant_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
    session_id: Uuid,
    sale_id: Option<Uuid>,
    movement_id: Option<Uuid>,
    tgl_bisnis: &'a str,
    amount: i64,
    reason: &'static str,
}

/// Mencatat tanda periksa dalam transaksi yang sama dengan transaksi penjualan/kas.
/// `session_closed_at` disalin langsung dari `cash_session.closed_at` (presisi penuh).
async fn tulis_tanda_periksa_sesi(
    tx: &Transaction<'_>,
    p: &KonteksTandaPeriksa<'_>,
) -> Result<(), ErrorDomain> {
    let terdampak = tx
        .execute(
            "INSERT INTO session_review_flag \
             (tenant_id, device_id, device_seq, session_id, sale_id, movement_id, \
              business_date, amount, reason, session_closed_at) \
             SELECT $1, $2, $3, $4, $5, $6, $7::text::date, $8, $9, cs.closed_at \
             FROM cash_session cs \
             WHERE cs.tenant_id = $1 AND cs.session_id = $4 AND cs.closed_at IS NOT NULL",
            &[
                &p.tenant_id,
                &p.device_id,
                &p.device_seq,
                &p.session_id,
                &p.sale_id,
                &p.movement_id,
                &p.tgl_bisnis,
                &p.amount,
                &p.reason,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis session_review_flag", &e))?;

    if terdampak != 1 {
        return Err(ErrorDomain::TidakDikenal(
            "gagal mencatat session_review_flag: cash_session tertutup tidak ditemukan".to_owned(),
        ));
    }
    Ok(())
}

struct KonteksCashMove<'a> {
    tenant_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
    tgl_bisnis: &'a str,
}

/// Hasil validasi angka uang `SALE_COMPLETE` (Keputusan 2C & 3B pada `BUG-0015`).
#[derive(Debug, PartialEq, Eq)]
struct HasilValidasiUang {
    expected_total: i64,
    sum_payments: i64,
    expected_change_due: Option<i64>,
    alasan_selisih: Option<String>,
}

/// Menghitung ulang total, pembayaran, dan kembalian memakai fungsi resmi `ata-core`.
/// - Data rusak/mustahil -> `Err(ErrorDomain::Permanen)` (karantina `422 QUARANTINED`).
/// - Selisih angka akhir -> `Ok` dengan `alasan_selisih = Some(...)` (`200 ACCEPTED`
///   disertai baris `sale_amount_review_flag` dalam transaksi yang sama).
fn validasi_uang_penjualan(body: &SaleCompleteBody) -> Result<HasilValidasiUang, ErrorDomain> {
    if body.lines.is_empty() {
        return Err(ErrorDomain::Permanen(
            "INVALID_SALE_LINES: penjualan tidak memiliki baris barang".to_owned(),
        ));
    }
    if body.cart_discount < 0 {
        return Err(ErrorDomain::Permanen(format!(
            "INVALID_CART_DISCOUNT: cart_discount negatif ({})",
            body.cart_discount
        )));
    }
    if body.total < 0 {
        return Err(ErrorDomain::Permanen(format!(
            "INVALID_SALE_TOTAL: total negatif ({})",
            body.total
        )));
    }
    if body.paid < 0 {
        return Err(ErrorDomain::Permanen(format!(
            "INVALID_SALE_PAID: paid negatif ({})",
            body.paid
        )));
    }

    let mut baris_keranjang = Vec::with_capacity(body.lines.len());
    let mut total_pajak: i64 = 0;

    for line in &body.lines {
        if line.tax < 0 {
            return Err(ErrorDomain::Permanen(format!(
                "INVALID_SALE_TAX: pajak baris negatif ({})",
                line.tax
            )));
        }
        total_pajak = total_pajak
            .checked_add(line.tax)
            .ok_or_else(|| ErrorDomain::Permanen("OVERFLOW_SALE_TAX: pajak overflow".to_owned()))?;

        baris_keranjang.push(BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(line.qty_milli),
            harga_satuan: Rupiah::dari_i64(line.unit_price),
            diskon: Diskon::Nominal(Rupiah::dari_i64(line.discount)),
        });
    }

    let ringkasan = hitung_total_keranjang(
        &baris_keranjang,
        Diskon::Nominal(Rupiah::dari_i64(body.cart_discount)),
    )
    .map_err(|e| ErrorDomain::Permanen(format!("INVALID_SALE_AMOUNT: {e}")))?;

    let expected_total = ringkasan
        .total
        .nilai()
        .checked_add(total_pajak)
        .ok_or_else(|| ErrorDomain::Permanen("OVERFLOW_SALE_TOTAL: total overflow".to_owned()))?;

    let mut sum_payments: i64 = 0;
    for payment in &body.payments {
        if payment.amount < 0 {
            return Err(ErrorDomain::Permanen(format!(
                "INVALID_PAYMENT_AMOUNT: payment.amount negatif ({})",
                payment.amount
            )));
        }
        sum_payments = sum_payments.checked_add(payment.amount).ok_or_else(|| {
            ErrorDomain::Permanen("OVERFLOW_PAYMENT_SUM: jumlah pembayaran overflow".to_owned())
        })?;
    }

    let mut daftar_alasan: Vec<&'static str> = Vec::new();
    if expected_total != body.total {
        daftar_alasan.push("TOTAL_MISMATCH");
    }
    if sum_payments != body.total {
        daftar_alasan.push("PAYMENT_SUM_MISMATCH");
    }

    let expected_change_due =
        match hitung_kembalian(Rupiah::dari_i64(body.total), Rupiah::dari_i64(body.paid)) {
            Ok(kembalian) => {
                if kembalian.nilai() != body.change_due {
                    daftar_alasan.push("CHANGE_DUE_MISMATCH");
                }
                Some(kembalian.nilai())
            }
            Err(ErrorUang::UangKurang { .. }) => {
                // Keputusan pemilik: paid < total (keduanya >= 0) diterima + tanda periksa.
                daftar_alasan.push("PAID_LESS_THAN_TOTAL");
                None
            }
            Err(e) => {
                return Err(ErrorDomain::Permanen(format!("INVALID_SALE_CHANGE: {e}")));
            }
        };

    let alasan_selisih = if daftar_alasan.is_empty() {
        None
    } else {
        Some(daftar_alasan.join(","))
    };

    Ok(HasilValidasiUang {
        expected_total,
        sum_payments,
        expected_change_due,
        alasan_selisih,
    })
}

struct KonteksTandaPeriksaUang<'a> {
    tenant_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
    session_id: Uuid,
    sale_id: Uuid,
    tgl_bisnis: &'a str,
    reported_total: i64,
    expected_total: i64,
    cart_discount: i64,
    sum_payments: i64,
    reported_paid: i64,
    reported_change_due: i64,
    expected_change_due: Option<i64>,
    reason: &'a str,
}

/// Mencatat tanda periksa selisih angka penjualan dalam transaksi yang sama dengan `sale`.
async fn tulis_tanda_periksa_uang(
    tx: &Transaction<'_>,
    p: &KonteksTandaPeriksaUang<'_>,
) -> Result<(), ErrorDomain> {
    let terdampak = tx
        .execute(
            "INSERT INTO sale_amount_review_flag \
             (tenant_id, device_id, device_seq, session_id, sale_id, business_date, \
              reported_total, expected_total, cart_discount, sum_payments, \
              reported_paid, reported_change_due, expected_change_due, reason) \
             VALUES ($1, $2, $3, $4, $5, $6::text::date, $7, $8, $9, $10, $11, $12, $13, $14)",
            &[
                &p.tenant_id,
                &p.device_id,
                &p.device_seq,
                &p.session_id,
                &p.sale_id,
                &p.tgl_bisnis,
                &p.reported_total,
                &p.expected_total,
                &p.cart_discount,
                &p.sum_payments,
                &p.reported_paid,
                &p.reported_change_due,
                &p.expected_change_due,
                &p.reason,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis sale_amount_review_flag", &e))?;

    if terdampak != 1 {
        return Err(ErrorDomain::TidakDikenal(
            "gagal mencatat sale_amount_review_flag: jumlah baris terdampak bukan 1".to_owned(),
        ));
    }
    Ok(())
}

struct KonteksSale<'a> {
    tenant_id: Uuid,
    store_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
    cashier_id: Uuid,
    tgl_bisnis: &'a str,
    occurred_at_ms: i64,
}

async fn proses_sale_complete(
    tx: &Transaction<'_>,
    k: &KonteksSale<'_>,
    perintah: &PerintahMasuk,
) -> Result<(&'static str, Value), ErrorDomain> {
    let tenant_id = k.tenant_id;
    let store_id = k.store_id;
    let device_id = k.device_id;
    let device_seq = k.device_seq;
    let cashier_id = k.cashier_id;
    let tgl_bisnis = k.tgl_bisnis;
    let occurred_at_ms = k.occurred_at_ms;
    let body = SaleCompleteBody::decode(perintah.body.as_slice())
        .map_err(|e| ErrorDomain::Permanen(format!("decode SaleCompleteBody gagal: {e}")))?;
    let (sale_id, _) = cek_id_16(&body.sale_id, "sale_id").map_err(ErrorDomain::Permanen)?;
    let (session_id, _) =
        cek_id_16(&body.session_id, "session_id").map_err(ErrorDomain::Permanen)?;

    let sesi = kunci_sesi(
        tx,
        tenant_id,
        session_id,
        "FK_SESSION_NOT_FOUND: session_id untuk SALE_COMPLETE tidak ditemukan",
    )
    .await?;
    let status_sesi = validasi_sesi_transaksi(&sesi, device_id, tgl_bisnis)?;
    let hasil_uang = validasi_uang_penjualan(&body)?;

    let prev_hash = perintah.prev_hash.as_slice();
    let hash = perintah.hash.as_slice();

    tx.execute(
        "INSERT INTO sale \
         (tenant_id, business_date, sale_id, store_id, device_id, device_seq, \
          session_id, receipt_no, sale_type, cashier_id, total, cart_discount, \
          occurred_at, prev_hash, hash) \
         VALUES ($1, $2::text::date, $3, $4, $5, $6, $7, $8, 'sale', $9, $10, $11, \
                 to_timestamp(($12::bigint)::numeric / 1000), $13, $14)",
        &[
            &tenant_id,
            &tgl_bisnis,
            &sale_id,
            &store_id,
            &device_id,
            &device_seq,
            &session_id,
            &body.receipt_no,
            &cashier_id,
            &body.total,
            &body.cart_discount,
            &occurred_at_ms,
            &prev_hash,
            &hash,
        ],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis sale", &e))?;

    // Kumpulkan delta stok agar pembaruan stock_balance diurutkan (store_id, product_id).
    let mut delta_stok: BTreeMap<(Uuid, Uuid), i64> = BTreeMap::new();

    for line in &body.lines {
        let (product_id, _) =
            cek_id_16(&line.product_id, "product_id").map_err(ErrorDomain::Permanen)?;
        let line_no = i32::try_from(line.line_no)
            .map_err(|_| ErrorDomain::Permanen("line_no melebihi i32".to_owned()))?;
        let qty_str = format_qty_milli(line.qty_milli);

        tx.execute(
            "INSERT INTO sale_line \
             (tenant_id, business_date, sale_id, line_no, product_id, qty, unit_price, discount, tax) \
             VALUES ($1, $2::text::date, $3, $4, $5, $6::text::numeric(18,3), $7, $8, $9)",
            &[
                &tenant_id,
                &tgl_bisnis,
                &sale_id,
                &line_no,
                &product_id,
                &qty_str,
                &line.unit_price,
                &line.discount,
                &line.tax,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis sale_line", &e))?;

        let qty_keluar = line
            .qty_milli
            .checked_neg()
            .ok_or_else(|| ErrorDomain::Permanen("qty_milli overflow".to_owned()))?;
        let qty_delta_str = format_qty_milli(qty_keluar);
        let movement_id = Uuid::now_v7();

        tx.execute(
            "INSERT INTO stock_movement \
             (tenant_id, business_date, movement_id, store_id, product_id, qty_delta, reason, source_id) \
             VALUES ($1, $2::text::date, $3, $4, $5, $6::text::numeric(18,3), 'sale', $7)",
            &[
                &tenant_id,
                &tgl_bisnis,
                &movement_id,
                &store_id,
                &product_id,
                &qty_delta_str,
                &sale_id,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis stock_movement", &e))?;

        let entri = delta_stok.entry((store_id, product_id)).or_insert(0);
        *entri = entri
            .checked_add(qty_keluar)
            .ok_or_else(|| ErrorDomain::Permanen("akumulasi stok overflow".to_owned()))?;
    }

    for payment in &body.payments {
        let (payment_id, _) =
            cek_id_16(&payment.payment_id, "payment_id").map_err(ErrorDomain::Permanen)?;
        let metode = match PaymentMethod::try_from(payment.method) {
            Ok(PaymentMethod::Cash) => "cash",
            Ok(PaymentMethod::Edc) => "edc",
            Ok(PaymentMethod::Qris) => "qris",
            _ => {
                return Err(ErrorDomain::Permanen(format!(
                    "metode pembayaran tidak dikenal: {}",
                    payment.method
                )));
            }
        };
        let provider = if payment.provider.is_empty() {
            None
        } else {
            Some(payment.provider.as_str())
        };
        let provider_ref = if payment.provider_ref.is_empty() {
            None
        } else {
            Some(payment.provider_ref.as_str())
        };

        tx.execute(
            "INSERT INTO payment \
             (tenant_id, business_date, payment_id, session_id, sale_id, method, amount, provider, provider_ref) \
             VALUES ($1, $2::text::date, $3, $4, $5, $6, $7, $8, $9)",
            &[
                &tenant_id,
                &tgl_bisnis,
                &payment_id,
                &session_id,
                &sale_id,
                &metode,
                &payment.amount,
                &provider,
                &provider_ref,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis payment", &e))?;

        if metode != "cash"
            && let (Some(prov), Some(pref)) = (provider, provider_ref)
        {
            tx.execute(
                "INSERT INTO payment_ref (tenant_id, provider, provider_ref, business_date, payment_id) \
                 VALUES ($1, $2, $3, $4::text::date, $5)",
                &[&tenant_id, &prov, &pref, &tgl_bisnis, &payment_id],
            )
            .await
            .map_err(|e| klasifikasi_error_pg("gagal menulis payment_ref", &e))?;
        }

        let event_id = Uuid::now_v7();
        tx.execute(
            "INSERT INTO payment_event \
             (tenant_id, business_date, event_id, payment_id, status, occurred_at) \
             VALUES ($1, $2::text::date, $3, $4, 'paid', to_timestamp(($5::bigint)::numeric / 1000))",
            &[
                &tenant_id,
                &tgl_bisnis,
                &event_id,
                &payment_id,
                &occurred_at_ms,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal menulis payment_event", &e))?;
    }

    // 3) Perbarui stock_balance berurutan menurut (store_id, product_id) dari BTreeMap.
    for ((sid, pid), delta) in delta_stok {
        let delta_str = format_qty_milli(delta);
        tx.execute(
            "INSERT INTO stock_balance (tenant_id, store_id, product_id, on_hand, avg_cost, version) \
             VALUES ($1, $2, $3, $4::text::numeric(18,3), 0, 1) \
             ON CONFLICT (tenant_id, store_id, product_id) DO UPDATE \
             SET on_hand = stock_balance.on_hand + EXCLUDED.on_hand, \
                 version = stock_balance.version + 1",
            &[&tenant_id, &sid, &pid, &delta_str],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal memperbarui stock_balance", &e))?;
    }

    let perlu_periksa = status_sesi == HasilCekSesiTransaksi::SudahDitutup;
    if perlu_periksa {
        tulis_tanda_periksa_sesi(
            tx,
            &KonteksTandaPeriksa {
                tenant_id,
                device_id,
                device_seq,
                session_id,
                sale_id: Some(sale_id),
                movement_id: None,
                tgl_bisnis,
                amount: body.total,
                reason: "SESSION_ALREADY_CLOSED",
            },
        )
        .await?;
    }

    let perlu_periksa_uang = hasil_uang.alasan_selisih.is_some();
    if let Some(ref alasan_uang) = hasil_uang.alasan_selisih {
        tulis_tanda_periksa_uang(
            tx,
            &KonteksTandaPeriksaUang {
                tenant_id,
                device_id,
                device_seq,
                session_id,
                sale_id,
                tgl_bisnis,
                reported_total: body.total,
                expected_total: hasil_uang.expected_total,
                cart_discount: body.cart_discount,
                sum_payments: hasil_uang.sum_payments,
                reported_paid: body.paid,
                reported_change_due: body.change_due,
                expected_change_due: hasil_uang.expected_change_due,
                reason: alasan_uang,
            },
        )
        .await?;
    }

    let mut payload = json!({
        "sale_id": sale_id.to_string(),
        "session_id": session_id.to_string(),
        "receipt_no": body.receipt_no,
        "business_date": tgl_bisnis,
        "total": body.total,
        "cart_discount": body.cart_discount,
        "paid": body.paid,
        "change_due": body.change_due,
        "needs_review": perlu_periksa,
        "needs_amount_review": perlu_periksa_uang,
    });
    if let Some(ref alasan_uang) = hasil_uang.alasan_selisih
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(
            "expected_total".to_owned(),
            json!(hasil_uang.expected_total),
        );
        obj.insert("sum_payments".to_owned(), json!(hasil_uang.sum_payments));
        obj.insert(
            "expected_change_due".to_owned(),
            json!(hasil_uang.expected_change_due),
        );
        obj.insert("amount_review_reason".to_owned(), json!(alasan_uang));
    }

    Ok(("sale_completed", payload))
}

async fn proses_cash_move(
    tx: &Transaction<'_>,
    km: &KonteksCashMove<'_>,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let tenant_id = km.tenant_id;
    let device_id = km.device_id;
    let device_seq = km.device_seq;
    let tgl_bisnis = km.tgl_bisnis;
    let body = CashMoveBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("decode CashMoveBody gagal: {e}")))?;
    let (movement_id, _) =
        cek_id_16(&body.movement_id, "movement_id").map_err(ErrorDomain::Permanen)?;
    let (session_id, _) =
        cek_id_16(&body.session_id, "session_id").map_err(ErrorDomain::Permanen)?;

    let sesi = kunci_sesi(
        tx,
        tenant_id,
        session_id,
        "FK_SESSION_NOT_FOUND: session_id untuk CASH_MOVE tidak ditemukan",
    )
    .await?;
    let status_sesi = validasi_sesi_transaksi(&sesi, device_id, tgl_bisnis)?;

    let kategori = match CashMoveCategory::try_from(body.category) {
        Ok(CashMoveCategory::ListrikAir) => "listrik_air",
        Ok(CashMoveCategory::Gaji) => "gaji",
        Ok(CashMoveCategory::Sewa) => "sewa",
        Ok(CashMoveCategory::Perlengkapan) => "perlengkapan",
        Ok(CashMoveCategory::AmbilPribadi) => "ambil_pribadi",
        Ok(CashMoveCategory::SetorBank) => "setor_bank",
        Ok(CashMoveCategory::Lainnya) => "lainnya",
        _ => {
            return Err(ErrorDomain::Permanen(format!(
                "kategori kas tidak dikenal: {}",
                body.category
            )));
        }
    };

    // Migrasi 0001 belum memiliki kolom category terpisah; simpan kategori sebagai awalan reason.
    let reason = if body.reason.trim().is_empty() {
        format!("[{kategori}]")
    } else {
        format!("[{kategori}] {}", body.reason.trim())
    };

    tx.execute(
        "INSERT INTO cash_movement (tenant_id, movement_id, session_id, amount, reason) \
         VALUES ($1, $2, $3, $4, $5)",
        &[&tenant_id, &movement_id, &session_id, &body.amount, &reason],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis cash_movement", &e))?;

    let perlu_periksa = status_sesi == HasilCekSesiTransaksi::SudahDitutup;
    if perlu_periksa {
        tulis_tanda_periksa_sesi(
            tx,
            &KonteksTandaPeriksa {
                tenant_id,
                device_id,
                device_seq,
                session_id,
                sale_id: None,
                movement_id: Some(movement_id),
                tgl_bisnis,
                amount: body.amount,
                reason: "SESSION_ALREADY_CLOSED",
            },
        )
        .await?;
    }

    Ok((
        "cash_moved",
        json!({
            "movement_id": movement_id.to_string(),
            "session_id": session_id.to_string(),
            "amount": body.amount,
            "category": kategori,
            "reason": body.reason,
            "needs_review": perlu_periksa,
        }),
    ))
}

async fn proses_session_close(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    device_id: Uuid,
    tgl_bisnis: &str,
    occurred_at_ms: i64,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let body = SessionCloseBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("decode SessionCloseBody gagal: {e}")))?;
    let (session_id, _) =
        cek_id_16(&body.session_id, "session_id").map_err(ErrorDomain::Permanen)?;

    let sesi = kunci_sesi(
        tx,
        tenant_id,
        session_id,
        "SESSION_NOT_FOUND: session_id untuk SESSION_CLOSE tidak ditemukan",
    )
    .await?;
    validasi_sesi_tutup(&sesi, device_id, tgl_bisnis)?;

    let terdampak = tx
        .execute(
            "UPDATE cash_session \
             SET closed_at = to_timestamp(($3::bigint)::numeric / 1000), \
                 counted_cash = $4, \
                 difference = $5 \
             WHERE tenant_id = $1 AND session_id = $2 \
               AND device_id = $6 AND closed_at IS NULL",
            &[
                &tenant_id,
                &session_id,
                &occurred_at_ms,
                &body.counted_cash,
                &body.difference,
                &device_id,
            ],
        )
        .await
        .map_err(|e| klasifikasi_error_pg("gagal memperbarui cash_session", &e))?;

    if terdampak != 1 {
        return Err(ErrorDomain::Permanen(
            "SESSION_ALREADY_CLOSED: session_id gagal ditutup karena sudah tertutup atau bukan milik perangkat".to_owned(),
        ));
    }

    Ok((
        "session_closed",
        json!({
            "session_id": session_id.to_string(),
            "counted_cash": body.counted_cash,
            "difference": body.difference,
            "deposited_cash": body.deposited_cash,
        }),
    ))
}

async fn proses_checkpoint(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    device_id: Uuid,
    tgl_bisnis: &str,
    body_bytes: &[u8],
) -> Result<(&'static str, Value), ErrorDomain> {
    let body = CheckpointBody::decode(body_bytes)
        .map_err(|e| ErrorDomain::Permanen(format!("decode CheckpointBody gagal: {e}")))?;
    let kind = match CheckpointKind::try_from(body.kind) {
        Ok(CheckpointKind::Periodic) => "periodic",
        Ok(CheckpointKind::Close) => "close",
        _ => {
            return Err(ErrorDomain::Permanen(format!(
                "jenis checkpoint tidak dikenal: {}",
                body.kind
            )));
        }
    };
    let (key_id, _) = cek_id_16(&body.key_id, "key_id").map_err(ErrorDomain::Permanen)?;
    let first_seq = i64::try_from(body.first_seq)
        .map_err(|_| ErrorDomain::Permanen("first_seq melebihi i64".to_owned()))?;
    let last_seq = i64::try_from(body.last_seq)
        .map_err(|_| ErrorDomain::Permanen("last_seq melebihi i64".to_owned()))?;
    let catalog_version = i64::try_from(body.catalog_version)
        .map_err(|_| ErrorDomain::Permanen("catalog_version melebihi i64".to_owned()))?;
    let alg_suite = i16::try_from(body.alg_suite)
        .map_err(|_| ErrorDomain::Permanen("alg_suite melebihi i16".to_owned()))?;
    let frontier: Value = if body.frontier_json.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&body.frontier_json)
            .map_err(|e| ErrorDomain::Permanen(format!("frontier_json tidak valid: {e}")))?
    };
    let sig_pqc: Option<&[u8]> = if body.sig_pqc.is_empty() {
        None
    } else {
        Some(body.sig_pqc.as_slice())
    };
    let chain_hash = body.chain_hash.as_slice();
    let prev_checkpoint = body.prev_checkpoint.as_slice();
    let sig_classic = body.sig_classic.as_slice();

    tx.execute(
        "INSERT INTO chain_checkpoint \
         (tenant_id, business_date, device_id, first_seq, last_seq, kind, \
          chain_hash, prev_checkpoint, frontier, catalog_version, alg_suite, \
          key_id, sig_classic, sig_pqc) \
         VALUES ($1, $2::text::date, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
        &[
            &tenant_id,
            &tgl_bisnis,
            &device_id,
            &first_seq,
            &last_seq,
            &kind,
            &chain_hash,
            &prev_checkpoint,
            &frontier,
            &catalog_version,
            &alg_suite,
            &key_id,
            &sig_classic,
            &sig_pqc,
        ],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis chain_checkpoint", &e))?;

    Ok((
        "checkpoint_recorded",
        json!({
            "device_id": device_id.to_string(),
            "first_seq": body.first_seq,
            "last_seq": body.last_seq,
            "kind": kind,
        }),
    ))
}

/// Kesalahan saat mengimpor katalog produk CSV atau membaca katalog kasir.
#[derive(Debug)]
pub enum ErrorImporCsv {
    /// Kesalahan format file atau validasi baris CSV (atomik penuh).
    Csv(ErrorParseCsv),
    /// Masukan parameter impor tidak valid (misalnya format tanggal bisnis salah).
    MasukanTidakValid(String),
    /// Pemanggil bukan `owner` atau `manager` aktif untuk toko tujuan.
    TidakBerwenang(String),
    /// Konflik data pada baris CSV tertentu (misalnya barcode sudah dipakai SKU lain).
    KonflikBaris { line_no: usize, pesan: String },
    /// Kesalahan pool atau query PostgreSQL.
    Database(String),
}

impl fmt::Display for ErrorImporCsv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Csv(e) => write!(f, "{e}"),
            Self::MasukanTidakValid(p) => write!(f, "masukan impor CSV tidak valid: {p}"),
            Self::TidakBerwenang(p) => write!(f, "tidak berwenang mengimpor CSV: {p}"),
            Self::KonflikBaris { line_no, pesan } => {
                write!(f, "baris {line_no}: konflik data: {pesan}")
            }
            Self::Database(p) => write!(f, "kesalahan database: {p}"),
        }
    }
}

impl std::error::Error for ErrorImporCsv {}

fn validasi_tanggal_iso(tgl: &str) -> Result<(), ErrorImporCsv> {
    let b = tgl.as_bytes();
    let format_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, ch)| i == 4 || i == 7 || ch.is_ascii_digit());
    if !format_ok {
        return Err(ErrorImporCsv::MasukanTidakValid(format!(
            "business_date '{tgl}' wajib berformat YYYY-MM-DD"
        )));
    }
    Ok(())
}

impl StorePg {
    /// Mengimpor CSV produk dan stok awal secara atomik penuh dan idempoten.
    ///
    /// - Memakai peran `ata_app` dan `set_config('app.tenant_id', $1, true)` (*fail-closed*).
    /// - `opening_unit_cost` hanya disimpan ke tabel stok/akuntansi internal, TIDAK ke katalog kasir.
    /// - Urutan penulisan diurutkan menurut `sku` untuk mencegah deadlock saat impor serentak.
    pub async fn impor_produk_csv(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
        imported_by: Uuid,
        business_date: &str,
        csv_bytes: &[u8],
    ) -> Result<HasilImporCsv, ErrorImporCsv> {
        validasi_tanggal_iso(business_date)?;
        let mut baris = parse_csv_produk(csv_bytes).map_err(ErrorImporCsv::Csv)?;
        // Urutkan menurut SKU agar dua impor paralel tidak saling mengunci (deadlock).
        baris.sort_by(|a, b| a.sku.cmp(&b.sku));

        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorImporCsv::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal membuka transaksi: {e}")))?;

        // Pilihan A (fail-closed): set tenant_id di awal transaksi sebelum query pertama.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorImporCsv::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let berwenang = tx
            .query_opt(
                "SELECT 1 \
                 FROM app_user u \
                 JOIN role_assignment r \
                   ON r.tenant_id = u.tenant_id AND r.user_id = u.user_id \
                 WHERE u.tenant_id = $1 \
                   AND u.user_id = $2 \
                   AND u.active = true \
                   AND r.role IN ('owner', 'manager') \
                   AND (r.store_id IS NULL OR r.store_id = $3) \
                 LIMIT 1",
                &[&tenant_id, &imported_by, &store_id],
            )
            .await
            .map_err(|e| {
                ErrorImporCsv::Database(format!("gagal memeriksa peran pengimpor: {e}"))
            })?;

        if berwenang.is_none() {
            return Err(ErrorImporCsv::TidakBerwenang(
                "pengguna bukan owner atau manager aktif untuk toko ini".to_owned(),
            ));
        }

        let toko_ada = tx
            .query_opt(
                "SELECT 1 FROM store WHERE tenant_id = $1 AND store_id = $2 LIMIT 1",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal memeriksa toko: {e}")))?;
        if toko_ada.is_none() {
            return Err(ErrorImporCsv::MasukanTidakValid(
                "store_id tidak ditemukan untuk tenant ini".to_owned(),
            ));
        }

        // Cek partisi bulan business_date di sini; jika belum ada, tutup transaksi cek
        // dan buat partisi dalam transaksi pendek terpisah (menghindari kunci panjang).
        let lengkap = partisi_bulanan_lengkap(&tx, business_date)
            .await
            .map_err(ErrorImporCsv::Database)?;
        tx.commit()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal commit pra-cek impor: {e}")))?;
        drop(client);

        if !lengkap {
            self.pastikan_partisi_bulan_terpisah(tenant_id, business_date)
                .await
                .map_err(|e| ErrorImporCsv::Database(e.to_string()))?;
        }

        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorImporCsv::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal membuka transaksi: {e}")))?;
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorImporCsv::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let mut hasil = HasilImporCsv {
            total_baris: baris.len(),
            produk_baru: 0,
            produk_tetap: 0,
            barcode_ditambahkan: 0,
            harga_ditulis: 0,
            stok_awal_dicatat: 0,
            stok_awal_dilewati_idempoten: 0,
        };

        for row in &baris {
            let (product_id, apakah_baru) = match tx
                .query_opt(
                    "SELECT product_id FROM product WHERE tenant_id = $1 AND sku = $2",
                    &[&tenant_id, &row.sku],
                )
                .await
                .map_err(|e| {
                    ErrorImporCsv::Database(format!(
                        "gagal membaca product baris {}: {e}",
                        row.line_no
                    ))
                })? {
                Some(r) => {
                    let pid: Uuid = r.try_get("product_id").map_err(|e| {
                        ErrorImporCsv::Database(format!("kolom product_id tidak terbaca: {e}"))
                    })?;
                    (pid, false)
                }
                None => {
                    let pid = Uuid::now_v7();
                    let inserted = tx
                        .query_one(
                            "INSERT INTO product (tenant_id, product_id, sku, name, attributes) \
                             VALUES ($1, $2, $3, $4, '{}'::jsonb) \
                             ON CONFLICT (tenant_id, sku) DO UPDATE SET sku = EXCLUDED.sku \
                             RETURNING product_id, (xmax = 0) AS baru",
                            &[&tenant_id, &pid, &row.sku, &row.name],
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!(
                                "gagal menyimpan product baris {}: {e}",
                                row.line_no
                            ))
                        })?;
                    let actual_pid: Uuid = inserted.try_get("product_id").map_err(|e| {
                        ErrorImporCsv::Database(format!("kolom product_id tidak terbaca: {e}"))
                    })?;
                    let baru: bool = inserted.try_get("baru").map_err(|e| {
                        ErrorImporCsv::Database(format!("status insert product tidak terbaca: {e}"))
                    })?;
                    (actual_pid, baru)
                }
            };

            if apakah_baru {
                hasil.produk_baru = hasil.produk_baru.saturating_add(1);
                Self::catat_perubahan_sync_tx(
                    &tx,
                    tenant_id,
                    OperasiSync::Upsert,
                    &PerubahanAmanKasir::Produk {
                        product_id,
                        sku: row.sku.clone(),
                        name: row.name.clone(),
                        active: true,
                    },
                )
                .await
                .map_err(|e| {
                    ErrorImporCsv::Database(format!("gagal mencatat log sync produk: {e}"))
                })?;
            } else {
                hasil.produk_tetap = hasil.produk_tetap.saturating_add(1);
            }

            if let Some(ref barcode) = row.barcode {
                let existing_bc = tx
                    .query_opt(
                        "SELECT product_id FROM product_barcode WHERE tenant_id = $1 AND code = $2",
                        &[&tenant_id, barcode],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal membaca product_barcode baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                match existing_bc {
                    Some(r) => {
                        let pemilik_pid: Uuid = r.try_get("product_id").map_err(|e| {
                            ErrorImporCsv::Database(format!("kolom product_id tidak terbaca: {e}"))
                        })?;
                        if pemilik_pid != product_id {
                            return Err(ErrorImporCsv::KonflikBaris {
                                line_no: row.line_no,
                                pesan: format!("barcode '{barcode}' sudah dipakai produk lain"),
                            });
                        }
                    }
                    None => {
                        tx.execute(
                            "INSERT INTO product_barcode (tenant_id, code, product_id) \
                             VALUES ($1, $2, $3)",
                            &[&tenant_id, barcode, &product_id],
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!(
                                "gagal menyimpan product_barcode baris {}: {e}",
                                row.line_no
                            ))
                        })?;
                        Self::catat_perubahan_sync_tx(
                            &tx,
                            tenant_id,
                            OperasiSync::Upsert,
                            &PerubahanAmanKasir::Barcode {
                                code: barcode.clone(),
                                product_id,
                            },
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!("gagal mencatat log sync barcode: {e}"))
                        })?;
                        hasil.barcode_ditambahkan = hasil.barcode_ditambahkan.saturating_add(1);
                    }
                }
            }

            // Harga jual: no-op jika harga aktif sudah sama; jika berubah tutup recorded_at lama.
            let harga_aktif = tx
                .query_opt(
                    "SELECT amount FROM price \
                     WHERE tenant_id = $1 AND store_id = $2 AND product_id = $3 \
                       AND upper_inf(valid_at) AND upper_inf(recorded_at) \
                     LIMIT 1",
                    &[&tenant_id, &store_id, &product_id],
                )
                .await
                .map_err(|e| {
                    ErrorImporCsv::Database(format!(
                        "gagal membaca price baris {}: {e}",
                        row.line_no
                    ))
                })?;

            match harga_aktif {
                Some(r) => {
                    let lama: i64 = r.try_get("amount").map_err(|e| {
                        ErrorImporCsv::Database(format!("kolom amount tidak terbaca: {e}"))
                    })?;
                    if lama != row.price_rp {
                        let ditutup = tx
                            .query_one(
                                "WITH batas AS ( \
                                   SELECT GREATEST( \
                                     clock_timestamp(), \
                                     (SELECT max(lower(recorded_at)) + interval '1 microsecond' \
                                      FROM price \
                                      WHERE tenant_id = $1 AND store_id = $2 \
                                        AND product_id = $3 AND upper_inf(recorded_at)) \
                                   ) AS t \
                                 ) \
                                 UPDATE price \
                                 SET recorded_at = tstzrange(lower(recorded_at), (SELECT t FROM batas)) \
                                 WHERE tenant_id = $1 AND store_id = $2 \
                                   AND product_id = $3 AND upper_inf(recorded_at) \
                                 RETURNING (SELECT t::text FROM batas) AS batas_t",
                                &[&tenant_id, &store_id, &product_id],
                            )
                            .await
                            .map_err(|e| {
                                ErrorImporCsv::Database(format!(
                                    "gagal menutup harga lama baris {}: {e}",
                                    row.line_no
                                ))
                            })?;
                        let batas_t: String = ditutup.try_get("batas_t").map_err(|e| {
                            ErrorImporCsv::Database(format!("kolom batas_t tidak terbaca: {e}"))
                        })?;

                        let row_harga = tx
                            .query_one(
                                "INSERT INTO price (tenant_id, store_id, product_id, valid_at, recorded_at, amount) \
                                 VALUES ($1, $2, $3, tstzrange($4::text::timestamptz, NULL), \
                                         tstzrange($4::text::timestamptz, NULL), $5) \
                                 RETURNING (floor(extract(epoch from lower(valid_at)) * 1000))::bigint AS valid_from_ms",
                                &[&tenant_id, &store_id, &product_id, &batas_t, &row.price_rp],
                            )
                            .await
                            .map_err(|e| {
                                ErrorImporCsv::Database(format!(
                                    "gagal menulis harga baru baris {}: {e}",
                                    row.line_no
                                ))
                            })?;
                        let valid_from_ms: i64 =
                            row_harga.try_get("valid_from_ms").map_err(|e| {
                                ErrorImporCsv::Database(format!(
                                    "kolom valid_from_ms tidak terbaca: {e}"
                                ))
                            })?;
                        Self::catat_perubahan_sync_tx(
                            &tx,
                            tenant_id,
                            OperasiSync::Upsert,
                            &PerubahanAmanKasir::Harga {
                                store_id,
                                product_id,
                                valid_from_ms,
                                valid_to_ms: None,
                                amount_rp: row.price_rp,
                            },
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!("gagal mencatat log sync harga: {e}"))
                        })?;
                        hasil.harga_ditulis = hasil.harga_ditulis.saturating_add(1);
                    }
                }
                None => {
                    let row_harga = tx
                        .query_one(
                            "INSERT INTO price (tenant_id, store_id, product_id, valid_at, recorded_at, amount) \
                             VALUES ($1, $2, $3, tstzrange(clock_timestamp(), NULL), \
                                     tstzrange(clock_timestamp(), NULL), $4) \
                             RETURNING (floor(extract(epoch from lower(valid_at)) * 1000))::bigint AS valid_from_ms",
                            &[&tenant_id, &store_id, &product_id, &row.price_rp],
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!(
                                "gagal menulis harga awal baris {}: {e}",
                                row.line_no
                            ))
                        })?;
                    let valid_from_ms: i64 = row_harga.try_get("valid_from_ms").map_err(|e| {
                        ErrorImporCsv::Database(format!("kolom valid_from_ms tidak terbaca: {e}"))
                    })?;
                    Self::catat_perubahan_sync_tx(
                        &tx,
                        tenant_id,
                        OperasiSync::Upsert,
                        &PerubahanAmanKasir::Harga {
                            store_id,
                            product_id,
                            valid_from_ms,
                            valid_to_ms: None,
                            amount_rp: row.price_rp,
                        },
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!("gagal mencatat log sync harga awal: {e}"))
                    })?;
                    hasil.harga_ditulis = hasil.harga_ditulis.saturating_add(1);
                }
            }

            // Stok awal: hanya dicatat satu kali per (tenant, store, product).
            if row.opening_qty_milli > 0 {
                let qty_text = format_qty_milli(row.opening_qty_milli);
                let cost_text = row.opening_unit_cost_e4.map(format_cost_e4);
                let movement_id = Uuid::now_v7();
                let source_id = id_sumber_stok_awal(tenant_id, store_id, product_id);

                let inserted = tx
                    .query_opt(
                        "INSERT INTO opening_stock_import \
                         (tenant_id, store_id, product_id, business_date, movement_id, \
                          source_id, qty, unit_cost, imported_by) \
                         VALUES ($1, $2, $3, $4::text::date, $5, $6, \
                                 $7::text::numeric(18,3), $8::text::numeric(18,4), $9) \
                         ON CONFLICT (tenant_id, store_id, product_id) DO NOTHING \
                         RETURNING movement_id",
                        &[
                            &tenant_id,
                            &store_id,
                            &product_id,
                            &business_date,
                            &movement_id,
                            &source_id,
                            &qty_text,
                            &cost_text,
                            &imported_by,
                        ],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal mencatat opening_stock_import baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                if inserted.is_some() {
                    tx.execute(
                        "INSERT INTO stock_movement \
                         (tenant_id, business_date, movement_id, store_id, product_id, \
                          qty_delta, unit_cost, reason, source_id) \
                         VALUES ($1, $2::text::date, $3, $4, $5, \
                                 $6::text::numeric(18,3), $7::text::numeric(18,4), 'receive', $8)",
                        &[
                            &tenant_id,
                            &business_date,
                            &movement_id,
                            &store_id,
                            &product_id,
                            &qty_text,
                            &cost_text,
                            &source_id,
                        ],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal mencatat stock_movement baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                    tx.execute(
                        "INSERT INTO stock_balance \
                         (tenant_id, store_id, product_id, on_hand, avg_cost, version) \
                         VALUES ($1, $2, $3, $4::text::numeric(18,3), \
                                 COALESCE($5::text::numeric(18,4), 0), 1) \
                         ON CONFLICT (tenant_id, store_id, product_id) \
                         DO UPDATE SET \
                           on_hand = stock_balance.on_hand + EXCLUDED.on_hand, \
                           avg_cost = CASE \
                             WHEN $5::text IS NOT NULL AND stock_balance.on_hand <= 0 \
                               THEN $5::text::numeric(18,4) \
                             ELSE stock_balance.avg_cost \
                           END, \
                           version = stock_balance.version + 1",
                        &[&tenant_id, &store_id, &product_id, &qty_text, &cost_text],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal memperbarui stock_balance baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                    let event_id = Uuid::now_v7();
                    let payload = json!({
                        "store_id": store_id.to_string(),
                        "product_id": product_id.to_string(),
                        "business_date": business_date,
                        "movement_id": movement_id.to_string(),
                        "source_id": source_id.to_string(),
                        "qty": qty_text,
                        "unit_cost": cost_text,
                    });
                    tx.execute(
                        "INSERT INTO outbox (tenant_id, event_id, event_type, payload) \
                         VALUES ($1, $2, 'opening_stock_recorded', $3)",
                        &[&tenant_id, &event_id, &payload],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal menulis outbox stok awal baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                    hasil.stok_awal_dicatat = hasil.stok_awal_dicatat.saturating_add(1);
                } else {
                    hasil.stok_awal_dilewati_idempoten =
                        hasil.stok_awal_dilewati_idempoten.saturating_add(1);
                }
            }
        }

        tx.commit()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal commit impor CSV: {e}")))?;

        Ok(hasil)
    }

    /// Membaca katalog produk yang aman dikirim ke perangkat kasir.
    /// Query tidak pernah menyentuh `stock_movement`, `stock_balance`, atau `opening_stock_import`
    /// sehingga harga beli tidak mungkin bocor ke kasir.
    pub async fn ambil_katalog_kasir(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
    ) -> Result<Vec<ItemKatalogKasir>, ErrorImporCsv> {
        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorImporCsv::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal membuka transaksi: {e}")))?;

        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorImporCsv::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let rows = tx
            .query(
                "SELECT p.product_id, p.sku, p.name, \
                        pr.amount AS price_rp, \
                        COALESCE( \
                          ARRAY_AGG(b.code ORDER BY b.code) FILTER (WHERE b.code IS NOT NULL), \
                          ARRAY[]::text[] \
                        ) AS barcodes \
                 FROM product p \
                 LEFT JOIN product_barcode b \
                   ON b.tenant_id = p.tenant_id AND b.product_id = p.product_id \
                 LEFT JOIN price pr \
                   ON pr.tenant_id = p.tenant_id AND pr.store_id = $2 \
                  AND pr.product_id = p.product_id \
                  AND upper_inf(pr.valid_at) AND upper_inf(pr.recorded_at) \
                 WHERE p.tenant_id = $1 \
                 GROUP BY p.product_id, p.sku, p.name, pr.amount \
                 ORDER BY p.sku",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal membaca katalog kasir: {e}")))?;

        let mut hasil = Vec::with_capacity(rows.len());
        for r in rows {
            let product_id: Uuid = r.try_get("product_id").map_err(|e| {
                ErrorImporCsv::Database(format!("kolom product_id tidak terbaca: {e}"))
            })?;
            let sku: String = r
                .try_get("sku")
                .map_err(|e| ErrorImporCsv::Database(format!("kolom sku tidak terbaca: {e}")))?;
            let name: String = r
                .try_get("name")
                .map_err(|e| ErrorImporCsv::Database(format!("kolom name tidak terbaca: {e}")))?;
            let price_rp: Option<i64> = r.try_get("price_rp").map_err(|e| {
                ErrorImporCsv::Database(format!("kolom price_rp tidak terbaca: {e}"))
            })?;
            let barcodes: Vec<String> = r.try_get("barcodes").map_err(|e| {
                ErrorImporCsv::Database(format!("kolom barcodes tidak terbaca: {e}"))
            })?;
            hasil.push(ItemKatalogKasir {
                product_id,
                sku,
                name,
                barcodes,
                price_rp,
            });
        }

        tx.commit()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal commit baca katalog: {e}")))?;

        Ok(hasil)
    }

    /// Membaca katalog produk kasir secara berpaginasi berdasarkan `sku` (`BUG-0010`).
    /// Query tidak pernah menyentuh `stock_movement`, `stock_balance`, atau `opening_stock_import`.
    pub async fn ambil_katalog_kasir_halaman(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
        after_sku: Option<&str>,
        limit: usize,
    ) -> Result<HalamanKatalogKasir, ErrorDownlink> {
        if limit == 0 || limit > BATAS_MAKS_PERUBAHAN_PAKET {
            return Err(ErrorDownlink::MasukanTidakValid(format!(
                "limit katalog wajib antara 1 dan {BATAS_MAKS_PERUBAHAN_PAKET}"
            )));
        }
        let batas_ambil = i64::try_from(limit.saturating_add(1)).map_err(|_| {
            ErrorDownlink::MasukanTidakValid("limit katalog terlalu besar".to_owned())
        })?;

        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorDownlink::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membuka transaksi: {e}")))?;

        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDownlink::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let rows = match after_sku {
            Some(sku_awal) => {
                tx.query(
                    "SELECT p.product_id, p.sku, p.name, \
                            pr.amount AS price_rp, \
                            COALESCE( \
                              ARRAY_AGG(b.code ORDER BY b.code) FILTER (WHERE b.code IS NOT NULL), \
                              ARRAY[]::text[] \
                            ) AS barcodes \
                     FROM product p \
                     LEFT JOIN product_barcode b \
                       ON b.tenant_id = p.tenant_id AND b.product_id = p.product_id \
                     LEFT JOIN price pr \
                       ON pr.tenant_id = p.tenant_id AND pr.store_id = $2 \
                      AND pr.product_id = p.product_id \
                      AND upper_inf(pr.valid_at) AND upper_inf(pr.recorded_at) \
                     WHERE p.tenant_id = $1 AND p.sku > $3 \
                     GROUP BY p.product_id, p.sku, p.name, pr.amount \
                     ORDER BY p.sku ASC \
                     LIMIT $4",
                    &[&tenant_id, &store_id, &sku_awal, &batas_ambil],
                )
                .await
            }
            None => {
                tx.query(
                    "SELECT p.product_id, p.sku, p.name, \
                            pr.amount AS price_rp, \
                            COALESCE( \
                              ARRAY_AGG(b.code ORDER BY b.code) FILTER (WHERE b.code IS NOT NULL), \
                              ARRAY[]::text[] \
                            ) AS barcodes \
                     FROM product p \
                     LEFT JOIN product_barcode b \
                       ON b.tenant_id = p.tenant_id AND b.product_id = p.product_id \
                     LEFT JOIN price pr \
                       ON pr.tenant_id = p.tenant_id AND pr.store_id = $2 \
                      AND pr.product_id = p.product_id \
                      AND upper_inf(pr.valid_at) AND upper_inf(pr.recorded_at) \
                     WHERE p.tenant_id = $1 \
                     GROUP BY p.product_id, p.sku, p.name, pr.amount \
                     ORDER BY p.sku ASC \
                     LIMIT $3",
                    &[&tenant_id, &store_id, &batas_ambil],
                )
                .await
            }
        }
        .map_err(|e| {
            ErrorDownlink::Database(format!("gagal membaca halaman katalog kasir: {e}"))
        })?;

        let has_more = rows.len() > limit;
        let ambil = if has_more { limit } else { rows.len() };
        let mut items = Vec::with_capacity(ambil);
        for r in rows.into_iter().take(ambil) {
            let product_id: Uuid = r.try_get("product_id").map_err(|e| {
                ErrorDownlink::Database(format!("kolom product_id tidak terbaca: {e}"))
            })?;
            let sku: String = r
                .try_get("sku")
                .map_err(|e| ErrorDownlink::Database(format!("kolom sku tidak terbaca: {e}")))?;
            let name: String = r
                .try_get("name")
                .map_err(|e| ErrorDownlink::Database(format!("kolom name tidak terbaca: {e}")))?;
            let price_rp: Option<i64> = r.try_get("price_rp").map_err(|e| {
                ErrorDownlink::Database(format!("kolom price_rp tidak terbaca: {e}"))
            })?;
            let barcodes: Vec<String> = r.try_get("barcodes").map_err(|e| {
                ErrorDownlink::Database(format!("kolom barcodes tidak terbaca: {e}"))
            })?;
            items.push(ItemKatalogKasir {
                product_id,
                sku,
                name,
                barcodes,
                price_rp,
            });
        }

        tx.commit().await.map_err(|e| {
            ErrorDownlink::Database(format!("gagal commit baca halaman katalog: {e}"))
        })?;

        let next_after_sku = items.last().map(|it| it.sku.clone());
        Ok(HalamanKatalogKasir {
            items,
            next_after_sku,
            has_more,
        })
    }

    /// Mencatat satu perubahan data induk aman kasir ke `sync_change_log` di dalam transaksi aktif.
    ///
    /// Mengunci baris `sync_tenant_cursor` milik `tenant_id` (`UPDATE ... RETURNING`) sehingga
    /// nomor urut `change_seq` selalu urut, stabil, dan tidak pernah melewatkan baris akibat
    /// transaksi yang commit terlambat (*out-of-order*, `Pilihan 1A` / `ADR-0020`).
    pub async fn catat_perubahan_sync_tx(
        tx: &Transaction<'_>,
        tenant_id: Uuid,
        operasi: OperasiSync,
        perubahan: &PerubahanAmanKasir,
    ) -> Result<i64, ErrorDownlink> {
        let (store_id, entity_type, entity_key, payload) = perubahan.ke_baris_log()?;

        tx.execute(
            "INSERT INTO sync_tenant_cursor (tenant_id, last_seq) \
             VALUES ($1, 0) \
             ON CONFLICT (tenant_id) DO NOTHING",
            &[&tenant_id],
        )
        .await
        .map_err(|e| {
            ErrorDownlink::Database(format!("gagal menyiapkan sync_tenant_cursor: {e}"))
        })?;

        let row_seq = tx
            .query_one(
                "UPDATE sync_tenant_cursor \
                 SET last_seq = last_seq + 1 \
                 WHERE tenant_id = $1 \
                 RETURNING last_seq",
                &[&tenant_id],
            )
            .await
            .map_err(|e| {
                ErrorDownlink::Database(format!("gagal menaikkan sync_tenant_cursor: {e}"))
            })?;
        let change_seq: i64 = row_seq
            .try_get("last_seq")
            .map_err(|e| ErrorDownlink::Database(format!("kolom last_seq tidak terbaca: {e}")))?;

        tx.execute(
            "INSERT INTO sync_change_log \
               (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            &[
                &tenant_id,
                &change_seq,
                &store_id,
                &entity_type,
                &operasi.ke_sql(),
                &entity_key,
                &payload,
            ],
        )
        .await
        .map_err(|e| ErrorDownlink::Database(format!("gagal menulis sync_change_log: {e}")))?;

        Ok(change_seq)
    }

    /// Membuka transaksi ber-tenant (`ata_app` + `set_config`) dan mencatat satu perubahan sync.
    pub async fn catat_perubahan_sync(
        &self,
        tenant_id: Uuid,
        operasi: OperasiSync,
        perubahan: &PerubahanAmanKasir,
    ) -> Result<i64, ErrorDownlink> {
        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorDownlink::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membuka transaksi: {e}")))?;
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDownlink::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let seq = Self::catat_perubahan_sync_tx(&tx, tenant_id, operasi, perubahan).await?;
        tx.commit()
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal commit log sync: {e}")))?;
        Ok(seq)
    }

    /// Mengambil satu halaman paket unduh arah turun berformat Protobuf `DownlinkEnvelope`.
    ///
    /// - Wajib berjalan di bawah peran `ata_app` dan `set_config('app.tenant_id', $1, true)`.
    /// - Memeriksa `sync_restore_epoch`, `sync_tenant_cursor.last_seq`, dan `change_token`
    ///   sesuai `RFC-0017`, `ADR-0034`, dan `tla/UnduhRestore.tla`.
    /// - Hanya membaca `sync_change_log` (tanpa menyentuh tabel harga beli).
    /// - Menegakkan batas jumlah perubahan (`1..=1000`) dan batas ukuran paket (`<= 1 MiB`).
    pub async fn ambil_paket_unduh(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
        cursor: i64,
        limit: usize,
        epoch: Option<Uuid>,
        cursor_token: Option<Uuid>,
    ) -> Result<DownlinkEnvelope, ErrorDownlink> {
        if cursor < 0 {
            return Err(ErrorDownlink::MasukanTidakValid(
                "cursor tidak boleh negatif".to_owned(),
            ));
        }
        if limit == 0 || limit > BATAS_MAKS_PERUBAHAN_PAKET {
            return Err(ErrorDownlink::MasukanTidakValid(format!(
                "limit wajib antara 1 dan {BATAS_MAKS_PERUBAHAN_PAKET}"
            )));
        }
        if cursor > 0 {
            if epoch.is_none() {
                return Err(ErrorDownlink::UpdateWajib(
                    "parameter epoch wajib dikirim saat cursor > 0",
                ));
            }
            if cursor_token.is_none() {
                return Err(ErrorDownlink::UpdateWajib(
                    "parameter cursor_token wajib dikirim saat cursor > 0",
                ));
            }
        }
        let batas_ambil = i64::try_from(limit.saturating_add(1))
            .map_err(|_| ErrorDownlink::MasukanTidakValid("limit terlalu besar".to_owned()))?;

        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorDownlink::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membuka transaksi: {e}")))?;

        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDownlink::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        // 1) Baca penanda generasi server aktif (tabel global satu baris, tanpa data tenant).
        let epoch_row = tx
            .query_opt(
                "SELECT restore_epoch FROM sync_restore_epoch WHERE one = 1",
                &[],
            )
            .await
            .map_err(|e| {
                ErrorDownlink::Database(format!("gagal membaca sync_restore_epoch: {e}"))
            })?;
        let server_epoch: Uuid = epoch_row
            .ok_or_else(|| {
                ErrorDownlink::Database("tabel sync_restore_epoch belum terisi".to_owned())
            })?
            .try_get("restore_epoch")
            .map_err(|e| {
                ErrorDownlink::Database(format!("kolom restore_epoch tidak terbaca: {e}"))
            })?;

        // 2) Baca nomor urut tertinggi tenant saat ini (belum ada baris -> 0).
        let cursor_row = tx
            .query_opt(
                "SELECT last_seq FROM sync_tenant_cursor WHERE tenant_id = $1",
                &[&tenant_id],
            )
            .await
            .map_err(|e| {
                ErrorDownlink::Database(format!("gagal membaca sync_tenant_cursor: {e}"))
            })?;
        let last_seq: i64 = match cursor_row {
            Some(row) => row.try_get("last_seq").map_err(|e| {
                ErrorDownlink::Database(format!("kolom last_seq tidak terbaca: {e}"))
            })?,
            None => 0,
        };

        // 3) Pengecekan NeedResync (cocok 1-ke-1 dengan tla/UnduhRestore.tla):
        //    - cursor == 0 dan epoch kosong: diizinkan (HP baru belajar server_epoch).
        //    - cursor == 0 dan epoch terisi tetapi beda: 409 RESYNC_REQUIRED.
        //    - cursor > 0 dan epoch beda: 409 RESYNC_REQUIRED.
        //    - cursor > last_seq: 409 RESYNC_REQUIRED.
        //    - cursor > 0 dan change_token baris cursor hilang/tidak cocok: 409 RESYNC_REQUIRED.
        if cursor == 0 && epoch.is_some_and(|e| e != server_epoch) {
            return Err(ErrorDownlink::WajibUnduhUlang {
                alasan: "EPOCH_MISMATCH",
                server_epoch,
            });
        }
        if cursor > 0 && epoch != Some(server_epoch) {
            return Err(ErrorDownlink::WajibUnduhUlang {
                alasan: "EPOCH_MISMATCH",
                server_epoch,
            });
        }
        if cursor > last_seq {
            return Err(ErrorDownlink::WajibUnduhUlang {
                alasan: "CURSOR_AHEAD",
                server_epoch,
            });
        }

        let mut last_change_token: Option<Uuid> = None;
        if cursor > 0 {
            let token_row = tx
                .query_opt(
                    "SELECT change_token \
                     FROM sync_change_log \
                     WHERE tenant_id = $1 AND change_seq = $2",
                    &[&tenant_id, &cursor],
                )
                .await
                .map_err(|e| {
                    ErrorDownlink::Database(format!(
                        "gagal memeriksa change_token pada cursor {cursor}: {e}"
                    ))
                })?;
            let Some(row) = token_row else {
                return Err(ErrorDownlink::WajibUnduhUlang {
                    alasan: "CURSOR_TOKEN_MISMATCH",
                    server_epoch,
                });
            };
            let token_server: Uuid = row.try_get("change_token").map_err(|e| {
                ErrorDownlink::Database(format!("kolom change_token tidak terbaca: {e}"))
            })?;
            if Some(token_server) != cursor_token {
                return Err(ErrorDownlink::WajibUnduhUlang {
                    alasan: "CURSOR_TOKEN_MISMATCH",
                    server_epoch,
                });
            }
            last_change_token = Some(token_server);
        }

        let now_row = tx
            .query_one(
                "SELECT (floor(extract(epoch from now()) * 1000))::bigint AS now_ms",
                &[],
            )
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membaca waktu server: {e}")))?;
        let generated_at_ms: i64 = now_row
            .try_get("now_ms")
            .map_err(|e| ErrorDownlink::Database(format!("kolom now_ms tidak terbaca: {e}")))?;

        let rows = tx
            .query(
                "SELECT change_seq, change_token, entity_type, operation, payload \
                 FROM sync_change_log \
                 WHERE tenant_id = $1 \
                   AND change_seq > $3 \
                   AND (store_id IS NULL OR store_id = $2) \
                 ORDER BY change_seq ASC \
                 LIMIT $4",
                &[&tenant_id, &store_id, &cursor, &batas_ambil],
            )
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membaca sync_change_log: {e}")))?;

        tx.commit().await.map_err(|e| {
            ErrorDownlink::Database(format!("gagal commit baca sync_change_log: {e}"))
        })?;

        let lebih_dari_limit = rows.len() > limit;
        let mut has_more = lebih_dari_limit;
        let mut next_cursor = cursor;
        let mut changes = Vec::new();
        let mut perkiraan_byte: usize = 96;

        for r in rows.into_iter().take(limit) {
            let change_seq: i64 = r.try_get("change_seq").map_err(|e| {
                ErrorDownlink::Database(format!("kolom change_seq tidak terbaca: {e}"))
            })?;
            let change_token: Uuid = r.try_get("change_token").map_err(|e| {
                ErrorDownlink::Database(format!("kolom change_token tidak terbaca: {e}"))
            })?;
            let entity_type: String = r.try_get("entity_type").map_err(|e| {
                ErrorDownlink::Database(format!("kolom entity_type tidak terbaca: {e}"))
            })?;
            let operation: String = r.try_get("operation").map_err(|e| {
                ErrorDownlink::Database(format!("kolom operation tidak terbaca: {e}"))
            })?;
            let payload: serde_json::Value = r.try_get("payload").map_err(|e| {
                ErrorDownlink::Database(format!("kolom payload tidak terbaca: {e}"))
            })?;

            let change = bangun_downlink_change(change_seq, &entity_type, &operation, &payload)?;
            let ukuran_item = change.encoded_len().saturating_add(4);
            if perkiraan_byte.saturating_add(ukuran_item) > BATAS_MAKS_BYTE_PAKET {
                if changes.is_empty() {
                    return Err(ErrorDownlink::FormatPaket(
                        "satu perubahan tunggal melebihi batas ukuran paket 1 MiB".to_owned(),
                    ));
                }
                has_more = true;
                break;
            }
            perkiraan_byte = perkiraan_byte.saturating_add(ukuran_item);
            next_cursor = change_seq;
            last_change_token = Some(change_token);
            changes.push(change);
        }

        let paket = DownlinkPacket {
            tenant_id: tenant_id.as_bytes().to_vec(),
            store_id: store_id.as_bytes().to_vec(),
            from_cursor: cursor,
            next_cursor,
            has_more,
            generated_at_ms,
            changes,
            restore_epoch: server_epoch.as_bytes().to_vec(),
            last_change_token: last_change_token.map_or_else(Vec::new, |t| t.as_bytes().to_vec()),
        };

        bungkus_paket_online(&paket)
            .map_err(|e| ErrorDownlink::FormatPaket(format!("gagal membungkus paket: {e}")))
    }

    /// Memastikan 6 partisi bulanan untuk `tanggal_iso` (`YYYY-MM-DD`) tersedia
    /// di dalam **transaksi pendek terpisah** dengan `SET LOCAL lock_timeout = '5s'`.
    ///
    /// Bila terjadi `lock_timeout` (`SQLSTATE 55P03`), mengembalikan `ErrorStore::Sementara`
    /// agar klien mengirim ulang nanti — tidak dikarantina dan tidak memajukan `last_seq`.
    async fn pastikan_partisi_bulan_terpisah(
        &self,
        tenant_id: Uuid,
        tanggal_iso: &str,
    ) -> Result<(), ErrorStore> {
        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal mengambil koneksi pool: {e}")))?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal membuka transaksi partisi: {e}")))?;

        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorStore::Database(format!("gagal mengatur app.tenant_id: {e}")))?;
        tx.batch_execute(SQL_LOCK_TIMEOUT)
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal mengatur lock_timeout: {e}")))?;

        if let Err(err) = tx
            .execute(
                "SELECT ata_ensure_business_date_partition($1::text::date)",
                &[&tanggal_iso],
            )
            .await
        {
            if apakah_lock_timeout(&err) {
                return Err(ErrorStore::Sementara(
                    "pembuatan partisi sedang menunggu kunci tabel (lock_timeout); silakan kirim ulang".to_owned(),
                ));
            }
            return Err(ErrorStore::Database(format!(
                "gagal membuat partisi bulan untuk business_date '{tanggal_iso}': {err}"
            )));
        }

        tx.commit()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal commit transaksi partisi: {e}")))?;
        Ok(())
    }
}

/// Memeriksa secara ringan (tanpa kunci berat) apakah 6 partisi bulanan buku besar
/// untuk `tanggal_iso` (`YYYY-MM-DD`) sudah terpasang pada tabel induknya.
async fn partisi_bulanan_lengkap(tx: &Transaction<'_>, tanggal_iso: &str) -> Result<bool, String> {
    let suffix = if tanggal_iso.len() >= 7 {
        format!("{}_{}", &tanggal_iso[0..4], &tanggal_iso[5..7])
    } else {
        return Err(format!("format tanggal ISO tidak valid: {tanggal_iso}"));
    };
    let nama_partisi = [
        format!("sale_{suffix}"),
        format!("sale_line_{suffix}"),
        format!("payment_{suffix}"),
        format!("payment_event_{suffix}"),
        format!("stock_movement_{suffix}"),
        format!("chain_checkpoint_{suffix}"),
    ];
    let refs: Vec<&str> = nama_partisi.iter().map(String::as_str).collect();

    let row = tx
        .query_one(
            "SELECT count(*)::bigint AS jumlah \
             FROM pg_inherits i \
             JOIN pg_class c ON c.oid = i.inhrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = 'public' \
               AND c.relname = ANY($1)",
            &[&refs],
        )
        .await
        .map_err(|e| format!("gagal memeriksa keberadaan partisi bulanan: {e}"))?;
    let jumlah: i64 = row
        .try_get("jumlah")
        .map_err(|e| format!("kolom jumlah partisi tidak terbaca: {e}"))?;
    Ok(jumlah == 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_constraint_permanen_dan_tidak_dikenal() {
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "payment_ref_pkey"),
            Some("DUPLICATE_PROVIDER_REF")
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "sale_2026_12_pkey"),
            Some("DUPLICATE_DOMAIN_KEY")
        );
        assert_eq!(
            klasifikasi_constraint_permanen(
                "23505",
                "sale_2026_12_tenant_id_business_date_receipt_no_key"
            ),
            Some("DUPLICATE_DOMAIN_KEY")
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23503", "sale_tenant_id_session_id_fkey"),
            Some("FK_SESSION_NOT_FOUND")
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23514", "sale_line_qty_check"),
            Some("CHECK_SALE_QTY_INVALID")
        );

        // Constraint di luar allowlist WAJIB ditolak (masuk golongan TidakDikenal).
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "command_log_pkey"),
            None
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "outbox_pkey"),
            None
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23503", "sale_tenant_id_device_id_fkey"),
            None
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23514", "sale_sale_type_check"),
            None
        );
        assert_eq!(
            klasifikasi_constraint_permanen("23514", "constraint_asing_masa_depan"),
            None
        );
    }

    #[test]
    fn validasi_tanggal_kalender_gregorian() {
        assert!(tanggal_kalender_valid(20240229));
        assert!(!tanggal_kalender_valid(20260229));
        assert!(!tanggal_kalender_valid(20260230));
        assert!(tanggal_kalender_valid(20261231));
        assert!(!tanggal_kalender_valid(20260431));
    }

    #[test]
    fn cocok_constraint_partisi_bulanan_ketat() {
        assert!(cocok_constraint_partisi_bulanan(
            "sale_pkey",
            "sale",
            "pkey"
        ));
        assert!(cocok_constraint_partisi_bulanan(
            "sale_2026_12_pkey",
            "sale",
            "pkey"
        ));
        assert!(!cocok_constraint_partisi_bulanan(
            "sale_2026_13_pkey",
            "sale",
            "pkey"
        ));
        assert!(!cocok_constraint_partisi_bulanan(
            "sale_line_2026_12_pkey",
            "sale",
            "pkey"
        ));
    }

    #[test]
    fn validasi_sesi_transaksi_dan_tutup_bug0014() {
        let dev_a = Uuid::now_v7();
        let dev_b = Uuid::now_v7();
        let terbuka = InfoSesi {
            device_id: dev_a,
            business_date: "2026-12-26".to_owned(),
            sudah_ditutup: false,
        };
        let tertutup = InfoSesi {
            device_id: dev_a,
            business_date: "2026-12-26".to_owned(),
            sudah_ditutup: true,
        };

        // Sesi terbuka cocok -> Terbuka & boleh ditutup.
        assert!(matches!(
            validasi_sesi_transaksi(&terbuka, dev_a, "2026-12-26"),
            Ok(HasilCekSesiTransaksi::Terbuka)
        ));
        assert!(validasi_sesi_tutup(&terbuka, dev_a, "2026-12-26").is_ok());

        // Sesi tertutup -> transaksi diterima dengan tanda periksa; tutup ulang ditolak.
        assert!(matches!(
            validasi_sesi_transaksi(&tertutup, dev_a, "2026-12-26"),
            Ok(HasilCekSesiTransaksi::SudahDitutup)
        ));
        assert!(matches!(
            validasi_sesi_tutup(&tertutup, dev_a, "2026-12-26"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("SESSION_ALREADY_CLOSED")
        ));

        // Perangkat lain -> kedua jalur ditolak SESSION_DEVICE_MISMATCH.
        assert!(matches!(
            validasi_sesi_transaksi(&terbuka, dev_b, "2026-12-26"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("SESSION_DEVICE_MISMATCH")
        ));
        assert!(matches!(
            validasi_sesi_tutup(&terbuka, dev_b, "2026-12-26"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("SESSION_DEVICE_MISMATCH")
        ));

        // Beda business_date -> kedua jalur ditolak BUSINESS_DATE_MISMATCH (Keputusan 3A).
        assert!(matches!(
            validasi_sesi_transaksi(&terbuka, dev_a, "2026-12-27"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("BUSINESS_DATE_MISMATCH")
        ));
        assert!(matches!(
            validasi_sesi_tutup(&terbuka, dev_a, "2026-12-27"),
            Err(ErrorDomain::Permanen(ref p)) if p.contains("BUSINESS_DATE_MISMATCH")
        ));

        // Allowlist constraint session_review_flag.
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "session_review_flag_pkey"),
            Some("DUPLICATE_DOMAIN_KEY")
        );
        assert_eq!(
            klasifikasi_constraint_permanen(
                "23503",
                "session_review_flag_tenant_id_session_id_fkey"
            ),
            Some("FK_SESSION_NOT_FOUND")
        );
    }

    #[test]
    fn validasi_uang_penjualan_bug0015() {
        use ata_core::perintah::{SaleLine, SalePayment};

        let contoh =
            |qty_milli, unit_price, disc_baris, cart_discount, total, paid, change_due, pay_amt| {
                SaleCompleteBody {
                    sale_id: vec![1; 16],
                    session_id: vec![2; 16],
                    receipt_no: "R-1".to_owned(),
                    lines: vec![SaleLine {
                        line_no: 1,
                        product_id: vec![3; 16],
                        name: "Barang".to_owned(),
                        qty_milli,
                        unit_price,
                        discount: disc_baris,
                        tax: 0,
                    }],
                    payments: vec![SalePayment {
                        payment_id: vec![4; 16],
                        method: PaymentMethod::Cash as i32,
                        amount: pay_amt,
                        provider: String::new(),
                        provider_ref: String::new(),
                    }],
                    total,
                    paid,
                    change_due,
                    cart_discount,
                }
            };

        // 1) Normal dengan pembulatan 1,5 x 3.333 = 5.000, tanpa tanda periksa.
        let ok_bulat =
            validasi_uang_penjualan(&contoh(1_500, 3_333, 0, 0, 5_000, 10_000, 5_000, 5_000));
        assert_eq!(
            ok_bulat.ok(),
            Some(HasilValidasiUang {
                expected_total: 5_000,
                sum_payments: 5_000,
                expected_change_due: Some(5_000),
                alasan_selisih: None,
            })
        );

        // 2) Diskon baris + diskon keranjang (2 x 12.000 - 4.000 - 2.000 = 18.000).
        let ok_diskon = validasi_uang_penjualan(&contoh(
            2_000, 12_000, 4_000, 2_000, 18_000, 20_000, 2_000, 18_000,
        ));
        assert_eq!(ok_diskon.ok().and_then(|h| h.alasan_selisih), None);

        // 3) Total tidak cocok -> diterima + TOTAL_MISMATCH.
        let beda_total =
            validasi_uang_penjualan(&contoh(1_000, 10_000, 0, 0, 9_000, 9_000, 0, 9_000));
        assert_eq!(
            beda_total.ok().and_then(|h| h.alasan_selisih),
            Some("TOTAL_MISMATCH".to_owned())
        );

        // 4) Jumlah pembayaran != total -> diterima + PAYMENT_SUM_MISMATCH.
        let beda_bayar =
            validasi_uang_penjualan(&contoh(1_000, 10_000, 0, 0, 10_000, 10_000, 0, 8_000));
        assert_eq!(
            beda_bayar.ok().and_then(|h| h.alasan_selisih),
            Some("PAYMENT_SUM_MISMATCH".to_owned())
        );

        // 5) paid < total (keduanya >= 0) -> diterima + PAID_LESS_THAN_TOTAL.
        let kurang_bayar =
            validasi_uang_penjualan(&contoh(1_000, 10_000, 0, 0, 10_000, 7_000, 0, 10_000));
        assert_eq!(
            kurang_bayar.ok(),
            Some(HasilValidasiUang {
                expected_total: 10_000,
                sum_payments: 10_000,
                expected_change_due: None,
                alasan_selisih: Some("PAID_LESS_THAN_TOTAL".to_owned()),
            })
        );

        // 6) change_due salah -> diterima + CHANGE_DUE_MISMATCH.
        let beda_kembali =
            validasi_uang_penjualan(&contoh(1_000, 10_000, 0, 0, 10_000, 15_000, 4_000, 10_000));
        assert_eq!(
            beda_kembali.ok().and_then(|h| h.alasan_selisih),
            Some("CHANGE_DUE_MISMATCH".to_owned())
        );

        // 7) Data mustahil/negatif -> karantina (Err Permanen).
        assert!(matches!(
            validasi_uang_penjualan(&contoh(0, 10_000, 0, 0, 0, 0, 0, 0)),
            Err(ErrorDomain::Permanen(_))
        ));
        assert!(matches!(
            validasi_uang_penjualan(&contoh(1_000, 10_000, 0, -1, 10_000, 10_000, 0, 10_000)),
            Err(ErrorDomain::Permanen(_))
        ));
        assert!(matches!(
            validasi_uang_penjualan(&contoh(1_000, 10_000, 0, 0, 10_000, -1, 0, 10_000)),
            Err(ErrorDomain::Permanen(_))
        ));
        assert!(matches!(
            validasi_uang_penjualan(&contoh(1_000, 10_000, 0, 0, 10_000, 10_000, 0, -1)),
            Err(ErrorDomain::Permanen(_))
        ));

        // 8) Allowlist constraint sale_amount_review_flag.
        assert_eq!(
            klasifikasi_constraint_permanen("23505", "sale_amount_review_flag_pkey"),
            Some("DUPLICATE_DOMAIN_KEY")
        );
        assert_eq!(
            klasifikasi_constraint_permanen(
                "23503",
                "sale_amount_review_flag_tenant_id_session_id_fkey"
            ),
            Some("FK_SESSION_NOT_FOUND")
        );
    }
}
