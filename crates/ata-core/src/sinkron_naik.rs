//! Pengiriman antrean perintah dari kasir ke pusat, ulang otomatis, dan tanya status.
//!
//! Mengikuti `docs/Rancangan_Ata_teknis.md` bagian 2.4, `docs/Rancangan_Ata_revisi.md`
//! bagian 10.2 & 14.1, `tla/Sinkronisasi.tla`, dan `ADR-0022` (tugas 4.2).
//!
//! Aturan utama:
//! - Baris `command` hanya boleh dibuang bila `device_seq <= durable_seq`.
//! - Selama `durable_seq = 0`, tidak ada baris perintah yang pernah dihapus.
//! - Jika `last_seq` dari server turun (server baru dipulihkan dari backup) atau
//!   server membalas `GAP`, kasir mengirim ulang mulai dari `last_seq + 1`.
//! - `HASH_MISMATCH`, `QUARANTINED`, `DEVICE_REJECTED`, dan `UNSUPPORTED_VERSION`
//!   menahan antrean dan menampilkan peringatan, tetapi penjualan baru tetap jalan.

use core::fmt;

use rusqlite::{Connection, OptionalExtension};

use crate::db::{Database, DbError};
use crate::perintah::{PANJANG_HASH, PANJANG_ID};

/// Jeda ulang awal setelah kegagalan jaringan (2 detik).
pub const JEDA_AWAL_MS: i64 = 2_000;

/// Jeda ulang dasar maksimal sebelum jitter (5 menit).
pub const JEDA_MAKS_MS: i64 = 300_000;

/// Batas atas jeda ulang termasuk jitter maksimum 25% (5 menit + 75 detik).
pub const JEDA_MAKS_DENGAN_JITTER_MS: i64 = 375_000;

/// Jumlah perintah maksimal per satu siklus kirim.
pub const BATAS_BATCH_KIRIM: u32 = 50;

/// Interval bawaan pemicu kirim berkala selama aplikasi hidup (30 detik).
pub const INTERVAL_BERKALA_MS: i64 = 30_000;

/// Pemicu pelaksanaan sinkronisasi naik.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PemicuSinkron {
    /// Diminta langsung oleh pengguna atau pengujian.
    Manual,
    /// Saat aplikasi baru dibuka atau kembali aktif.
    SaatAplikasiDibuka,
    /// Segera setelah transaksi pembayaran selesai disimpan lokal.
    SetelahTransaksi,
    /// Pemicu berkala dari pengatur waktu selama aplikasi hidup.
    Berkala,
}

/// Status balasan dari `POST /v1/commands` sesuai `teknis 2.4`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBalasanServer {
    Accepted,
    Duplicate,
    Gap,
    HashMismatch,
    Quarantined,
    DeviceRejected,
    UnsupportedVersion,
}

/// Status perangkat yang dilaporkan `GET /v1/devices/status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusPerangkatServer {
    Active,
    Draining,
    Revoked,
    Lost,
}

/// Status tahan persisten yang menghentikan pengiriman otomatis sampai ditangani.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTahanSinkron {
    HashMismatch,
    Quarantined,
    DeviceRejected,
    UnsupportedVersion,
}

impl StatusTahanSinkron {
    /// Kode teks baku huruf besar untuk disimpan di SQLite dan dikirim ke UI.
    #[must_use]
    pub const fn ke_str(self) -> &'static str {
        match self {
            Self::HashMismatch => "HASH_MISMATCH",
            Self::Quarantined => "QUARANTINED",
            Self::DeviceRejected => "DEVICE_REJECTED",
            Self::UnsupportedVersion => "UNSUPPORTED_VERSION",
        }
    }

    /// Membaca kode teks baku dari database lokal.
    #[must_use]
    pub fn dari_str_baku(nilai: &str) -> Option<Self> {
        match nilai {
            "HASH_MISMATCH" => Some(Self::HashMismatch),
            "QUARANTINED" => Some(Self::Quarantined),
            "DEVICE_REJECTED" => Some(Self::DeviceRejected),
            "UNSUPPORTED_VERSION" => Some(Self::UnsupportedVersion),
            _ => None,
        }
    }
}

/// Satu perintah mentah dari tabel lokal `command` yang siap dikirim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerintahKirim {
    pub device_seq: u64,
    pub command_id: [u8; PANJANG_ID],
    pub header: Vec<u8>,
    pub body: Vec<u8>,
    pub prev_hash: [u8; PANJANG_HASH],
    pub hash: [u8; PANJANG_HASH],
}

/// Balasan terstruktur dari `POST /v1/commands`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalasanKirim {
    pub status: StatusBalasanServer,
    pub last_seq: u64,
    pub durable_seq: u64,
    pub detail: Option<String>,
}

/// Balasan terstruktur dari `GET /v1/devices/status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalasanStatusServer {
    pub device_id: [u8; PANJANG_ID],
    pub status: StatusPerangkatServer,
    pub last_seq: u64,
    pub durable_seq: u64,
}

/// Kesalahan sementara atau format saat berkomunikasi dengan server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKirim {
    Jaringan(String),
    Timeout(String),
    ServerSementara(String),
    BalasanRusak(String),
}

impl ErrorKirim {
    /// Kode teks singkat tanpa membocorkan detail jaringan mentah ke UI.
    #[must_use]
    pub const fn kode(&self) -> &'static str {
        match self {
            Self::Jaringan(_) => "NETWORK_ERROR",
            Self::Timeout(_) => "TIMEOUT",
            Self::ServerSementara(_) => "SERVER_UNAVAILABLE",
            Self::BalasanRusak(_) => "INVALID_SERVER_RESPONSE",
        }
    }
}

impl fmt::Display for ErrorKirim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Jaringan(p)
            | Self::Timeout(p)
            | Self::ServerSementara(p)
            | Self::BalasanRusak(p) => write!(f, "{}: {p}", self.kode()),
        }
    }
}

impl std::error::Error for ErrorKirim {}

/// Antarmuka transport yang disuntikkan oleh platform atau tes (0 dependency jaringan di `ata-core`).
pub trait PengirimSinkron: Send + Sync {
    /// Bertanya status perangkat (`last_seq`, `durable_seq`, `status`) ke server.
    fn tanya_status(
        &self,
        tenant_id: &[u8; PANJANG_ID],
        device_id: &[u8; PANJANG_ID],
    ) -> Result<BalasanStatusServer, ErrorKirim>;

    /// Mengirim satu perintah berantai apa adanya ke `POST /v1/commands`.
    fn kirim_perintah(&self, perintah: &PerintahKirim) -> Result<BalasanKirim, ErrorKirim>;
}

/// Ringkasan hasil satu kali pelaksanaan sinkronisasi naik.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusHasilSinkron {
    Selesai,
    DilewatiBelumWaktunya,
    DilewatiSedangBerjalan,
    DilewatiOffline,
    Tertahan,
    GagalSementara,
}

/// Hasil satu siklus sinkronisasi naik.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingkasanSinkron {
    pub status: StatusHasilSinkron,
    pub terkirim: u32,
    pub sent_seq: u64,
    pub durable_seq: u64,
    pub dibuang: u64,
    pub held_status: Option<StatusTahanSinkron>,
    pub last_error_code: Option<String>,
    pub next_retry_at_ms: Option<i64>,
}

/// Potret status sinkronisasi yang tersimpan di database lokal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSinkronLokal {
    pub sent_seq: u64,
    pub durable_seq: u64,
    pub unsent_count: u64,
    pub undurable_count: u64,
    pub last_sync_at_ms: Option<i64>,
    pub held_status: Option<StatusTahanSinkron>,
    pub last_error_code: Option<String>,
    pub retry_count: u32,
    pub next_retry_at_ms: Option<i64>,
}

/// Kesalahan internal saat menjalankan sinkronisasi naik.
#[derive(Debug)]
pub enum ErrorSinkron {
    Db(DbError),
    PerangkatBelumSiap,
}

impl fmt::Display for ErrorSinkron {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Db(err) => write!(f, "kesalahan database sinkronisasi: {err}"),
            Self::PerangkatBelumSiap => f.write_str("identitas perangkat lokal belum tersedia"),
        }
    }
}

impl std::error::Error for ErrorSinkron {}

impl From<DbError> for ErrorSinkron {
    fn from(value: DbError) -> Self {
        Self::Db(value)
    }
}

impl From<rusqlite::Error> for ErrorSinkron {
    fn from(value: rusqlite::Error) -> Self {
        Self::Db(DbError::Sqlite(value))
    }
}

/// Menghitung jeda ulang otomatis (*exponential backoff + jitter* deterministik).
///
/// Nilai dasar naik dua kali lipat mulai 2 detik sampai maksimal 5 menit,
/// lalu ditambah acakan deterministik 0%–25% dari `jitter_seed` (tanpa float).
#[must_use]
pub fn hitung_jeda_ulang_ms(retry_count: u32, jitter_seed: u64) -> i64 {
    let pangkat = retry_count.min(8);
    let pengali = 1_i64 << pangkat;
    let dasar = JEDA_AWAL_MS.saturating_mul(pengali).min(JEDA_MAKS_MS);
    let rentang_jitter = dasar / 4;
    let acak_mix = jitter_seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    let rentang_u64 = u64::try_from(rentang_jitter.max(0)).unwrap_or(0);
    let jitter_u64 = if rentang_u64 > 0 {
        acak_mix % (rentang_u64.saturating_add(1))
    } else {
        0
    };
    let jitter = i64::try_from(jitter_u64).unwrap_or(0);
    dasar.saturating_add(jitter)
}

/// Membaca potret status sinkronisasi saat ini dari `device_state` dan tabel `command`.
///
/// # Errors
/// Mengembalikan [`DbError`] bila query SQLite gagal atau angka tidak valid.
pub fn baca_status_sinkron_lokal(conn: &Connection) -> Result<StatusSinkronLokal, DbError> {
    struct BarisStatusLokal {
        sent_i64: i64,
        durable_i64: i64,
        last_sync_at_ms: Option<i64>,
        held_str: Option<String>,
        last_error_code: Option<String>,
        retry_i64: i64,
        next_retry_at_ms: Option<i64>,
    }

    let baris = conn
        .query_row(
            "SELECT sent_seq, durable_seq, last_sync_at_ms, sync_held_status,
                    sync_last_error_code, sync_retry_count, sync_next_retry_at_ms
             FROM device_state
             WHERE one = 1",
            [],
            |r| {
                Ok(BarisStatusLokal {
                    sent_i64: r.get(0)?,
                    durable_i64: r.get(1)?,
                    last_sync_at_ms: r.get(2)?,
                    held_str: r.get(3)?,
                    last_error_code: r.get(4)?,
                    retry_i64: r.get(5)?,
                    next_retry_at_ms: r.get(6)?,
                })
            },
        )
        .optional()
        .map_err(DbError::Sqlite)?;

    let BarisStatusLokal {
        sent_i64,
        durable_i64,
        last_sync_at_ms,
        held_str,
        last_error_code,
        retry_i64,
        next_retry_at_ms,
    } = baris.unwrap_or(BarisStatusLokal {
        sent_i64: 0,
        durable_i64: 0,
        last_sync_at_ms: None,
        held_str: None,
        last_error_code: None,
        retry_i64: 0,
        next_retry_at_ms: None,
    });

    let sent_seq = u64::try_from(sent_i64.max(0)).unwrap_or(0);
    let durable_seq = u64::try_from(durable_i64.max(0)).unwrap_or(0);
    let retry_count = u32::try_from(retry_i64.max(0)).unwrap_or(u32::MAX);
    let held_status = held_str
        .as_deref()
        .and_then(StatusTahanSinkron::dari_str_baku);

    let unsent_i64: i64 = conn
        .query_row(
            "SELECT count(*) FROM command WHERE device_seq > ?1",
            [sent_i64.max(0)],
            |r| r.get(0),
        )
        .map_err(DbError::Sqlite)?;
    let undurable_i64: i64 = conn
        .query_row(
            "SELECT count(*) FROM command WHERE device_seq > ?1",
            [durable_i64.max(0)],
            |r| r.get(0),
        )
        .map_err(DbError::Sqlite)?;

    Ok(StatusSinkronLokal {
        sent_seq,
        durable_seq,
        unsent_count: u64::try_from(unsent_i64.max(0)).unwrap_or(0),
        undurable_count: u64::try_from(undurable_i64.max(0)).unwrap_or(0),
        last_sync_at_ms,
        held_status,
        last_error_code,
        retry_count,
        next_retry_at_ms,
    })
}

/// Menghapus baris `command` yang sudah **pasti** aman tersalin (`device_seq <= durable_seq`).
///
/// Jika `durable_seq == 0`, fungsi ini tidak pernah menghapus apa pun.
///
/// # Errors
/// Mengembalikan [`DbError`] bila operasi hapus SQLite gagal.
pub fn bersihkan_antrean_aman(conn: &Connection, durable_seq: u64) -> Result<u64, DbError> {
    if durable_seq == 0 {
        return Ok(0);
    }
    let batas = i64::try_from(durable_seq)
        .map_err(|_| DbError::MigrasiTidakValid("durable_seq melebihi batas i64".to_owned()))?;
    let dibuang = conn
        .execute("DELETE FROM command WHERE device_seq <= ?1", [batas])
        .map_err(DbError::Sqlite)?;
    u64::try_from(dibuang)
        .map_err(|_| DbError::MigrasiTidakValid("jumlah hapus tidak valid".to_owned()))
}

struct IdentitasPerangkat {
    tenant_id: [u8; PANJANG_ID],
    device_id: [u8; PANJANG_ID],
}

fn baca_identitas_sinkron(conn: &Connection) -> Result<Option<IdentitasPerangkat>, DbError> {
    let baris: Option<(Vec<u8>, Vec<u8>)> = conn
        .query_row(
            "SELECT tenant_id, device_id FROM device_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(DbError::Sqlite)?;
    let Some((t_vec, d_vec)) = baris else {
        return Ok(None);
    };
    let tenant_id: [u8; PANJANG_ID] = t_vec.try_into().map_err(|_| {
        DbError::MigrasiTidakValid("panjang tenant_id lokal bukan 16 byte".to_owned())
    })?;
    let device_id: [u8; PANJANG_ID] = d_vec.try_into().map_err(|_| {
        DbError::MigrasiTidakValid("panjang device_id lokal bukan 16 byte".to_owned())
    })?;
    Ok(Some(IdentitasPerangkat {
        tenant_id,
        device_id,
    }))
}

fn baca_batch_perintah(
    conn: &Connection,
    setelah_seq: u64,
    batas: u32,
) -> Result<Vec<PerintahKirim>, ErrorSinkron> {
    let setelah_i64 = i64::try_from(setelah_seq).unwrap_or(i64::MAX);
    let mut stmt = conn.prepare(
        "SELECT device_seq, command_id, header, body, prev_hash, hash
         FROM command
         WHERE device_seq > ?1
         ORDER BY device_seq ASC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map((setelah_i64, i64::from(batas)), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, Vec<u8>>(2)?,
            r.get::<_, Vec<u8>>(3)?,
            r.get::<_, Vec<u8>>(4)?,
            r.get::<_, Vec<u8>>(5)?,
        ))
    })?;

    let mut hasil = Vec::new();
    for row in rows {
        let (seq_i64, cmd_id_v, header, body, prev_v, hash_v) = row?;
        let device_seq = u64::try_from(seq_i64.max(0)).unwrap_or(0);
        let command_id: [u8; PANJANG_ID] = cmd_id_v.try_into().map_err(|_| {
            DbError::MigrasiTidakValid("panjang command_id lokal bukan 16 byte".to_owned())
        })?;
        let prev_hash: [u8; PANJANG_HASH] = prev_v.try_into().map_err(|_| {
            DbError::MigrasiTidakValid("panjang prev_hash lokal bukan 32 byte".to_owned())
        })?;
        let hash: [u8; PANJANG_HASH] = hash_v.try_into().map_err(|_| {
            DbError::MigrasiTidakValid("panjang hash lokal bukan 32 byte".to_owned())
        })?;
        hasil.push(PerintahKirim {
            device_seq,
            command_id,
            header,
            body,
            prev_hash,
            hash,
        });
    }
    Ok(hasil)
}

fn simpan_gagal_sementara(
    conn: &Connection,
    retry_count_lama: u32,
    kode_error: &str,
    sekarang_ms: i64,
    jitter_seed: u64,
) -> Result<(u32, i64), ErrorSinkron> {
    let jeda = hitung_jeda_ulang_ms(retry_count_lama, jitter_seed);
    let next_retry_at_ms = sekarang_ms.saturating_add(jeda);
    let retry_baru = retry_count_lama.saturating_add(1);
    let retry_i64 = i64::from(retry_baru);
    conn.execute(
        "UPDATE device_state
         SET sync_retry_count = ?1,
             sync_next_retry_at_ms = ?2,
             sync_last_error_code = ?3
         WHERE one = 1",
        (retry_i64, next_retry_at_ms, kode_error),
    )?;
    Ok((retry_baru, next_retry_at_ms))
}

fn simpan_tahan(
    conn: &Connection,
    status: StatusTahanSinkron,
    retry_count_lama: u32,
    sekarang_ms: i64,
    jitter_seed: u64,
) -> Result<i64, ErrorSinkron> {
    let kode = status.ke_str();
    let jeda = hitung_jeda_ulang_ms(retry_count_lama, jitter_seed);
    let next_retry_at_ms = sekarang_ms.saturating_add(jeda);
    let retry_baru = retry_count_lama.saturating_add(1);
    let retry_i64 = i64::from(retry_baru);
    conn.execute(
        "UPDATE device_state
         SET sync_held_status = ?1,
             sync_last_error_code = ?1,
             sync_retry_count = ?2,
             sync_next_retry_at_ms = ?3,
             last_sync_at_ms = ?4
         WHERE one = 1",
        (kode, retry_i64, next_retry_at_ms, sekarang_ms),
    )?;
    Ok(next_retry_at_ms)
}

/// Data identitas dan status lokal awal yang disiapkan sebelum memanggil `tanya_status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RencanaTanyaStatus {
    pub tenant_id: [u8; PANJANG_ID],
    pub device_id: [u8; PANJANG_ID],
    pub awal: StatusSinkronLokal,
}

/// Hasil langkah 1 (`siapkan_tanya_status`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HasilSiapkanTanya {
    Lanjut(RencanaTanyaStatus),
    Berhenti(RingkasanSinkron),
}

/// Kemajuan pengiriman satu batch perintah antar langkah DB ↔ jaringan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KemajuanKirimBatch {
    pub sent_seq: u64,
    pub durable_seq: u64,
    pub dibuang: u64,
    pub terkirim: u32,
    pub retry_count_awal: u32,
}

/// Hasil langkah 2 (`terapkan_status_server_dan_ambil_batch`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HasilTerapkanStatus {
    Lanjut {
        kemajuan: KemajuanKirimBatch,
        batch: Vec<PerintahKirim>,
    },
    Berhenti(RingkasanSinkron),
}

/// Hasil langkah 3 (`terapkan_balasan_perintah`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HasilTerapkanPerintah {
    Lanjut(KemajuanKirimBatch),
    Berhenti(RingkasanSinkron),
}

/// Mencatat kegagalan sementara (termasuk `"SENDER_PANIC"` dari pekerja latar) beserta jadwal backoff.
///
/// # Errors
/// Mengembalikan [`ErrorSinkron`] bila query atau update SQLite gagal.
pub fn catat_error_sinkron_sementara(
    conn: &Connection,
    kode_error: &str,
    sekarang_ms: i64,
    jitter_seed: u64,
) -> Result<RingkasanSinkron, ErrorSinkron> {
    let awal = baca_status_sinkron_lokal(conn)?;
    let (_, next_retry) =
        simpan_gagal_sementara(conn, awal.retry_count, kode_error, sekarang_ms, jitter_seed)?;
    Ok(RingkasanSinkron {
        status: StatusHasilSinkron::GagalSementara,
        terkirim: 0,
        sent_seq: awal.sent_seq,
        durable_seq: awal.durable_seq,
        dibuang: 0,
        held_status: awal.held_status,
        last_error_code: Some(kode_error.to_owned()),
        next_retry_at_ms: Some(next_retry),
    })
}

/// Langkah 1 (kunci DB singkat): cek status tahan, jadwal ulang otomatis, dan interval berkala.
///
/// # Errors
/// Mengembalikan [`ErrorSinkron`] bila database lokal bermasalah atau identitas perangkat belum siap.
pub fn siapkan_tanya_status(
    conn: &Connection,
    pemicu: PemicuSinkron,
    sekarang_ms: i64,
) -> Result<HasilSiapkanTanya, ErrorSinkron> {
    let Some(identitas) = baca_identitas_sinkron(conn)? else {
        return Err(ErrorSinkron::PerangkatBelumSiap);
    };
    let awal = baca_status_sinkron_lokal(conn)?;

    // Hormati jadwal ulang otomatis untuk pemicu Berkala/SetelahTransaksi (termasuk saat tertahan,
    // BUG-0059). Pemicu SaatAplikasiDibuka dan Manual boleh melewati jeda backoff (selaras ADR-0027).
    // Jika jam HP mundur jauh (> JEDA_MAKS_DENGAN_JITTER_MS), jangan kunci sinkronisasi.
    let boleh_lewati_backoff = matches!(
        pemicu,
        PemicuSinkron::Manual | PemicuSinkron::SaatAplikasiDibuka
    );
    if !boleh_lewati_backoff
        && let Some(jadwal) = awal.next_retry_at_ms
        && sekarang_ms < jadwal
        && jadwal.saturating_sub(sekarang_ms) <= JEDA_MAKS_DENGAN_JITTER_MS
    {
        return Ok(HasilSiapkanTanya::Berhenti(RingkasanSinkron {
            status: StatusHasilSinkron::DilewatiBelumWaktunya,
            terkirim: 0,
            sent_seq: awal.sent_seq,
            durable_seq: awal.durable_seq,
            dibuang: 0,
            held_status: awal.held_status,
            last_error_code: awal.last_error_code,
            next_retry_at_ms: Some(jadwal),
        }));
    }

    // Untuk pemicu berkala normal (tidak sedang tertahan), jangan membanjiri server
    // jika belum lewat interval. Saat sedang tertahan, jadwal ditentukan oleh backoff.
    if pemicu == PemicuSinkron::Berkala
        && awal.held_status.is_none()
        && awal.unsent_count == 0
        && let Some(terakhir) = awal.last_sync_at_ms
        && sekarang_ms < terakhir.saturating_add(INTERVAL_BERKALA_MS)
    {
        return Ok(HasilSiapkanTanya::Berhenti(RingkasanSinkron {
            status: StatusHasilSinkron::DilewatiBelumWaktunya,
            terkirim: 0,
            sent_seq: awal.sent_seq,
            durable_seq: awal.durable_seq,
            dibuang: 0,
            held_status: awal.held_status,
            last_error_code: awal.last_error_code,
            next_retry_at_ms: None,
        }));
    }

    Ok(HasilSiapkanTanya::Lanjut(RencanaTanyaStatus {
        tenant_id: identitas.tenant_id,
        device_id: identitas.device_id,
        awal,
    }))
}

/// Langkah 2 (kunci DB singkat): terapkan hasil `tanya_status` dan ambil batch perintah berikutnya.
///
/// # Errors
/// Mengembalikan [`ErrorSinkron`] bila operasi database lokal gagal.
pub fn terapkan_status_server_dan_ambil_batch(
    conn: &Connection,
    rencana: &RencanaTanyaStatus,
    hasil_status: Result<BalasanStatusServer, ErrorKirim>,
    sekarang_ms: i64,
    jitter_seed: u64,
) -> Result<HasilTerapkanStatus, ErrorSinkron> {
    let awal = &rencana.awal;
    let status_server = match hasil_status {
        Ok(s) => s,
        Err(err) => {
            let kode = err.kode();
            let (_, next_retry) =
                simpan_gagal_sementara(conn, awal.retry_count, kode, sekarang_ms, jitter_seed)?;
            return Ok(HasilTerapkanStatus::Berhenti(RingkasanSinkron {
                status: StatusHasilSinkron::GagalSementara,
                terkirim: 0,
                sent_seq: awal.sent_seq,
                durable_seq: awal.durable_seq,
                dibuang: 0,
                held_status: awal.held_status,
                last_error_code: Some(kode.to_owned()),
                next_retry_at_ms: Some(next_retry),
            }));
        }
    };

    if status_server.device_id != rencana.device_id
        || status_server.durable_seq > status_server.last_seq
    {
        let kode = "INVALID_SERVER_RESPONSE";
        let (_, next_retry) =
            simpan_gagal_sementara(conn, awal.retry_count, kode, sekarang_ms, jitter_seed)?;
        return Ok(HasilTerapkanStatus::Berhenti(RingkasanSinkron {
            status: StatusHasilSinkron::GagalSementara,
            terkirim: 0,
            sent_seq: awal.sent_seq,
            durable_seq: awal.durable_seq,
            dibuang: 0,
            held_status: awal.held_status,
            last_error_code: Some(kode.to_owned()),
            next_retry_at_ms: Some(next_retry),
        }));
    }

    if status_server.status != StatusPerangkatServer::Active {
        let next_retry = simpan_tahan(
            conn,
            StatusTahanSinkron::DeviceRejected,
            awal.retry_count,
            sekarang_ms,
            jitter_seed,
        )?;
        return Ok(HasilTerapkanStatus::Berhenti(RingkasanSinkron {
            status: StatusHasilSinkron::Tertahan,
            terkirim: 0,
            sent_seq: awal.sent_seq,
            durable_seq: awal.durable_seq,
            dibuang: 0,
            held_status: Some(StatusTahanSinkron::DeviceRejected),
            last_error_code: Some(StatusTahanSinkron::DeviceRejected.ke_str().to_owned()),
            next_retry_at_ms: Some(next_retry),
        }));
    }

    // Jika last_seq server turun, server baru dipulihkan dari backup: kirim ulang mulai last_seq + 1.
    let sent_seq = if status_server.last_seq < awal.sent_seq {
        status_server.last_seq
    } else {
        awal.sent_seq
    };
    let mut durable_seq = awal.durable_seq;
    let mut dibuang = 0_u64;

    if status_server.durable_seq > durable_seq {
        durable_seq = status_server.durable_seq;
        dibuang = dibuang.saturating_add(bersihkan_antrean_aman(conn, durable_seq)?);
    }

    let batch = baca_batch_perintah(conn, sent_seq, BATAS_BATCH_KIRIM)?;
    let sent_i64 = i64::try_from(sent_seq).unwrap_or(i64::MAX);
    let durable_i64 = i64::try_from(durable_seq).unwrap_or(i64::MAX);
    if awal.held_status.is_some() && !batch.is_empty() {
        // Saat sebelumnya tertahan dan masih ada perintah yang akan dikirim, jangan reset
        // retry_count/held_status sebelum minimal satu perintah benar-benar diterima server
        // (BUG-0059: cegah reset backoff ke 2s bila penolakan masih terjadi).
        conn.execute(
            "UPDATE device_state
             SET sent_seq = ?1,
                 durable_seq = ?2,
                 last_sync_at_ms = ?3
             WHERE one = 1",
            (sent_i64, durable_i64, sekarang_ms),
        )?;
    } else {
        // Aman dibersihkan bila status normal atau tanya_status Active dan batch sudah kosong
        // (perangkat sudah aktif kembali / perintah tertahan sudah dilewati di server).
        conn.execute(
            "UPDATE device_state
             SET sent_seq = ?1,
                 durable_seq = ?2,
                 last_sync_at_ms = ?3,
                 sync_retry_count = 0,
                 sync_next_retry_at_ms = NULL,
                 sync_last_error_code = NULL,
                 sync_held_status = NULL
             WHERE one = 1",
            (sent_i64, durable_i64, sekarang_ms),
        )?;
    }

    Ok(HasilTerapkanStatus::Lanjut {
        kemajuan: KemajuanKirimBatch {
            sent_seq,
            durable_seq,
            dibuang,
            terkirim: 0,
            retry_count_awal: awal.retry_count,
        },
        batch,
    })
}

/// Langkah 3 (kunci DB singkat): terapkan balasan satu perintah `POST /v1/commands`.
///
/// # Errors
/// Mengembalikan [`ErrorSinkron`] bila operasi database lokal gagal.
pub fn terapkan_balasan_perintah(
    conn: &Connection,
    device_seq: u64,
    mut kemajuan: KemajuanKirimBatch,
    hasil_balasan: Result<BalasanKirim, ErrorKirim>,
    sekarang_ms: i64,
    jitter_seed: u64,
) -> Result<HasilTerapkanPerintah, ErrorSinkron> {
    let balasan = match hasil_balasan {
        Ok(b) => b,
        Err(err) => {
            let kode = err.kode();
            let (_, next_retry) = simpan_gagal_sementara(
                conn,
                kemajuan.retry_count_awal,
                kode,
                sekarang_ms,
                jitter_seed,
            )?;
            return Ok(HasilTerapkanPerintah::Berhenti(RingkasanSinkron {
                status: StatusHasilSinkron::GagalSementara,
                terkirim: kemajuan.terkirim,
                sent_seq: kemajuan.sent_seq,
                durable_seq: kemajuan.durable_seq,
                dibuang: kemajuan.dibuang,
                held_status: None,
                last_error_code: Some(kode.to_owned()),
                next_retry_at_ms: Some(next_retry),
            }));
        }
    };

    if balasan.durable_seq > balasan.last_seq {
        let kode = "INVALID_SERVER_RESPONSE";
        let (_, next_retry) = simpan_gagal_sementara(conn, 0, kode, sekarang_ms, jitter_seed)?;
        return Ok(HasilTerapkanPerintah::Berhenti(RingkasanSinkron {
            status: StatusHasilSinkron::GagalSementara,
            terkirim: kemajuan.terkirim,
            sent_seq: kemajuan.sent_seq,
            durable_seq: kemajuan.durable_seq,
            dibuang: kemajuan.dibuang,
            held_status: None,
            last_error_code: Some(kode.to_owned()),
            next_retry_at_ms: Some(next_retry),
        }));
    }

    if balasan.durable_seq > kemajuan.durable_seq {
        kemajuan.durable_seq = balasan.durable_seq;
        kemajuan.dibuang = kemajuan
            .dibuang
            .saturating_add(bersihkan_antrean_aman(conn, kemajuan.durable_seq)?);
    }

    match balasan.status {
        StatusBalasanServer::Accepted | StatusBalasanServer::Duplicate => {
            if balasan.last_seq < kemajuan.sent_seq {
                // Server dipulihkan di tengah pengiriman: mundurkan sent_seq dan ulang siklus berikutnya.
                kemajuan.sent_seq = balasan.last_seq;
                let si = i64::try_from(kemajuan.sent_seq).unwrap_or(i64::MAX);
                let di = i64::try_from(kemajuan.durable_seq).unwrap_or(i64::MAX);
                conn.execute(
                    "UPDATE device_state SET sent_seq = ?1, durable_seq = ?2, last_sync_at_ms = ?3 WHERE one = 1",
                    (si, di, sekarang_ms),
                )?;
                return Ok(HasilTerapkanPerintah::Berhenti(RingkasanSinkron {
                    status: StatusHasilSinkron::Selesai,
                    terkirim: kemajuan.terkirim,
                    sent_seq: kemajuan.sent_seq,
                    durable_seq: kemajuan.durable_seq,
                    dibuang: kemajuan.dibuang,
                    held_status: None,
                    last_error_code: None,
                    next_retry_at_ms: None,
                }));
            }
            kemajuan.sent_seq = kemajuan.sent_seq.max(device_seq);
            kemajuan.terkirim = kemajuan.terkirim.saturating_add(1);
            let si = i64::try_from(kemajuan.sent_seq).unwrap_or(i64::MAX);
            let di = i64::try_from(kemajuan.durable_seq).unwrap_or(i64::MAX);
            conn.execute(
                "UPDATE device_state
                 SET sent_seq = ?1,
                     durable_seq = ?2,
                     last_sync_at_ms = ?3,
                     sync_retry_count = 0,
                     sync_next_retry_at_ms = NULL,
                     sync_last_error_code = NULL,
                     sync_held_status = NULL
                 WHERE one = 1",
                (si, di, sekarang_ms),
            )?;
            Ok(HasilTerapkanPerintah::Lanjut(kemajuan))
        }
        StatusBalasanServer::Gap => {
            kemajuan.sent_seq = balasan.last_seq;
            let si = i64::try_from(kemajuan.sent_seq).unwrap_or(i64::MAX);
            let di = i64::try_from(kemajuan.durable_seq).unwrap_or(i64::MAX);
            conn.execute(
                "UPDATE device_state
                 SET sent_seq = ?1,
                     durable_seq = ?2,
                     last_sync_at_ms = ?3
                 WHERE one = 1",
                (si, di, sekarang_ms),
            )?;
            Ok(HasilTerapkanPerintah::Berhenti(RingkasanSinkron {
                status: StatusHasilSinkron::Selesai,
                terkirim: kemajuan.terkirim,
                sent_seq: kemajuan.sent_seq,
                durable_seq: kemajuan.durable_seq,
                dibuang: kemajuan.dibuang,
                held_status: None,
                last_error_code: None,
                next_retry_at_ms: None,
            }))
        }
        StatusBalasanServer::HashMismatch => {
            let next_retry = simpan_tahan(
                conn,
                StatusTahanSinkron::HashMismatch,
                kemajuan.retry_count_awal,
                sekarang_ms,
                jitter_seed,
            )?;
            Ok(HasilTerapkanPerintah::Berhenti(RingkasanSinkron {
                status: StatusHasilSinkron::Tertahan,
                terkirim: kemajuan.terkirim,
                sent_seq: kemajuan.sent_seq,
                durable_seq: kemajuan.durable_seq,
                dibuang: kemajuan.dibuang,
                held_status: Some(StatusTahanSinkron::HashMismatch),
                last_error_code: Some(StatusTahanSinkron::HashMismatch.ke_str().to_owned()),
                next_retry_at_ms: Some(next_retry),
            }))
        }
        StatusBalasanServer::Quarantined => {
            let next_retry = simpan_tahan(
                conn,
                StatusTahanSinkron::Quarantined,
                kemajuan.retry_count_awal,
                sekarang_ms,
                jitter_seed,
            )?;
            Ok(HasilTerapkanPerintah::Berhenti(RingkasanSinkron {
                status: StatusHasilSinkron::Tertahan,
                terkirim: kemajuan.terkirim,
                sent_seq: kemajuan.sent_seq,
                durable_seq: kemajuan.durable_seq,
                dibuang: kemajuan.dibuang,
                held_status: Some(StatusTahanSinkron::Quarantined),
                last_error_code: Some(StatusTahanSinkron::Quarantined.ke_str().to_owned()),
                next_retry_at_ms: Some(next_retry),
            }))
        }
        StatusBalasanServer::DeviceRejected => {
            let next_retry = simpan_tahan(
                conn,
                StatusTahanSinkron::DeviceRejected,
                kemajuan.retry_count_awal,
                sekarang_ms,
                jitter_seed,
            )?;
            Ok(HasilTerapkanPerintah::Berhenti(RingkasanSinkron {
                status: StatusHasilSinkron::Tertahan,
                terkirim: kemajuan.terkirim,
                sent_seq: kemajuan.sent_seq,
                durable_seq: kemajuan.durable_seq,
                dibuang: kemajuan.dibuang,
                held_status: Some(StatusTahanSinkron::DeviceRejected),
                last_error_code: Some(StatusTahanSinkron::DeviceRejected.ke_str().to_owned()),
                next_retry_at_ms: Some(next_retry),
            }))
        }
        StatusBalasanServer::UnsupportedVersion => {
            let next_retry = simpan_tahan(
                conn,
                StatusTahanSinkron::UnsupportedVersion,
                kemajuan.retry_count_awal,
                sekarang_ms,
                jitter_seed,
            )?;
            Ok(HasilTerapkanPerintah::Berhenti(RingkasanSinkron {
                status: StatusHasilSinkron::Tertahan,
                terkirim: kemajuan.terkirim,
                sent_seq: kemajuan.sent_seq,
                durable_seq: kemajuan.durable_seq,
                dibuang: kemajuan.dibuang,
                held_status: Some(StatusTahanSinkron::UnsupportedVersion),
                last_error_code: Some(StatusTahanSinkron::UnsupportedVersion.ke_str().to_owned()),
                next_retry_at_ms: Some(next_retry),
            }))
        }
    }
}

/// Menjalankan satu siklus sinkronisasi naik secara sinkron memakai ketiga langkah pendek di atas
/// tanpa duplikasi logika.
///
/// # Errors
/// Mengembalikan [`ErrorSinkron`] bila database lokal bermasalah atau perangkat belum disiapkan.
pub fn jalankan_sinkron(
    db: &mut Database,
    pengirim: &dyn PengirimSinkron,
    pemicu: PemicuSinkron,
    sekarang_ms: i64,
    jitter_seed: u64,
) -> Result<RingkasanSinkron, ErrorSinkron> {
    let rencana = match siapkan_tanya_status(db.conn(), pemicu, sekarang_ms)? {
        HasilSiapkanTanya::Lanjut(r) => r,
        HasilSiapkanTanya::Berhenti(ringkasan) => return Ok(ringkasan),
    };

    let hasil_status = pengirim.tanya_status(&rencana.tenant_id, &rencana.device_id);
    let (mut kemajuan, batch) = match terapkan_status_server_dan_ambil_batch(
        db.conn(),
        &rencana,
        hasil_status,
        sekarang_ms,
        jitter_seed,
    )? {
        HasilTerapkanStatus::Lanjut { kemajuan, batch } => (kemajuan, batch),
        HasilTerapkanStatus::Berhenti(ringkasan) => return Ok(ringkasan),
    };

    for perintah in batch {
        let hasil_balasan = pengirim.kirim_perintah(&perintah);
        match terapkan_balasan_perintah(
            db.conn(),
            perintah.device_seq,
            kemajuan,
            hasil_balasan,
            sekarang_ms,
            jitter_seed,
        )? {
            HasilTerapkanPerintah::Lanjut(baru) => kemajuan = baru,
            HasilTerapkanPerintah::Berhenti(ringkasan) => return Ok(ringkasan),
        }
    }

    Ok(RingkasanSinkron {
        status: StatusHasilSinkron::Selesai,
        terkirim: kemajuan.terkirim,
        sent_seq: kemajuan.sent_seq,
        durable_seq: kemajuan.durable_seq,
        dibuang: kemajuan.dibuang,
        held_status: None,
        last_error_code: None,
        next_retry_at_ms: None,
    })
}
