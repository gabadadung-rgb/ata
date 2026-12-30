//! Pengelolaan keranjang tersimpan dan pembayaran tunai (`PayCash`).
//!
//! Mengikuti `docs/Rancangan_Ata_teknis.md` bagian 2.3, 3, 4.1, 4.3,
//! `docs/Rancangan_Ata_revisi.md` bagian 5, 6, 7, 9, serta `ADR-0005`.

use core::fmt;

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

use crate::db::Database;
use crate::hitung_satuan::hitung_stok_dasar_milli;
use crate::perintah::{
    CommandHeader, CommandType, ErrorPerintah, PANJANG_HASH, PANJANG_ID, PaymentMethod,
    SaleCompleteBody, SaleLine, SalePayment, VERSI_FORMAT_V1, VERSI_FORMAT_V2, buat_perintah,
};
use crate::sesi::{
    ErrorSesi, baca_device_state, baca_sesi_terbuka, pastikan_pengguna_aktif,
    simpan_perintah_dan_majukan_state,
};
use crate::uang::{
    BarisKeranjang, Diskon, ErrorUang, JumlahMilli, RingkasanKeranjang, Rupiah, SKALA_MILLI,
    hitung_kembalian, hitung_nilai_baris, hitung_rincian_baris, hitung_total_keranjang,
};

/// Status siklus hidup keranjang di database lokal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKeranjang {
    Open,
    Held,
    Paid,
    Dropped,
}

impl StatusKeranjang {
    #[must_use]
    pub const fn ke_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Held => "held",
            Self::Paid => "paid",
            Self::Dropped => "dropped",
        }
    }

    #[must_use]
    pub fn dari_str_baku(nilai: &str) -> Option<Self> {
        match nilai {
            "open" => Some(Self::Open),
            "held" => Some(Self::Held),
            "paid" => Some(Self::Paid),
            "dropped" => Some(Self::Dropped),
            _ => None,
        }
    }
}

/// Rincian satu baris barang dalam keranjang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoBarisKeranjang {
    pub line_no: i64,
    pub product_id: [u8; PANJANG_ID],
    pub name: String,
    pub qty_milli: i64,
    pub unit_price: i64,
    pub discount: i64,
    pub nilai_kotor: i64,
    pub total_baris: i64,
    pub locked_subtotal_rp: Option<i64>,
    pub unit_id: Option<[u8; PANJANG_ID]>,
    pub unit_name: Option<String>,
    pub conversion_milli: Option<i64>,
}

/// Rincian lengkap keranjang beserta total yang sudah dihitung `ata-core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoKeranjang {
    pub cart_id: [u8; PANJANG_ID],
    pub sale_id: [u8; PANJANG_ID],
    pub revision: i64,
    pub state: StatusKeranjang,
    pub discount: i64,
    pub lines: Vec<InfoBarisKeranjang>,
    pub ringkasan: RingkasanKeranjang,
}

/// Masukan untuk membuat keranjang baru.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBuatKeranjang {
    pub cart_id: [u8; PANJANG_ID],
    pub sale_id: [u8; PANJANG_ID],
}

/// Masukan untuk menambah barang ke keranjang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputTambahBarang {
    pub cart_id: [u8; PANJANG_ID],
    pub expected_revision: i64,
    pub product_id: [u8; PANJANG_ID],
    pub qty_milli: i64,
    pub sekarang_ms: i64,
}

/// Masukan untuk mengubah jumlah barang pada satu baris keranjang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputUbahJumlah {
    pub cart_id: [u8; PANJANG_ID],
    pub expected_revision: i64,
    pub line_no: i64,
    pub qty_milli: i64,
}

/// Masukan untuk menghapus satu baris barang dari keranjang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputHapusBaris {
    pub cart_id: [u8; PANJANG_ID],
    pub expected_revision: i64,
    pub line_no: i64,
}

/// Masukan untuk mengatur diskon pada satu baris barang (E3: 0..=100% nilai kotor baris).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputAturDiskonBaris {
    pub cart_id: [u8; PANJANG_ID],
    pub expected_revision: i64,
    pub line_no: i64,
    pub diskon: Diskon,
}

/// Masukan untuk mengatur diskon tingkat keranjang (E3: 0..=100% setelah diskon baris).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputAturDiskonKeranjang {
    pub cart_id: [u8; PANJANG_ID],
    pub expected_revision: i64,
    pub diskon: Diskon,
}

/// Masukan untuk menahan, melanjutkan, atau membatalkan keranjang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputUbahStatusKeranjang {
    pub cart_id: [u8; PANJANG_ID],
    pub expected_revision: i64,
}

/// Masukan untuk menyelesaikan pembayaran tunai (`PayCash`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBayarTunai {
    pub command_id: [u8; PANJANG_ID],
    pub payment_id: [u8; PANJANG_ID],
    pub print_job_id: [u8; PANJANG_ID],
    pub cart_id: [u8; PANJANG_ID],
    pub expected_revision: i64,
    pub actor_user_id: [u8; PANJANG_ID],
    pub occurred_at_ms: i64,
    pub catalog_version: u64,
    pub paid: i64,
}

/// Hasil pembayaran tunai (`PayCash`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilBayarTunai {
    pub sale_id: [u8; PANJANG_ID],
    pub session_id: [u8; PANJANG_ID],
    pub device_seq: u64,
    pub receipt_no: String,
    pub total: i64,
    pub paid: i64,
    pub change_due: i64,
    pub hash: [u8; PANJANG_HASH],
    /// Bernilai `true` bila ini adalah ulangan (ketuk ganda) pada keranjang yang sudah `paid`.
    pub sudah_dibayar: bool,
}

/// Kesalahan yang mungkin terjadi pada operasi keranjang dan `PayCash`.
#[derive(Debug)]
pub enum ErrorPenjualan {
    Sesi(ErrorSesi),
    Uang(ErrorUang),
    Perintah(ErrorPerintah),
    KeranjangTidakDitemukan,
    KeranjangTidakTerbuka {
        status: StatusKeranjang,
    },
    KeranjangBukanDitahan,
    KeranjangKosong,
    /// Revisi keranjang yang dikirim pemanggil tidak cocok dengan revisi di database (`STALE_CART`).
    StaleCart {
        revisi_saat_ini: i64,
        revisi_diminta: i64,
    },
    BarisTidakDitemukan {
        line_no: i64,
    },
    ProdukTidakDitemukan,
    ProdukNonaktif,
    SatuanNonaktif {
        unit_name: String,
    },
    IsiSatuanBerubah {
        unit_name: String,
        lama_milli: i64,
        baru_milli: i64,
    },
    HargaTidakDitemukan,
    KodeTokoKosong,
    DataRusak(String),
    LuapanAritmetika,
    Sqlite(rusqlite::Error),
}

impl fmt::Display for ErrorPenjualan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sesi(e) => write!(f, "kesalahan sesi: {e}"),
            Self::Uang(e) => write!(f, "kesalahan uang: {e}"),
            Self::Perintah(e) => write!(f, "kesalahan perintah: {e}"),
            Self::KeranjangTidakDitemukan => write!(f, "keranjang tidak ditemukan"),
            Self::KeranjangTidakTerbuka { status } => {
                write!(f, "keranjang tidak berstatus open: {}", status.ke_str())
            }
            Self::KeranjangBukanDitahan => write!(f, "keranjang tidak sedang ditahan (held)"),
            Self::KeranjangKosong => write!(f, "keranjang masih kosong"),
            Self::StaleCart {
                revisi_saat_ini,
                revisi_diminta,
            } => write!(
                f,
                "STALE_CART: revisi keranjang berubah (diminta {revisi_diminta}, saat ini {revisi_saat_ini})"
            ),
            Self::BarisTidakDitemukan { line_no } => {
                write!(f, "baris keranjang {line_no} tidak ditemukan")
            }
            Self::ProdukTidakDitemukan => write!(f, "produk tidak ditemukan"),
            Self::ProdukNonaktif => write!(f, "produk tidak aktif"),
            Self::SatuanNonaktif { unit_name } => {
                write!(f, "satuan '{unit_name}' sudah tidak aktif")
            }
            Self::IsiSatuanBerubah {
                unit_name,
                lama_milli,
                baru_milli,
            } => write!(
                f,
                "isi satuan '{unit_name}' berubah dari {lama_milli} menjadi {baru_milli} milli"
            ),
            Self::HargaTidakDitemukan => write!(f, "harga aktif produk tidak ditemukan"),
            Self::KodeTokoKosong => write!(f, "store_code belum diisi di device_state"),
            Self::DataRusak(p) => write!(f, "data penjualan rusak: {p}"),
            Self::LuapanAritmetika => write!(f, "perhitungan melebihi batas i64"),
            Self::Sqlite(e) => write!(f, "kesalahan database: {e}"),
        }
    }
}

impl std::error::Error for ErrorPenjualan {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sesi(e) => Some(e),
            Self::Uang(e) => Some(e),
            Self::Perintah(e) => Some(e),
            Self::Sqlite(e) => Some(e),
            _ => None,
        }
    }
}

impl From<ErrorSesi> for ErrorPenjualan {
    fn from(value: ErrorSesi) -> Self {
        Self::Sesi(value)
    }
}

impl From<ErrorUang> for ErrorPenjualan {
    fn from(value: ErrorUang) -> Self {
        Self::Uang(value)
    }
}

impl From<ErrorPerintah> for ErrorPenjualan {
    fn from(value: ErrorPerintah) -> Self {
        Self::Perintah(value)
    }
}

impl From<rusqlite::Error> for ErrorPenjualan {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sqlite(value)
    }
}

/// Membuat keranjang baru dalam keadaan `open` dan `revision = 1`.
///
/// Sesuai aturan F1, wajib sudah ada sesi kasir yang terbuka.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika tidak ada sesi terbuka atau gagal menulis ke database.
pub fn buat_keranjang(
    db: &mut Database,
    input: &InputBuatKeranjang,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    // F1: wajib ada sesi kasir terbuka sebelum membuat keranjang.
    let _ = baca_sesi_terbuka(&tx)?;

    tx.execute(
        "INSERT INTO cart (cart_id, revision, state, sale_id, discount)
         VALUES (?1, 1, 'open', ?2, 0)",
        (&input.cart_id[..], &input.sale_id[..]),
    )?;

    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(info)
}

/// Membaca isi lengkap keranjang beserta subtotal, diskon, dan total akhir.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika keranjang tidak ditemukan atau datanya tidak valid.
pub fn baca_keranjang(
    db: &Database,
    cart_id: &[u8; PANJANG_ID],
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let conn = db.conn();
    let header = baca_header_keranjang_conn(conn, cart_id)?;
    let lines = baca_baris_keranjang_conn(conn, cart_id)?;
    hitung_info_keranjang(header, lines)
}

/// Menambahkan barang ke keranjang `open` dengan mengambil harga aktif saat `sekarang_ms`.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang (`STALE_CART`), status bukan `open`,
/// jumlah `<= 0`, produk tidak ditemukan/nonaktif, atau harga aktif tidak ditemukan.
pub fn tambah_barang(
    db: &mut Database,
    input: &InputTambahBarang,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    if input.qty_milli <= 0 {
        return Err(ErrorPenjualan::Uang(ErrorUang::JumlahHarusPositif {
            nilai: input.qty_milli,
        }));
    }

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    pastikan_open_dan_revisi(&header, input.expected_revision)?;

    let active: Option<i64> = tx
        .query_row(
            "SELECT active FROM product WHERE product_id = ?1",
            [&input.product_id[..]],
            |r| r.get(0),
        )
        .optional()?;
    match active {
        None => return Err(ErrorPenjualan::ProdukTidakDitemukan),
        Some(0) => return Err(ErrorPenjualan::ProdukNonaktif),
        Some(_) => {}
    }

    let harga: Option<i64> = tx
        .query_row(
            "SELECT amount FROM price
             WHERE product_id = ?1
               AND valid_from <= ?2
               AND (valid_to IS NULL OR ?2 < valid_to)
             ORDER BY valid_from DESC
             LIMIT 1",
            (&input.product_id[..], input.sekarang_ms),
            |r| r.get(0),
        )
        .optional()?;
    let Some(unit_price) = harga else {
        return Err(ErrorPenjualan::HargaTidakDitemukan);
    };

    // Jika produk yang sama dengan harga sama (dan tanpa diskon baris) sudah ada di keranjang,
    // gabungkan kuantitinya ke baris tersebut alih-alih membuat baris duplikat.
    let baris_lama: Option<(i64, i64)> = tx
        .query_row(
            "SELECT line_no, qty_milli FROM cart_line
             WHERE cart_id = ?1 AND product_id = ?2 AND unit_price = ?3
               AND discount = 0 AND discount_kind = 'nominal'
               AND unit_id IS NULL AND locked_subtotal_rp IS NULL
             ORDER BY line_no ASC
             LIMIT 1",
            (&input.cart_id[..], &input.product_id[..], unit_price),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    if let Some((line_no, qty_lama)) = baris_lama {
        let qty_baru = qty_lama
            .checked_add(input.qty_milli)
            .ok_or(ErrorPenjualan::Uang(ErrorUang::Overflow))?;
        let _ = hitung_nilai_baris(
            JumlahMilli::dari_i64(qty_baru),
            Rupiah::dari_i64(unit_price),
        )?;
        tx.execute(
            "UPDATE cart_line SET qty_milli = ?1 WHERE cart_id = ?2 AND line_no = ?3",
            (qty_baru, &input.cart_id[..], line_no),
        )?;
    } else {
        // Validasi nilai baris lebih awal agar overflow/harga negatif langsung tertangkap.
        let _ = hitung_nilai_baris(
            JumlahMilli::dari_i64(input.qty_milli),
            Rupiah::dari_i64(unit_price),
        )?;

        let next_line_no: i64 = tx.query_row(
            "SELECT COALESCE(MAX(line_no), 0) + 1 FROM cart_line WHERE cart_id = ?1",
            [&input.cart_id[..]],
            |r| r.get(0),
        )?;

        tx.execute(
            "INSERT INTO cart_line (cart_id, line_no, product_id, qty_milli, unit_price, discount)
             VALUES (?1, ?2, ?3, ?4, ?5, 0)",
            (
                &input.cart_id[..],
                next_line_no,
                &input.product_id[..],
                input.qty_milli,
                unit_price,
            ),
        )?;
    }

    selaraskan_diskon_keranjang(&tx, &input.cart_id, header.discount, header.jenis_diskon)?;
    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(info)
}

/// Masukan untuk menambah baris penjualan bersatuan atau beli per nominal (`format v2`).
///
/// Harga, `unit_name`, `conversion_milli`, dan `allow_fraction` **wajib dibaca dari database**
/// oleh `ata-core`, bukan dipercaya dari parameter pemanggil/UI.
/// Tepat satu dari `qty_milli` atau `nominal_terkunci_rp` harus diisi (`> 0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputTambahBarangSatuan {
    pub cart_id: [u8; PANJANG_ID],
    pub expected_revision: i64,
    pub product_id: [u8; PANJANG_ID],
    pub unit_id: [u8; PANJANG_ID],
    pub qty_milli: Option<i64>,
    pub nominal_terkunci_rp: Option<i64>,
    pub sekarang_ms: i64,
}

/// Hasil penambahan baris bersatuan/nominal lengkap dengan angka final dari database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilTambahBarangSatuan {
    pub keranjang: InfoKeranjang,
    pub unit_name: String,
    pub unit_price: i64,
    pub qty_milli: i64,
    pub line_total: i64,
}

/// Menambahkan baris penjualan bersatuan (mis. dus/karung) atau beli per nominal (`format v2`).
///
/// Snapshot `unit_id`, `unit_name`, dan `conversion_milli` selalu diambil dari `product_unit`
/// di database lalu disalin ke `sale_line` saat bayar agar riwayat tidak berubah.
pub fn tambah_barang_satuan(
    db: &mut Database,
    input: &InputTambahBarangSatuan,
) -> Result<HasilTambahBarangSatuan, ErrorPenjualan> {
    let is_nominal = match (input.qty_milli, input.nominal_terkunci_rp) {
        (Some(qty), None) => {
            if qty <= 0 {
                return Err(ErrorPenjualan::Uang(ErrorUang::JumlahHarusPositif {
                    nilai: qty,
                }));
            }
            false
        }
        (None, Some(nom)) => {
            if nom <= 0 {
                return Err(ErrorPenjualan::DataRusak(format!(
                    "nominal_terkunci_rp wajib > 0 (diterima {nom})"
                )));
            }
            true
        }
        _ => {
            return Err(ErrorPenjualan::DataRusak(
                "tepat satu dari qty_milli atau nominal_terkunci_rp harus diisi".to_owned(),
            ));
        }
    };

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    pastikan_open_dan_revisi(&header, input.expected_revision)?;

    let active: Option<i64> = tx
        .query_row(
            "SELECT active FROM product WHERE product_id = ?1",
            [&input.product_id[..]],
            |r| r.get(0),
        )
        .optional()?;
    match active {
        None => return Err(ErrorPenjualan::ProdukTidakDitemukan),
        Some(0) => return Err(ErrorPenjualan::ProdukNonaktif),
        Some(_) => {}
    }

    let unit_row: Option<(String, i64, Option<i64>, i64, i64)> = tx
        .query_row(
            "SELECT unit_name, conversion_milli, sell_price_rp, active, allow_fraction
             FROM product_unit
             WHERE unit_id = ?1 AND product_id = ?2",
            (&input.unit_id[..], &input.product_id[..]),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((unit_name, conversion_milli, sell_price_rp, unit_aktif, allow_fraction_i64)) =
        unit_row
    else {
        return Err(ErrorPenjualan::DataRusak(
            "satuan tidak ditemukan untuk barang tersebut".to_owned(),
        ));
    };
    if unit_aktif == 0 {
        return Err(ErrorPenjualan::SatuanNonaktif { unit_name });
    }
    if conversion_milli <= 0 {
        return Err(ErrorPenjualan::DataRusak(format!(
            "conversion_milli satuan '{unit_name}' tidak valid ({conversion_milli})"
        )));
    }
    let allow_fraction = allow_fraction_i64 != 0;

    let unit_price = if let Some(p) = sell_price_rp {
        p
    } else {
        let harga_dasar: Option<i64> = tx
            .query_row(
                "SELECT amount FROM price
                 WHERE product_id = ?1
                   AND valid_from <= ?2
                   AND (valid_to IS NULL OR ?2 < valid_to)
                 ORDER BY valid_from DESC
                 LIMIT 1",
                (&input.product_id[..], input.sekarang_ms),
                |r| r.get(0),
            )
            .optional()?;
        let Some(dasar) = harga_dasar else {
            return Err(ErrorPenjualan::HargaTidakDitemukan);
        };
        let pembilang = i128::from(dasar)
            .checked_mul(i128::from(conversion_milli))
            .ok_or(ErrorPenjualan::LuapanAritmetika)?;
        crate::uang::bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(SKALA_MILLI))?
    };
    if unit_price <= 0 {
        return Err(ErrorPenjualan::DataRusak(format!(
            "harga satuan '{unit_name}' wajib > 0 (diterima {unit_price})"
        )));
    }

    let (qty_milli, locked_subtotal_rp, line_total) = if is_nominal {
        if !allow_fraction {
            return Err(ErrorPenjualan::DataRusak(format!(
                "satuan '{unit_name}' tidak boleh dijual per nominal rupiah"
            )));
        }
        let nom = input.nominal_terkunci_rp.unwrap_or(0);
        let pembilang = i128::from(nom)
            .checked_mul(i128::from(SKALA_MILLI))
            .ok_or(ErrorPenjualan::LuapanAritmetika)?;
        let qty =
            crate::uang::bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(unit_price))?;
        if qty <= 0 {
            return Err(ErrorPenjualan::Uang(ErrorUang::JumlahHarusPositif {
                nilai: qty,
            }));
        }
        (qty, Some(nom), nom)
    } else {
        let qty = input.qty_milli.unwrap_or(0);
        if !allow_fraction && qty % SKALA_MILLI != 0 {
            return Err(ErrorPenjualan::DataRusak(format!(
                "satuan '{unit_name}' tidak boleh dijual pecahan"
            )));
        }
        let total =
            hitung_nilai_baris(JumlahMilli::dari_i64(qty), Rupiah::dari_i64(unit_price))?.nilai();
        (qty, None, total)
    };

    let _ = hitung_stok_dasar_milli(qty_milli, Some(conversion_milli))
        .map_err(|e| ErrorPenjualan::DataRusak(format!("satuan/jumlah tidak valid: {e}")))?;

    let next_line_no: i64 = tx.query_row(
        "SELECT COALESCE(MAX(line_no), 0) + 1 FROM cart_line WHERE cart_id = ?1",
        [&input.cart_id[..]],
        |r| r.get(0),
    )?;

    tx.execute(
        "INSERT INTO cart_line
         (cart_id, line_no, product_id, qty_milli, unit_price, discount,
          locked_subtotal_rp, unit_id, unit_name, conversion_milli)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9)",
        (
            &input.cart_id[..],
            next_line_no,
            &input.product_id[..],
            qty_milli,
            unit_price,
            locked_subtotal_rp,
            &input.unit_id[..],
            &unit_name,
            conversion_milli,
        ),
    )?;

    selaraskan_diskon_keranjang(&tx, &input.cart_id, header.discount, header.jenis_diskon)?;
    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(HasilTambahBarangSatuan {
        keranjang: info,
        unit_name,
        unit_price,
        qty_milli,
        line_total,
    })
}

/// Mengubah jumlah barang pada satu baris keranjang `open`.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang (`STALE_CART`), status bukan `open`,
/// baris tidak ditemukan, atau jumlah baru `<= 0`.
pub fn ubah_jumlah_baris(
    db: &mut Database,
    input: &InputUbahJumlah,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    if input.qty_milli <= 0 {
        return Err(ErrorPenjualan::Uang(ErrorUang::JumlahHarusPositif {
            nilai: input.qty_milli,
        }));
    }

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    pastikan_open_dan_revisi(&header, input.expected_revision)?;

    let baris_lama: Option<(i64, i64, String, i64)> = tx
        .query_row(
            "SELECT unit_price, discount, discount_kind, discount_bps
             FROM cart_line WHERE cart_id = ?1 AND line_no = ?2",
            (&input.cart_id[..], input.line_no),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((unit_price, diskon_lama, kind_str, bps_i64)) = baris_lama else {
        return Err(ErrorPenjualan::BarisTidakDitemukan {
            line_no: input.line_no,
        });
    };

    let nilai_kotor_baru = hitung_nilai_baris(
        JumlahMilli::dari_i64(input.qty_milli),
        Rupiah::dari_i64(unit_price),
    )?;
    let jenis_diskon_baris = baca_jenis_diskon(&kind_str, bps_i64)?;
    let diskon_baru = match jenis_diskon_baris {
        JenisDiskon::PersenBps(bps) => {
            crate::uang::hitung_diskon(nilai_kotor_baru, Diskon::PersenBps(bps))?.nilai()
        }
        // Untuk diskon nominal, bila melebihi nilai baris baru, batasi ke nilai baris baru.
        JenisDiskon::Nominal => diskon_lama.min(nilai_kotor_baru.nilai()),
    };

    tx.execute(
        "UPDATE cart_line SET qty_milli = ?1, discount = ?2
         WHERE cart_id = ?3 AND line_no = ?4",
        (
            input.qty_milli,
            diskon_baru,
            &input.cart_id[..],
            input.line_no,
        ),
    )?;

    selaraskan_diskon_keranjang(&tx, &input.cart_id, header.discount, header.jenis_diskon)?;
    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(info)
}

/// Menghapus satu baris dari keranjang `open`.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang (`STALE_CART`), status bukan `open`,
/// atau baris tidak ditemukan.
pub fn hapus_baris(
    db: &mut Database,
    input: &InputHapusBaris,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    pastikan_open_dan_revisi(&header, input.expected_revision)?;

    let terhapus = tx.execute(
        "DELETE FROM cart_line WHERE cart_id = ?1 AND line_no = ?2",
        (&input.cart_id[..], input.line_no),
    )?;
    if terhapus == 0 {
        return Err(ErrorPenjualan::BarisTidakDitemukan {
            line_no: input.line_no,
        });
    }

    selaraskan_diskon_keranjang(&tx, &input.cart_id, header.discount, header.jenis_diskon)?;
    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(info)
}

/// Mengatur diskon pada satu baris keranjang `open` (aturan E3: 0..=100% nilai kotor baris).
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang, status bukan `open`, baris tidak ditemukan,
/// atau diskon negatif / melebihi nilai baris.
pub fn atur_diskon_baris(
    db: &mut Database,
    input: &InputAturDiskonBaris,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    pastikan_open_dan_revisi(&header, input.expected_revision)?;

    let baris: Option<(i64, i64)> = tx
        .query_row(
            "SELECT qty_milli, unit_price FROM cart_line WHERE cart_id = ?1 AND line_no = ?2",
            (&input.cart_id[..], input.line_no),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((qty_milli, unit_price)) = baris else {
        return Err(ErrorPenjualan::BarisTidakDitemukan {
            line_no: input.line_no,
        });
    };

    let nilai_kotor = hitung_nilai_baris(
        JumlahMilli::dari_i64(qty_milli),
        Rupiah::dari_i64(unit_price),
    )?;
    let nilai_diskon = crate::uang::hitung_diskon(nilai_kotor, input.diskon)?;
    let (discount_kind, discount_bps) = encode_jenis_diskon(input.diskon);

    tx.execute(
        "UPDATE cart_line
         SET discount = ?1, discount_kind = ?2, discount_bps = ?3
         WHERE cart_id = ?4 AND line_no = ?5",
        (
            nilai_diskon.nilai(),
            discount_kind,
            discount_bps,
            &input.cart_id[..],
            input.line_no,
        ),
    )?;

    selaraskan_diskon_keranjang(&tx, &input.cart_id, header.discount, header.jenis_diskon)?;
    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(info)
}

/// Mengatur diskon tingkat keranjang `open` (aturan E3: 0..=100% setelah diskon baris).
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang, status bukan `open`,
/// atau diskon negatif / melebihi nilai keranjang setelah diskon baris.
pub fn atur_diskon_keranjang(
    db: &mut Database,
    input: &InputAturDiskonKeranjang,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    pastikan_open_dan_revisi(&header, input.expected_revision)?;

    let lines = baca_baris_keranjang_tx(&tx, &input.cart_id)?;
    let ringkasan_sebelum = hitung_total_dari_baris(&lines, 0)?;
    let nilai_diskon =
        crate::uang::hitung_diskon(ringkasan_sebelum.setelah_diskon_baris, input.diskon)?;
    let (discount_kind, discount_bps) = encode_jenis_diskon(input.diskon);

    tx.execute(
        "UPDATE cart SET discount = ?1, discount_kind = ?2, discount_bps = ?3 WHERE cart_id = ?4",
        (
            nilai_diskon.nilai(),
            discount_kind,
            discount_bps,
            &input.cart_id[..],
        ),
    )?;

    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(info)
}

/// Menahan keranjang (`open` -> `held`).
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang atau status bukan `open`.
pub fn tahan_keranjang(
    db: &mut Database,
    input: &InputUbahStatusKeranjang,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    ubah_status_keranjang(db, input, StatusKeranjang::Open, StatusKeranjang::Held)
}

/// Informasi perubahan harga satu produk saat keranjang `held` dilanjutkan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerubahanHargaBarang {
    pub product_id: [u8; PANJANG_ID],
    pub name: String,
    pub old_price: i64,
    pub new_price: i64,
}

/// Hasil melanjutkan keranjang `held` beserta daftar harga yang berubah.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilLanjutkanKeranjang {
    pub keranjang: InfoKeranjang,
    pub perubahan_harga: Vec<PerubahanHargaBarang>,
}

/// Melanjutkan keranjang yang ditahan (`held` -> `open`) tanpa menyegarkan harga.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang atau status bukan `held`.
pub fn lanjutkan_keranjang(
    db: &mut Database,
    input: &InputUbahStatusKeranjang,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    ubah_status_keranjang(db, input, StatusKeranjang::Held, StatusKeranjang::Open)
}

/// Melanjutkan keranjang yang ditahan (`held` -> `open`) sambil menyegarkan harga aktif.
///
/// Bila produk menjadi nonaktif atau tidak memiliki harga aktif pada `sekarang_ms`,
/// operasi ditolak tanpa mengubah keranjang. Bila harga berubah, diskon persen baris
/// dan diskon persen keranjang ikut dihitung ulang.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang, status bukan `held`,
/// produk nonaktif, atau harga aktif tidak ditemukan.
pub fn lanjutkan_keranjang_segar(
    db: &mut Database,
    input: &InputUbahStatusKeranjang,
    sekarang_ms: i64,
) -> Result<HasilLanjutkanKeranjang, ErrorPenjualan> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    if header.state != StatusKeranjang::Held {
        return Err(ErrorPenjualan::KeranjangBukanDitahan);
    }
    if header.revision != input.expected_revision {
        return Err(ErrorPenjualan::StaleCart {
            revisi_saat_ini: header.revision,
            revisi_diminta: input.expected_revision,
        });
    }

    struct BarisCekHarga {
        line_no: i64,
        product_id: [u8; PANJANG_ID],
        name: String,
        active: i64,
        qty_milli: i64,
        unit_price: i64,
        discount: i64,
        kind_str: String,
        bps_i64: i64,
        locked_subtotal_rp: Option<i64>,
        unit_id: Option<[u8; PANJANG_ID]>,
        unit_name: Option<String>,
        conversion_milli: Option<i64>,
    }

    let mut daftar_baris = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT cl.line_no, cl.product_id, p.name, p.active,
                    cl.qty_milli, cl.unit_price, cl.discount,
                    cl.discount_kind, cl.discount_bps,
                    cl.locked_subtotal_rp, cl.unit_id, cl.unit_name, cl.conversion_milli
             FROM cart_line cl
             JOIN product p ON p.product_id = cl.product_id
             WHERE cl.cart_id = ?1
             ORDER BY cl.line_no ASC",
        )?;
        let iter = stmt.query_map([&input.cart_id[..]], |r| {
            let line_no: i64 = r.get(0)?;
            let product_vec: Vec<u8> = r.get(1)?;
            let name: String = r.get(2)?;
            let active: i64 = r.get(3)?;
            let qty_milli: i64 = r.get(4)?;
            let unit_price: i64 = r.get(5)?;
            let discount: i64 = r.get(6)?;
            let kind_str: String = r.get(7)?;
            let bps_i64: i64 = r.get(8)?;
            let locked_subtotal_rp: Option<i64> = r.get(9)?;
            let unit_id_vec: Option<Vec<u8>> = r.get(10)?;
            let unit_name: Option<String> = r.get(11)?;
            let conversion_milli: Option<i64> = r.get(12)?;
            Ok((
                line_no,
                product_vec,
                name,
                active,
                qty_milli,
                unit_price,
                discount,
                kind_str,
                bps_i64,
                locked_subtotal_rp,
                unit_id_vec,
                unit_name,
                conversion_milli,
            ))
        })?;
        for item in iter {
            let (
                line_no,
                product_vec,
                name,
                active,
                qty_milli,
                unit_price,
                discount,
                kind_str,
                bps_i64,
                locked_subtotal_rp,
                unit_id_vec,
                unit_name,
                conversion_milli,
            ) = item?;
            let unit_id = match unit_id_vec {
                Some(v) => Some(slice_ke_16(&v, "unit_id")?),
                None => None,
            };
            daftar_baris.push(BarisCekHarga {
                line_no,
                product_id: slice_ke_16(&product_vec, "product_id")?,
                name,
                active,
                qty_milli,
                unit_price,
                discount,
                kind_str,
                bps_i64,
                locked_subtotal_rp,
                unit_id,
                unit_name,
                conversion_milli,
            });
        }
    }

    let mut perubahan_harga = Vec::new();
    let mut ada_harga_berubah = false;

    for baris in &daftar_baris {
        if baris.active == 0 {
            return Err(ErrorPenjualan::ProdukNonaktif);
        }

        let harga_baru: i64 = if let Some(uid) = baris.unit_id {
            let nama_satuan = baris.unit_name.clone().unwrap_or_default();
            let snapshot_konv = baris.conversion_milli.unwrap_or(SKALA_MILLI);
            let unit_row: Option<(i64, i64, Option<i64>)> = tx
                .query_row(
                    "SELECT active, conversion_milli, sell_price_rp
                     FROM product_unit
                     WHERE unit_id = ?1 AND product_id = ?2",
                    (&uid[..], &baris.product_id[..]),
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((unit_aktif, katalog_konv, sell_price_rp)) = unit_row else {
                return Err(ErrorPenjualan::SatuanNonaktif {
                    unit_name: nama_satuan,
                });
            };
            if unit_aktif == 0 {
                return Err(ErrorPenjualan::SatuanNonaktif {
                    unit_name: nama_satuan,
                });
            }
            if katalog_konv != snapshot_konv {
                return Err(ErrorPenjualan::IsiSatuanBerubah {
                    unit_name: nama_satuan,
                    lama_milli: snapshot_konv,
                    baru_milli: katalog_konv,
                });
            }
            if let Some(harga_satuan) = sell_price_rp {
                harga_satuan
            } else {
                let harga_dasar: Option<i64> = tx
                    .query_row(
                        "SELECT amount FROM price
                         WHERE product_id = ?1
                           AND valid_from <= ?2
                           AND (valid_to IS NULL OR ?2 < valid_to)
                         ORDER BY valid_from DESC
                         LIMIT 1",
                        (&baris.product_id[..], sekarang_ms),
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(dasar) = harga_dasar else {
                    return Err(ErrorPenjualan::HargaTidakDitemukan);
                };
                let pembilang = i128::from(dasar)
                    .checked_mul(i128::from(katalog_konv))
                    .ok_or(ErrorPenjualan::LuapanAritmetika)?;
                crate::uang::bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(SKALA_MILLI))?
            }
        } else {
            let harga_aktif: Option<i64> = tx
                .query_row(
                    "SELECT amount FROM price
                     WHERE product_id = ?1
                       AND valid_from <= ?2
                       AND (valid_to IS NULL OR ?2 < valid_to)
                     ORDER BY valid_from DESC
                     LIMIT 1",
                    (&baris.product_id[..], sekarang_ms),
                    |r| r.get(0),
                )
                .optional()?;
            let Some(h) = harga_aktif else {
                return Err(ErrorPenjualan::HargaTidakDitemukan);
            };
            h
        };

        if let Some(locked) = baris.locked_subtotal_rp {
            if harga_baru <= 0 {
                return Err(ErrorPenjualan::HargaTidakDitemukan);
            }
            // Baris nominal: total rupiah tetap terkunci, gram dihitung ulang dari harga terbaru.
            let pembilang = i128::from(locked)
                .checked_mul(i128::from(SKALA_MILLI))
                .ok_or(ErrorPenjualan::LuapanAritmetika)?;
            let qty_milli_baru =
                crate::uang::bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(harga_baru))?;
            if qty_milli_baru <= 0 {
                return Err(ErrorPenjualan::Uang(ErrorUang::JumlahHarusPositif {
                    nilai: qty_milli_baru,
                }));
            }
            if harga_baru != baris.unit_price || qty_milli_baru != baris.qty_milli {
                ada_harga_berubah = true;
                tx.execute(
                    "UPDATE cart_line SET unit_price = ?1, qty_milli = ?2
                     WHERE cart_id = ?3 AND line_no = ?4",
                    (
                        harga_baru,
                        qty_milli_baru,
                        &input.cart_id[..],
                        baris.line_no,
                    ),
                )?;
                perubahan_harga.push(PerubahanHargaBarang {
                    product_id: baris.product_id,
                    name: baris.name.clone(),
                    old_price: baris.unit_price,
                    new_price: harga_baru,
                });
            }
        } else if harga_baru != baris.unit_price {
            ada_harga_berubah = true;
            let nilai_kotor_baru = hitung_nilai_baris(
                JumlahMilli::dari_i64(baris.qty_milli),
                Rupiah::dari_i64(harga_baru),
            )?;
            let jenis_diskon_baris = baca_jenis_diskon(&baris.kind_str, baris.bps_i64)?;
            let diskon_baru = match jenis_diskon_baris {
                JenisDiskon::PersenBps(bps) => {
                    crate::uang::hitung_diskon(nilai_kotor_baru, Diskon::PersenBps(bps))?.nilai()
                }
                JenisDiskon::Nominal => baris.discount.min(nilai_kotor_baru.nilai()),
            };
            tx.execute(
                "UPDATE cart_line SET unit_price = ?1, discount = ?2
                 WHERE cart_id = ?3 AND line_no = ?4",
                (harga_baru, diskon_baru, &input.cart_id[..], baris.line_no),
            )?;
            perubahan_harga.push(PerubahanHargaBarang {
                product_id: baris.product_id,
                name: baris.name.clone(),
                old_price: baris.unit_price,
                new_price: harga_baru,
            });
        }
    }

    if ada_harga_berubah {
        selaraskan_diskon_keranjang(&tx, &input.cart_id, header.discount, header.jenis_diskon)?;
    }

    tx.execute(
        "UPDATE cart SET state = 'open' WHERE cart_id = ?1",
        [&input.cart_id[..]],
    )?;
    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;

    Ok(HasilLanjutkanKeranjang {
        keranjang: info,
        perubahan_harga,
    })
}

/// Membatalkan keranjang (`open` atau `held` -> `dropped`).
///
/// Pembatalan tidak memeriksa status aktif produk atau ketersediaan harga sehingga
/// keranjang `held` tetap selalu dapat dibersihkan oleh kasir.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] jika revisi usang atau status bukan `open`/`held`.
pub fn batalkan_keranjang(
    db: &mut Database,
    input: &InputUbahStatusKeranjang,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    if !matches!(header.state, StatusKeranjang::Open | StatusKeranjang::Held) {
        return Err(ErrorPenjualan::KeranjangTidakTerbuka {
            status: header.state,
        });
    }
    if header.revision != input.expected_revision {
        return Err(ErrorPenjualan::StaleCart {
            revisi_saat_ini: header.revision,
            revisi_diminta: input.expected_revision,
        });
    }

    tx.execute(
        "UPDATE cart SET state = 'dropped' WHERE cart_id = ?1",
        [&input.cart_id[..]],
    )?;
    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(info)
}

fn ubah_status_keranjang(
    db: &mut Database,
    input: &InputUbahStatusKeranjang,
    dari: StatusKeranjang,
    ke: StatusKeranjang,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;
    if header.state != dari {
        return Err(if dari == StatusKeranjang::Held {
            ErrorPenjualan::KeranjangBukanDitahan
        } else {
            ErrorPenjualan::KeranjangTidakTerbuka {
                status: header.state,
            }
        });
    }
    if header.revision != input.expected_revision {
        return Err(ErrorPenjualan::StaleCart {
            revisi_saat_ini: header.revision,
            revisi_diminta: input.expected_revision,
        });
    }

    tx.execute(
        "UPDATE cart SET state = ?1 WHERE cart_id = ?2",
        (ke.ke_str(), &input.cart_id[..]),
    )?;
    naikkan_revisi(&tx, &input.cart_id, header.revision)?;
    let info = baca_keranjang_tx(&tx, &input.cart_id)?;
    tx.commit()?;
    Ok(info)
}

/// Menyelesaikan pembayaran tunai (`PayCash`) dalam satu transaksi database (`BEGIN IMMEDIATE`).
///
/// Urutan aturan (sesuai `ADR-0005`):
/// 1. Cek status `paid` dulu (B1): jika sudah `paid`, langsung kembalikan penjualan lama.
/// 2. Pastikan status `open` dan `revision` cocok (`STALE_CART`).
/// 3. Pastikan pengguna aktif, ada sesi kasir terbuka (F1), `store_code` terisi (A1), dan keranjang tidak kosong.
/// 4. Hitung total dan kembalian memakai `ata-core::uang` (tanpa float).
/// 5. Tulis `sale`, `sale_line`, `stock_local` (C1 & D1), `command` (`SALE_COMPLETE` + BLAKE3),
///    `print_job`, majukan `device_state`, dan ubah `cart.state` menjadi `paid`.
///
/// # Errors
/// Mengembalikan [`ErrorPenjualan`] bila validasi gagal; seluruh perubahan otomatis di-rollback.
pub fn bayar_tunai(
    db: &mut Database,
    input: &InputBayarTunai,
) -> Result<HasilBayarTunai, ErrorPenjualan> {
    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let header = baca_header_keranjang_tx(&tx, &input.cart_id)?;

    // B1: cek status paid terlebih dahulu sebelum cek revision agar ketuk ganda selalu idempoten.
    if header.state == StatusKeranjang::Paid {
        let hasil = baca_hasil_sale_sudah_bayar(&tx, &header.sale_id)?;
        tx.commit()?;
        return Ok(hasil);
    }

    pastikan_open_dan_revisi(&header, input.expected_revision)?;

    let _ = pastikan_pengguna_aktif(&tx, &input.actor_user_id)?;
    let (session_id, business_date, _) = baca_sesi_terbuka(&tx)?;
    let state = baca_device_state(&tx)?;
    if state.store_code.trim().is_empty() {
        return Err(ErrorPenjualan::KodeTokoKosong);
    }

    let lines = baca_baris_keranjang_tx(&tx, &input.cart_id)?;
    if lines.is_empty() {
        return Err(ErrorPenjualan::KeranjangKosong);
    }

    let ringkasan = hitung_total_dari_baris(&lines, header.discount)?;
    let total = ringkasan.total;
    let paid = Rupiah::dari_i64(input.paid);
    let change_due = hitung_kembalian(total, paid)?;

    // A1: nomor struk berurutan per business_date mulai dari 1.
    let urutan_hari: i64 = tx.query_row(
        "SELECT count(*) + 1
         FROM sale s
         JOIN cash_session cs ON cs.session_id = s.session_id
         WHERE cs.business_date = ?1",
        [i64::from(business_date)],
        |r| r.get(0),
    )?;
    let receipt_no = format!(
        "{}-{}-{}-{}",
        state.store_code, state.device_code, business_date, urutan_hari
    );

    let seq_i64 = i64::try_from(state.next_seq).map_err(|_| ErrorPenjualan::LuapanAritmetika)?;

    tx.execute(
        "INSERT INTO sale
         (sale_id, session_id, device_seq, receipt_no, total, paid, change_due, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (
            &header.sale_id[..],
            &session_id[..],
            seq_i64,
            &receipt_no,
            total.nilai(),
            paid.nilai(),
            change_due.nilai(),
            input.occurred_at_ms,
        ),
    )?;

    let mut proto_lines = Vec::with_capacity(lines.len());
    let mut ada_fitur_v2 = false;
    for baris in &lines {
        let unit_id_slice = baris.unit_id.as_ref().map(|u| &u[..]);
        if baris.locked_subtotal_rp.is_some()
            || baris.unit_id.is_some()
            || baris.unit_name.is_some()
            || baris.conversion_milli.is_some()
        {
            ada_fitur_v2 = true;
        }
        tx.execute(
            "INSERT INTO sale_line
             (sale_id, line_no, product_id, name, qty_milli, unit_price, discount, tax,
              locked_subtotal_rp, unit_id, unit_name, conversion_milli)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?9, ?10, ?11)",
            (
                &header.sale_id[..],
                baris.line_no,
                &baris.product_id[..],
                &baris.name,
                baris.qty_milli,
                baris.unit_price,
                baris.discount,
                baris.locked_subtotal_rp,
                unit_id_slice,
                baris.unit_name.as_deref(),
                baris.conversion_milli,
            ),
        )?;

        // C1 & D1: stok boleh minus; potong stok memakai fungsi bersama (i128, ADR-0043).
        let stok_keluar = hitung_stok_dasar_milli(baris.qty_milli, baris.conversion_milli)
            .map_err(|e| ErrorPenjualan::DataRusak(format!("gagal hitung stok dasar: {e}")))?;
        let neg_qty = stok_keluar
            .checked_neg()
            .ok_or(ErrorPenjualan::LuapanAritmetika)?;
        tx.execute(
            "INSERT INTO stock_local (product_id, qty_milli)
             VALUES (?1, ?2)
             ON CONFLICT(product_id) DO UPDATE
             SET qty_milli = stock_local.qty_milli - ?3",
            (&baris.product_id[..], neg_qty, stok_keluar),
        )?;

        let line_no_u32 = u32::try_from(baris.line_no)
            .map_err(|_| ErrorPenjualan::DataRusak("line_no di luar batas u32".to_owned()))?;
        proto_lines.push(SaleLine {
            line_no: line_no_u32,
            product_id: baris.product_id.to_vec(),
            name: baris.name.clone(),
            qty_milli: baris.qty_milli,
            unit_price: baris.unit_price,
            discount: baris.discount,
            tax: 0,
            locked_subtotal_rp: baris.locked_subtotal_rp,
            unit_id: baris.unit_id.map(|u| u.to_vec()),
            unit_name: baris.unit_name.clone(),
            conversion_milli: baris.conversion_milli,
        });
    }

    let format_version = if ada_fitur_v2 {
        VERSI_FORMAT_V2
    } else {
        VERSI_FORMAT_V1
    };
    let cmd_header = CommandHeader {
        format_version,
        tenant_id: state.tenant_id.to_vec(),
        store_id: state.store_id.to_vec(),
        device_id: state.device_id.to_vec(),
        device_seq: state.next_seq,
        command_id: input.command_id.to_vec(),
        command_type: CommandType::SaleComplete as i32,
        occurred_at_ms: input.occurred_at_ms,
        business_date,
        catalog_version: input.catalog_version,
        actor_user_id: input.actor_user_id.to_vec(),
    };
    let cmd_body = SaleCompleteBody {
        sale_id: header.sale_id.to_vec(),
        session_id: session_id.to_vec(),
        receipt_no: receipt_no.clone(),
        lines: proto_lines,
        payments: vec![SalePayment {
            payment_id: input.payment_id.to_vec(),
            method: PaymentMethod::Cash as i32,
            amount: total.nilai(),
            provider: String::new(),
            provider_ref: String::new(),
        }],
        total: total.nilai(),
        paid: paid.nilai(),
        change_due: change_due.nilai(),
        cart_discount: header.discount,
    };
    let perintah = buat_perintah(&cmd_header, &cmd_body, state.head_hash)?;
    simpan_perintah_dan_majukan_state(&tx, state.next_seq, &input.command_id, &perintah)?;

    tx.execute(
        "INSERT INTO print_job (job_id, sale_id, state) VALUES (?1, ?2, 'waiting')",
        (&input.print_job_id[..], &header.sale_id[..]),
    )?;

    let next_rev = header
        .revision
        .checked_add(1)
        .ok_or(ErrorPenjualan::LuapanAritmetika)?;
    tx.execute(
        "UPDATE cart SET state = 'paid', revision = ?1 WHERE cart_id = ?2",
        (next_rev, &input.cart_id[..]),
    )?;

    tx.commit()?;

    Ok(HasilBayarTunai {
        sale_id: header.sale_id,
        session_id,
        device_seq: state.next_seq,
        receipt_no,
        total: total.nilai(),
        paid: paid.nilai(),
        change_due: change_due.nilai(),
        hash: perintah.hash,
        sudah_dibayar: false,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JenisDiskon {
    Nominal,
    PersenBps(u16),
}

const fn encode_jenis_diskon(diskon: Diskon) -> (&'static str, i64) {
    match diskon {
        Diskon::Nominal(_) => ("nominal", 0),
        Diskon::PersenBps(bps) => ("percent_bps", bps as i64),
    }
}

fn baca_jenis_diskon(kind: &str, bps_i64: i64) -> Result<JenisDiskon, ErrorPenjualan> {
    match kind {
        "nominal" => Ok(JenisDiskon::Nominal),
        "percent_bps" => {
            let bps = u16::try_from(bps_i64).map_err(|_| {
                ErrorPenjualan::DataRusak(format!("discount_bps di luar batas u16: {bps_i64}"))
            })?;
            if bps > 10_000 {
                return Err(ErrorPenjualan::DataRusak(format!(
                    "discount_bps melebihi 10000: {bps}"
                )));
            }
            Ok(JenisDiskon::PersenBps(bps))
        }
        other => Err(ErrorPenjualan::DataRusak(format!(
            "discount_kind tidak dikenal: {other}"
        ))),
    }
}

struct HeaderKeranjang {
    cart_id: [u8; PANJANG_ID],
    sale_id: [u8; PANJANG_ID],
    revision: i64,
    state: StatusKeranjang,
    discount: i64,
    jenis_diskon: JenisDiskon,
}

struct BarisMentah {
    line_no: i64,
    product_id: [u8; PANJANG_ID],
    name: String,
    qty_milli: i64,
    unit_price: i64,
    discount: i64,
    locked_subtotal_rp: Option<i64>,
    unit_id: Option<[u8; PANJANG_ID]>,
    unit_name: Option<String>,
    conversion_milli: Option<i64>,
}

fn pastikan_open_dan_revisi(
    header: &HeaderKeranjang,
    expected_revision: i64,
) -> Result<(), ErrorPenjualan> {
    if header.state != StatusKeranjang::Open {
        return Err(ErrorPenjualan::KeranjangTidakTerbuka {
            status: header.state,
        });
    }
    if header.revision != expected_revision {
        return Err(ErrorPenjualan::StaleCart {
            revisi_saat_ini: header.revision,
            revisi_diminta: expected_revision,
        });
    }
    Ok(())
}

fn baca_header_keranjang_tx(
    tx: &Transaction<'_>,
    cart_id: &[u8; PANJANG_ID],
) -> Result<HeaderKeranjang, ErrorPenjualan> {
    baca_header_keranjang_conn(tx, cart_id)
}

fn baca_header_keranjang_conn(
    conn: &rusqlite::Connection,
    cart_id: &[u8; PANJANG_ID],
) -> Result<HeaderKeranjang, ErrorPenjualan> {
    let baris: Option<(Vec<u8>, i64, String, i64, String, i64)> = conn
        .query_row(
            "SELECT sale_id, revision, state, discount, discount_kind, discount_bps
             FROM cart WHERE cart_id = ?1",
            [&cart_id[..]],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?;
    let Some((sale_vec, revision, state_str, discount, kind_str, bps_i64)) = baris else {
        return Err(ErrorPenjualan::KeranjangTidakDitemukan);
    };
    let state = StatusKeranjang::dari_str_baku(&state_str).ok_or_else(|| {
        ErrorPenjualan::DataRusak(format!("status cart tidak dikenal: {state_str}"))
    })?;
    let jenis_diskon = baca_jenis_diskon(&kind_str, bps_i64)?;
    Ok(HeaderKeranjang {
        cart_id: *cart_id,
        sale_id: slice_ke_16(&sale_vec, "sale_id")?,
        revision,
        state,
        discount,
        jenis_diskon,
    })
}

fn baca_baris_keranjang_tx(
    tx: &Transaction<'_>,
    cart_id: &[u8; PANJANG_ID],
) -> Result<Vec<BarisMentah>, ErrorPenjualan> {
    baca_baris_keranjang_conn(tx, cart_id)
}

fn baca_baris_keranjang_conn(
    conn: &rusqlite::Connection,
    cart_id: &[u8; PANJANG_ID],
) -> Result<Vec<BarisMentah>, ErrorPenjualan> {
    let mut stmt = conn.prepare(
        "SELECT cl.line_no, cl.product_id, p.name, cl.qty_milli, cl.unit_price, cl.discount,
                cl.locked_subtotal_rp, cl.unit_id, cl.unit_name, cl.conversion_milli
         FROM cart_line cl
         JOIN product p ON p.product_id = cl.product_id
         WHERE cl.cart_id = ?1
         ORDER BY cl.line_no",
    )?;
    let iter = stmt.query_map([&cart_id[..]], |r| {
        let line_no: i64 = r.get(0)?;
        let product_vec: Vec<u8> = r.get(1)?;
        let name: String = r.get(2)?;
        let qty_milli: i64 = r.get(3)?;
        let unit_price: i64 = r.get(4)?;
        let discount: i64 = r.get(5)?;
        let locked_subtotal_rp: Option<i64> = r.get(6)?;
        let unit_id_vec: Option<Vec<u8>> = r.get(7)?;
        let unit_name: Option<String> = r.get(8)?;
        let conversion_milli: Option<i64> = r.get(9)?;
        Ok((
            line_no,
            product_vec,
            name,
            qty_milli,
            unit_price,
            discount,
            locked_subtotal_rp,
            unit_id_vec,
            unit_name,
            conversion_milli,
        ))
    })?;

    let mut hasil = Vec::new();
    for item in iter {
        let (
            line_no,
            product_vec,
            name,
            qty_milli,
            unit_price,
            discount,
            locked_subtotal_rp,
            unit_id_vec,
            unit_name,
            conversion_milli,
        ) = item?;
        let unit_id = match unit_id_vec {
            Some(v) => Some(slice_ke_16(&v, "unit_id")?),
            None => None,
        };
        hasil.push(BarisMentah {
            line_no,
            product_id: slice_ke_16(&product_vec, "product_id")?,
            name,
            qty_milli,
            unit_price,
            discount,
            locked_subtotal_rp,
            unit_id,
            unit_name,
            conversion_milli,
        });
    }
    Ok(hasil)
}

fn baca_keranjang_tx(
    tx: &Transaction<'_>,
    cart_id: &[u8; PANJANG_ID],
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let header = baca_header_keranjang_tx(tx, cart_id)?;
    let lines = baca_baris_keranjang_tx(tx, cart_id)?;
    hitung_info_keranjang(header, lines)
}

fn baris_ke_uang(b: &BarisMentah) -> BarisKeranjang {
    if let Some(locked) = b.locked_subtotal_rp {
        BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(SKALA_MILLI),
            harga_satuan: Rupiah::dari_i64(locked),
            diskon: Diskon::Nominal(Rupiah::dari_i64(b.discount)),
        }
    } else {
        BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(b.qty_milli),
            harga_satuan: Rupiah::dari_i64(b.unit_price),
            diskon: Diskon::Nominal(Rupiah::dari_i64(b.discount)),
        }
    }
}

fn hitung_info_keranjang(
    header: HeaderKeranjang,
    lines: Vec<BarisMentah>,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let mut info_lines = Vec::with_capacity(lines.len());
    for b in &lines {
        let rincian = hitung_rincian_baris(baris_ke_uang(b))?;
        info_lines.push(InfoBarisKeranjang {
            line_no: b.line_no,
            product_id: b.product_id,
            name: b.name.clone(),
            qty_milli: b.qty_milli,
            unit_price: b.unit_price,
            discount: b.discount,
            nilai_kotor: rincian.nilai_kotor.nilai(),
            total_baris: rincian.total_baris.nilai(),
            locked_subtotal_rp: b.locked_subtotal_rp,
            unit_id: b.unit_id,
            unit_name: b.unit_name.clone(),
            conversion_milli: b.conversion_milli,
        });
    }
    let ringkasan = hitung_total_dari_baris(&lines, header.discount)?;
    Ok(InfoKeranjang {
        cart_id: header.cart_id,
        sale_id: header.sale_id,
        revision: header.revision,
        state: header.state,
        discount: header.discount,
        lines: info_lines,
        ringkasan,
    })
}

fn hitung_total_dari_baris(
    lines: &[BarisMentah],
    cart_discount: i64,
) -> Result<RingkasanKeranjang, ErrorPenjualan> {
    let mut baris_uang = Vec::with_capacity(lines.len());
    for b in lines {
        baris_uang.push(baris_ke_uang(b));
    }
    Ok(hitung_total_keranjang(
        &baris_uang,
        Diskon::Nominal(Rupiah::dari_i64(cart_discount)),
    )?)
}

fn selaraskan_diskon_keranjang(
    tx: &Transaction<'_>,
    cart_id: &[u8; PANJANG_ID],
    diskon_saat_ini: i64,
    jenis_diskon: JenisDiskon,
) -> Result<(), ErrorPenjualan> {
    let lines = baca_baris_keranjang_tx(tx, cart_id)?;
    let ringkasan = hitung_total_dari_baris(&lines, 0)?;
    let batas = ringkasan.setelah_diskon_baris;
    let diskon_baru = match jenis_diskon {
        JenisDiskon::PersenBps(bps) => {
            crate::uang::hitung_diskon(batas, Diskon::PersenBps(bps))?.nilai()
        }
        JenisDiskon::Nominal => diskon_saat_ini.min(batas.nilai()),
    };
    if diskon_baru != diskon_saat_ini {
        tx.execute(
            "UPDATE cart SET discount = ?1 WHERE cart_id = ?2",
            (diskon_baru, &cart_id[..]),
        )?;
    }
    Ok(())
}

fn naikkan_revisi(
    tx: &Transaction<'_>,
    cart_id: &[u8; PANJANG_ID],
    revisi_lama: i64,
) -> Result<(), ErrorPenjualan> {
    let revisi_baru = revisi_lama
        .checked_add(1)
        .ok_or(ErrorPenjualan::LuapanAritmetika)?;
    tx.execute(
        "UPDATE cart SET revision = ?1 WHERE cart_id = ?2",
        (revisi_baru, &cart_id[..]),
    )?;
    Ok(())
}

fn baca_hasil_sale_sudah_bayar(
    tx: &Transaction<'_>,
    sale_id: &[u8; PANJANG_ID],
) -> Result<HasilBayarTunai, ErrorPenjualan> {
    struct BarisSale {
        session_vec: Vec<u8>,
        device_seq_i64: i64,
        receipt_no: String,
        total: i64,
        paid: i64,
        change_due: i64,
        hash_vec: Vec<u8>,
    }

    let baris: Option<BarisSale> = tx
        .query_row(
            "SELECT s.session_id, s.device_seq, s.receipt_no, s.total, s.paid, s.change_due, c.hash
             FROM sale s
             JOIN command c ON c.device_seq = s.device_seq
             WHERE s.sale_id = ?1",
            [&sale_id[..]],
            |r| {
                Ok(BarisSale {
                    session_vec: r.get(0)?,
                    device_seq_i64: r.get(1)?,
                    receipt_no: r.get(2)?,
                    total: r.get(3)?,
                    paid: r.get(4)?,
                    change_due: r.get(5)?,
                    hash_vec: r.get(6)?,
                })
            },
        )
        .optional()?;
    let Some(b) = baris else {
        return Err(ErrorPenjualan::DataRusak(
            "keranjang berstatus paid tetapi data sale/command tidak ditemukan".to_owned(),
        ));
    };
    let device_seq = u64::try_from(b.device_seq_i64)
        .map_err(|_| ErrorPenjualan::DataRusak("device_seq negatif".to_owned()))?;

    Ok(HasilBayarTunai {
        sale_id: *sale_id,
        session_id: slice_ke_16(&b.session_vec, "session_id")?,
        device_seq,
        receipt_no: b.receipt_no,
        total: b.total,
        paid: b.paid,
        change_due: b.change_due,
        hash: slice_ke_32(&b.hash_vec, "hash")?,
        sudah_dibayar: true,
    })
}

fn slice_ke_16(data: &[u8], nama: &str) -> Result<[u8; PANJANG_ID], ErrorPenjualan> {
    data.try_into()
        .map_err(|_| ErrorPenjualan::DataRusak(format!("panjang {nama} bukan 16 byte")))
}

fn slice_ke_32(data: &[u8], nama: &str) -> Result<[u8; PANJANG_HASH], ErrorPenjualan> {
    data.try_into()
        .map_err(|_| ErrorPenjualan::DataRusak(format!("panjang {nama} bukan 32 byte")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{KunciDb, buka_db_memori};
    use crate::perintah::{PerintahTersandi, hash_awal, verifikasi_rantai};
    use crate::sesi::{InputBukaKasir, InputTutupKasir, buat_hash_pin, buka_kasir, tutup_kasir};

    const TENANT: [u8; 16] = [1u8; 16];
    const STORE: [u8; 16] = [2u8; 16];
    const DEVICE: [u8; 16] = [3u8; 16];
    const KASIR: [u8; 16] = [10u8; 16];
    const PRODUK_KOPI: [u8; 16] = [21u8; 16];
    const PRODUK_GULA: [u8; 16] = [22u8; 16];
    const PRODUK_NONAKTIF: [u8; 16] = [23u8; 16];

    fn id(kode: u8) -> [u8; 16] {
        [kode; 16]
    }

    fn siapkan_db_dan_sesi() -> Database {
        let mut db = buka_db_memori(&KunciDb::dari_bytes([0x77; 32])).unwrap();
        let awal = hash_awal(&TENANT, &DEVICE);
        db.conn()
            .execute(
                "INSERT INTO device_state
                 (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash)
                 VALUES (1, ?1, ?2, ?3, 'K01', 'T01', 1, ?4)",
                (&TENANT[..], &STORE[..], &DEVICE[..], &awal[..]),
            )
            .unwrap();

        let hash_pin = buat_hash_pin("123456").unwrap();
        db.conn()
            .execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash)
                 VALUES (?1, 'Budi', 'cashier', ?2)",
                (&KASIR[..], &hash_pin),
            )
            .unwrap();

        // Produk aktif dengan harga dan stok awal kopi.
        db.conn()
            .execute(
                "INSERT INTO product (product_id, sku, name, active)
                 VALUES (?1, 'SKU-KOPI', 'Kopi Bubuk', 1)",
                [&PRODUK_KOPI[..]],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO price (product_id, valid_from, valid_to, amount)
                 VALUES (?1, 1000, NULL, 3333)",
                [&PRODUK_KOPI[..]],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO stock_local (product_id, qty_milli)
                 VALUES (?1, 1000)",
                [&PRODUK_KOPI[..]],
            )
            .unwrap();

        // Produk aktif kedua SENGAJA tanpa baris di stock_local (uji D1).
        db.conn()
            .execute(
                "INSERT INTO product (product_id, sku, name, active)
                 VALUES (?1, 'SKU-GULA', 'Gula Pasir', 1)",
                [&PRODUK_GULA[..]],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO price (product_id, valid_from, valid_to, amount)
                 VALUES (?1, 1000, NULL, 12000)",
                [&PRODUK_GULA[..]],
            )
            .unwrap();

        // Produk nonaktif.
        db.conn()
            .execute(
                "INSERT INTO product (product_id, sku, name, active)
                 VALUES (?1, 'SKU-MATI', 'Produk Lama', 0)",
                [&PRODUK_NONAKTIF[..]],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO price (product_id, valid_from, valid_to, amount)
                 VALUES (?1, 1000, NULL, 5000)",
                [&PRODUK_NONAKTIF[..]],
            )
            .unwrap();

        buka_kasir(
            &mut db,
            &InputBukaKasir {
                command_id: id(101),
                session_id: id(100),
                actor_user_id: KASIR,
                business_date: 20261225,
                occurred_at_ms: 2_000,
                catalog_version: 1,
                opening_cash: 100_000,
            },
        )
        .unwrap();

        db
    }

    fn baca_semua_perintah(db: &Database) -> Vec<PerintahTersandi> {
        let mut stmt = db
            .conn()
            .prepare("SELECT header, body, prev_hash, hash FROM command ORDER BY device_seq")
            .unwrap();
        stmt.query_map([], |r| {
            let header: Vec<u8> = r.get(0)?;
            let body: Vec<u8> = r.get(1)?;
            let prev_vec: Vec<u8> = r.get(2)?;
            let hash_vec: Vec<u8> = r.get(3)?;
            Ok(PerintahTersandi {
                header,
                body,
                prev_hash: prev_vec.try_into().unwrap(),
                hash: hash_vec.try_into().unwrap(),
            })
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
    }

    #[test]
    fn buat_keranjang_wajib_ada_sesi_terbuka_f1() {
        let mut db = buka_db_memori(&KunciDb::dari_bytes([0x77; 32])).unwrap();
        let awal = hash_awal(&TENANT, &DEVICE);
        db.conn()
            .execute(
                "INSERT INTO device_state
                 (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash)
                 VALUES (1, ?1, ?2, ?3, 'K01', 'T01', 1, ?4)",
                (&TENANT[..], &STORE[..], &DEVICE[..], &awal[..]),
            )
            .unwrap();

        let hasil = buat_keranjang(
            &mut db,
            &InputBuatKeranjang {
                cart_id: id(50),
                sale_id: id(60),
            },
        );
        assert!(matches!(
            hasil,
            Err(ErrorPenjualan::Sesi(ErrorSesi::TidakAdaSesiTerbuka))
        ));
    }

    #[test]
    fn ketuk_ganda_paycash_hanya_membuat_satu_struk_b1() {
        let mut db = siapkan_db_dan_sesi();
        let c = buat_keranjang(
            &mut db,
            &InputBuatKeranjang {
                cart_id: id(50),
                sale_id: id(60),
            },
        )
        .unwrap();
        assert_eq!(c.revision, 1);

        // 1,5 × 3.333 = 5.000 (pembulatan setengah ke atas, rancangan bagian 9)
        let c = tambah_barang(
            &mut db,
            &InputTambahBarang {
                cart_id: id(50),
                expected_revision: c.revision,
                product_id: PRODUK_KOPI,
                qty_milli: 1_500,
                sekarang_ms: 2_500,
            },
        )
        .unwrap();
        assert_eq!(c.ringkasan.total.nilai(), 5_000);

        let hasil1 = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(201),
                payment_id: id(211),
                print_job_id: id(221),
                cart_id: id(50),
                expected_revision: c.revision,
                actor_user_id: KASIR,
                occurred_at_ms: 3_000,
                catalog_version: 1,
                paid: 10_000,
            },
        )
        .unwrap();
        assert!(!hasil1.sudah_dibayar);
        assert_eq!(hasil1.receipt_no, "T01-K01-20261225-1");
        assert_eq!(hasil1.total, 5_000);
        assert_eq!(hasil1.paid, 10_000);
        assert_eq!(hasil1.change_due, 5_000);
        assert_eq!(hasil1.device_seq, 2);

        // Ketuk kedua dengan revisi LAMA pun tetap mengembalikan struk yang sama (B1).
        let hasil2 = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(202),
                payment_id: id(212),
                print_job_id: id(222),
                cart_id: id(50),
                expected_revision: 1,
                actor_user_id: KASIR,
                occurred_at_ms: 3_100,
                catalog_version: 1,
                paid: 20_000,
            },
        )
        .unwrap();
        assert!(hasil2.sudah_dibayar);
        assert_eq!(hasil2.sale_id, hasil1.sale_id);
        assert_eq!(hasil2.receipt_no, hasil1.receipt_no);
        assert_eq!(hasil2.device_seq, hasil1.device_seq);
        assert_eq!(hasil2.total, hasil1.total);
        assert_eq!(hasil2.paid, hasil1.paid);
        assert_eq!(hasil2.change_due, hasil1.change_due);
        assert_eq!(hasil2.hash, hasil1.hash);

        let jml_sale: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM sale", [], |r| r.get(0))
            .unwrap();
        let jml_sale_line: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM sale_line", [], |r| r.get(0))
            .unwrap();
        let jml_print: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM print_job", [], |r| r.get(0))
            .unwrap();
        let jml_cmd: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM command", [], |r| r.get(0))
            .unwrap();
        let stok_kopi: i64 = db
            .conn()
            .query_row(
                "SELECT qty_milli FROM stock_local WHERE product_id = ?1",
                [&PRODUK_KOPI[..]],
                |r| r.get(0),
            )
            .unwrap();

        assert_eq!(jml_sale, 1);
        assert_eq!(jml_sale_line, 1);
        assert_eq!(jml_print, 1);
        assert_eq!(jml_cmd, 2); // SESSION_OPEN + SALE_COMPLETE
        assert_eq!(stok_kopi, -500); // 1.000 - 1.500 = -500 (C1)
    }

    #[test]
    fn stok_barang_belum_tercatat_dibuat_minus_d1() {
        let mut db = siapkan_db_dan_sesi();
        let c = buat_keranjang(
            &mut db,
            &InputBuatKeranjang {
                cart_id: id(51),
                sale_id: id(61),
            },
        )
        .unwrap();
        let c = tambah_barang(
            &mut db,
            &InputTambahBarang {
                cart_id: id(51),
                expected_revision: c.revision,
                product_id: PRODUK_GULA,
                qty_milli: 2_000,
                sekarang_ms: 2_500,
            },
        )
        .unwrap();

        bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(203),
                payment_id: id(213),
                print_job_id: id(223),
                cart_id: id(51),
                expected_revision: c.revision,
                actor_user_id: KASIR,
                occurred_at_ms: 3_000,
                catalog_version: 1,
                paid: 24_000,
            },
        )
        .unwrap();

        let stok_gula: i64 = db
            .conn()
            .query_row(
                "SELECT qty_milli FROM stock_local WHERE product_id = ?1",
                [&PRODUK_GULA[..]],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stok_gula, -2_000);
    }

    #[test]
    fn revisi_lama_ditolak_stale_cart() {
        let mut db = siapkan_db_dan_sesi();
        let c = buat_keranjang(
            &mut db,
            &InputBuatKeranjang {
                cart_id: id(52),
                sale_id: id(62),
            },
        )
        .unwrap();
        let c = tambah_barang(
            &mut db,
            &InputTambahBarang {
                cart_id: id(52),
                expected_revision: c.revision,
                product_id: PRODUK_GULA,
                qty_milli: 1_000,
                sekarang_ms: 2_500,
            },
        )
        .unwrap();

        let gagal_ubah = ubah_jumlah_baris(
            &mut db,
            &InputUbahJumlah {
                cart_id: id(52),
                expected_revision: 1, // revisi lama
                line_no: 1,
                qty_milli: 3_000,
            },
        );
        assert!(matches!(
            gagal_ubah,
            Err(ErrorPenjualan::StaleCart {
                revisi_saat_ini: 2,
                revisi_diminta: 1
            })
        ));

        let gagal_bayar = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(204),
                payment_id: id(214),
                print_job_id: id(224),
                cart_id: id(52),
                expected_revision: 1,
                actor_user_id: KASIR,
                occurred_at_ms: 3_000,
                catalog_version: 1,
                paid: c.ringkasan.total.nilai(),
            },
        );
        assert!(matches!(
            gagal_bayar,
            Err(ErrorPenjualan::StaleCart {
                revisi_saat_ini: 2,
                revisi_diminta: 1
            })
        ));
    }

    #[test]
    fn diskon_baris_dan_diskon_keranjang_e3() {
        let mut db = siapkan_db_dan_sesi();
        let c = buat_keranjang(
            &mut db,
            &InputBuatKeranjang {
                cart_id: id(53),
                sale_id: id(63),
            },
        )
        .unwrap();
        let c = tambah_barang(
            &mut db,
            &InputTambahBarang {
                cart_id: id(53),
                expected_revision: c.revision,
                product_id: PRODUK_GULA,
                qty_milli: 2_000,
                sekarang_ms: 2_500,
            },
        )
        .unwrap(); // kotor = 24.000

        // Diskon baris melebihi nilai baris ditolak.
        let gagal_diskon = atur_diskon_baris(
            &mut db,
            &InputAturDiskonBaris {
                cart_id: id(53),
                expected_revision: c.revision,
                line_no: 1,
                diskon: Diskon::Nominal(Rupiah::dari_i64(25_000)),
            },
        );
        assert!(matches!(
            gagal_diskon,
            Err(ErrorPenjualan::Uang(ErrorUang::DiskonMelebihiNilai { .. }))
        ));

        let c = atur_diskon_baris(
            &mut db,
            &InputAturDiskonBaris {
                cart_id: id(53),
                expected_revision: c.revision,
                line_no: 1,
                diskon: Diskon::Nominal(Rupiah::dari_i64(4_000)),
            },
        )
        .unwrap(); // sisa = 20.000

        let c = atur_diskon_keranjang(
            &mut db,
            &InputAturDiskonKeranjang {
                cart_id: id(53),
                expected_revision: c.revision,
                diskon: Diskon::PersenBps(1_000), // 10% = 2.000
            },
        )
        .unwrap();
        assert_eq!(c.discount, 2_000);
        assert_eq!(c.ringkasan.total.nilai(), 18_000);

        let hasil = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(205),
                payment_id: id(215),
                print_job_id: id(225),
                cart_id: id(53),
                expected_revision: c.revision,
                actor_user_id: KASIR,
                occurred_at_ms: 3_000,
                catalog_version: 1,
                paid: 20_000,
            },
        )
        .unwrap();
        assert_eq!(hasil.total, 18_000);
        assert_eq!(hasil.change_due, 2_000);
    }

    #[test]
    fn urutan_nomor_struk_naik_per_business_date_a1() {
        let mut db = siapkan_db_dan_sesi();
        for i in 1u8..=2 {
            let c = buat_keranjang(
                &mut db,
                &InputBuatKeranjang {
                    cart_id: id(70 + i),
                    sale_id: id(80 + i),
                },
            )
            .unwrap();
            let c = tambah_barang(
                &mut db,
                &InputTambahBarang {
                    cart_id: id(70 + i),
                    expected_revision: c.revision,
                    product_id: PRODUK_GULA,
                    qty_milli: 1_000,
                    sekarang_ms: 2_500,
                },
            )
            .unwrap();
            let h = bayar_tunai(
                &mut db,
                &InputBayarTunai {
                    command_id: id(230 + i),
                    payment_id: id(240 + i),
                    print_job_id: id(250 + i),
                    cart_id: id(70 + i),
                    expected_revision: c.revision,
                    actor_user_id: KASIR,
                    occurred_at_ms: 3_000 + i64::from(i),
                    catalog_version: 1,
                    paid: 12_000,
                },
            )
            .unwrap();
            assert_eq!(h.receipt_no, format!("T01-K01-20261225-{i}"));
        }

        // Verifikasi seluruh rantai hash dari buka kasir sampai tutup kasir.
        let tutup = tutup_kasir(
            &mut db,
            &InputTutupKasir {
                command_id: id(255),
                actor_user_id: KASIR,
                occurred_at_ms: 5_000,
                catalog_version: 1,
                counted_cash: 124_000,
                deposited_cash: 100_000,
            },
        )
        .unwrap();
        assert_eq!(tutup.expected_cash, 124_000);
        assert_eq!(tutup.difference, 0);

        let rantai = baca_semua_perintah(&db);
        assert_eq!(rantai.len(), 4);
        verifikasi_rantai(&TENANT, &DEVICE, &rantai).unwrap();
    }

    #[test]
    fn kasus_salah_uang_kurang_kosong_nonaktif_dan_status() {
        let mut db = siapkan_db_dan_sesi();
        let c = buat_keranjang(
            &mut db,
            &InputBuatKeranjang {
                cart_id: id(90),
                sale_id: id(91),
            },
        )
        .unwrap();

        // Bayar keranjang kosong ditolak.
        let kosong = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(161),
                payment_id: id(162),
                print_job_id: id(163),
                cart_id: id(90),
                expected_revision: c.revision,
                actor_user_id: KASIR,
                occurred_at_ms: 3_000,
                catalog_version: 1,
                paid: 10_000,
            },
        );
        assert!(matches!(kosong, Err(ErrorPenjualan::KeranjangKosong)));

        // Tambah produk nonaktif ditolak.
        let nonaktif = tambah_barang(
            &mut db,
            &InputTambahBarang {
                cart_id: id(90),
                expected_revision: c.revision,
                product_id: PRODUK_NONAKTIF,
                qty_milli: 1_000,
                sekarang_ms: 2_500,
            },
        );
        assert!(matches!(nonaktif, Err(ErrorPenjualan::ProdukNonaktif)));

        // Tambah lalu hapus baris.
        let c = tambah_barang(
            &mut db,
            &InputTambahBarang {
                cart_id: id(90),
                expected_revision: c.revision,
                product_id: PRODUK_GULA,
                qty_milli: 1_000,
                sekarang_ms: 2_500,
            },
        )
        .unwrap();

        // Uang kurang ditolak dan tidak mengubah apa pun.
        let kurang = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(164),
                payment_id: id(165),
                print_job_id: id(166),
                cart_id: id(90),
                expected_revision: c.revision,
                actor_user_id: KASIR,
                occurred_at_ms: 3_000,
                catalog_version: 1,
                paid: 5_000,
            },
        );
        assert!(matches!(
            kurang,
            Err(ErrorPenjualan::Uang(ErrorUang::UangKurang { .. }))
        ));

        let c = tahan_keranjang(
            &mut db,
            &InputUbahStatusKeranjang {
                cart_id: id(90),
                expected_revision: c.revision,
            },
        )
        .unwrap();
        assert_eq!(c.state, StatusKeranjang::Held);

        // Keranjang ditahan tidak boleh dibayar.
        let held = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(167),
                payment_id: id(168),
                print_job_id: id(169),
                cart_id: id(90),
                expected_revision: c.revision,
                actor_user_id: KASIR,
                occurred_at_ms: 3_100,
                catalog_version: 1,
                paid: 12_000,
            },
        );
        assert!(matches!(
            held,
            Err(ErrorPenjualan::KeranjangTidakTerbuka {
                status: StatusKeranjang::Held
            })
        ));

        let c = lanjutkan_keranjang(
            &mut db,
            &InputUbahStatusKeranjang {
                cart_id: id(90),
                expected_revision: c.revision,
            },
        )
        .unwrap();
        let c = hapus_baris(
            &mut db,
            &InputHapusBaris {
                cart_id: id(90),
                expected_revision: c.revision,
                line_no: 1,
            },
        )
        .unwrap();
        assert!(c.lines.is_empty());

        let c = batalkan_keranjang(
            &mut db,
            &InputUbahStatusKeranjang {
                cart_id: id(90),
                expected_revision: c.revision,
            },
        )
        .unwrap();
        assert_eq!(c.state, StatusKeranjang::Dropped);
    }

    #[test]
    fn rollback_utuh_saat_store_code_kosong() {
        let mut db = buka_db_memori(&KunciDb::dari_bytes([0x88; 32])).unwrap();
        let awal = hash_awal(&TENANT, &DEVICE);
        db.conn()
            .execute(
                "INSERT INTO device_state
                 (one, tenant_id, store_id, device_id, device_code, next_seq, head_hash)
                 VALUES (1, ?1, ?2, ?3, 'K01', 1, ?4)",
                (&TENANT[..], &STORE[..], &DEVICE[..], &awal[..]),
            )
            .unwrap();
        let hash_pin = buat_hash_pin("123456").unwrap();
        db.conn()
            .execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash)
                 VALUES (?1, 'Budi', 'cashier', ?2)",
                (&KASIR[..], &hash_pin),
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO product (product_id, sku, name, active)
                 VALUES (?1, 'SKU-GULA', 'Gula Pasir', 1)",
                [&PRODUK_GULA[..]],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO price (product_id, valid_from, valid_to, amount)
                 VALUES (?1, 1000, NULL, 12000)",
                [&PRODUK_GULA[..]],
            )
            .unwrap();
        buka_kasir(
            &mut db,
            &InputBukaKasir {
                command_id: id(101),
                session_id: id(100),
                actor_user_id: KASIR,
                business_date: 20261225,
                occurred_at_ms: 2_000,
                catalog_version: 1,
                opening_cash: 50_000,
            },
        )
        .unwrap();

        let c = buat_keranjang(
            &mut db,
            &InputBuatKeranjang {
                cart_id: id(95),
                sale_id: id(96),
            },
        )
        .unwrap();
        let c = tambah_barang(
            &mut db,
            &InputTambahBarang {
                cart_id: id(95),
                expected_revision: c.revision,
                product_id: PRODUK_GULA,
                qty_milli: 1_000,
                sekarang_ms: 2_500,
            },
        )
        .unwrap();

        let gagal = bayar_tunai(
            &mut db,
            &InputBayarTunai {
                command_id: id(171),
                payment_id: id(172),
                print_job_id: id(173),
                cart_id: id(95),
                expected_revision: c.revision,
                actor_user_id: KASIR,
                occurred_at_ms: 3_000,
                catalog_version: 1,
                paid: 12_000,
            },
        );
        assert!(matches!(gagal, Err(ErrorPenjualan::KodeTokoKosong)));

        let jml_sale: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM sale", [], |r| r.get(0))
            .unwrap();
        let jml_cmd: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM command", [], |r| r.get(0))
            .unwrap();
        assert_eq!(jml_sale, 0);
        assert_eq!(jml_cmd, 1); // hanya SESSION_OPEN
    }
}
