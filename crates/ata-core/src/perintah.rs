//! Format perintah Protobuf dan rantai hash BLAKE3.
//!
//! Mengikuti `docs/Rancangan_Ata_teknis.md` bagian 2 dan
//! `docs/Rancangan_Ata_akuntansi.md` bagian 1 serta 7.
//!
//! Byte `header` dan `body` dibuat sekali saat perintah dibentuk, lalu disimpan
//! dan dikirim apa adanya agar hash tidak berubah karena urutan serialisasi.

use core::fmt;
use prost::Message;

include!(concat!(env!("OUT_DIR"), "/ata.perintah.v1.rs"));

/// Versi format perintah pertama.
pub const VERSI_FORMAT_V1: u32 = 1;

/// Versi format perintah 2: mendukung `SaleLine.locked_subtotal_rp` (beli per nominal).
pub const VERSI_FORMAT_V2: u32 = 2;

/// Konteks BLAKE3 `derive_key` untuk hash awal (genesis) tiap perangkat.
pub const KONTEKS_GENESIS_V1: &str = "pos.genesis.v1";

/// Konteks BLAKE3 `derive_key` untuk tiap mata rantai perintah.
pub const KONTEKS_RANTAI_V1: &str = "pos.chain.v1";

/// Panjang baku UUID dalam byte.
pub const PANJANG_ID: usize = 16;

/// Panjang baku hash BLAKE3 dalam byte.
pub const PANJANG_HASH: usize = 32;

/// Satu perintah yang sudah dikodekan ke byte Protobuf dan memiliki rantai hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerintahTersandi {
    /// Byte Protobuf `CommandHeader` (disimpan dan dikirim apa adanya).
    pub header: Vec<u8>,
    /// Byte Protobuf isi perintah sesuai `command_type`.
    pub body: Vec<u8>,
    /// Hash perintah sebelumnya (32 byte) atau `hash_awal` untuk perintah ke-1.
    pub prev_hash: [u8; PANJANG_HASH],
    /// Hash BLAKE3 perintah ini (32 byte).
    pub hash: [u8; PANJANG_HASH],
}

/// Kesalahan yang mungkin terjadi saat membuat atau memverifikasi perintah.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorPerintah {
    /// `format_version` belum dikenali.
    VersiTidakDidukung(u32),
    /// `device_seq` bernilai 0 (nomor urut wajib mulai dari 1).
    UrutanNol,
    /// `device_seq` tidak berurutan (melompat atau duplikat).
    UrutanTidakSesuai { diharapkan: u64, ditemukan: u64 },
    /// Panjang kolom ID bukan 16 byte.
    PanjangIdSalah {
        nama: &'static str,
        ditemukan: usize,
    },
    /// Panjang kolom hash bukan 32 byte.
    PanjangHashSalah {
        nama: &'static str,
        ditemukan: usize,
    },
    /// Nilai enum `CommandType` tidak dikenal atau belum dipilih.
    JenisPerintahTidakDikenal(i32),
    /// Jenis perintah resmi dikenal (tahap pilot) tetapi belum didukung versi ini.
    JenisPerintahBelumDidukung(i32),
    /// `business_date` tidak memenuhi format kalender `YYYYMMDD`.
    TanggalBisnisTidakValid(u32),
    /// Kategori `CASH_MOVE` tidak dikenal atau belum dipilih.
    KategoriKasTidakDikenal(i32),
    /// `CASH_MOVE` kategori `Lainnya` tidak memiliki catatan/alasan.
    AlasanWajib,
    /// Metode pembayaran tidak dikenal atau belum dipilih.
    MetodeBayarTidakDikenal(i32),
    /// Jenis checkpoint tidak dikenal atau belum dipilih.
    JenisCheckpointTidakDikenal(i32),
    /// Checkpoint tutup kasir wajib membawa tanda tangan pasca-kuantum (`sig_pqc`).
    TandaTanganPqcWajib,
    /// Panjang byte `header` atau `body` melebihi batas 4 byte (`u32::MAX`).
    DataTerlaluBesar { bagian: &'static str, ukuran: usize },
    /// Hash yang tersimpan tidak cocok dengan hasil hitung ulang.
    HashTidakCocok,
    /// `prev_hash` tidak tersambung dengan hash sebelumnya atau `hash_awal`.
    RantaiPutus { device_seq: u64 },
    /// Gagal membaca byte Protobuf (masukan rusak).
    DecodeProtobuf(String),
    /// Gagal menulis struct menjadi byte Protobuf.
    EncodeProtobuf(String),
}

impl fmt::Display for ErrorPerintah {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VersiTidakDidukung(v) => write!(f, "versi format {v} tidak didukung"),
            Self::UrutanNol => write!(f, "device_seq wajib mulai dari 1"),
            Self::UrutanTidakSesuai {
                diharapkan,
                ditemukan,
            } => write!(
                f,
                "urutan device_seq tidak sesuai: diharapkan {diharapkan}, ditemukan {ditemukan}"
            ),
            Self::PanjangIdSalah { nama, ditemukan } => {
                write!(f, "panjang {nama} harus 16 byte, ditemukan {ditemukan}")
            }
            Self::PanjangHashSalah { nama, ditemukan } => {
                write!(f, "panjang {nama} harus 32 byte, ditemukan {ditemukan}")
            }
            Self::JenisPerintahTidakDikenal(v) => {
                write!(f, "jenis perintah tidak dikenal: {v}")
            }
            Self::JenisPerintahBelumDidukung(v) => {
                write!(f, "jenis perintah belum didukung pada versi ini: {v}")
            }
            Self::TanggalBisnisTidakValid(t) => {
                write!(f, "tanggal bisnis tidak valid (YYYYMMDD): {t}")
            }
            Self::KategoriKasTidakDikenal(v) => {
                write!(f, "kategori kas tidak dikenal: {v}")
            }
            Self::AlasanWajib => {
                write!(f, "alasan wajib diisi untuk kategori kas Lainnya")
            }
            Self::MetodeBayarTidakDikenal(v) => {
                write!(f, "metode pembayaran tidak dikenal: {v}")
            }
            Self::JenisCheckpointTidakDikenal(v) => {
                write!(f, "jenis checkpoint tidak dikenal: {v}")
            }
            Self::TandaTanganPqcWajib => {
                write!(
                    f,
                    "tanda tangan pasca-kuantum wajib untuk checkpoint tutup kasir"
                )
            }
            Self::DataTerlaluBesar { bagian, ukuran } => {
                write!(f, "ukuran {bagian} terlalu besar untuk u32: {ukuran} byte")
            }
            Self::HashTidakCocok => write!(f, "hash perintah tidak cocok"),
            Self::RantaiPutus { device_seq } => {
                write!(f, "rantai hash putus pada device_seq {device_seq}")
            }
            Self::DecodeProtobuf(pesan) => write!(f, "gagal decode Protobuf: {pesan}"),
            Self::EncodeProtobuf(pesan) => write!(f, "gagal encode Protobuf: {pesan}"),
        }
    }
}

impl std::error::Error for ErrorPerintah {}

/// Menghitung hash awal (genesis) untuk satu perangkat.
///
/// Rumus: `BLAKE3_derive_key("pos.genesis.v1", tenant_id || device_id)`
#[must_use]
pub fn hash_awal(tenant_id: &[u8; PANJANG_ID], device_id: &[u8; PANJANG_ID]) -> [u8; PANJANG_HASH] {
    let mut bahan = [0u8; PANJANG_ID * 2];
    bahan[..PANJANG_ID].copy_from_slice(tenant_id);
    bahan[PANJANG_ID..].copy_from_slice(device_id);
    blake3::derive_key(KONTEKS_GENESIS_V1, &bahan)
}

/// Menghitung hash satu mata rantai perintah dari `prev_hash`, `header`, dan `body`.
///
/// Rumus:
/// `BLAKE3_derive_key("pos.chain.v1", prev_hash || len_le4(header) || header || len_le4(body) || body)`
pub fn hitung_hash(
    prev_hash: &[u8; PANJANG_HASH],
    header_bytes: &[u8],
    body_bytes: &[u8],
) -> Result<[u8; PANJANG_HASH], ErrorPerintah> {
    let len_header =
        u32::try_from(header_bytes.len()).map_err(|_| ErrorPerintah::DataTerlaluBesar {
            bagian: "header",
            ukuran: header_bytes.len(),
        })?;
    let len_body =
        u32::try_from(body_bytes.len()).map_err(|_| ErrorPerintah::DataTerlaluBesar {
            bagian: "body",
            ukuran: body_bytes.len(),
        })?;

    let total_kapasitas = PANJANG_HASH
        .saturating_add(4)
        .saturating_add(header_bytes.len())
        .saturating_add(4)
        .saturating_add(body_bytes.len());
    let mut bahan = Vec::with_capacity(total_kapasitas);
    bahan.extend_from_slice(prev_hash);
    bahan.extend_from_slice(&len_header.to_le_bytes());
    bahan.extend_from_slice(header_bytes);
    bahan.extend_from_slice(&len_body.to_le_bytes());
    bahan.extend_from_slice(body_bytes);

    Ok(blake3::derive_key(KONTEKS_RANTAI_V1, &bahan))
}

/// Membentuk satu `PerintahTersandi` dari header, body Protobuf, dan `prev_hash`.
///
/// Header dan body divalidasi lebih dulu, dikodekan sekali ke byte Protobuf,
/// lalu diikat dengan hash BLAKE3.
pub fn buat_perintah<B: Message>(
    header: &CommandHeader,
    body: &B,
    prev_hash: [u8; PANJANG_HASH],
) -> Result<PerintahTersandi, ErrorPerintah> {
    let jenis = validasi_header(header)?;
    let header_bytes = header.encode_to_vec();
    let body_bytes = body.encode_to_vec();

    // Validasi isi body sesuai jenis perintah agar perintah cacat tidak pernah lahir.
    validasi_body_bytes(jenis, header.format_version, &body_bytes)?;

    let hash = hitung_hash(&prev_hash, &header_bytes, &body_bytes)?;
    Ok(PerintahTersandi {
        header: header_bytes,
        body: body_bytes,
        prev_hash,
        hash,
    })
}

/// Memverifikasi satu perintah: memeriksa hash, decode header, dan validasi header & body.
///
/// Mengembalikan `CommandHeader` hasil decode jika semua pemeriksaan lolos.
pub fn verifikasi_perintah(perintah: &PerintahTersandi) -> Result<CommandHeader, ErrorPerintah> {
    let hash_hitung = hitung_hash(&perintah.prev_hash, &perintah.header, &perintah.body)?;
    if blake3::Hash::from_bytes(hash_hitung) != blake3::Hash::from_bytes(perintah.hash) {
        return Err(ErrorPerintah::HashTidakCocok);
    }

    let header = CommandHeader::decode(perintah.header.as_slice())
        .map_err(|e| ErrorPerintah::DecodeProtobuf(e.to_string()))?;
    let jenis = validasi_header(&header)?;
    validasi_body_bytes(jenis, header.format_version, &perintah.body)?;

    Ok(header)
}

/// Memverifikasi seluruh rantai perintah milik satu perangkat mulai dari `hash_awal`.
///
/// Memeriksa:
/// 1. `prev_hash` perintah ke-1 sama dengan `hash_awal(tenant_id, device_id)`.
/// 2. Setiap perintah lolos `verifikasi_perintah`.
/// 3. `device_seq` naik berurutan 1, 2, 3, ... tanpa lompat atau duplikat.
/// 4. `prev_hash` perintah berikutnya sama dengan `hash` perintah sebelumnya.
/// 5. `tenant_id` dan `device_id` di setiap header cocok dengan perangkat pemilik rantai.
pub fn verifikasi_rantai(
    tenant_id: &[u8; PANJANG_ID],
    device_id: &[u8; PANJANG_ID],
    rantai: &[PerintahTersandi],
) -> Result<(), ErrorPerintah> {
    let mut prev_diharapkan = hash_awal(tenant_id, device_id);
    let mut seq_diharapkan: u64 = 1;

    for perintah in rantai {
        let header = verifikasi_perintah(perintah)?;

        if header.device_seq != seq_diharapkan {
            return Err(ErrorPerintah::UrutanTidakSesuai {
                diharapkan: seq_diharapkan,
                ditemukan: header.device_seq,
            });
        }

        if header.tenant_id.as_slice() != tenant_id
            || header.device_id.as_slice() != device_id
            || blake3::Hash::from_bytes(perintah.prev_hash)
                != blake3::Hash::from_bytes(prev_diharapkan)
        {
            return Err(ErrorPerintah::RantaiPutus {
                device_seq: header.device_seq,
            });
        }

        prev_diharapkan = perintah.hash;
        seq_diharapkan = seq_diharapkan.saturating_add(1);
    }

    Ok(())
}

fn cek_id(nama: &'static str, nilai: &[u8]) -> Result<(), ErrorPerintah> {
    if nilai.len() != PANJANG_ID {
        return Err(ErrorPerintah::PanjangIdSalah {
            nama,
            ditemukan: nilai.len(),
        });
    }
    Ok(())
}

fn cek_hash(nama: &'static str, nilai: &[u8]) -> Result<(), ErrorPerintah> {
    if nilai.len() != PANJANG_HASH {
        return Err(ErrorPerintah::PanjangHashSalah {
            nama,
            ditemukan: nilai.len(),
        });
    }
    Ok(())
}

fn cek_tanggal_bisnis(tanggal: u32) -> Result<(), ErrorPerintah> {
    let tahun = tanggal / 10_000;
    let bulan = (tanggal / 100) % 100;
    let hari = tanggal % 100;
    if tahun < 2000 || !(1..=12).contains(&bulan) || !(1..=31).contains(&hari) {
        return Err(ErrorPerintah::TanggalBisnisTidakValid(tanggal));
    }
    Ok(())
}

fn validasi_header(header: &CommandHeader) -> Result<CommandType, ErrorPerintah> {
    if !matches!(header.format_version, VERSI_FORMAT_V1 | VERSI_FORMAT_V2) {
        return Err(ErrorPerintah::VersiTidakDidukung(header.format_version));
    }
    cek_id("tenant_id", &header.tenant_id)?;
    cek_id("store_id", &header.store_id)?;
    cek_id("device_id", &header.device_id)?;
    if header.device_seq == 0 {
        return Err(ErrorPerintah::UrutanNol);
    }
    cek_id("command_id", &header.command_id)?;

    let jenis = CommandType::try_from(header.command_type)
        .map_err(|_| ErrorPerintah::JenisPerintahTidakDikenal(header.command_type))?;
    if jenis == CommandType::Unspecified {
        return Err(ErrorPerintah::JenisPerintahTidakDikenal(
            header.command_type,
        ));
    }

    cek_tanggal_bisnis(header.business_date)?;
    cek_id("actor_user_id", &header.actor_user_id)?;

    Ok(jenis)
}

fn validasi_body_bytes(
    jenis: CommandType,
    format_version: u32,
    body_bytes: &[u8],
) -> Result<(), ErrorPerintah> {
    match jenis {
        CommandType::SessionOpen => {
            let body = SessionOpenBody::decode(body_bytes)
                .map_err(|e| ErrorPerintah::DecodeProtobuf(e.to_string()))?;
            cek_id("session_id", &body.session_id)?;
        }
        CommandType::SaleComplete => {
            let body = SaleCompleteBody::decode(body_bytes)
                .map_err(|e| ErrorPerintah::DecodeProtobuf(e.to_string()))?;
            cek_id("sale_id", &body.sale_id)?;
            cek_id("session_id", &body.session_id)?;
            for baris in &body.lines {
                cek_id("product_id", &baris.product_id)?;
                let ada_satuan = baris.unit_id.is_some()
                    || baris.unit_name.is_some()
                    || baris.conversion_milli.is_some();
                if (ada_satuan || baris.locked_subtotal_rp.is_some())
                    && format_version != VERSI_FORMAT_V2
                {
                    return Err(ErrorPerintah::DecodeProtobuf(format!(
                        "field satuan/locked_subtotal_rp hanya boleh pada format v2 (diterima v{format_version})"
                    )));
                }
                if ada_satuan {
                    match (&baris.unit_id, &baris.unit_name, baris.conversion_milli) {
                        (Some(uid), Some(uname), Some(konv)) => {
                            cek_id("unit_id", uid)?;
                            if uname.trim().is_empty() || uname.chars().any(char::is_control) {
                                return Err(ErrorPerintah::DecodeProtobuf(
                                    "unit_name wajib terisi dan tanpa karakter kontrol".to_owned(),
                                ));
                            }
                            if konv <= 0 {
                                return Err(ErrorPerintah::DecodeProtobuf(format!(
                                    "conversion_milli wajib > 0 (diterima {konv})"
                                )));
                            }
                        }
                        _ => {
                            return Err(ErrorPerintah::DecodeProtobuf(
                                "unit_id, unit_name, dan conversion_milli wajib diisi semua atau kosong semua".to_owned(),
                            ));
                        }
                    }
                }
            }
            for bayar in &body.payments {
                cek_id("payment_id", &bayar.payment_id)?;
                let metode = PaymentMethod::try_from(bayar.method)
                    .map_err(|_| ErrorPerintah::MetodeBayarTidakDikenal(bayar.method))?;
                if metode == PaymentMethod::Unspecified {
                    return Err(ErrorPerintah::MetodeBayarTidakDikenal(bayar.method));
                }
            }
        }
        CommandType::CashMove => {
            let body = CashMoveBody::decode(body_bytes)
                .map_err(|e| ErrorPerintah::DecodeProtobuf(e.to_string()))?;
            cek_id("movement_id", &body.movement_id)?;
            cek_id("session_id", &body.session_id)?;
            let kategori = CashMoveCategory::try_from(body.category)
                .map_err(|_| ErrorPerintah::KategoriKasTidakDikenal(body.category))?;
            if kategori == CashMoveCategory::Unspecified {
                return Err(ErrorPerintah::KategoriKasTidakDikenal(body.category));
            }
            if kategori == CashMoveCategory::Lainnya && body.reason.trim().is_empty() {
                return Err(ErrorPerintah::AlasanWajib);
            }
        }
        CommandType::SessionClose => {
            let body = SessionCloseBody::decode(body_bytes)
                .map_err(|e| ErrorPerintah::DecodeProtobuf(e.to_string()))?;
            cek_id("session_id", &body.session_id)?;
        }
        CommandType::Checkpoint => {
            let body = CheckpointBody::decode(body_bytes)
                .map_err(|e| ErrorPerintah::DecodeProtobuf(e.to_string()))?;
            let kind = CheckpointKind::try_from(body.kind)
                .map_err(|_| ErrorPerintah::JenisCheckpointTidakDikenal(body.kind))?;
            if kind == CheckpointKind::Unspecified {
                return Err(ErrorPerintah::JenisCheckpointTidakDikenal(body.kind));
            }
            cek_hash("chain_hash", &body.chain_hash)?;
            cek_hash("prev_checkpoint", &body.prev_checkpoint)?;
            cek_id("key_id", &body.key_id)?;
            if kind == CheckpointKind::Close && body.sig_pqc.is_empty() {
                return Err(ErrorPerintah::TandaTanganPqcWajib);
            }
        }
        CommandType::ProductCreate => {
            let body = ProductCreateBody::decode(body_bytes)
                .map_err(|e| ErrorPerintah::DecodeProtobuf(e.to_string()))?;
            crate::buat_barang::validasi_product_create(&body)
                .map_err(|e| ErrorPerintah::DecodeProtobuf(e.to_string()))?;
        }
        CommandType::Unspecified => {
            return Err(ErrorPerintah::JenisPerintahTidakDikenal(jenis as i32));
        }
        CommandType::PaymentRecord
        | CommandType::PaymentStatus
        | CommandType::SaleReturn
        | CommandType::SaleVoid
        | CommandType::PriceOverrideSet
        | CommandType::PriceOverrideRevoke => {
            // Jenis perintah tahap pilot belum diimplementasikan di MVP.
            return Err(ErrorPerintah::JenisPerintahBelumDidukung(jenis as i32));
        }
    }

    Ok(())
}
