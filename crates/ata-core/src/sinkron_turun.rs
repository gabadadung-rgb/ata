//! Sinkronisasi arah turun (pusat ke kasir) dengan format Protobuf berversi.
//!
//! Acuan: `docs/Rancangan_Ata_teknis.md` bagian 2.5, `docs/rfc/RFC-0011-unduh-data-kasir.md`,
//! dan `docs/adr/ADR-0020-unduh-data-kasir.md`.
//!
//! Prinsip utama:
//! - Satu format amplop `DownlinkEnvelope` untuk jalur online dan paket USB bertanda tangan.
//! - Paket USB wajib lolos verifikasi tanda tangan (*fail-closed*) lewat trait
//!   `PemverifikasiTandaTangan` agar `ata-core` tidak perlu menambah crate kripto C baru.
//! - Penerapan satu paket berjalan atomik dalam satu transaksi `BEGIN IMMEDIATE`.
//! - `device_state.sync_cursor` hanya dimajukan tepat sebelum `COMMIT`.
//! - Uang selalu bilangan bulat rupiah (`i64`), tanpa float.

use std::collections::HashSet;
use std::fmt;

use prost::Message;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

/// Kode Protobuf hasil kompilasi `proto/unduh.proto`.
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/ata.unduh.v1.rs"));
}

use proto::downlink_change::Entity;
use proto::{
    BarcodeChange, ChangeOperation, DownlinkChange, DownlinkEnvelope, DownlinkPacket, PriceChange,
    ProductChange, RoleChange, UserChange, UserRole,
};

/// Versi format paket unduh yang didukung saat ini.
pub const VERSI_FORMAT_UNDUH: u32 = 1;

/// Konteks domain untuk hash isi paket unduh.
pub const KONTEKS_HASH_UNDUH: &str = "ata.downlink.v1";

/// Kode algoritma: tanpa tanda tangan (hanya diizinkan pada jalur online TLS).
pub const ALG_TANPA_TANDA_TANGAN: u32 = 0;

/// Kode algoritma: Ed25519 (wajib pada paket USB bertanda tangan).
pub const ALG_ED25519: u32 = 1;

/// Batas jumlah perubahan bawaan per halaman paket unduh.
pub const BATAS_DEFAULT_PERUBAHAN_PAKET: usize = 200;

/// Batas jumlah perubahan maksimum keras per paket unduh (`BUG-0010`).
pub const BATAS_MAKS_PERUBAHAN_PAKET: usize = 1_000;

/// Batas ukuran byte maksimum keras untuk payload terenkode Protobuf (1 MiB).
pub const BATAS_MAKS_BYTE_PAKET: usize = 1_048_576;

/// Sumber paket unduh menentukan kewajiban tanda tangan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SumberPaket {
    /// Diterima langsung dari server lewat koneksi TLS.
    Online,
    /// Diimpor dari media fisik (USB); wajib bertanda tangan valid.
    Usb,
}

/// Kontrak verifikasi tanda tangan Ed25519 yang disuntikkan pemanggil (`Pilihan 4A`).
///
/// Pendekatan ini menjaga `ata-core` tetap ringan dan aman untuk build Android
/// tanpa menambahkan dependensi kripto berbasis C (`aws-lc-sys`).
pub trait PemverifikasiTandaTangan {
    /// Mengembalikan `true` hanya jika `signature` valid untuk `pesan_hash` dengan kunci `key_id`.
    fn verifikasi_ed25519(
        &self,
        key_id: &[u8; 16],
        pesan_hash: &[u8; 32],
        signature: &[u8; 64],
    ) -> bool;
}

/// Hasil sukses dari penerapan satu paket unduh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HasilTerapUnduh {
    /// Paket diterapkan atomik dan cursor lokal dimajukan.
    Diterapkan {
        jumlah_perubahan: usize,
        sync_cursor: i64,
        has_more: bool,
    },
    /// Seluruh rentang paket sudah berada di belakang cursor lokal (idempoten).
    SudahDiterapkan { sync_cursor: i64 },
    /// Paket kosong dan sesuai posisi cursor lokal saat ini.
    TidakAdaPerubahan { sync_cursor: i64 },
}

/// Kode error yang disimpan di `device_state.downlink_last_error_code` bila
/// hasil unduh ulang tidak memuat barang aktif atau pengguna aktif berperan sah.
pub const KODE_ERROR_RESYNC_KOSONG: &str = "EMPTY_RESYNC_DATA";

/// Hasil penerapan satu halaman paket ke tabel sementara staging (`RFC-0017`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HasilTerapStaging {
    /// Halaman disimpan ke `sync_staging_*`; katalog aktif belum diubah.
    HalamanDisimpan {
        jumlah_perubahan: usize,
        resync_cursor: i64,
    },
    /// Halaman terakhir lolos guard data kosong dan katalog aktif sudah ditukar atomik (`4B`).
    SelesaiDitukar {
        jumlah_perubahan: usize,
        sync_cursor: i64,
        server_restore_epoch: [u8; 16],
    },
    /// Hasil unduh ulang ditolak sebelum tukar data karena kosong/tidak lengkap (`ADR-0035`).
    DitolakKosong {
        alasan: &'static str,
        next_retry_at_ms: i64,
    },
    /// Paket usang di belakang `resync_cursor` lokal (idempoten).
    SudahDiterapkan { resync_cursor: i64 },
}

/// Kesalahan saat memverifikasi atau menerapkan paket unduh arah turun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorUnduh {
    VersiTidakDidukung(u32),
    UkuranMelebihiBatas { ukuran: usize, batas: usize },
    FormatRusak(String),
    HashTidakCocok,
    TandaTanganWajib,
    AlgoritmaTidakDidukung(u32),
    TandaTanganTidakValid,
    TenantTidakCocok,
    TokoTidakCocok,
    EpochWajib,
    EpochLokalKosong,
    EpochTidakCocok { lokal: [u8; 16], diterima: [u8; 16] },
    SedangUnduhUlang,
    CursorMelompat { lokal: i64, diterima: i64 },
    PaketTidakKonsisten(String),
    PerangkatSudahTerdaftar,
    TrustAnchorBelumAda,
    Database(String),
}

impl fmt::Display for ErrorUnduh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VersiTidakDidukung(v) => {
                write!(f, "versi format paket unduh tidak didukung: {v}")
            }
            Self::UkuranMelebihiBatas { ukuran, batas } => {
                write!(f, "ukuran paket unduh ({ukuran}) melebihi batas ({batas})")
            }
            Self::FormatRusak(pesan) => write!(f, "format paket unduh rusak: {pesan}"),
            Self::HashTidakCocok => write!(f, "hash BLAKE3 paket unduh tidak cocok"),
            Self::TandaTanganWajib => {
                write!(
                    f,
                    "paket USB wajib memiliki tanda tangan Ed25519 yang valid"
                )
            }
            Self::AlgoritmaTidakDidukung(alg) => {
                write!(f, "algoritma tanda tangan tidak didukung: {alg}")
            }
            Self::TandaTanganTidakValid => write!(f, "tanda tangan Ed25519 paket tidak valid"),
            Self::TenantTidakCocok => write!(f, "tenant_id paket tidak cocok dengan perangkat"),
            Self::TokoTidakCocok => write!(f, "store_id paket tidak cocok dengan perangkat"),
            Self::EpochWajib => {
                write!(
                    f,
                    "restore_epoch wajib 16 byte UUID bukan nol pada paket unduh"
                )
            }
            Self::EpochLokalKosong => {
                write!(
                    f,
                    "sync_cursor > 0 tetapi server_restore_epoch lokal kosong; wajib unduh ulang dari 0"
                )
            }
            Self::EpochTidakCocok { .. } => {
                write!(
                    f,
                    "restore_epoch paket tidak cocok dengan server_restore_epoch lokal"
                )
            }
            Self::SedangUnduhUlang => {
                write!(
                    f,
                    "perangkat sedang dalam mode unduh ulang; gunakan jalur staging"
                )
            }
            Self::CursorMelompat { lokal, diterima } => write!(
                f,
                "cursor paket melompat (lokal={lokal}, paket.from_cursor={diterima})"
            ),
            Self::PaketTidakKonsisten(pesan) => {
                write!(f, "isi paket unduh tidak konsisten: {pesan}")
            }
            Self::PerangkatSudahTerdaftar => {
                write!(
                    f,
                    "device_state sudah ada; identitas perangkat tidak boleh ditimpa"
                )
            }
            Self::TrustAnchorBelumAda => write!(
                f,
                "trust anchor Ed25519 server belum terpasang di HP; seluruh downlink menunggu tanpa memajukan cursor"
            ),
            Self::Database(pesan) => write!(f, "kesalahan database lokal: {pesan}"),
        }
    }
}

impl std::error::Error for ErrorUnduh {}

/// Menghitung hash BLAKE3 berdomain untuk `payload` paket unduh.
#[must_use]
pub fn hitung_hash_paket(format_version: u32, payload: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_derive_key(KONTEKS_HASH_UNDUH);
    hasher.update(&format_version.to_le_bytes());
    hasher.update(payload);
    *hasher.finalize().as_bytes()
}

/// Membungkus `DownlinkPacket` menjadi `DownlinkEnvelope` tanpa tanda tangan (jalur online TLS).
///
/// Mengembalikan error bila ukuran payload terenkode melebihi `BATAS_MAKS_BYTE_PAKET`.
pub fn bungkus_paket_online(paket: &DownlinkPacket) -> Result<DownlinkEnvelope, ErrorUnduh> {
    let payload = paket.encode_to_vec();
    if payload.len() > BATAS_MAKS_BYTE_PAKET {
        return Err(ErrorUnduh::UkuranMelebihiBatas {
            ukuran: payload.len(),
            batas: BATAS_MAKS_BYTE_PAKET,
        });
    }
    let payload_hash = hitung_hash_paket(VERSI_FORMAT_UNDUH, &payload);
    Ok(DownlinkEnvelope {
        format_version: VERSI_FORMAT_UNDUH,
        payload,
        payload_hash: payload_hash.to_vec(),
        alg_suite: ALG_TANPA_TANDA_TANGAN,
        key_id: Vec::new(),
        signature: Vec::new(),
    })
}

/// Sama seperti [`bungkus_paket_online`], sekaligus mengembalikan byte Protobuf siap kirim.
pub fn bungkus_paket_online_bytes(paket: &DownlinkPacket) -> Result<Vec<u8>, ErrorUnduh> {
    bungkus_paket_online(paket).map(|a| a.encode_to_vec())
}

/// Memverifikasi amplop `DownlinkEnvelope` (versi, ukuran, hash BLAKE3, dan tanda tangan).
pub fn verifikasi_dan_urai_amplop(
    amplop: &DownlinkEnvelope,
    sumber: SumberPaket,
    pemverifikasi: Option<&dyn PemverifikasiTandaTangan>,
) -> Result<DownlinkPacket, ErrorUnduh> {
    if amplop.format_version != VERSI_FORMAT_UNDUH {
        return Err(ErrorUnduh::VersiTidakDidukung(amplop.format_version));
    }
    if amplop.payload.len() > BATAS_MAKS_BYTE_PAKET {
        return Err(ErrorUnduh::UkuranMelebihiBatas {
            ukuran: amplop.payload.len(),
            batas: BATAS_MAKS_BYTE_PAKET,
        });
    }
    if amplop.payload_hash.len() != 32 {
        return Err(ErrorUnduh::FormatRusak(
            "panjang payload_hash wajib 32 byte".to_owned(),
        ));
    }
    let expected_hash = hitung_hash_paket(amplop.format_version, &amplop.payload);
    if !bandingkan_konstan(&expected_hash, &amplop.payload_hash) {
        return Err(ErrorUnduh::HashTidakCocok);
    }

    match (sumber, amplop.alg_suite) {
        (SumberPaket::Usb, ALG_TANPA_TANDA_TANGAN) => {
            return Err(ErrorUnduh::TandaTanganWajib);
        }
        (SumberPaket::Online, ALG_TANPA_TANDA_TANGAN) => {
            if !amplop.key_id.is_empty() || !amplop.signature.is_empty() {
                return Err(ErrorUnduh::FormatRusak(
                    "alg_suite 0 tidak boleh membawa key_id atau signature".to_owned(),
                ));
            }
        }
        (_, ALG_ED25519) => {
            let verifier = pemverifikasi.ok_or(ErrorUnduh::TandaTanganWajib)?;
            let key_id: [u8; 16] = amplop.key_id.as_slice().try_into().map_err(|_| {
                ErrorUnduh::FormatRusak("panjang key_id wajib 16 byte untuk Ed25519".to_owned())
            })?;
            let signature: [u8; 64] = amplop.signature.as_slice().try_into().map_err(|_| {
                ErrorUnduh::FormatRusak("panjang signature wajib 64 byte untuk Ed25519".to_owned())
            })?;
            if !verifier.verifikasi_ed25519(&key_id, &expected_hash, &signature) {
                return Err(ErrorUnduh::TandaTanganTidakValid);
            }
        }
        (_, alg) => {
            return Err(ErrorUnduh::AlgoritmaTidakDidukung(alg));
        }
    }

    let paket = DownlinkPacket::decode(amplop.payload.as_slice())
        .map_err(|e| ErrorUnduh::FormatRusak(format!("gagal decode DownlinkPacket: {e}")))?;
    if paket.changes.len() > BATAS_MAKS_PERUBAHAN_PAKET {
        return Err(ErrorUnduh::UkuranMelebihiBatas {
            ukuran: paket.changes.len(),
            batas: BATAS_MAKS_PERUBAHAN_PAKET,
        });
    }
    Ok(paket)
}

/// Mengurai byte mentah `DownlinkEnvelope` lalu memverifikasi dan menerapkannya secara atomik.
pub fn terapkan_paket_unduh_bytes(
    conn: &mut Connection,
    bytes_amplop: &[u8],
    sumber: SumberPaket,
    pemverifikasi: Option<&dyn PemverifikasiTandaTangan>,
) -> Result<HasilTerapUnduh, ErrorUnduh> {
    // Beri sedikit ruang ekstra untuk field amplop (header, hash, key_id, signature).
    let batas_amplop = BATAS_MAKS_BYTE_PAKET.saturating_add(1_024);
    if bytes_amplop.len() > batas_amplop {
        return Err(ErrorUnduh::UkuranMelebihiBatas {
            ukuran: bytes_amplop.len(),
            batas: batas_amplop,
        });
    }
    let amplop = DownlinkEnvelope::decode(bytes_amplop)
        .map_err(|e| ErrorUnduh::FormatRusak(format!("gagal decode DownlinkEnvelope: {e}")))?;
    terapkan_paket_unduh(conn, &amplop, sumber, pemverifikasi)
}

/// Memverifikasi satu paket unduh dan menerapkannya secara atomik dalam transaksi `BEGIN IMMEDIATE`.
///
/// `device_state.sync_cursor` hanya dimajukan tepat sebelum `COMMIT`.
pub fn terapkan_paket_unduh(
    conn: &mut Connection,
    amplop: &DownlinkEnvelope,
    sumber: SumberPaket,
    pemverifikasi: Option<&dyn PemverifikasiTandaTangan>,
) -> Result<HasilTerapUnduh, ErrorUnduh> {
    let paket = verifikasi_dan_urai_amplop(amplop, sumber, pemverifikasi)?;

    if paket.tenant_id.len() != 16 {
        return Err(ErrorUnduh::FormatRusak(
            "tenant_id pada paket wajib 16 byte".to_owned(),
        ));
    }
    if paket.store_id.len() != 16 {
        return Err(ErrorUnduh::FormatRusak(
            "store_id pada paket wajib 16 byte".to_owned(),
        ));
    }
    if paket.from_cursor < 0 {
        return Err(ErrorUnduh::PaketTidakKonsisten(
            "from_cursor tidak boleh negatif".to_owned(),
        ));
    }
    if paket.next_cursor < paket.from_cursor {
        return Err(ErrorUnduh::PaketTidakKonsisten(
            "next_cursor tidak boleh lebih kecil dari from_cursor".to_owned(),
        ));
    }
    let (paket_epoch, paket_token) = validasi_epoch_dan_token(&paket)?;

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorUnduh::Database(format!("gagal memulai transaksi IMMEDIATE: {e}")))?;

    struct BarisStateUnduh {
        tenant_lokal: Vec<u8>,
        store_lokal: Vec<u8>,
        sync_cursor_lokal: i64,
        epoch_lokal_raw: Option<Vec<u8>>,
        resync_target_raw: Option<Vec<u8>>,
    }
    let st = tx
        .query_row(
            "SELECT tenant_id, store_id, sync_cursor, server_restore_epoch, resync_target_epoch \
             FROM device_state WHERE one = 1",
            [],
            |row| {
                Ok(BarisStateUnduh {
                    tenant_lokal: row.get(0)?,
                    store_lokal: row.get(1)?,
                    sync_cursor_lokal: row.get(2)?,
                    epoch_lokal_raw: row.get(3)?,
                    resync_target_raw: row.get(4)?,
                })
            },
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca device_state: {e}")))?;
    let tenant_lokal = st.tenant_lokal;
    let store_lokal = st.store_lokal;
    let sync_cursor_lokal = st.sync_cursor_lokal;
    let epoch_lokal_raw = st.epoch_lokal_raw;
    let resync_target_raw = st.resync_target_raw;

    if paket.tenant_id != tenant_lokal {
        return Err(ErrorUnduh::TenantTidakCocok);
    }
    if paket.store_id != store_lokal {
        return Err(ErrorUnduh::TokoTidakCocok);
    }
    if resync_target_raw.is_some() {
        return Err(ErrorUnduh::SedangUnduhUlang);
    }
    if let Some(ep_vec) = epoch_lokal_raw {
        let ep_lokal: [u8; 16] = ep_vec.try_into().map_err(|_| {
            ErrorUnduh::Database("server_restore_epoch lokal bukan 16 byte".to_owned())
        })?;
        if ep_lokal != paket_epoch {
            return Err(ErrorUnduh::EpochTidakCocok {
                lokal: ep_lokal,
                diterima: paket_epoch,
            });
        }
    } else if sync_cursor_lokal > 0 {
        return Err(ErrorUnduh::EpochLokalKosong);
    }

    if paket.from_cursor > sync_cursor_lokal {
        return Err(ErrorUnduh::CursorMelompat {
            lokal: sync_cursor_lokal,
            diterima: paket.from_cursor,
        });
    }

    if paket.next_cursor < sync_cursor_lokal {
        if paket.has_more {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "has_more true tetapi cursor tidak maju".to_owned(),
            ));
        }
        // Pilihan B (ADR-0027): paket usang tidak boleh menandai initial_sync_done = 1.
        return Ok(HasilTerapUnduh::SudahDiterapkan {
            sync_cursor: sync_cursor_lokal,
        });
    }

    if paket.next_cursor == sync_cursor_lokal {
        if paket.changes.is_empty() {
            if paket.has_more {
                return Err(ErrorUnduh::PaketTidakKonsisten(
                    "has_more true tetapi cursor tidak maju".to_owned(),
                ));
            }
            let token_slice = paket_token.as_ref().map(|t| &t[..]);
            tx.execute(
                "UPDATE device_state \
                 SET server_restore_epoch = ?1, sync_cursor_token = ?2 \
                 WHERE one = 1",
                params![&paket_epoch[..], token_slice],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal menyimpan epoch/token unduh: {e}")))?;
            tandai_unduhan_awal_selesai_tx(&tx)?;
            tx.commit()
                .map_err(|e| ErrorUnduh::Database(format!("gagal commit paket unduh: {e}")))?;
            return Ok(HasilTerapUnduh::TidakAdaPerubahan {
                sync_cursor: sync_cursor_lokal,
            });
        }
        if paket.from_cursor < sync_cursor_lokal {
            if paket.has_more {
                return Err(ErrorUnduh::PaketTidakKonsisten(
                    "has_more true tetapi cursor tidak maju".to_owned(),
                ));
            }
            // Pilihan B (ADR-0027): replay SudahDiterapkan tidak boleh menandai initial_sync_done = 1.
            return Ok(HasilTerapUnduh::SudahDiterapkan {
                sync_cursor: sync_cursor_lokal,
            });
        }
        return Err(ErrorUnduh::PaketTidakKonsisten(
            "paket memuat perubahan tetapi next_cursor sama dengan cursor lokal".to_owned(),
        ));
    }

    let mut prev_seq = paket.from_cursor;
    let mut diterapkan: usize = 0;
    let mut user_terdampak_peran: HashSet<Vec<u8>> = HashSet::new();

    for perubahan in &paket.changes {
        if perubahan.change_seq <= 0 {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "change_seq wajib lebih besar dari 0".to_owned(),
            ));
        }
        if perubahan.change_seq <= prev_seq {
            return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                "change_seq tidak naik ketat: {} setelah {}",
                perubahan.change_seq, prev_seq
            )));
        }
        if perubahan.change_seq > paket.next_cursor {
            return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                "change_seq {} melewati next_cursor {}",
                perubahan.change_seq, paket.next_cursor
            )));
        }
        prev_seq = perubahan.change_seq;

        // Jika terjadi tumpang tindih aman (from_cursor <= sync_cursor_lokal),
        // lewati perubahan yang sudah pernah masuk sebelum cursor lokal saat ini.
        if perubahan.change_seq <= sync_cursor_lokal {
            continue;
        }

        let tenant_lokal_arr: [u8; 16] = tenant_lokal
            .as_slice()
            .try_into()
            .map_err(|_| ErrorUnduh::Database("tenant_id device_state bukan 16 byte".to_owned()))?;
        terapkan_satu_perubahan(
            &tx,
            perubahan,
            &tenant_lokal_arr,
            &store_lokal,
            &mut user_terdampak_peran,
        )?;
        diterapkan = diterapkan.saturating_add(1);
    }

    // Turunkan ulang app_user.role setelah seluruh RoleChange dan UserChange di paket selesai.
    for user_id in user_terdampak_peran {
        sinkronkan_peran_pengguna(&tx, &user_id, &store_lokal)?;
    }

    // Majukan sync_cursor beserta restore_epoch dan last_change_token tepat sebelum commit.
    let token_slice = paket_token.as_ref().map(|t| &t[..]);
    tx.execute(
        "UPDATE device_state \
         SET sync_cursor = ?1, server_restore_epoch = ?2, sync_cursor_token = ?3 \
         WHERE one = 1",
        params![paket.next_cursor, &paket_epoch[..], token_slice],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal memperbarui sync_cursor: {e}")))?;

    if !paket.has_more {
        tandai_unduhan_awal_selesai_tx(&tx)?;
    }

    tx.commit()
        .map_err(|e| ErrorUnduh::Database(format!("gagal commit paket unduh: {e}")))?;

    Ok(HasilTerapUnduh::Diterapkan {
        jumlah_perubahan: diterapkan,
        sync_cursor: paket.next_cursor,
        has_more: paket.has_more,
    })
}

fn tandai_unduhan_awal_selesai_tx(tx: &Transaction<'_>) -> Result<(), ErrorUnduh> {
    tx.execute(
        "UPDATE device_state SET initial_sync_done = 1 WHERE one = 1 AND initial_sync_done = 0",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menandai initial_sync_done: {e}")))?;
    Ok(())
}

fn terapkan_satu_perubahan(
    tx: &Transaction<'_>,
    perubahan: &DownlinkChange,
    tenant_lokal: &[u8; 16],
    store_lokal: &[u8],
    user_terdampak_peran: &mut HashSet<Vec<u8>>,
) -> Result<(), ErrorUnduh> {
    let op = ChangeOperation::try_from(perubahan.operation).map_err(|_| {
        ErrorUnduh::PaketTidakKonsisten(format!(
            "operasi perubahan tidak dikenal: {}",
            perubahan.operation
        ))
    })?;
    if op == ChangeOperation::ChangeOpUnspecified {
        return Err(ErrorUnduh::PaketTidakKonsisten(
            "operasi perubahan tidak boleh unspecified".to_owned(),
        ));
    }

    let entitas = perubahan
        .entity
        .as_ref()
        .ok_or_else(|| ErrorUnduh::PaketTidakKonsisten("entity perubahan kosong".to_owned()))?;

    match entitas {
        Entity::Product(p) => terapkan_produk(tx, op, p),
        Entity::Barcode(b) => terapkan_barcode(tx, op, b),
        Entity::Price(pr) => terapkan_harga(tx, op, pr),
        Entity::User(u) => {
            terapkan_pengguna(tx, op, u, store_lokal)?;
            user_terdampak_peran.insert(u.user_id.clone());
            Ok(())
        }
        Entity::Role(r) => {
            terapkan_peran(tx, op, r)?;
            user_terdampak_peran.insert(r.user_id.clone());
            Ok(())
        }
        Entity::ServerEncKey(k) => crate::kunci_server_lokal::terapkan_server_enc_key_tx(
            tx,
            op,
            k,
            tenant_lokal,
            crate::kunci_server_lokal::TabelKunciPublik::Aktif,
        ),
        Entity::ProductUnit(u) => crate::master_barang_lokal::terapkan_product_unit_tx(
            tx,
            op,
            u,
            crate::master_barang_lokal::TabelMasterBarang::Aktif,
        ),
        Entity::StoreSetting(s) => crate::master_barang_lokal::terapkan_store_setting_tx(
            tx,
            op,
            s,
            store_lokal,
            crate::master_barang_lokal::TabelMasterBarang::Aktif,
        ),
    }
}

fn terapkan_produk(
    tx: &Transaction<'_>,
    op: ChangeOperation,
    p: &ProductChange,
) -> Result<(), ErrorUnduh> {
    cek_uuid_16(&p.product_id, "product_id")?;
    match op {
        ChangeOperation::ChangeOpUpsert => {
            cek_teks_aman(&p.sku, "sku", 64, true)?;
            cek_teks_aman(&p.name, "name", 200, true)?;
            let extra = crate::master_barang_lokal::validasi_kolom_produk_baru(p)?;
            let aktif: i64 = i64::from(p.active);
            tx.execute(
                "INSERT INTO product \
                 (product_id, sku, name, active, ownership_kind, primary_location, \
                  backup_location, track_expiry, expiry_alert_days, max_shrink_bps, min_stock_milli) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
                 ON CONFLICT(product_id) DO UPDATE SET \
                   sku = excluded.sku, \
                   name = excluded.name, \
                   active = excluded.active, \
                   ownership_kind = excluded.ownership_kind, \
                   primary_location = excluded.primary_location, \
                   backup_location = excluded.backup_location, \
                   track_expiry = excluded.track_expiry, \
                   expiry_alert_days = excluded.expiry_alert_days, \
                   max_shrink_bps = excluded.max_shrink_bps, \
                   min_stock_milli = excluded.min_stock_milli",
                params![
                    p.product_id,
                    p.sku,
                    p.name,
                    aktif,
                    extra.ownership_kind,
                    extra.primary_location,
                    extra.backup_location,
                    extra.track_expiry,
                    extra.expiry_alert_days,
                    extra.max_shrink_bps,
                    extra.min_stock_milli,
                ],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal upsert product: {e}")))?;
        }
        ChangeOperation::ChangeOpDelete => {
            // Tombstone produk menonaktifkan produk agar riwayat sale_line/cart_line tetap utuh.
            tx.execute(
                "UPDATE product SET active = 0 WHERE product_id = ?1",
                params![p.product_id],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal menonaktifkan product: {e}")))?;
        }
        ChangeOperation::ChangeOpUnspecified => {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "operasi produk unspecified".to_owned(),
            ));
        }
    }
    Ok(())
}

fn terapkan_barcode(
    tx: &Transaction<'_>,
    op: ChangeOperation,
    b: &BarcodeChange,
) -> Result<(), ErrorUnduh> {
    cek_teks_aman(&b.code, "barcode", 64, true)?;
    match op {
        ChangeOperation::ChangeOpUpsert => {
            cek_uuid_16(&b.product_id, "barcode.product_id")?;
            tx.execute(
                "INSERT INTO barcode (code, product_id) \
                 VALUES (?1, ?2) \
                 ON CONFLICT(code) DO UPDATE SET product_id = excluded.product_id",
                params![b.code, b.product_id],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal upsert barcode: {e}")))?;
        }
        ChangeOperation::ChangeOpDelete => {
            tx.execute("DELETE FROM barcode WHERE code = ?1", params![b.code])
                .map_err(|e| ErrorUnduh::Database(format!("gagal delete barcode: {e}")))?;
        }
        ChangeOperation::ChangeOpUnspecified => {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "operasi barcode unspecified".to_owned(),
            ));
        }
    }
    Ok(())
}

fn terapkan_harga(
    tx: &Transaction<'_>,
    op: ChangeOperation,
    pr: &PriceChange,
) -> Result<(), ErrorUnduh> {
    cek_uuid_16(&pr.product_id, "price.product_id")?;
    match op {
        ChangeOperation::ChangeOpUpsert => {
            if pr.amount_rp < 0 {
                return Err(ErrorUnduh::PaketTidakKonsisten(
                    "amount_rp harga tidak boleh negatif".to_owned(),
                ));
            }
            if let Some(valid_to) = pr.valid_to_ms
                && valid_to < pr.valid_from_ms
            {
                return Err(ErrorUnduh::PaketTidakKonsisten(
                    "valid_to_ms lebih kecil dari valid_from_ms".to_owned(),
                ));
            }
            tx.execute(
                "INSERT INTO price (product_id, valid_from, valid_to, amount) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(product_id, valid_from) DO UPDATE SET \
                   valid_to = excluded.valid_to, \
                   amount = excluded.amount",
                params![
                    pr.product_id,
                    pr.valid_from_ms,
                    pr.valid_to_ms,
                    pr.amount_rp
                ],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal upsert price: {e}")))?;
        }
        ChangeOperation::ChangeOpDelete => {
            tx.execute(
                "DELETE FROM price WHERE product_id = ?1 AND valid_from = ?2",
                params![pr.product_id, pr.valid_from_ms],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal delete price: {e}")))?;
        }
        ChangeOperation::ChangeOpUnspecified => {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "operasi price unspecified".to_owned(),
            ));
        }
    }
    Ok(())
}

fn terapkan_pengguna(
    tx: &Transaction<'_>,
    op: ChangeOperation,
    u: &UserChange,
    store_lokal: &[u8],
) -> Result<(), ErrorUnduh> {
    cek_uuid_16(&u.user_id, "user.user_id")?;
    match op {
        ChangeOperation::ChangeOpUpsert => {
            cek_teks_aman(&u.name, "user.name", 200, true)?;
            cek_teks_aman(&u.pin_hash, "user.pin_hash", 512, false)?;
            let peran_awal =
                hitung_peran_tertinggi(tx, &u.user_id, store_lokal)?.unwrap_or("cashier");
            let aktif: i64 = i64::from(u.active);
            // Saat update, failed_tries dan locked_until lokal TIDAK direset oleh sinkronisasi.
            tx.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active) \
                 VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(user_id) DO UPDATE SET \
                   name = excluded.name, \
                   pin_hash = excluded.pin_hash, \
                   active = excluded.active",
                params![u.user_id, u.name, peran_awal, u.pin_hash, aktif],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal upsert app_user: {e}")))?;
        }
        ChangeOperation::ChangeOpDelete => {
            tx.execute(
                "UPDATE app_user SET active = 0 WHERE user_id = ?1",
                params![u.user_id],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal menonaktifkan app_user: {e}")))?;
        }
        ChangeOperation::ChangeOpUnspecified => {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "operasi user unspecified".to_owned(),
            ));
        }
    }
    Ok(())
}

fn terapkan_peran(
    tx: &Transaction<'_>,
    op: ChangeOperation,
    r: &RoleChange,
) -> Result<(), ErrorUnduh> {
    cek_uuid_16(&r.user_id, "role.user_id")?;
    if !r.store_id.is_empty() && r.store_id.len() != 16 {
        return Err(ErrorUnduh::PaketTidakKonsisten(
            "role.store_id wajib kosong atau 16 byte".to_owned(),
        ));
    }
    let peran_str = nama_peran_baku(r.role)?;
    match op {
        ChangeOperation::ChangeOpUpsert => {
            tx.execute(
                "INSERT INTO role_assignment (user_id, role, store_id) \
                 VALUES (?1, ?2, ?3) \
                 ON CONFLICT(user_id, role, store_id) DO NOTHING",
                params![r.user_id, peran_str, r.store_id],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal upsert role_assignment: {e}")))?;
        }
        ChangeOperation::ChangeOpDelete => {
            tx.execute(
                "DELETE FROM role_assignment WHERE user_id = ?1 AND role = ?2 AND store_id = ?3",
                params![r.user_id, peran_str, r.store_id],
            )
            .map_err(|e| ErrorUnduh::Database(format!("gagal delete role_assignment: {e}")))?;
        }
        ChangeOperation::ChangeOpUnspecified => {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "operasi role unspecified".to_owned(),
            ));
        }
    }
    Ok(())
}

fn sinkronkan_peran_pengguna(
    tx: &Transaction<'_>,
    user_id: &[u8],
    store_lokal: &[u8],
) -> Result<(), ErrorUnduh> {
    let ada_pengguna: Option<i64> = tx
        .query_row(
            "SELECT active FROM app_user WHERE user_id = ?1",
            params![user_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| ErrorUnduh::Database(format!("gagal memeriksa app_user: {e}")))?;

    if ada_pengguna.is_none() {
        return Ok(());
    }

    if let Some(peran_tertinggi) = hitung_peran_tertinggi(tx, user_id, store_lokal)? {
        tx.execute(
            "UPDATE app_user SET role = ?1 WHERE user_id = ?2",
            params![peran_tertinggi, user_id],
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal memperbarui role app_user: {e}")))?;
    } else {
        // Jika seluruh peran pengguna untuk toko ini dicabut, nonaktifkan akses lokal.
        tx.execute(
            "UPDATE app_user SET active = 0 WHERE user_id = ?1",
            params![user_id],
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal menonaktifkan app_user: {e}")))?;
    }
    Ok(())
}

fn hitung_peran_tertinggi(
    tx: &Transaction<'_>,
    user_id: &[u8],
    store_lokal: &[u8],
) -> Result<Option<&'static str>, ErrorUnduh> {
    let mut stmt = tx
        .prepare(
            "SELECT role FROM role_assignment \
             WHERE user_id = ?1 AND (store_id = X'' OR store_id = ?2)",
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal menyiapkan query role: {e}")))?;

    let rows = stmt
        .query_map(params![user_id, store_lokal], |row| row.get::<_, String>(0))
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca role_assignment: {e}")))?;

    let mut peringkat_tertinggi: u8 = 0;
    let mut hasil: Option<&'static str> = None;
    for r in rows {
        let peran = r.map_err(|e| ErrorUnduh::Database(format!("baris role rusak: {e}")))?;
        let (peringkat, nama) = match peran.as_str() {
            "owner" => (4, "owner"),
            "manager" => (3, "manager"),
            "supervisor" => (2, "supervisor"),
            "cashier" => (1, "cashier"),
            _ => continue,
        };
        if peringkat > peringkat_tertinggi {
            peringkat_tertinggi = peringkat;
            hasil = Some(nama);
        }
    }
    Ok(hasil)
}

fn nama_peran_baku(role_raw: i32) -> Result<&'static str, ErrorUnduh> {
    let role = UserRole::try_from(role_raw)
        .map_err(|_| ErrorUnduh::PaketTidakKonsisten(format!("peran tidak dikenal: {role_raw}")))?;
    match role {
        UserRole::Cashier => Ok("cashier"),
        UserRole::Supervisor => Ok("supervisor"),
        UserRole::Manager => Ok("manager"),
        UserRole::Owner => Ok("owner"),
        UserRole::Unspecified => Err(ErrorUnduh::PaketTidakKonsisten(
            "peran pengguna tidak boleh unspecified".to_owned(),
        )),
    }
}

fn cek_uuid_16(bytes: &[u8], nama: &str) -> Result<(), ErrorUnduh> {
    if bytes.len() != 16 {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "{nama} wajib 16 byte, diterima {}",
            bytes.len()
        )));
    }
    Ok(())
}

fn cek_teks_aman(
    teks: &str,
    nama: &str,
    maks_char: usize,
    wajib_isi: bool,
) -> Result<(), ErrorUnduh> {
    if wajib_isi && teks.trim().is_empty() {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "{nama} tidak boleh kosong"
        )));
    }
    if teks.chars().count() > maks_char {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "{nama} melebihi batas {maks_char} karakter"
        )));
    }
    if teks.chars().any(char::is_control) {
        return Err(ErrorUnduh::PaketTidakKonsisten(format!(
            "{nama} mengandung karakter kontrol terlarang"
        )));
    }
    Ok(())
}

/// Perbandingan waktu-konstan untuk digest 32 byte agar tidak rentan timing side-channel.
fn bandingkan_konstan(a: &[u8; 32], b: &[u8]) -> bool {
    if b.len() != 32 {
        return false;
    }
    let mut beda: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        beda |= x ^ y;
    }
    beda == 0
}

/// Batas panjang karakter `store_code` sesuai `ADR-0025`.
pub const MAKS_PANJANG_STORE_CODE: usize = 32;

/// Batas panjang karakter `device_code` sesuai `ADR-0026`.
pub const MAKS_PANJANG_DEVICE_CODE: usize = 16;

/// Batas maksimum jumlah perubahan (`changes`) yang diminta per satu halaman unduh.
pub const LIMIT_HALAMAN_UNDUH: u32 = 200;

/// Batas maksimum jeda ulang unduh termasuk jitter 25% (5 menit + 75 detik).
pub const JEDA_MAKS_UNDUH_DENGAN_JITTER_MS: i64 = 375_000;

/// Identitas perangkat hasil pendaftaran server (`POST /v1/devices/enroll`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentitasPerangkatBaru {
    pub tenant_id: [u8; 16],
    pub store_id: [u8; 16],
    pub device_id: [u8; 16],
    pub store_code: String,
    pub device_code: String,
}

fn validasi_kode_identitas(nama: &str, nilai: &str, maks_len: usize) -> Result<String, ErrorUnduh> {
    let rapi = nilai.trim();
    if rapi.is_empty() {
        return Err(ErrorUnduh::FormatRusak(format!(
            "{nama} tidak boleh kosong"
        )));
    }
    if rapi.len() > maks_len {
        return Err(ErrorUnduh::FormatRusak(format!(
            "{nama} maksimal {maks_len} karakter"
        )));
    }
    if !rapi.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(ErrorUnduh::FormatRusak(format!(
            "{nama} hanya boleh berisi huruf A-Z/a-z, angka 0-9, dan '-'"
        )));
    }
    Ok(rapi.to_owned())
}

/// Menyimpan identitas perangkat baru ke `device_state` dengan `initial_sync_done = 0`.
///
/// Menolak jika `device_state` (`one = 1`) sudah ada agar rantai hash lokal tidak pernah tertimpa.
pub fn simpan_identitas_perangkat(
    conn: &mut Connection,
    input: &IdentitasPerangkatBaru,
) -> Result<(), ErrorUnduh> {
    simpan_identitas_perangkat_dengan_trust_anchor(conn, input, None, 0)
}

/// Menyimpan `device_state` dan (opsional) *trust anchor* Ed25519 ke `server_enc_verify_key`
/// dalam **satu transaksi SQLite atomik** (`BEGIN IMMEDIATE ... COMMIT`).
///
/// Jika penyimpanan `server_enc_verify_key` gagal atau aplikasi mati sebelum `COMMIT`,
/// **keduanya di-rollback** sehingga pendaftaran tidak pernah macet setengah jadi.
/// `tenant_id` yang disimpan wajib berasal dari data pendaftaran HP sendiri (`input.tenant_id`).
pub fn simpan_identitas_perangkat_dengan_trust_anchor(
    conn: &mut Connection,
    input: &IdentitasPerangkatBaru,
    verify_key_ed25519: Option<&[u8; 32]>,
    installed_at_ms: i64,
) -> Result<(), ErrorUnduh> {
    let store_code =
        validasi_kode_identitas("store_code", &input.store_code, MAKS_PANJANG_STORE_CODE)?;
    let device_code =
        validasi_kode_identitas("device_code", &input.device_code, MAKS_PANJANG_DEVICE_CODE)?;

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorUnduh::Database(format!("gagal memulai transaksi identitas: {e}")))?;

    let sudah_ada: i64 = tx
        .query_row("SELECT COUNT(*) FROM device_state WHERE one = 1", [], |r| {
            r.get(0)
        })
        .map_err(|e| ErrorUnduh::Database(format!("gagal memeriksa device_state: {e}")))?;
    if sudah_ada > 0 {
        return Err(ErrorUnduh::PerangkatSudahTerdaftar);
    }

    let head = crate::perintah::hash_awal(&input.tenant_id, &input.device_id);
    tx.execute(
        "INSERT INTO device_state \
           (one, tenant_id, store_id, device_id, store_code, device_code, next_seq, head_hash, \
            sent_seq, durable_seq, sync_cursor, initial_sync_done) \
         VALUES (1, ?1, ?2, ?3, ?4, ?5, 1, ?6, 0, 0, 0, 0)",
        params![
            &input.tenant_id[..],
            &input.store_id[..],
            &input.device_id[..],
            store_code,
            device_code,
            &head[..],
        ],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menyimpan identitas perangkat: {e}")))?;

    if let Some(vk) = verify_key_ed25519 {
        tx.execute(
            "INSERT INTO server_enc_verify_key \
               (one, tenant_id, verify_key_ed25519, installed_at_ms) \
             VALUES (1, ?1, ?2, ?3)",
            params![&input.tenant_id[..], &vk[..], installed_at_ms],
        )
        .map_err(|e| {
            ErrorUnduh::Database(format!("gagal menyimpan trust anchor saat enroll: {e}"))
        })?;
    }

    tx.commit()
        .map_err(|e| ErrorUnduh::Database(format!("gagal commit identitas perangkat: {e}")))?;
    Ok(())
}

/// Error jaringan saat mengunduh satu halaman arah turun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorUnduhJaringan {
    Sementara(String),
    ResyncRequired {
        server_epoch: [u8; 16],
        pesan: String,
    },
    UpdateRequired(String),
}

/// Antarmuka pengunduh halaman arah turun (diimplementasikan di Kotlin/Android atau tes).
///
/// Callback hanya mengembalikan byte mentah Protobuf `DownlinkEnvelope`;
/// seluruh penguraian dan verifikasi dilakukan di `ata-core` (`SumberPaket::Online`).
pub trait PengunduhSinkron: Send + Sync {
    fn unduh_halaman(
        &self,
        tenant_id: [u8; 16],
        store_id: [u8; 16],
        cursor: i64,
        limit: u32,
        epoch: Option<[u8; 16]>,
        cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ErrorUnduhJaringan>;

    /// Mengambil kunci verifikasi publik Ed25519 (*trust anchor*) dari server lewat TLS
    /// (`GET /v1/devices/trust-anchor`). Default `Ok(None)` menjaga kompatibilitas pemanggil lama.
    fn ambil_trust_anchor(
        &self,
        _tenant_id: [u8; 16],
        _device_id: [u8; 16],
    ) -> Result<Option<[u8; 32]>, ErrorUnduhJaringan> {
        Ok(None)
    }
}

/// Parameter satu permintaan halaman unduh yang dibaca dari `device_state`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermintaanUnduh {
    pub tenant_id: [u8; 16],
    pub store_id: [u8; 16],
    pub cursor: i64,
    pub limit: u32,
    pub initial_sync_done: bool,
    pub next_retry_at_ms: Option<i64>,
}

/// Membaca parameter unduh terkini dari `device_state` (kunci DB singkat).
pub fn siapkan_unduh(conn: &Connection) -> Result<Option<PermintaanUnduh>, ErrorUnduh> {
    struct BarisStatusUnduh {
        tenant_id: Vec<u8>,
        store_id: Vec<u8>,
        cursor: i64,
        done: i64,
        next_retry_at_ms: Option<i64>,
    }
    let baris: Option<BarisStatusUnduh> = conn
        .query_row(
            "SELECT tenant_id, store_id, sync_cursor, initial_sync_done, downlink_next_retry_at_ms \
             FROM device_state WHERE one = 1",
            [],
            |r| {
                Ok(BarisStatusUnduh {
                    tenant_id: r.get(0)?,
                    store_id: r.get(1)?,
                    cursor: r.get(2)?,
                    done: r.get(3)?,
                    next_retry_at_ms: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca device_state: {e}")))?;

    let Some(b) = baris else {
        return Ok(None);
    };
    let tenant_id: [u8; 16] = b
        .tenant_id
        .try_into()
        .map_err(|_| ErrorUnduh::FormatRusak("tenant_id lokal bukan 16 byte".to_owned()))?;
    let store_id: [u8; 16] = b
        .store_id
        .try_into()
        .map_err(|_| ErrorUnduh::FormatRusak("store_id lokal bukan 16 byte".to_owned()))?;

    Ok(Some(PermintaanUnduh {
        tenant_id,
        store_id,
        cursor: b.cursor,
        limit: LIMIT_HALAMAN_UNDUH,
        initial_sync_done: b.done != 0,
        next_retry_at_ms: b.next_retry_at_ms,
    }))
}

/// Menerapkan satu halaman byte Protobuf dari jaringan (`SumberPaket::Online`)
/// lalu membersihkan status error unduh dan memperbarui `downlink_last_at_ms`.
pub fn terapkan_unduh_online(
    conn: &mut Connection,
    bytes_amplop: &[u8],
    sekarang_ms: i64,
    pemverifikasi: Option<&dyn PemverifikasiTandaTangan>,
) -> Result<HasilTerapUnduh, ErrorUnduh> {
    let hasil = terapkan_paket_unduh_bytes(conn, bytes_amplop, SumberPaket::Online, pemverifikasi)?;
    conn.execute(
        "UPDATE device_state \
         SET downlink_last_at_ms = ?1, \
             downlink_last_error_code = NULL, \
             downlink_retry_count = 0, \
             downlink_next_retry_at_ms = NULL \
         WHERE one = 1",
        params![sekarang_ms],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal memperbarui status unduh sukses: {e}")))?;
    Ok(hasil)
}

/// Menghitung jeda percobaan ulang unduh eksponensial + jitter deterministik 0%–25%
/// memakai ulang [`crate::sinkron_naik::hitung_jeda_ulang_ms`] (rancangan 14.1, `ADR-0027`).
///
/// `jitter_seed` dicampur dengan `device_id` sehingga setiap HP tidak mencoba ulang serentak.
#[must_use]
pub fn jeda_backoff_unduh_ms(retry_count: i64, device_id: &[u8; 16]) -> i64 {
    let mut hi = [0_u8; 8];
    let mut lo = [0_u8; 8];
    hi.copy_from_slice(&device_id[..8]);
    lo.copy_from_slice(&device_id[8..]);
    let dev_mix = u64::from_be_bytes(hi) ^ u64::from_be_bytes(lo).rotate_left(17);
    let retry_u32 = u32::try_from(retry_count.saturating_sub(1).max(0)).unwrap_or(u32::MAX);
    let jitter_seed = dev_mix ^ u64::from(retry_u32).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    crate::sinkron_naik::hitung_jeda_ulang_ms(retry_u32, jitter_seed)
}

/// Mencatat kegagalan unduh sementara beserta jadwal percobaan ulang otomatis ber-jitter.
/// Mengembalikan waktu `next_retry_at_ms` yang baru disimpan.
pub fn catat_error_unduh(
    conn: &Connection,
    kode_error: &str,
    sekarang_ms: i64,
) -> Result<i64, ErrorUnduh> {
    let baris: Option<(i64, Vec<u8>)> = conn
        .query_row(
            "SELECT downlink_retry_count, device_id FROM device_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca downlink_retry_count: {e}")))?;
    let (retry_lama, device_id) = match baris {
        Some((r, dev_vec)) => {
            let dev: [u8; 16] = dev_vec.try_into().unwrap_or([0_u8; 16]);
            (r, dev)
        }
        None => (0, [0_u8; 16]),
    };
    let retry_baru = retry_lama.saturating_add(1);
    let next_retry_at_ms =
        sekarang_ms.saturating_add(jeda_backoff_unduh_ms(retry_baru, &device_id));
    conn.execute(
        "UPDATE device_state \
         SET downlink_last_error_code = ?1, \
             downlink_retry_count = ?2, \
             downlink_next_retry_at_ms = ?3 \
         WHERE one = 1",
        params![kode_error, retry_baru, next_retry_at_ms],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal mencatat error unduh: {e}")))?;
    Ok(next_retry_at_ms)
}

/// Memvalidasi `restore_epoch` (wajib 16 byte bukan nol di Online & Usb) dan
/// `last_change_token` (boleh kosong hanya bila `next_cursor == 0` dan `changes` kosong).
fn validasi_epoch_dan_token(
    paket: &DownlinkPacket,
) -> Result<([u8; 16], Option<[u8; 16]>), ErrorUnduh> {
    let epoch: [u8; 16] = paket
        .restore_epoch
        .as_slice()
        .try_into()
        .map_err(|_| ErrorUnduh::EpochWajib)?;
    if epoch == [0_u8; 16] {
        return Err(ErrorUnduh::EpochWajib);
    }

    let token_wajib = paket.next_cursor > 0 || !paket.changes.is_empty();
    let token = if paket.last_change_token.is_empty() {
        if token_wajib {
            return Err(ErrorUnduh::FormatRusak(
                "last_change_token wajib 16 byte UUID bukan nol".to_owned(),
            ));
        }
        None
    } else {
        let tok: [u8; 16] = paket.last_change_token.as_slice().try_into().map_err(|_| {
            ErrorUnduh::FormatRusak("panjang last_change_token wajib 16 byte".to_owned())
        })?;
        if tok == [0_u8; 16] {
            return Err(ErrorUnduh::FormatRusak(
                "last_change_token tidak boleh berupa UUID nol".to_owned(),
            ));
        }
        Some(tok)
    };
    Ok((epoch, token))
}

/// Parameter satu permintaan unduh lanjutan yang sudah mendukung `epoch`, `cursor_token`,
/// dan mode unduh ulang aman (`RFC-0017` PR 4a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermintaanUnduhLanjutan {
    pub tenant_id: [u8; 16],
    pub store_id: [u8; 16],
    pub device_id: [u8; 16],
    pub cursor: i64,
    pub limit: u32,
    pub epoch: Option<[u8; 16]>,
    pub cursor_token: Option<[u8; 16]>,
    pub sedang_unduh_ulang: bool,
    pub initial_sync_done: bool,
    pub next_retry_at_ms: Option<i64>,
}

/// Membaca parameter unduh terkini termasuk `server_restore_epoch` dan status unduh ulang.
///
/// Jika HP sudah punya `sync_cursor > 0` tetapi belum menyimpan `server_restore_epoch`,
/// fungsi ini langsung mengembalikan mode unduh ulang dari `cursor = 0` tanpa mengirim `epoch`
/// (`ADR-0034`).
pub fn siapkan_unduh_lanjutan(
    conn: &Connection,
) -> Result<Option<PermintaanUnduhLanjutan>, ErrorUnduh> {
    struct BarisLanjutan {
        tenant_id: Vec<u8>,
        store_id: Vec<u8>,
        device_id: Vec<u8>,
        sync_cursor: i64,
        epoch_raw: Option<Vec<u8>>,
        token_raw: Option<Vec<u8>>,
        resync_epoch_raw: Option<Vec<u8>>,
        resync_cursor: i64,
        resync_token_raw: Option<Vec<u8>>,
        done: i64,
        next_retry_at_ms: Option<i64>,
    }

    let baris: Option<BarisLanjutan> = conn
        .query_row(
            "SELECT tenant_id, store_id, device_id, sync_cursor, server_restore_epoch, sync_cursor_token, \
                    resync_target_epoch, resync_cursor, resync_cursor_token, \
                    initial_sync_done, downlink_next_retry_at_ms \
             FROM device_state WHERE one = 1",
            [],
            |r| {
                Ok(BarisLanjutan {
                    tenant_id: r.get(0)?,
                    store_id: r.get(1)?,
                    device_id: r.get(2)?,
                    sync_cursor: r.get(3)?,
                    epoch_raw: r.get(4)?,
                    token_raw: r.get(5)?,
                    resync_epoch_raw: r.get(6)?,
                    resync_cursor: r.get(7)?,
                    resync_token_raw: r.get(8)?,
                    done: r.get(9)?,
                    next_retry_at_ms: r.get(10)?,
                })
            },
        )
        .optional()
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca device_state: {e}")))?;

    let Some(b) = baris else {
        return Ok(None);
    };
    let tenant_id: [u8; 16] = b
        .tenant_id
        .try_into()
        .map_err(|_| ErrorUnduh::FormatRusak("tenant_id lokal bukan 16 byte".to_owned()))?;
    let store_id: [u8; 16] = b
        .store_id
        .try_into()
        .map_err(|_| ErrorUnduh::FormatRusak("store_id lokal bukan 16 byte".to_owned()))?;
    let device_id: [u8; 16] = b
        .device_id
        .try_into()
        .map_err(|_| ErrorUnduh::FormatRusak("device_id lokal bukan 16 byte".to_owned()))?;

    let epoch_lokal = parse_blob_16_opsional(b.epoch_raw, "server_restore_epoch")?;
    let token_lokal = parse_blob_16_opsional(b.token_raw, "sync_cursor_token")?;
    let resync_epoch = parse_blob_16_opsional(b.resync_epoch_raw, "resync_target_epoch")?;
    let resync_token = parse_blob_16_opsional(b.resync_token_raw, "resync_cursor_token")?;

    let (cursor, epoch, cursor_token, sedang_unduh_ulang) = if let Some(target) = resync_epoch {
        (b.resync_cursor, Some(target), resync_token, true)
    } else if b.sync_cursor > 0 && epoch_lokal.is_none() {
        // HP lama sebelum PR 4: langsung mulai unduh ulang dari cursor = 0 tanpa mengirim epoch.
        (0, None, None, true)
    } else {
        (b.sync_cursor, epoch_lokal, token_lokal, false)
    };

    Ok(Some(PermintaanUnduhLanjutan {
        tenant_id,
        store_id,
        device_id,
        cursor,
        limit: LIMIT_HALAMAN_UNDUH,
        epoch,
        cursor_token,
        sedang_unduh_ulang,
        initial_sync_done: b.done != 0,
        next_retry_at_ms: b.next_retry_at_ms,
    }))
}

fn parse_blob_16_opsional(
    raw: Option<Vec<u8>>,
    nama: &str,
) -> Result<Option<[u8; 16]>, ErrorUnduh> {
    match raw {
        None => Ok(None),
        Some(v) => {
            let arr: [u8; 16] = v
                .try_into()
                .map_err(|_| ErrorUnduh::Database(format!("{nama} lokal bukan 16 byte")))?;
            Ok(Some(arr))
        }
    }
}

/// Memulai atau mengulang bersih mode unduh ulang untuk `target_epoch` baru.
///
/// Mengosongkan kelima tabel `sync_staging_*` dan mereset `resync_cursor = 0` tanpa
/// menyentuh katalog aktif, `server_restore_epoch`, `sync_cursor`, penjualan, maupun antrean.
pub fn mulai_atau_ulang_unduh_ulang(
    conn: &mut Connection,
    target_epoch: [u8; 16],
) -> Result<(), ErrorUnduh> {
    if target_epoch == [0_u8; 16] {
        return Err(ErrorUnduh::EpochWajib);
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorUnduh::Database(format!("gagal memulai transaksi resync: {e}")))?;

    kosongkan_staging_tx(&tx)?;
    tx.execute(
        "UPDATE device_state \
         SET resync_target_epoch = ?1, resync_cursor = 0, resync_cursor_token = NULL \
         WHERE one = 1",
        params![&target_epoch[..]],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menyimpan resync_target_epoch: {e}")))?;

    tx.commit()
        .map_err(|e| ErrorUnduh::Database(format!("gagal commit mulai resync: {e}")))?;
    Ok(())
}

/// Mengurai byte mentah `DownlinkEnvelope` lalu menerapkannya ke tabel sementara staging.
pub fn terapkan_paket_staging_bytes(
    conn: &mut Connection,
    bytes_amplop: &[u8],
    sumber: SumberPaket,
    pemverifikasi: Option<&dyn PemverifikasiTandaTangan>,
    sekarang_ms: i64,
) -> Result<HasilTerapStaging, ErrorUnduh> {
    let batas_amplop = BATAS_MAKS_BYTE_PAKET.saturating_add(1_024);
    if bytes_amplop.len() > batas_amplop {
        return Err(ErrorUnduh::UkuranMelebihiBatas {
            ukuran: bytes_amplop.len(),
            batas: batas_amplop,
        });
    }
    let amplop = DownlinkEnvelope::decode(bytes_amplop)
        .map_err(|e| ErrorUnduh::FormatRusak(format!("gagal decode DownlinkEnvelope: {e}")))?;
    terapkan_paket_staging(conn, &amplop, sumber, pemverifikasi, sekarang_ms)
}

/// Menerapkan satu halaman paket unduh ulang ke tabel sementara `sync_staging_*`.
///
/// Katalog aktif hanya ditukar sekaligus (*atomic swap* `4B`) saat `has_more = false`
/// dan guard data kosong (`ADR-0035`) terpenuhi.
pub fn terapkan_paket_staging(
    conn: &mut Connection,
    amplop: &DownlinkEnvelope,
    sumber: SumberPaket,
    pemverifikasi: Option<&dyn PemverifikasiTandaTangan>,
    sekarang_ms: i64,
) -> Result<HasilTerapStaging, ErrorUnduh> {
    let paket = verifikasi_dan_urai_amplop(amplop, sumber, pemverifikasi)?;

    if paket.tenant_id.len() != 16 {
        return Err(ErrorUnduh::FormatRusak(
            "tenant_id pada paket wajib 16 byte".to_owned(),
        ));
    }
    if paket.store_id.len() != 16 {
        return Err(ErrorUnduh::FormatRusak(
            "store_id pada paket wajib 16 byte".to_owned(),
        ));
    }
    if paket.from_cursor < 0 {
        return Err(ErrorUnduh::PaketTidakKonsisten(
            "from_cursor tidak boleh negatif".to_owned(),
        ));
    }
    if paket.next_cursor < paket.from_cursor {
        return Err(ErrorUnduh::PaketTidakKonsisten(
            "next_cursor tidak boleh lebih kecil dari from_cursor".to_owned(),
        ));
    }
    let (paket_epoch, paket_token) = validasi_epoch_dan_token(&paket)?;

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorUnduh::Database(format!("gagal memulai transaksi staging: {e}")))?;

    struct BarisStagingState {
        tenant_lokal: Vec<u8>,
        store_lokal: Vec<u8>,
        device_id: Vec<u8>,
        resync_target_raw: Option<Vec<u8>>,
        resync_cursor_lokal: i64,
        retry_lama: i64,
    }
    let st = tx
        .query_row(
            "SELECT tenant_id, store_id, device_id, resync_target_epoch, resync_cursor, \
                    downlink_retry_count \
             FROM device_state WHERE one = 1",
            [],
            |r| {
                Ok(BarisStagingState {
                    tenant_lokal: r.get(0)?,
                    store_lokal: r.get(1)?,
                    device_id: r.get(2)?,
                    resync_target_raw: r.get(3)?,
                    resync_cursor_lokal: r.get(4)?,
                    retry_lama: r.get(5)?,
                })
            },
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca device_state: {e}")))?;

    if paket.tenant_id != st.tenant_lokal {
        return Err(ErrorUnduh::TenantTidakCocok);
    }
    if paket.store_id != st.store_lokal {
        return Err(ErrorUnduh::TokoTidakCocok);
    }

    let (target_epoch, resync_cursor_lokal) = match st.resync_target_raw {
        Some(ep_vec) => {
            let ep_lokal: [u8; 16] = ep_vec.try_into().map_err(|_| {
                ErrorUnduh::Database("resync_target_epoch lokal bukan 16 byte".to_owned())
            })?;
            if ep_lokal != paket_epoch {
                return Err(ErrorUnduh::EpochTidakCocok {
                    lokal: ep_lokal,
                    diterima: paket_epoch,
                });
            }
            (ep_lokal, st.resync_cursor_lokal)
        }
        None => {
            if paket.from_cursor != 0 {
                return Err(ErrorUnduh::CursorMelompat {
                    lokal: 0,
                    diterima: paket.from_cursor,
                });
            }
            kosongkan_staging_tx(&tx)?;
            (paket_epoch, 0)
        }
    };

    if paket.from_cursor > resync_cursor_lokal {
        return Err(ErrorUnduh::CursorMelompat {
            lokal: resync_cursor_lokal,
            diterima: paket.from_cursor,
        });
    }

    if paket.next_cursor < resync_cursor_lokal {
        if paket.has_more {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "has_more true tetapi cursor staging tidak maju".to_owned(),
            ));
        }
        return Ok(HasilTerapStaging::SudahDiterapkan {
            resync_cursor: resync_cursor_lokal,
        });
    }

    if paket.next_cursor == resync_cursor_lokal {
        if !paket.changes.is_empty() {
            if paket.from_cursor < resync_cursor_lokal && !paket.has_more {
                return Ok(HasilTerapStaging::SudahDiterapkan {
                    resync_cursor: resync_cursor_lokal,
                });
            }
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "paket staging memuat perubahan tetapi next_cursor tidak maju".to_owned(),
            ));
        }
        if paket.has_more {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "has_more true tetapi cursor staging tidak maju".to_owned(),
            ));
        }
    }

    let mut prev_seq = paket.from_cursor;
    let mut diterapkan: usize = 0;
    for perubahan in &paket.changes {
        if perubahan.change_seq <= 0 {
            return Err(ErrorUnduh::PaketTidakKonsisten(
                "change_seq wajib lebih besar dari 0".to_owned(),
            ));
        }
        if perubahan.change_seq <= prev_seq {
            return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                "change_seq tidak naik ketat: {} setelah {}",
                perubahan.change_seq, prev_seq
            )));
        }
        if perubahan.change_seq > paket.next_cursor {
            return Err(ErrorUnduh::PaketTidakKonsisten(format!(
                "change_seq {} melewati next_cursor {}",
                perubahan.change_seq, paket.next_cursor
            )));
        }
        prev_seq = perubahan.change_seq;
        if perubahan.change_seq <= resync_cursor_lokal {
            continue;
        }
        let tenant_lokal_arr: [u8; 16] =
            st.tenant_lokal.as_slice().try_into().map_err(|_| {
                ErrorUnduh::Database("tenant_id device_state bukan 16 byte".to_owned())
            })?;
        terapkan_satu_perubahan_staging(&tx, perubahan, &tenant_lokal_arr, &st.store_lokal)?;
        diterapkan = diterapkan.saturating_add(1);
    }

    if paket.has_more {
        let token_slice = paket_token.as_ref().map(|t| &t[..]);
        tx.execute(
            "UPDATE device_state \
             SET resync_target_epoch = ?1, resync_cursor = ?2, resync_cursor_token = ?3 \
             WHERE one = 1",
            params![&target_epoch[..], paket.next_cursor, token_slice],
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal memperbarui resync_cursor: {e}")))?;
        tx.commit()
            .map_err(|e| ErrorUnduh::Database(format!("gagal commit halaman staging: {e}")))?;
        return Ok(HasilTerapStaging::HalamanDisimpan {
            jumlah_perubahan: diterapkan,
            resync_cursor: paket.next_cursor,
        });
    }

    // Halaman terakhir: jalankan guard data kosong (ADR-0035 keputusan a).
    let jml_produk_aktif: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM sync_staging_product WHERE active = 1",
            [],
            |r| r.get(0),
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal memeriksa produk aktif staging: {e}")))?;
    let jml_user_aktif_berperan: i64 = tx
        .query_row(
            "SELECT COUNT(DISTINCT u.user_id) \
             FROM sync_staging_user u \
             JOIN sync_staging_role r ON r.user_id = u.user_id \
             WHERE u.active = 1 AND (r.store_id = X'' OR r.store_id = ?1)",
            params![&st.store_lokal[..]],
            |r| r.get(0),
        )
        .map_err(|e| {
            ErrorUnduh::Database(format!("gagal memeriksa pengguna aktif staging: {e}"))
        })?;

    if jml_produk_aktif == 0 || jml_user_aktif_berperan == 0 {
        let alasan = if jml_produk_aktif == 0 {
            "NO_ACTIVE_PRODUCT"
        } else {
            "NO_ACTIVE_USER_WITH_ROLE"
        };
        kosongkan_staging_tx(&tx)?;
        let retry_baru = st.retry_lama.saturating_add(1);
        let dev_id: [u8; 16] = st.device_id.try_into().unwrap_or([0_u8; 16]);
        let next_retry_at_ms =
            sekarang_ms.saturating_add(jeda_backoff_unduh_ms(retry_baru, &dev_id));
        tx.execute(
            "UPDATE device_state \
             SET resync_target_epoch = ?1, \
                 resync_cursor = 0, \
                 resync_cursor_token = NULL, \
                 downlink_last_error_code = ?2, \
                 downlink_retry_count = ?3, \
                 downlink_next_retry_at_ms = ?4 \
             WHERE one = 1",
            params![
                &target_epoch[..],
                KODE_ERROR_RESYNC_KOSONG,
                retry_baru,
                next_retry_at_ms
            ],
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal menyimpan backoff resync kosong: {e}")))?;
        tx.commit()
            .map_err(|e| ErrorUnduh::Database(format!("gagal commit tolak resync kosong: {e}")))?;
        return Ok(HasilTerapStaging::DitolakKosong {
            alasan,
            next_retry_at_ms,
        });
    }

    // Tukar data sekaligus (atomic swap 4B).
    tukar_staging_ke_aktif_tx(&tx, &st.store_lokal)?;
    kosongkan_staging_tx(&tx)?;

    let token_slice = paket_token.as_ref().map(|t| &t[..]);
    tx.execute(
        "UPDATE device_state \
         SET server_restore_epoch = ?1, \
             sync_cursor = ?2, \
             sync_cursor_token = ?3, \
             resync_target_epoch = NULL, \
             resync_cursor = 0, \
             resync_cursor_token = NULL, \
             initial_sync_done = 1, \
             downlink_last_at_ms = ?4, \
             downlink_last_error_code = NULL, \
             downlink_retry_count = 0, \
             downlink_next_retry_at_ms = NULL \
         WHERE one = 1",
        params![
            &target_epoch[..],
            paket.next_cursor,
            token_slice,
            sekarang_ms
        ],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menyelesaikan state atomic swap: {e}")))?;

    tx.commit()
        .map_err(|e| ErrorUnduh::Database(format!("gagal commit atomic swap: {e}")))?;

    Ok(HasilTerapStaging::SelesaiDitukar {
        jumlah_perubahan: diterapkan,
        sync_cursor: paket.next_cursor,
        server_restore_epoch: target_epoch,
    })
}

fn kosongkan_staging_tx(tx: &Transaction<'_>) -> Result<(), ErrorUnduh> {
    for sql in [
        "DELETE FROM sync_staging_barcode",
        "DELETE FROM sync_staging_price",
        "DELETE FROM sync_staging_role",
        "DELETE FROM sync_staging_product_unit",
        "DELETE FROM sync_staging_product",
        "DELETE FROM sync_staging_user",
        "DELETE FROM sync_staging_store_setting",
        "DELETE FROM sync_staging_server_enc_key",
    ] {
        tx.execute(sql, [])
            .map_err(|e| ErrorUnduh::Database(format!("gagal mengosongkan staging: {e}")))?;
    }
    Ok(())
}

fn terapkan_satu_perubahan_staging(
    tx: &Transaction<'_>,
    perubahan: &DownlinkChange,
    tenant_lokal: &[u8; 16],
    store_lokal: &[u8],
) -> Result<(), ErrorUnduh> {
    let op = ChangeOperation::try_from(perubahan.operation).map_err(|_| {
        ErrorUnduh::PaketTidakKonsisten(format!(
            "operasi perubahan tidak dikenal: {}",
            perubahan.operation
        ))
    })?;
    if op == ChangeOperation::ChangeOpUnspecified {
        return Err(ErrorUnduh::PaketTidakKonsisten(
            "operasi perubahan tidak boleh unspecified".to_owned(),
        ));
    }
    let entitas = perubahan
        .entity
        .as_ref()
        .ok_or_else(|| ErrorUnduh::PaketTidakKonsisten("entity perubahan kosong".to_owned()))?;

    match entitas {
        Entity::Product(p) => {
            cek_uuid_16(&p.product_id, "product_id")?;
            match op {
                ChangeOperation::ChangeOpUpsert => {
                    cek_teks_aman(&p.sku, "sku", 64, true)?;
                    cek_teks_aman(&p.name, "name", 200, true)?;
                    let extra = crate::master_barang_lokal::validasi_kolom_produk_baru(p)?;
                    let aktif: i64 = i64::from(p.active);
                    tx.execute(
                        "INSERT INTO sync_staging_product \
                         (product_id, sku, name, active, ownership_kind, primary_location, \
                          backup_location, track_expiry, expiry_alert_days, max_shrink_bps, min_stock_milli) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
                         ON CONFLICT(product_id) DO UPDATE SET \
                           sku = excluded.sku, name = excluded.name, active = excluded.active, \
                           ownership_kind = excluded.ownership_kind, \
                           primary_location = excluded.primary_location, \
                           backup_location = excluded.backup_location, \
                           track_expiry = excluded.track_expiry, \
                           expiry_alert_days = excluded.expiry_alert_days, \
                           max_shrink_bps = excluded.max_shrink_bps, \
                           min_stock_milli = excluded.min_stock_milli",
                        params![
                            p.product_id,
                            p.sku,
                            p.name,
                            aktif,
                            extra.ownership_kind,
                            extra.primary_location,
                            extra.backup_location,
                            extra.track_expiry,
                            extra.expiry_alert_days,
                            extra.max_shrink_bps,
                            extra.min_stock_milli,
                        ],
                    )
                    .map_err(|e| {
                        ErrorUnduh::Database(format!("gagal upsert staging product: {e}"))
                    })?;
                }
                ChangeOperation::ChangeOpDelete => {
                    tx.execute(
                        "UPDATE sync_staging_product SET active = 0 WHERE product_id = ?1",
                        params![p.product_id],
                    )
                    .map_err(|e| {
                        ErrorUnduh::Database(format!("gagal nonaktifkan staging product: {e}"))
                    })?;
                }
                ChangeOperation::ChangeOpUnspecified => {
                    return Err(ErrorUnduh::PaketTidakKonsisten(
                        "operasi produk unspecified".to_owned(),
                    ));
                }
            }
        }
        Entity::Barcode(b) => {
            cek_teks_aman(&b.code, "barcode", 64, true)?;
            match op {
                ChangeOperation::ChangeOpUpsert => {
                    cek_uuid_16(&b.product_id, "barcode.product_id")?;
                    tx.execute(
                        "INSERT INTO sync_staging_barcode (code, product_id) \
                         VALUES (?1, ?2) \
                         ON CONFLICT(code) DO UPDATE SET product_id = excluded.product_id",
                        params![b.code, b.product_id],
                    )
                    .map_err(|e| {
                        ErrorUnduh::Database(format!("gagal upsert staging barcode: {e}"))
                    })?;
                }
                ChangeOperation::ChangeOpDelete => {
                    tx.execute(
                        "DELETE FROM sync_staging_barcode WHERE code = ?1",
                        params![b.code],
                    )
                    .map_err(|e| {
                        ErrorUnduh::Database(format!("gagal delete staging barcode: {e}"))
                    })?;
                }
                ChangeOperation::ChangeOpUnspecified => {
                    return Err(ErrorUnduh::PaketTidakKonsisten(
                        "operasi barcode unspecified".to_owned(),
                    ));
                }
            }
        }
        Entity::Price(pr) => {
            cek_uuid_16(&pr.product_id, "price.product_id")?;
            match op {
                ChangeOperation::ChangeOpUpsert => {
                    if pr.amount_rp < 0 {
                        return Err(ErrorUnduh::PaketTidakKonsisten(
                            "amount_rp harga tidak boleh negatif".to_owned(),
                        ));
                    }
                    if let Some(valid_to) = pr.valid_to_ms
                        && valid_to < pr.valid_from_ms
                    {
                        return Err(ErrorUnduh::PaketTidakKonsisten(
                            "valid_to_ms lebih kecil dari valid_from_ms".to_owned(),
                        ));
                    }
                    tx.execute(
                        "INSERT INTO sync_staging_price (product_id, valid_from, valid_to, amount) \
                         VALUES (?1, ?2, ?3, ?4) \
                         ON CONFLICT(product_id, valid_from) DO UPDATE SET \
                           valid_to = excluded.valid_to, amount = excluded.amount",
                        params![
                            pr.product_id,
                            pr.valid_from_ms,
                            pr.valid_to_ms,
                            pr.amount_rp
                        ],
                    )
                    .map_err(|e| {
                        ErrorUnduh::Database(format!("gagal upsert staging price: {e}"))
                    })?;
                }
                ChangeOperation::ChangeOpDelete => {
                    tx.execute(
                        "DELETE FROM sync_staging_price WHERE product_id = ?1 AND valid_from = ?2",
                        params![pr.product_id, pr.valid_from_ms],
                    )
                    .map_err(|e| {
                        ErrorUnduh::Database(format!("gagal delete staging price: {e}"))
                    })?;
                }
                ChangeOperation::ChangeOpUnspecified => {
                    return Err(ErrorUnduh::PaketTidakKonsisten(
                        "operasi price unspecified".to_owned(),
                    ));
                }
            }
        }
        Entity::User(u) => {
            cek_uuid_16(&u.user_id, "user.user_id")?;
            match op {
                ChangeOperation::ChangeOpUpsert => {
                    cek_teks_aman(&u.name, "user.name", 200, true)?;
                    cek_teks_aman(&u.pin_hash, "user.pin_hash", 512, false)?;
                    let aktif: i64 = i64::from(u.active);
                    tx.execute(
                        "INSERT INTO sync_staging_user (user_id, name, pin_hash, active) \
                         VALUES (?1, ?2, ?3, ?4) \
                         ON CONFLICT(user_id) DO UPDATE SET \
                           name = excluded.name, pin_hash = excluded.pin_hash, active = excluded.active",
                        params![u.user_id, u.name, u.pin_hash, aktif],
                    )
                    .map_err(|e| ErrorUnduh::Database(format!("gagal upsert staging user: {e}")))?;
                }
                ChangeOperation::ChangeOpDelete => {
                    tx.execute(
                        "UPDATE sync_staging_user SET active = 0 WHERE user_id = ?1",
                        params![u.user_id],
                    )
                    .map_err(|e| {
                        ErrorUnduh::Database(format!("gagal nonaktifkan staging user: {e}"))
                    })?;
                }
                ChangeOperation::ChangeOpUnspecified => {
                    return Err(ErrorUnduh::PaketTidakKonsisten(
                        "operasi user unspecified".to_owned(),
                    ));
                }
            }
        }
        Entity::Role(r) => {
            cek_uuid_16(&r.user_id, "role.user_id")?;
            if !r.store_id.is_empty() && r.store_id.len() != 16 {
                return Err(ErrorUnduh::PaketTidakKonsisten(
                    "role.store_id wajib kosong atau 16 byte".to_owned(),
                ));
            }
            let peran_str = nama_peran_baku(r.role)?;
            match op {
                ChangeOperation::ChangeOpUpsert => {
                    tx.execute(
                        "INSERT INTO sync_staging_role (user_id, role, store_id) \
                         VALUES (?1, ?2, ?3) \
                         ON CONFLICT(user_id, role, store_id) DO NOTHING",
                        params![r.user_id, peran_str, r.store_id],
                    )
                    .map_err(|e| ErrorUnduh::Database(format!("gagal upsert staging role: {e}")))?;
                }
                ChangeOperation::ChangeOpDelete => {
                    tx.execute(
                        "DELETE FROM sync_staging_role \
                         WHERE user_id = ?1 AND role = ?2 AND store_id = ?3",
                        params![r.user_id, peran_str, r.store_id],
                    )
                    .map_err(|e| ErrorUnduh::Database(format!("gagal delete staging role: {e}")))?;
                }
                ChangeOperation::ChangeOpUnspecified => {
                    return Err(ErrorUnduh::PaketTidakKonsisten(
                        "operasi role unspecified".to_owned(),
                    ));
                }
            }
        }
        Entity::ServerEncKey(k) => {
            crate::kunci_server_lokal::terapkan_server_enc_key_tx(
                tx,
                op,
                k,
                tenant_lokal,
                crate::kunci_server_lokal::TabelKunciPublik::Staging,
            )?;
        }
        Entity::ProductUnit(u) => {
            crate::master_barang_lokal::terapkan_product_unit_tx(
                tx,
                op,
                u,
                crate::master_barang_lokal::TabelMasterBarang::Staging,
            )?;
        }
        Entity::StoreSetting(s) => {
            crate::master_barang_lokal::terapkan_store_setting_tx(
                tx,
                op,
                s,
                store_lokal,
                crate::master_barang_lokal::TabelMasterBarang::Staging,
            )?;
        }
    }
    Ok(())
}

fn tukar_staging_ke_aktif_tx(tx: &Transaction<'_>, store_lokal: &[u8]) -> Result<(), ErrorUnduh> {
    // 1. Bersihkan tabel anak terlebih dahulu agar aman terhadap Foreign Key.
    tx.execute("DELETE FROM barcode", [])
        .map_err(|e| ErrorUnduh::Database(format!("gagal membersihkan barcode: {e}")))?;
    tx.execute("DELETE FROM price", [])
        .map_err(|e| ErrorUnduh::Database(format!("gagal membersihkan price: {e}")))?;
    tx.execute("DELETE FROM role_assignment", [])
        .map_err(|e| ErrorUnduh::Database(format!("gagal membersihkan role_assignment: {e}")))?;

    // 2. Perbarui tabel induk terlebih dahulu.
    // Produk (4B + 4C.1): hanya upsert dan nonaktifkan produk lama, TIDAK PERNAH DELETE FROM product.
    tx.execute(
        "INSERT INTO product \
         (product_id, sku, name, active, ownership_kind, primary_location, \
          backup_location, track_expiry, expiry_alert_days, max_shrink_bps, min_stock_milli) \
         SELECT product_id, sku, name, active, ownership_kind, primary_location, \
                backup_location, track_expiry, expiry_alert_days, max_shrink_bps, min_stock_milli \
         FROM sync_staging_product \
         WHERE 1=1 \
         ON CONFLICT(product_id) DO UPDATE SET \
           sku = excluded.sku, name = excluded.name, active = excluded.active, \
           ownership_kind = excluded.ownership_kind, \
           primary_location = excluded.primary_location, \
           backup_location = excluded.backup_location, \
           track_expiry = excluded.track_expiry, \
           expiry_alert_days = excluded.expiry_alert_days, \
           max_shrink_bps = excluded.max_shrink_bps, \
           min_stock_milli = excluded.min_stock_milli",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal upsert product dari staging: {e}")))?;
    tx.execute(
        "UPDATE product SET active = 0 \
         WHERE product_id NOT IN (SELECT product_id FROM sync_staging_product) \
           AND local_pending_sync = 0",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menonaktifkan product lama: {e}")))?;

    // Pengguna: pertahankan failed_tries dan locked_until lokal, nonaktifkan yang hilang.
    tx.execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active) \
         SELECT user_id, name, 'cashier', pin_hash, active FROM sync_staging_user \
         WHERE 1=1 \
         ON CONFLICT(user_id) DO UPDATE SET \
           name = excluded.name, pin_hash = excluded.pin_hash, active = excluded.active",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal upsert app_user dari staging: {e}")))?;
    tx.execute(
        "UPDATE app_user SET active = 0 \
         WHERE user_id NOT IN (SELECT user_id FROM sync_staging_user)",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menonaktifkan app_user lama: {e}")))?;

    // 3. Salin tabel anak setelah induk lengkap.
    tx.execute(
        "INSERT INTO barcode (code, product_id) \
         SELECT code, product_id FROM sync_staging_barcode",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menyalin barcode dari staging: {e}")))?;
    tx.execute(
        "INSERT INTO price (product_id, valid_from, valid_to, amount) \
         SELECT product_id, valid_from, valid_to, amount FROM sync_staging_price",
        [],
    )
    .map_err(|e| ErrorUnduh::Database(format!("gagal menyalin price dari staging: {e}")))?;
    tx.execute(
        "INSERT INTO role_assignment (user_id, role, store_id) \
         SELECT user_id, role, store_id FROM sync_staging_role",
        [],
    )
    .map_err(|e| {
        ErrorUnduh::Database(format!("gagal menyalin role_assignment dari staging: {e}"))
    })?;

    // 3b. Salin satuan barang dan pengaturan toko dari staging setelah product lengkap.
    crate::master_barang_lokal::tukar_staging_master_barang_ke_aktif_tx(tx)?;

    // 4. Turunkan ulang app_user.role secara deterministik dari role_assignment terbaru.
    let daftar_user: Vec<Vec<u8>> = {
        let mut stmt = tx
            .prepare("SELECT user_id FROM app_user")
            .map_err(|e| ErrorUnduh::Database(format!("gagal membaca daftar app_user: {e}")))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, Vec<u8>>(0))
            .map_err(|e| ErrorUnduh::Database(format!("gagal memetakan user_id: {e}")))?;
        let mut hasil = Vec::new();
        for row in rows {
            hasil.push(row.map_err(|e| ErrorUnduh::Database(format!("baris user_id rusak: {e}")))?);
        }
        hasil
    };
    for user_id in daftar_user {
        sinkronkan_peran_pengguna(tx, &user_id, store_lokal)?;
    }

    // 5. Salin kunci publik enkripsi server dari staging secara atomik.
    crate::kunci_server_lokal::tukar_staging_kunci_ke_aktif_tx(tx)?;
    Ok(())
}
