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
    CursorMelompat { lokal: i64, diterima: i64 },
    PaketTidakKonsisten(String),
    PerangkatSudahTerdaftar,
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

    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorUnduh::Database(format!("gagal memulai transaksi IMMEDIATE: {e}")))?;

    let (tenant_lokal, store_lokal, sync_cursor_lokal): (Vec<u8>, Vec<u8>, i64) = tx
        .query_row(
            "SELECT tenant_id, store_id, sync_cursor FROM device_state WHERE one = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(|e| ErrorUnduh::Database(format!("gagal membaca device_state: {e}")))?;

    if paket.tenant_id != tenant_lokal {
        return Err(ErrorUnduh::TenantTidakCocok);
    }
    if paket.store_id != store_lokal {
        return Err(ErrorUnduh::TokoTidakCocok);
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

        terapkan_satu_perubahan(&tx, perubahan, &store_lokal, &mut user_terdampak_peran)?;
        diterapkan = diterapkan.saturating_add(1);
    }

    // Turunkan ulang app_user.role setelah seluruh RoleChange dan UserChange di paket selesai.
    for user_id in user_terdampak_peran {
        sinkronkan_peran_pengguna(&tx, &user_id, &store_lokal)?;
    }

    // Majukan sync_cursor hanya di akhir, tepat sebelum commit.
    tx.execute(
        "UPDATE device_state SET sync_cursor = ?1 WHERE one = 1",
        params![paket.next_cursor],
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
            let aktif: i64 = i64::from(p.active);
            tx.execute(
                "INSERT INTO product (product_id, sku, name, active) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(product_id) DO UPDATE SET \
                   sku = excluded.sku, \
                   name = excluded.name, \
                   active = excluded.active",
                params![p.product_id, p.sku, p.name, aktif],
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

    tx.commit()
        .map_err(|e| ErrorUnduh::Database(format!("gagal commit identitas perangkat: {e}")))?;
    Ok(())
}

/// Error jaringan saat mengunduh satu halaman arah turun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorUnduhJaringan {
    Sementara(String),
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
    ) -> Result<Vec<u8>, ErrorUnduhJaringan>;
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
