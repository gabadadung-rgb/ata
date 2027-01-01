use core::fmt;

use crate::buat_barang::ErrorBuatBarang;
use crate::db::DbError;
use crate::hitung_satuan::ErrorSatuan;
use crate::penjualan::ErrorPenjualan;
use crate::sesi::ErrorSesi;
use crate::uang::ErrorUang;

/// Kode kesalahan tetap tanpa kalimat bahasa UI (`docs/Rancangan_Ata_teknis.md` bagian 4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiErrorCode {
    InvalidPin,
    UserNotFound,
    UserInactive,
    UserLocked,
    Unauthorized,
    SessionAlreadyOpen,
    NoOpenSession,
    StaleCart,
    CartNotFound,
    CartNotOpen,
    CartNotHeld,
    CartEmpty,
    ProductNotFound,
    ProductInactive,
    UnitInactive,
    UnitConversionChanged,
    UnitProductMismatch,
    UnitNominalNotAllowed,
    UnitFractionNotAllowed,
    ForbiddenCostField,
    NonPositiveAmount,
    PriceNotFound,
    InsufficientPayment,
    InvalidInput,
    PrintJobNotFound,
    SaleNotFound,
    FeatureNotAvailable,
    DeviceNotReady,
    AlreadyRegistered,
    ArithmeticOverflow,
    InternalLock,
    DbError,
}

impl UiErrorCode {
    /// Kode teks baku huruf besar untuk logging/UI lintas platform.
    #[must_use]
    pub const fn ke_str(self) -> &'static str {
        match self {
            Self::InvalidPin => "INVALID_PIN",
            Self::UserNotFound => "USER_NOT_FOUND",
            Self::UserInactive => "USER_INACTIVE",
            Self::UserLocked => "USER_LOCKED",
            Self::Unauthorized => "UNAUTHORIZED",
            Self::SessionAlreadyOpen => "SESSION_ALREADY_OPEN",
            Self::NoOpenSession => "NO_OPEN_SESSION",
            Self::StaleCart => "STALE_CART",
            Self::CartNotFound => "CART_NOT_FOUND",
            Self::CartNotOpen => "CART_NOT_OPEN",
            Self::CartNotHeld => "CART_NOT_HELD",
            Self::CartEmpty => "CART_EMPTY",
            Self::ProductNotFound => "PRODUCT_NOT_FOUND",
            Self::ProductInactive => "PRODUCT_INACTIVE",
            Self::UnitInactive => "UNIT_INACTIVE",
            Self::UnitConversionChanged => "UNIT_CONVERSION_CHANGED",
            Self::UnitProductMismatch => "UNIT_PRODUCT_MISMATCH",
            Self::UnitNominalNotAllowed => "UNIT_NOMINAL_NOT_ALLOWED",
            Self::UnitFractionNotAllowed => "UNIT_FRACTION_NOT_ALLOWED",
            Self::ForbiddenCostField => "FORBIDDEN_COST_FIELD",
            Self::NonPositiveAmount => "NON_POSITIVE_AMOUNT",
            Self::PriceNotFound => "PRICE_NOT_FOUND",
            Self::InsufficientPayment => "INSUFFICIENT_PAYMENT",
            Self::InvalidInput => "INVALID_INPUT",
            Self::PrintJobNotFound => "PRINT_JOB_NOT_FOUND",
            Self::SaleNotFound => "SALE_NOT_FOUND",
            Self::FeatureNotAvailable => "FEATURE_NOT_AVAILABLE",
            Self::DeviceNotReady => "DEVICE_NOT_READY",
            Self::AlreadyRegistered => "ALREADY_REGISTERED",
            Self::ArithmeticOverflow => "ARITHMETIC_OVERFLOW",
            Self::InternalLock => "INTERNAL_LOCK",
            Self::DbError => "DB_ERROR",
        }
    }
}

/// Kesalahan terstruktur yang dikembalikan `dispatch(action)` ke UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiError {
    pub code: UiErrorCode,
    /// Detail teknis opsional (bukan kalimat terjemahan UI).
    pub detail: Option<String>,
    /// Sisa percobaan PIN sebelum akun terkunci (diisi untuk `InvalidPin`).
    pub sisa_percobaan: Option<i64>,
    /// Waktu kunci akun berakhir dalam epoch ms UTC (diisi untuk `UserLocked`).
    pub locked_until_ms: Option<i64>,
}

impl UiError {
    #[must_use]
    pub(super) const fn kode(code: UiErrorCode) -> Self {
        Self {
            code,
            detail: None,
            sisa_percobaan: None,
            locked_until_ms: None,
        }
    }

    #[must_use]
    pub(super) fn dengan_detail(code: UiErrorCode, detail: String) -> Self {
        Self {
            code,
            detail: Some(detail),
            sisa_percobaan: None,
            locked_until_ms: None,
        }
    }
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {detail}", self.code.ke_str()),
            None => f.write_str(self.code.ke_str()),
        }
    }
}

impl std::error::Error for UiError {}

pub(super) fn peta_error_db(err: DbError) -> UiError {
    UiError::dengan_detail(UiErrorCode::DbError, err.to_string())
}

pub(super) fn peta_error_sqlite(err: rusqlite::Error) -> UiError {
    UiError::dengan_detail(UiErrorCode::DbError, err.to_string())
}

pub(super) fn peta_error_sesi(err: ErrorSesi) -> UiError {
    match err {
        ErrorSesi::PinSalah { sisa_percobaan } => UiError {
            code: UiErrorCode::InvalidPin,
            detail: Some(format!("sisa_percobaan={sisa_percobaan}")),
            sisa_percobaan: Some(sisa_percobaan),
            locked_until_ms: None,
        },
        ErrorSesi::PenggunaTidakDitemukan => UiError::kode(UiErrorCode::UserNotFound),
        ErrorSesi::AkunNonaktif => UiError::kode(UiErrorCode::UserInactive),
        ErrorSesi::AkunTerkunci { terkunci_sampai_ms } => UiError {
            code: UiErrorCode::UserLocked,
            detail: Some(format!("locked_until_ms={terkunci_sampai_ms}")),
            sisa_percobaan: None,
            locked_until_ms: Some(terkunci_sampai_ms),
        },
        ErrorSesi::IzinDitolak | ErrorSesi::TidakBolehBukaKunciSendiri => {
            UiError::kode(UiErrorCode::Unauthorized)
        }
        ErrorSesi::SesiSudahTerbuka => UiError::kode(UiErrorCode::SessionAlreadyOpen),
        ErrorSesi::TidakAdaSesiTerbuka => UiError::kode(UiErrorCode::NoOpenSession),
        ErrorSesi::PerangkatBelumSiap => UiError::kode(UiErrorCode::DeviceNotReady),
        ErrorSesi::LuapanAritmetika => UiError::kode(UiErrorCode::ArithmeticOverflow),
        ErrorSesi::PinTidakValid(d) | ErrorSesi::NominalTidakValid(d) => {
            UiError::dengan_detail(UiErrorCode::InvalidInput, d)
        }
        ErrorSesi::AlasanWajib => UiError::kode(UiErrorCode::InvalidInput),
        ErrorSesi::JamMonotonikGagal => UiError::dengan_detail(
            UiErrorCode::DeviceNotReady,
            "jam_monotonik_gagal".to_owned(),
        ),
        ErrorSesi::HashPinRusak(d)
        | ErrorSesi::PeranTidakDikenal(d)
        | ErrorSesi::DataPerangkatRusak(d) => UiError::dengan_detail(UiErrorCode::DbError, d),
        ErrorSesi::Perintah(e) => UiError::dengan_detail(UiErrorCode::InvalidInput, e.to_string()),
        ErrorSesi::Sqlite(e) => peta_error_sqlite(e),
    }
}

pub(super) fn peta_error_uang(err: ErrorUang) -> UiError {
    match err {
        ErrorUang::UangKurang { total, diterima } => UiError::dengan_detail(
            UiErrorCode::InsufficientPayment,
            format!("total={total},paid={diterima}"),
        ),
        ErrorUang::JumlahHarusPositif { .. } => {
            UiError::dengan_detail(UiErrorCode::NonPositiveAmount, err.to_string())
        }
        ErrorUang::Overflow => UiError::kode(UiErrorCode::ArithmeticOverflow),
        lain => UiError::dengan_detail(UiErrorCode::InvalidInput, lain.to_string()),
    }
}

/// Memetakan kesalahan penjualan (`ata-core`) menjadi `UiError` terstruktur.
#[must_use]
pub fn peta_error_penjualan(err: ErrorPenjualan) -> UiError {
    match err {
        ErrorPenjualan::Sesi(e) => peta_error_sesi(e),
        ErrorPenjualan::Uang(e) => peta_error_uang(e),
        ErrorPenjualan::Perintah(e) => {
            UiError::dengan_detail(UiErrorCode::InvalidInput, e.to_string())
        }
        ErrorPenjualan::KeranjangTidakDitemukan => UiError::kode(UiErrorCode::CartNotFound),
        ErrorPenjualan::KeranjangTidakTerbuka { .. } => UiError::kode(UiErrorCode::CartNotOpen),
        ErrorPenjualan::KeranjangBukanDitahan => UiError::kode(UiErrorCode::CartNotHeld),
        ErrorPenjualan::KeranjangKosong => UiError::kode(UiErrorCode::CartEmpty),
        ErrorPenjualan::StaleCart {
            revisi_saat_ini,
            revisi_diminta,
        } => UiError::dengan_detail(
            UiErrorCode::StaleCart,
            format!("requested={revisi_diminta},current={revisi_saat_ini}"),
        ),
        ErrorPenjualan::BarisTidakDitemukan { line_no } => {
            UiError::dengan_detail(UiErrorCode::InvalidInput, format!("line_no={line_no}"))
        }
        ErrorPenjualan::ProdukTidakDitemukan => UiError::kode(UiErrorCode::ProductNotFound),
        ErrorPenjualan::ProdukNonaktif => UiError::kode(UiErrorCode::ProductInactive),
        ErrorPenjualan::SatuanNonaktif { unit_name } => UiError::dengan_detail(
            UiErrorCode::UnitInactive,
            format!("satuan '{unit_name}' sudah tidak aktif"),
        ),
        ErrorPenjualan::IsiSatuanBerubah {
            unit_name,
            lama_milli,
            baru_milli,
        } => UiError::dengan_detail(
            UiErrorCode::UnitConversionChanged,
            format!("isi satuan '{unit_name}' berubah dari {lama_milli} ke {baru_milli} milli"),
        ),
        ErrorPenjualan::SatuanTidakCocok => UiError::kode(UiErrorCode::UnitProductMismatch),
        ErrorPenjualan::NominalTidakDiizinkan { unit_name } => UiError::dengan_detail(
            UiErrorCode::UnitNominalNotAllowed,
            format!("satuan '{unit_name}' tidak boleh dijual per nominal rupiah"),
        ),
        ErrorPenjualan::PecahanTidakDiizinkan { unit_name } => UiError::dengan_detail(
            UiErrorCode::UnitFractionNotAllowed,
            format!("satuan '{unit_name}' tidak boleh dijual pecahan"),
        ),
        ErrorPenjualan::JumlahTidakPositif { keterangan } => {
            UiError::dengan_detail(UiErrorCode::NonPositiveAmount, keterangan)
        }
        ErrorPenjualan::HargaTidakDitemukan => UiError::kode(UiErrorCode::PriceNotFound),
        ErrorPenjualan::KodeTokoKosong => UiError::kode(UiErrorCode::DeviceNotReady),
        ErrorPenjualan::LuapanAritmetika => UiError::kode(UiErrorCode::ArithmeticOverflow),
        ErrorPenjualan::DataRusak(d) => UiError::dengan_detail(UiErrorCode::DbError, d),
        ErrorPenjualan::Sqlite(e) => peta_error_sqlite(e),
    }
}

/// Memetakan kesalahan buat barang baru menjadi `UiError` terstruktur.
#[must_use]
pub fn peta_error_buat_barang(err: ErrorBuatBarang) -> UiError {
    match err {
        ErrorBuatBarang::MengandungDataModalTerlarang => {
            UiError::kode(UiErrorCode::ForbiddenCostField)
        }
        ErrorBuatBarang::PesanTidakValid(msg) => {
            UiError::dengan_detail(UiErrorCode::InvalidInput, msg)
        }
        ErrorBuatBarang::Database(msg) => UiError::dengan_detail(UiErrorCode::DbError, msg),
        ErrorBuatBarang::Otorisasi(err_oto) => {
            use crate::otorisasi::ErrorOtorisasi;
            match err_oto {
                ErrorOtorisasi::BelumLogin
                | ErrorOtorisasi::PeranDitolak { .. }
                | ErrorOtorisasi::PerangkatTidakCocok
                | ErrorOtorisasi::TiketKedaluwarsa { .. } => {
                    UiError::dengan_detail(UiErrorCode::Unauthorized, err_oto.to_string())
                }
                ErrorOtorisasi::AkunTidakDitemukan => {
                    UiError::dengan_detail(UiErrorCode::UserNotFound, err_oto.to_string())
                }
                ErrorOtorisasi::AkunNonaktif => {
                    UiError::dengan_detail(UiErrorCode::UserInactive, err_oto.to_string())
                }
                ErrorOtorisasi::PinSalah { sisa_percobaan } => UiError {
                    code: UiErrorCode::InvalidPin,
                    detail: Some(err_oto.to_string()),
                    sisa_percobaan: Some(sisa_percobaan),
                    locked_until_ms: None,
                },
                ErrorOtorisasi::AkunTerkunci { terkunci_sampai_ms } => UiError {
                    code: UiErrorCode::UserLocked,
                    detail: Some(err_oto.to_string()),
                    sisa_percobaan: None,
                    locked_until_ms: Some(terkunci_sampai_ms),
                },
                ErrorOtorisasi::Sesi(msg) | ErrorOtorisasi::Database(msg) => {
                    UiError::dengan_detail(UiErrorCode::DbError, msg)
                }
            }
        }
    }
}

/// Memetakan kesalahan aturan satuan (`hitung_satuan`) menjadi `UiError` terstruktur.
#[must_use]
pub fn peta_error_satuan(err: ErrorSatuan) -> UiError {
    match err {
        ErrorSatuan::PecahanTidakDiizinkan { .. } => {
            UiError::dengan_detail(UiErrorCode::UnitFractionNotAllowed, err.to_string())
        }
        ErrorSatuan::BeliNominalTidakDiizinkan { .. } => {
            UiError::dengan_detail(UiErrorCode::UnitNominalNotAllowed, err.to_string())
        }
        ErrorSatuan::KonversiTidakPositif { .. }
        | ErrorSatuan::NominalHarusPositif { .. }
        | ErrorSatuan::HargaHarusPositif { .. } => {
            UiError::dengan_detail(UiErrorCode::NonPositiveAmount, err.to_string())
        }
        ErrorSatuan::Uang(e) => peta_error_uang(e),
        ErrorSatuan::KonversiDasarBukanSeribu { .. } => {
            UiError::dengan_detail(UiErrorCode::InvalidInput, err.to_string())
        }
    }
}
