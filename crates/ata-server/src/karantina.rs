//! Logika operator karantina, tindak lanjut uang, dan penyelesaian tanda periksa sesi
//! (`docs/ROADMAP.md` tugas `4.4`, `docs/BUG.md` `BUG-0013` & `BUG-0014`).
//!
//! Prinsip utama:
//! - Semua transaksi wajib memakai `SET LOCAL app.tenant_id = ...` (RLS *fail-closed*).
//! - Persetujuan ganda wajib pada setiap aksi ubah/tulis:
//!   1) `executed_by_operator`: nama/ID pelaksana tim Ata yang menjalankan perintah.
//!   2) `approved_by`: `app_user.user_id` aktif berperan `owner` atau `manager` di toko terkait.
//!   3) `approval_note`: kapan dan lewat apa `owner`/`manager` menyetujui.
//! - Byte asli `payload` dan alasan awal `reason` pada `quarantined_command` tidak pernah diubah.
//! - `FK_PRODUCT_NOT_FOUND` dan `SESSION_OPEN` ditolak secara bawaan saat `lewati` dan
//!   hanya boleh dipaksa dengan flag eksplisit + persetujuan `owner`.
//! - Status tindak lanjut uang (`quarantine_financial_followup`) dan penyelesaian tanda periksa
//!   sesi (`session_review_resolution`) bersifat *append-only*.

use crate::store::StorePg;
use ata_core::perintah::{
    CashMoveBody, CommandHeader, CommandType, PANJANG_HASH, SaleCompleteBody, SessionCloseBody,
    SessionOpenBody,
};
use prost::Message;
use std::fmt;
use tokio_postgres::Transaction;
use uuid::Uuid;

/// Kesalahan operasi operator karantina dan penyelesaian tanda periksa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKarantina {
    /// Argumen tidak lengkap atau format salah.
    MasukanTidakValid(String),
    /// Penyetuju tidak ditemukan, tidak aktif, milik toko lain, atau perannya tidak berhak.
    TidakBerhak(String),
    /// Perintah karantina / tanda periksa / perangkat tidak ditemukan pada tenant tersebut.
    TidakDitemukan(String),
    /// Nomor urut tidak sama dengan `device.last_seq + 1`.
    UrutanTidakCocok(String),
    /// Baris sudah pernah dilewati atau diselesaikan sebelumnya.
    SudahSelesai(String),
    /// Ditolak secara bawaan demi keamanan data (`FK_PRODUCT_NOT_FOUND` atau `SESSION_OPEN`).
    DitolakBawaan(String),
    /// Kesalahan koneksi atau query database PostgreSQL.
    Database(String),
}

impl fmt::Display for ErrorKarantina {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MasukanTidakValid(m) => write!(f, "masukan tidak valid: {m}"),
            Self::TidakBerhak(m) => write!(f, "tidak berhak: {m}"),
            Self::TidakDitemukan(m) => write!(f, "tidak ditemukan: {m}"),
            Self::UrutanTidakCocok(m) => write!(f, "urutan tidak cocok: {m}"),
            Self::SudahSelesai(m) => write!(f, "sudah selesai: {m}"),
            Self::DitolakBawaan(m) => write!(f, "ditolak secara bawaan: {m}"),
            Self::Database(m) => write!(f, "kesalahan database: {m}"),
        }
    }
}

impl std::error::Error for ErrorKarantina {}

/// Ringkasan jenis perintah dan nilai rupiah bulat (`int64`) dari byte `payload` karantina.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingkasanUangPerintah {
    pub jenis_perintah: String,
    pub nominal_utama: Option<i64>,
    pub keterangan: String,
    pub apakah_session_open: bool,
    pub byte_rusak: bool,
}

/// Satu baris tampilan perintah pada `quarantined_command`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemKarantina {
    pub device_id: Uuid,
    pub device_seq: i64,
    pub reason: String,
    pub declared_hash_hex: Option<String>,
    pub ringkasan_uang: RingkasanUangPerintah,
    pub skipped_by: Option<Uuid>,
    pub skipped_at: Option<String>,
    pub executed_by_operator: Option<String>,
    pub skip_reason: Option<String>,
    pub approval_note: Option<String>,
    pub chain_broken: bool,
}

/// Parameter untuk melewati satu perintah rusak (*tombstone*).
#[derive(Debug, Clone)]
pub struct ParameterLewati {
    pub tenant_id: Uuid,
    pub device_id: Uuid,
    pub device_seq: i64,
    pub executed_by_operator: String,
    pub approved_by: Uuid,
    pub approval_note: String,
    pub skip_reason: String,
    pub chain_broken: bool,
    pub izinkan_lewat_fk_produk: bool,
    pub izinkan_lewat_session_open: bool,
    pub izinkan_lewat_byte_rusak: bool,
}

/// Hasil pratinjau `lewati` tanpa menulis perubahan apa pun ke database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PratinjauLewati {
    pub tenant_id: Uuid,
    pub device_id: Uuid,
    pub device_seq: i64,
    pub reason: String,
    pub jenis_perintah: String,
    pub nominal_utama: Option<i64>,
    pub keterangan_uang: String,
    pub chain_broken: bool,
    pub executed_by_operator: String,
    pub approved_by: Uuid,
    pub approval_note: String,
    pub skip_reason: String,
    pub peringatan: Option<String>,
}

/// Ringkasan hasil `lewati_karantina`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilLewati {
    pub device_id: Uuid,
    pub device_seq: i64,
    pub last_seq_baru: i64,
    pub jenis_perintah: String,
    pub nominal_utama: Option<i64>,
    pub keterangan_uang: String,
    pub chain_broken: bool,
    pub peringatan: Option<String>,
}

/// Status tindak lanjut uang pada tabel *append-only* `quarantine_financial_followup`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTindakLanjut {
    MenungguRekonsiliasi,
    DicatatUlangManual,
    TidakBerdampakUang,
    DibatalkanPelanggan,
}

impl StatusTindakLanjut {
    pub fn ke_str(self) -> &'static str {
        match self {
            Self::MenungguRekonsiliasi => "menunggu_rekonsiliasi",
            Self::DicatatUlangManual => "dicatat_ulang_manual",
            Self::TidakBerdampakUang => "tidak_berdampak_uang",
            Self::DibatalkanPelanggan => "dibatalkan_pelanggan",
        }
    }

    pub fn dari_str(s: &str) -> Result<Self, ErrorKarantina> {
        match s.trim() {
            "menunggu_rekonsiliasi" => Ok(Self::MenungguRekonsiliasi),
            "dicatat_ulang_manual" => Ok(Self::DicatatUlangManual),
            "tidak_berdampak_uang" => Ok(Self::TidakBerdampakUang),
            "dibatalkan_pelanggan" => Ok(Self::DibatalkanPelanggan),
            lain => Err(ErrorKarantina::MasukanTidakValid(format!(
                "status tindak lanjut '{lain}' tidak dikenal (pilih: menunggu_rekonsiliasi, dicatat_ulang_manual, tidak_berdampak_uang, dibatalkan_pelanggan)"
            ))),
        }
    }
}

/// Parameter menambah catatan tindak lanjut uang pada `quarantine_financial_followup`.
#[derive(Debug, Clone)]
pub struct ParameterTindakLanjut {
    pub tenant_id: Uuid,
    pub device_id: Uuid,
    pub device_seq: i64,
    pub status: StatusTindakLanjut,
    pub amount_rupiah: Option<i64>,
    pub note: String,
    pub recorded_by_operator: String,
    pub approved_by: Uuid,
    pub approval_note: String,
}

/// Satu baris riwayat tindak lanjut uang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTindakLanjut {
    pub followup_id: Uuid,
    pub device_id: Uuid,
    pub device_seq: i64,
    pub status: String,
    pub amount_rupiah: Option<i64>,
    pub note: String,
    pub recorded_by_operator: String,
    pub approved_by: Uuid,
    pub approval_note: String,
    pub recorded_at: String,
}

/// Satu baris tampilan tanda periksa `session_review_flag` (`BUG-0014`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemReviewSesi {
    pub device_id: Uuid,
    pub device_seq: i64,
    pub session_id: Uuid,
    pub sale_id: Option<Uuid>,
    pub movement_id: Option<Uuid>,
    pub business_date: String,
    pub amount: i64,
    pub reason: String,
    pub session_closed_at: String,
    pub received_at: String,
    pub executed_by_operator: Option<String>,
    pub approved_by: Option<Uuid>,
    pub approval_note: Option<String>,
    pub resolution_note: Option<String>,
    pub resolved_at: Option<String>,
}

/// Parameter menyelesaikan satu baris `session_review_flag`.
#[derive(Debug, Clone)]
pub struct ParameterSelesaikanReviewSesi {
    pub tenant_id: Uuid,
    pub device_id: Uuid,
    pub device_seq: i64,
    pub executed_by_operator: String,
    pub approved_by: Uuid,
    pub approval_note: String,
    pub resolution_note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeranPenyetuju {
    Owner,
    Manager,
}

fn wajib_tidak_kosong(nama: &str, nilai: &str) -> Result<String, ErrorKarantina> {
    let bersih = nilai.trim();
    if bersih.is_empty() {
        return Err(ErrorKarantina::MasukanTidakValid(format!(
            "{nama} wajib diisi dan tidak boleh kosong"
        )));
    }
    Ok(bersih.to_owned())
}

fn encode_hex_kecil(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    out
}

/// Mengurai `payload` biner `[prev_hash 32B][hash 32B][len_header u32 LE][header][len_body u32 LE][body]`
/// yang ditulis `simpan_karantina` tanpa pernah gagal/panic walau byte rusak.
pub fn urai_ringkasan_uang(payload: &[u8]) -> RingkasanUangPerintah {
    let rusak = |pesan: &str| RingkasanUangPerintah {
        jenis_perintah: "TIDAK_TERBACA".to_owned(),
        nominal_utama: None,
        keterangan: format!("(byte rusak — nominal tidak bisa dibaca: {pesan})"),
        apakah_session_open: false,
        byte_rusak: true,
    };

    let prefix_hash = PANJANG_HASH * 2;
    if payload.len() < prefix_hash + 4 {
        return rusak("panjang payload kurang dari awalan hash + panjang header");
    }
    let sisa = &payload[prefix_hash..];
    let len_header = u32::from_le_bytes([sisa[0], sisa[1], sisa[2], sisa[3]]) as usize;
    let header_mulai = 4usize;
    let Some(header_akhir) = header_mulai.checked_add(len_header) else {
        return rusak("panjang header overflow");
    };
    if header_akhir.checked_add(4).is_none_or(|b| b > sisa.len()) {
        return rusak("potongan header melebihi ukuran payload");
    }
    let header_bytes = &sisa[header_mulai..header_akhir];
    let len_body = u32::from_le_bytes([
        sisa[header_akhir],
        sisa[header_akhir + 1],
        sisa[header_akhir + 2],
        sisa[header_akhir + 3],
    ]) as usize;
    let body_mulai = header_akhir + 4;
    let Some(body_akhir) = body_mulai.checked_add(len_body) else {
        return rusak("panjang body overflow");
    };
    if body_akhir > sisa.len() {
        return rusak("potongan body melebihi ukuran payload");
    }
    let body_bytes = &sisa[body_mulai..body_akhir];

    let Ok(header) = CommandHeader::decode(header_bytes) else {
        return rusak("header protobuf tidak valid");
    };

    match CommandType::try_from(header.command_type) {
        Ok(CommandType::SaleComplete) => match SaleCompleteBody::decode(body_bytes) {
            Ok(b) => RingkasanUangPerintah {
                jenis_perintah: "SALE_COMPLETE".to_owned(),
                nominal_utama: Some(b.total),
                keterangan: format!(
                    "total=Rp{} paid=Rp{} change_due=Rp{}",
                    b.total, b.paid, b.change_due
                ),
                apakah_session_open: false,
                byte_rusak: false,
            },
            Err(_) => RingkasanUangPerintah {
                jenis_perintah: "SALE_COMPLETE".to_owned(),
                nominal_utama: None,
                keterangan: "(byte rusak — nominal SALE_COMPLETE tidak bisa dibaca)".to_owned(),
                apakah_session_open: false,
                byte_rusak: true,
            },
        },
        Ok(CommandType::CashMove) => match CashMoveBody::decode(body_bytes) {
            Ok(b) => RingkasanUangPerintah {
                jenis_perintah: "CASH_MOVE".to_owned(),
                nominal_utama: Some(b.amount),
                keterangan: format!("amount=Rp{}", b.amount),
                apakah_session_open: false,
                byte_rusak: false,
            },
            Err(_) => RingkasanUangPerintah {
                jenis_perintah: "CASH_MOVE".to_owned(),
                nominal_utama: None,
                keterangan: "(byte rusak — nominal CASH_MOVE tidak bisa dibaca)".to_owned(),
                apakah_session_open: false,
                byte_rusak: true,
            },
        },
        Ok(CommandType::SessionOpen) => match SessionOpenBody::decode(body_bytes) {
            Ok(b) => RingkasanUangPerintah {
                jenis_perintah: "SESSION_OPEN".to_owned(),
                nominal_utama: Some(b.opening_cash),
                keterangan: format!("opening_cash=Rp{}", b.opening_cash),
                apakah_session_open: true,
                byte_rusak: false,
            },
            Err(_) => RingkasanUangPerintah {
                jenis_perintah: "SESSION_OPEN".to_owned(),
                nominal_utama: None,
                keterangan: "(byte rusak — nominal SESSION_OPEN tidak bisa dibaca)".to_owned(),
                apakah_session_open: true,
                byte_rusak: true,
            },
        },
        Ok(CommandType::SessionClose) => match SessionCloseBody::decode(body_bytes) {
            Ok(b) => RingkasanUangPerintah {
                jenis_perintah: "SESSION_CLOSE".to_owned(),
                nominal_utama: Some(b.counted_cash),
                keterangan: format!(
                    "counted_cash=Rp{} deposited_cash=Rp{}",
                    b.counted_cash, b.deposited_cash
                ),
                apakah_session_open: false,
                byte_rusak: false,
            },
            Err(_) => RingkasanUangPerintah {
                jenis_perintah: "SESSION_CLOSE".to_owned(),
                nominal_utama: None,
                keterangan: "(byte rusak — nominal SESSION_CLOSE tidak bisa dibaca)".to_owned(),
                apakah_session_open: false,
                byte_rusak: true,
            },
        },
        Ok(CommandType::Checkpoint) => RingkasanUangPerintah {
            jenis_perintah: "CHECKPOINT".to_owned(),
            nominal_utama: None,
            keterangan: "tanpa nilai uang".to_owned(),
            apakah_session_open: false,
            byte_rusak: false,
        },
        Ok(lain) => RingkasanUangPerintah {
            jenis_perintah: format!("{lain:?}"),
            nominal_utama: None,
            keterangan: "jenis perintah di luar MVP".to_owned(),
            apakah_session_open: false,
            byte_rusak: false,
        },
        Err(_) => RingkasanUangPerintah {
            jenis_perintah: format!("UNKNOWN({})", header.command_type),
            nominal_utama: None,
            keterangan: "(jenis perintah tidak dikenal)".to_owned(),
            apakah_session_open: false,
            byte_rusak: true,
        },
    }
}

async fn set_tenant(tx: &Transaction<'_>, tenant_id: Uuid) -> Result<(), ErrorKarantina> {
    let tid = tenant_id.to_string();
    tx.execute("SELECT set_config('app.tenant_id', $1, true)", &[&tid])
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengatur app.tenant_id: {e}")))?;
    Ok(())
}

async fn validasi_penyetuju(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    approved_by: Uuid,
) -> Result<PeranPenyetuju, ErrorKarantina> {
    let rows = tx
        .query(
            "SELECT r.role \
             FROM app_user u \
             JOIN role_assignment r \
               ON r.tenant_id = u.tenant_id AND r.user_id = u.user_id \
             WHERE u.tenant_id = $1 AND u.user_id = $2 AND u.active = true",
            &[&tenant_id, &approved_by],
        )
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memeriksa peran penyetuju: {e}")))?;

    let mut punya_manager = false;
    for row in rows {
        let role: String = row.get(0);
        if role == "owner" {
            return Ok(PeranPenyetuju::Owner);
        }
        if role == "manager" {
            punya_manager = true;
        }
    }

    if punya_manager {
        return Ok(PeranPenyetuju::Manager);
    }

    Err(ErrorKarantina::TidakBerhak(format!(
        "pengguna {approved_by} bukan owner/manager aktif pada toko {tenant_id}"
    )))
}

/// Mengambil daftar perintah karantina pada satu toko (`tenant_id`).
pub async fn daftar_karantina(
    store: &StorePg,
    tenant_id: Uuid,
    sertakan_sudah_dilewati: bool,
) -> Result<Vec<ItemKarantina>, ErrorKarantina> {
    let mut client = store
        .pool()
        .get()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengambil koneksi pool: {e}")))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memulai transaksi: {e}")))?;
    set_tenant(&tx, tenant_id).await?;

    let sql = if sertakan_sudah_dilewati {
        "SELECT device_id, device_seq, payload, declared_hash, reason, \
                skipped_by, skipped_at::text, executed_by_operator, \
                skip_reason, approval_note, chain_broken \
         FROM quarantined_command \
         WHERE tenant_id = $1 \
         ORDER BY device_id, device_seq"
    } else {
        "SELECT device_id, device_seq, payload, declared_hash, reason, \
                skipped_by, skipped_at::text, executed_by_operator, \
                skip_reason, approval_note, chain_broken \
         FROM quarantined_command \
         WHERE tenant_id = $1 AND skipped_at IS NULL \
         ORDER BY device_id, device_seq"
    };

    let rows = tx
        .query(sql, &[&tenant_id])
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal membaca quarantined_command: {e}")))?;

    let mut hasil = Vec::with_capacity(rows.len());
    for row in rows {
        let payload: Vec<u8> = row.get(2);
        let declared_hash: Option<Vec<u8>> = row.get(3);
        hasil.push(ItemKarantina {
            device_id: row.get(0),
            device_seq: row.get(1),
            ringkasan_uang: urai_ringkasan_uang(&payload),
            declared_hash_hex: declared_hash.as_deref().map(encode_hex_kecil),
            reason: row.get(4),
            skipped_by: row.get(5),
            skipped_at: row.get(6),
            executed_by_operator: row.get(7),
            skip_reason: row.get(8),
            approval_note: row.get(9),
            chain_broken: row.get(10),
        });
    }

    tx.commit()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal commit baca karantina: {e}")))?;
    Ok(hasil)
}

/// Melewati tepat satu perintah rusak (*tombstone*) secara atomik.
pub async fn lewati_karantina(
    store: &StorePg,
    param: ParameterLewati,
) -> Result<HasilLewati, ErrorKarantina> {
    if param.device_seq < 1 {
        return Err(ErrorKarantina::MasukanTidakValid(
            "device_seq wajib >= 1".to_owned(),
        ));
    }
    let operator = wajib_tidak_kosong("executed_by_operator", &param.executed_by_operator)?;
    let approval_note = wajib_tidak_kosong("approval_note", &param.approval_note)?;
    let skip_reason = wajib_tidak_kosong("skip_reason", &param.skip_reason)?;

    let mut client = store
        .pool()
        .get()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengambil koneksi pool: {e}")))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memulai transaksi: {e}")))?;
    set_tenant(&tx, param.tenant_id).await?;

    let peran = validasi_penyetuju(&tx, param.tenant_id, param.approved_by).await?;

    // Kunci baris perangkat lebih dulu untuk mencegah kondisi balap / deadlock dengan terima_perintah.
    let dev_row = tx
        .query_opt(
            "SELECT last_seq \
             FROM device \
             WHERE tenant_id = $1 AND device_id = $2 \
             FOR UPDATE",
            &[&param.tenant_id, &param.device_id],
        )
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengunci device: {e}")))?;
    let Some(dev) = dev_row else {
        return Err(ErrorKarantina::TidakDitemukan(format!(
            "perangkat {} tidak ditemukan di toko {}",
            param.device_id, param.tenant_id
        )));
    };
    let last_seq: i64 = dev.get(0);

    let q_row = tx
        .query_opt(
            "SELECT payload, declared_hash, reason, (skipped_at IS NOT NULL) \
             FROM quarantined_command \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3 \
             FOR UPDATE",
            &[&param.tenant_id, &param.device_id, &param.device_seq],
        )
        .await
        .map_err(|e| {
            ErrorKarantina::Database(format!("gagal mengunci quarantined_command: {e}"))
        })?;
    let Some(q) = q_row else {
        return Err(ErrorKarantina::TidakDitemukan(format!(
            "baris karantina ({}, seq={}) tidak ditemukan di toko {}",
            param.device_id, param.device_seq, param.tenant_id
        )));
    };

    let payload: Vec<u8> = q.get(0);
    let declared_hash: Option<Vec<u8>> = q.get(1);
    let reason: String = q.get(2);
    let sudah_dilewati: bool = q.get(3);

    if sudah_dilewati {
        return Err(ErrorKarantina::SudahSelesai(format!(
            "karantina ({}, seq={}) sudah pernah dilewati",
            param.device_id, param.device_seq
        )));
    }

    let diharapkan = last_seq.saturating_add(1);
    if param.device_seq != diharapkan {
        return Err(ErrorKarantina::UrutanTidakCocok(format!(
            "hanya boleh melewati nomor urut berikutnya (device.last_seq={last_seq}, diharapkan seq={diharapkan}, diminta seq={})",
            param.device_seq
        )));
    }

    let ringkasan = urai_ringkasan_uang(&payload);
    let peringatan = validasi_batas_lewati(&param, peran, &reason, &ringkasan)?;

    let Some(hash_bytes) = declared_hash else {
        return Err(ErrorKarantina::MasukanTidakValid(
            "declared_hash kosong pada baris karantina; tidak dapat memajukan rantai perangkat"
                .to_owned(),
        ));
    };
    if hash_bytes.len() != PANJANG_HASH {
        return Err(ErrorKarantina::MasukanTidakValid(format!(
            "panjang declared_hash bukan {PANJANG_HASH} byte"
        )));
    }

    let terdampak = tx
        .execute(
            "UPDATE quarantined_command \
             SET skipped_by = $4, \
                 skipped_at = now(), \
                 executed_by_operator = $5, \
                 skip_reason = $6, \
                 approval_note = $7, \
                 chain_broken = $8 \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3 AND skipped_at IS NULL",
            &[
                &param.tenant_id,
                &param.device_id,
                &param.device_seq,
                &param.approved_by,
                &operator,
                &skip_reason,
                &approval_note,
                &param.chain_broken,
            ],
        )
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memperbarui tombstone: {e}")))?;
    if terdampak != 1 {
        return Err(ErrorKarantina::SudahSelesai(
            "baris karantina sudah dilewati transaksi lain".to_owned(),
        ));
    }

    tx.execute(
        "UPDATE device SET last_seq = $3, last_hash = $4 \
         WHERE tenant_id = $1 AND device_id = $2",
        &[
            &param.tenant_id,
            &param.device_id,
            &param.device_seq,
            &hash_bytes.as_slice(),
        ],
    )
    .await
    .map_err(|e| ErrorKarantina::Database(format!("gagal memajukan device.last_seq: {e}")))?;

    tx.commit()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal commit lewati karantina: {e}")))?;

    Ok(HasilLewati {
        device_id: param.device_id,
        device_seq: param.device_seq,
        last_seq_baru: param.device_seq,
        jenis_perintah: ringkasan.jenis_perintah,
        nominal_utama: ringkasan.nominal_utama,
        keterangan_uang: ringkasan.keterangan,
        chain_broken: param.chain_broken,
        peringatan,
    })
}

fn validasi_batas_lewati(
    param: &ParameterLewati,
    peran: PeranPenyetuju,
    reason: &str,
    ringkasan: &RingkasanUangPerintah,
) -> Result<Option<String>, ErrorKarantina> {
    // 1) Tolak secara bawaan untuk FK_PRODUCT_NOT_FOUND.
    if reason.contains("FK_PRODUCT_NOT_FOUND") {
        if !param.izinkan_lewat_fk_produk {
            return Err(ErrorKarantina::DitolakBawaan(
                "FK_PRODUCT_NOT_FOUND ditolak secara bawaan: pulihkan product_id yang hilang (setel active = 0 jika sudah tidak dijual) sesuai runbook restore-server.md. Hanya boleh dipaksa dengan flag --izinkan-lewat-fk-produk dan persetujuan owner.".to_owned(),
            ));
        }
        if peran != PeranPenyetuju::Owner {
            return Err(ErrorKarantina::TidakBerhak(
                "memaksa melewati FK_PRODUCT_NOT_FOUND hanya boleh disetujui oleh owner".to_owned(),
            ));
        }
    }

    // 2) Tolak secara bawaan untuk byte yang tidak bisa dibaca.
    if ringkasan.byte_rusak {
        if !param.izinkan_lewat_byte_rusak {
            return Err(ErrorKarantina::DitolakBawaan(
                "byte payload karantina tidak bisa dibaca sehingga nominal uang tidak diketahui; ditolak secara bawaan. Hanya boleh dipaksa dengan flag --izinkan-lewat-byte-rusak dan persetujuan owner.".to_owned(),
            ));
        }
        if peran != PeranPenyetuju::Owner {
            return Err(ErrorKarantina::TidakBerhak(
                "memaksa melewati perintah dengan byte rusak hanya boleh disetujui oleh owner"
                    .to_owned(),
            ));
        }
    }

    // 3) Tolak secara bawaan untuk SESSION_OPEN.
    if ringkasan.apakah_session_open {
        if !param.izinkan_lewat_session_open {
            return Err(ErrorKarantina::DitolakBawaan(
                "SESSION_OPEN ditolak secara bawaan karena semua SALE_COMPLETE, CASH_MOVE, dan SESSION_CLOSE sesudahnya pada session_id ini akan ikut tertahan FK_SESSION_NOT_FOUND. Hanya boleh dipaksa dengan flag --izinkan-lewat-session-open dan persetujuan owner.".to_owned(),
            ));
        }
        if peran != PeranPenyetuju::Owner {
            return Err(ErrorKarantina::TidakBerhak(
                "memaksa melewati SESSION_OPEN hanya boleh disetujui oleh owner".to_owned(),
            ));
        }
        return Ok(Some(
            "PERINGATAN: SESSION_OPEN dilewati; baris cash_session tidak dibuat sehingga transaksi sesudahnya pada session_id ini berisiko tertahan FK_SESSION_NOT_FOUND.".to_owned(),
        ));
    }

    if ringkasan.byte_rusak {
        return Ok(Some(
            "PERINGATAN: byte payload tidak bisa dibaca; periksa catatan fisik/struk sebelum menindaklanjuti uang.".to_owned(),
        ));
    }

    Ok(None)
}

/// Memvalidasi dan menampilkan pratinjau `lewati` **tanpa menulis apa pun** ke database.
pub async fn pratinjau_lewati(
    store: &StorePg,
    param: &ParameterLewati,
) -> Result<PratinjauLewati, ErrorKarantina> {
    if param.device_seq < 1 {
        return Err(ErrorKarantina::MasukanTidakValid(
            "device_seq wajib >= 1".to_owned(),
        ));
    }
    let operator = wajib_tidak_kosong("executed_by_operator", &param.executed_by_operator)?;
    let approval_note = wajib_tidak_kosong("approval_note", &param.approval_note)?;
    let skip_reason = wajib_tidak_kosong("skip_reason", &param.skip_reason)?;

    let mut client = store
        .pool()
        .get()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengambil koneksi pool: {e}")))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memulai transaksi: {e}")))?;
    set_tenant(&tx, param.tenant_id).await?;

    let peran = validasi_penyetuju(&tx, param.tenant_id, param.approved_by).await?;

    let dev_row = tx
        .query_opt(
            "SELECT last_seq FROM device WHERE tenant_id = $1 AND device_id = $2",
            &[&param.tenant_id, &param.device_id],
        )
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal membaca device: {e}")))?;
    let Some(dev) = dev_row else {
        return Err(ErrorKarantina::TidakDitemukan(format!(
            "perangkat {} tidak ditemukan di toko {}",
            param.device_id, param.tenant_id
        )));
    };
    let last_seq: i64 = dev.get(0);

    let q_row = tx
        .query_opt(
            "SELECT payload, declared_hash, reason, (skipped_at IS NOT NULL) \
             FROM quarantined_command \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3",
            &[&param.tenant_id, &param.device_id, &param.device_seq],
        )
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal membaca quarantined_command: {e}")))?;
    let Some(q) = q_row else {
        return Err(ErrorKarantina::TidakDitemukan(format!(
            "baris karantina ({}, seq={}) tidak ditemukan di toko {}",
            param.device_id, param.device_seq, param.tenant_id
        )));
    };

    let payload: Vec<u8> = q.get(0);
    let declared_hash: Option<Vec<u8>> = q.get(1);
    let reason: String = q.get(2);
    let sudah_dilewati: bool = q.get(3);

    if sudah_dilewati {
        return Err(ErrorKarantina::SudahSelesai(format!(
            "karantina ({}, seq={}) sudah pernah dilewati",
            param.device_id, param.device_seq
        )));
    }

    let diharapkan = last_seq.saturating_add(1);
    if param.device_seq != diharapkan {
        return Err(ErrorKarantina::UrutanTidakCocok(format!(
            "hanya boleh melewati nomor urut berikutnya (device.last_seq={last_seq}, diharapkan seq={diharapkan}, diminta seq={})",
            param.device_seq
        )));
    }

    let ringkasan = urai_ringkasan_uang(&payload);
    let peringatan = validasi_batas_lewati(param, peran, &reason, &ringkasan)?;

    let Some(hash_bytes) = declared_hash else {
        return Err(ErrorKarantina::MasukanTidakValid(
            "declared_hash kosong pada baris karantina; tidak dapat memajukan rantai perangkat"
                .to_owned(),
        ));
    };
    if hash_bytes.len() != PANJANG_HASH {
        return Err(ErrorKarantina::MasukanTidakValid(format!(
            "panjang declared_hash bukan {PANJANG_HASH} byte"
        )));
    }

    tx.rollback()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal menutup transaksi pratinjau: {e}")))?;

    Ok(PratinjauLewati {
        tenant_id: param.tenant_id,
        device_id: param.device_id,
        device_seq: param.device_seq,
        reason,
        jenis_perintah: ringkasan.jenis_perintah,
        nominal_utama: ringkasan.nominal_utama,
        keterangan_uang: ringkasan.keterangan,
        chain_broken: param.chain_broken,
        executed_by_operator: operator,
        approved_by: param.approved_by,
        approval_note,
        skip_reason,
        peringatan,
    })
}

/// Menambah satu baris riwayat tindak lanjut uang (*append-only*).
pub async fn tambah_tindak_lanjut(
    store: &StorePg,
    param: ParameterTindakLanjut,
) -> Result<ItemTindakLanjut, ErrorKarantina> {
    if param.device_seq < 1 {
        return Err(ErrorKarantina::MasukanTidakValid(
            "device_seq wajib >= 1".to_owned(),
        ));
    }
    let operator = wajib_tidak_kosong("recorded_by_operator", &param.recorded_by_operator)?;
    let approval_note = wajib_tidak_kosong("approval_note", &param.approval_note)?;
    let note = wajib_tidak_kosong("note", &param.note)?;
    let followup_id = Uuid::now_v7();
    let status_str = param.status.ke_str();

    let mut client = store
        .pool()
        .get()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengambil koneksi pool: {e}")))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memulai transaksi: {e}")))?;
    set_tenant(&tx, param.tenant_id).await?;
    let _peran = validasi_penyetuju(&tx, param.tenant_id, param.approved_by).await?;

    let row = tx
        .query_one(
            "INSERT INTO quarantine_financial_followup \
             (followup_id, tenant_id, device_id, device_seq, status, amount_rupiah, note, \
              recorded_by_operator, approved_by, approval_note) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
             RETURNING recorded_at::text",
            &[
                &followup_id,
                &param.tenant_id,
                &param.device_id,
                &param.device_seq,
                &status_str,
                &param.amount_rupiah,
                &note,
                &operator,
                &param.approved_by,
                &approval_note,
            ],
        )
        .await
        .map_err(|e| {
            ErrorKarantina::Database(format!("gagal menyimpan tindak lanjut uang: {e}"))
        })?;
    let recorded_at: String = row.get(0);

    tx.commit()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal commit tindak lanjut uang: {e}")))?;

    Ok(ItemTindakLanjut {
        followup_id,
        device_id: param.device_id,
        device_seq: param.device_seq,
        status: status_str.to_owned(),
        amount_rupiah: param.amount_rupiah,
        note,
        recorded_by_operator: operator,
        approved_by: param.approved_by,
        approval_note,
        recorded_at,
    })
}

/// Membaca seluruh riwayat tindak lanjut uang untuk satu perintah karantina.
pub async fn daftar_tindak_lanjut(
    store: &StorePg,
    tenant_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
) -> Result<Vec<ItemTindakLanjut>, ErrorKarantina> {
    let mut client = store
        .pool()
        .get()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengambil koneksi pool: {e}")))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memulai transaksi: {e}")))?;
    set_tenant(&tx, tenant_id).await?;

    let rows = tx
        .query(
            "SELECT followup_id, device_id, device_seq, status, amount_rupiah, note, \
                    recorded_by_operator, approved_by, approval_note, recorded_at::text \
             FROM quarantine_financial_followup \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3 \
             ORDER BY recorded_at, followup_id",
            &[&tenant_id, &device_id, &device_seq],
        )
        .await
        .map_err(|e| {
            ErrorKarantina::Database(format!("gagal membaca quarantine_financial_followup: {e}"))
        })?;

    let mut hasil = Vec::with_capacity(rows.len());
    for row in rows {
        hasil.push(ItemTindakLanjut {
            followup_id: row.get(0),
            device_id: row.get(1),
            device_seq: row.get(2),
            status: row.get(3),
            amount_rupiah: row.get(4),
            note: row.get(5),
            recorded_by_operator: row.get(6),
            approved_by: row.get(7),
            approval_note: row.get(8),
            recorded_at: row.get(9),
        });
    }

    tx.commit()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal commit baca tindak lanjut: {e}")))?;
    Ok(hasil)
}

/// Mengambil daftar tanda periksa `session_review_flag` (`BUG-0014`) pada satu toko.
pub async fn daftar_review_sesi(
    store: &StorePg,
    tenant_id: Uuid,
    sertakan_sudah_selesai: bool,
) -> Result<Vec<ItemReviewSesi>, ErrorKarantina> {
    let mut client = store
        .pool()
        .get()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengambil koneksi pool: {e}")))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memulai transaksi: {e}")))?;
    set_tenant(&tx, tenant_id).await?;

    let sql = if sertakan_sudah_selesai {
        "SELECT f.device_id, f.device_seq, f.session_id, f.sale_id, f.movement_id, \
                f.business_date::text, f.amount, f.reason, f.session_closed_at::text, \
                f.received_at::text, r.executed_by_operator, r.approved_by, \
                r.approval_note, r.resolution_note, r.resolved_at::text \
         FROM session_review_flag f \
         LEFT JOIN session_review_resolution r \
           ON r.tenant_id = f.tenant_id AND r.device_id = f.device_id AND r.device_seq = f.device_seq \
         WHERE f.tenant_id = $1 \
         ORDER BY f.received_at, f.device_id, f.device_seq"
    } else {
        "SELECT f.device_id, f.device_seq, f.session_id, f.sale_id, f.movement_id, \
                f.business_date::text, f.amount, f.reason, f.session_closed_at::text, \
                f.received_at::text, r.executed_by_operator, r.approved_by, \
                r.approval_note, r.resolution_note, r.resolved_at::text \
         FROM session_review_flag f \
         LEFT JOIN session_review_resolution r \
           ON r.tenant_id = f.tenant_id AND r.device_id = f.device_id AND r.device_seq = f.device_seq \
         WHERE f.tenant_id = $1 AND r.resolved_at IS NULL \
         ORDER BY f.received_at, f.device_id, f.device_seq"
    };

    let rows = tx
        .query(sql, &[&tenant_id])
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal membaca session_review_flag: {e}")))?;

    let mut hasil = Vec::with_capacity(rows.len());
    for row in rows {
        hasil.push(ItemReviewSesi {
            device_id: row.get(0),
            device_seq: row.get(1),
            session_id: row.get(2),
            sale_id: row.get(3),
            movement_id: row.get(4),
            business_date: row.get(5),
            amount: row.get(6),
            reason: row.get(7),
            session_closed_at: row.get(8),
            received_at: row.get(9),
            executed_by_operator: row.get(10),
            approved_by: row.get(11),
            approval_note: row.get(12),
            resolution_note: row.get(13),
            resolved_at: row.get(14),
        });
    }

    tx.commit()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal commit baca review sesi: {e}")))?;
    Ok(hasil)
}

/// Menyelesaikan satu baris `session_review_flag` lewat tabel *append-only*
/// `session_review_resolution` tanpa mengubah baris aslinya.
pub async fn selesaikan_review_sesi(
    store: &StorePg,
    param: ParameterSelesaikanReviewSesi,
) -> Result<(), ErrorKarantina> {
    if param.device_seq < 1 {
        return Err(ErrorKarantina::MasukanTidakValid(
            "device_seq wajib >= 1".to_owned(),
        ));
    }
    let operator = wajib_tidak_kosong("executed_by_operator", &param.executed_by_operator)?;
    let approval_note = wajib_tidak_kosong("approval_note", &param.approval_note)?;
    let resolution_note = wajib_tidak_kosong("resolution_note", &param.resolution_note)?;

    let mut client = store
        .pool()
        .get()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal mengambil koneksi pool: {e}")))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| ErrorKarantina::Database(format!("gagal memulai transaksi: {e}")))?;
    set_tenant(&tx, param.tenant_id).await?;
    let _peran = validasi_penyetuju(&tx, param.tenant_id, param.approved_by).await?;

    let ada_flag = tx
        .query_opt(
            "SELECT 1 FROM session_review_flag \
             WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3",
            &[&param.tenant_id, &param.device_id, &param.device_seq],
        )
        .await
        .map_err(|e| {
            ErrorKarantina::Database(format!("gagal memeriksa session_review_flag: {e}"))
        })?;
    if ada_flag.is_none() {
        return Err(ErrorKarantina::TidakDitemukan(format!(
            "session_review_flag ({}, seq={}) tidak ditemukan di toko {}",
            param.device_id, param.device_seq, param.tenant_id
        )));
    }

    let inserted = tx
        .execute(
            "INSERT INTO session_review_resolution \
             (tenant_id, device_id, device_seq, executed_by_operator, approved_by, \
              approval_note, resolution_note) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (tenant_id, device_id, device_seq) DO NOTHING",
            &[
                &param.tenant_id,
                &param.device_id,
                &param.device_seq,
                &operator,
                &param.approved_by,
                &approval_note,
                &resolution_note,
            ],
        )
        .await
        .map_err(|e| {
            ErrorKarantina::Database(format!("gagal menyimpan session_review_resolution: {e}"))
        })?;
    if inserted == 0 {
        return Err(ErrorKarantina::SudahSelesai(format!(
            "session_review_flag ({}, seq={}) sudah pernah diselesaikan",
            param.device_id, param.device_seq
        )));
    }

    tx.commit().await.map_err(|e| {
        ErrorKarantina::Database(format!("gagal commit penyelesaian review sesi: {e}"))
    })?;
    Ok(())
}
