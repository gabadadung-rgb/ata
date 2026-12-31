//! Lapisan sambungan UniFFI antara `ata-core` dan aplikasi platform (Android/iOS).
//!
//! Crate ini sengaja dipisahkan dari `ata-core` agar `ata-core` tetap bebas `unsafe`
//! dan tidak bergantung pada pustaka lintas bahasa.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

pub mod barang_satuan;
pub mod json_protokol;
pub mod qr_dan_status_daftar;
pub mod tampilan_thin_ui;
pub mod url_uuid_hex;

use ata_core::db::KunciDb;
use ata_core::pendaftaran::{hash_kode_daftar, pesan_bukti_kunci};
use ata_core::penjualan::StatusKeranjang;
use ata_core::sesi::Peran;
use ata_core::ui::{
    Action, AlertCode, AlertItem, AlertLevel, CartLineView, CartView, CashierView, HeldCartSummary,
    LastCloseView, MesinKasir, PaymentView, PembuatId, PrintJobView, ReceiptLineView, Screen,
    SearchItemView, SearchView, SessionView, StatusCetak, StatusSelisihKas, SumberJam, SyncView,
    UiError, UiErrorCode, UserSummary, ViewState,
};
use zeroize::{Zeroize, Zeroizing};

uniffi::setup_scaffolding!();

#[cfg(feature = "uji-runtime")]
mod uji_runtime;

/// Mengembalikan versi `ata-core` untuk ditampilkan pada aplikasi platform.
#[uniffi::export]
#[must_use]
pub fn versi_core() -> String {
    ata_core::versi_core().to_owned()
}

/// Sumber waktu yang disediakan platform (misalnya Android) untuk `ata-core`.
#[uniffi::export(with_foreign)]
pub trait FfiSumberJam: Send + Sync {
    /// Waktu saat ini dalam milidetik sejak epoch UTC.
    fn sekarang_ms(&self) -> i64;
    /// Tanggal bisnis lokal dalam format `YYYYMMDD`.
    fn tanggal_bisnis(&self) -> u32;
}

/// Pembuat ID unik 16 byte (UUIDv7) yang disediakan platform.
#[uniffi::export(with_foreign)]
pub trait FfiPembuatId: Send + Sync {
    /// Menghasilkan ID unik sepanjang 16 byte.
    fn id_baru(&self) -> Vec<u8>;
}

struct AdaptorJam(Arc<dyn FfiSumberJam>);

impl SumberJam for AdaptorJam {
    fn sekarang_ms(&self) -> i64 {
        self.0.sekarang_ms()
    }

    fn tanggal_bisnis(&self) -> u32 {
        self.0.tanggal_bisnis()
    }
}

struct AdaptorId(Arc<dyn FfiPembuatId>);

impl PembuatId for AdaptorId {
    fn id_baru(&self) -> [u8; 16] {
        let bytes = self.0.id_baru();
        let mut hasil = [0u8; 16];
        if let Ok(arr) = <[u8; 16]>::try_from(bytes.as_slice()) {
            hasil = arr;
        }
        hasil
    }
}

/// Layar aplikasi kasir MVP yang diekspor ke platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiScreen {
    Masuk,
    BukaKasir,
    Jual,
    Bayar,
    TutupKasir,
    StatusSinkron,
}

/// Peran baku pengguna.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiPeran {
    Cashier,
    Supervisor,
    Manager,
    Owner,
}

/// Tingkat peringatan pada layar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAlertLevel {
    Info,
    Warning,
    Critical,
}

/// Kode peringatan tetap tanpa teks bahasa UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAlertCode {
    OfflineMode,
    UnsentCommands,
    SyncHeld,
    PrintFailed,
}

/// Satu peringatan untuk ditampilkan UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiAlertItem {
    pub level: FfiAlertLevel,
    pub code: FfiAlertCode,
}

/// Kode kesalahan tetap tanpa kalimat bahasa UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiUiErrorCode {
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

/// Kesalahan terstruktur yang dikirim ke UI.
///
/// Untuk `DbError`, `detail` sengaja dikosongkan agar path file dan pesan SQL mentah
/// tidak pernah bocor ke layar pengguna.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum FfiUiError {
    Kode {
        code: FfiUiErrorCode,
        detail: Option<String>,
        sisa_percobaan: Option<i64>,
        locked_until_ms: Option<i64>,
    },
}

impl FfiUiError {
    #[must_use]
    const fn dari(code: FfiUiErrorCode, detail: Option<String>) -> Self {
        Self::Kode {
            code,
            detail,
            sisa_percobaan: None,
            locked_until_ms: None,
        }
    }

    #[must_use]
    pub const fn code(&self) -> FfiUiErrorCode {
        match self {
            Self::Kode { code, .. } => *code,
        }
    }

    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Kode { detail, .. } => detail.as_deref(),
        }
    }

    #[must_use]
    pub const fn sisa_percobaan(&self) -> Option<i64> {
        match self {
            Self::Kode { sisa_percobaan, .. } => *sisa_percobaan,
        }
    }

    #[must_use]
    pub const fn locked_until_ms(&self) -> Option<i64> {
        match self {
            Self::Kode {
                locked_until_ms, ..
            } => *locked_until_ms,
        }
    }
}

impl fmt::Display for FfiUiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Kode {
                code,
                detail: Some(detail),
                ..
            } => write!(f, "{code:?}: {detail}"),
            Self::Kode {
                code, detail: None, ..
            } => write!(f, "{code:?}"),
        }
    }
}

impl std::error::Error for FfiUiError {}

/// Aksi UI tahap tugas `2.2`–`2.5` (Masuk, Buka kasir, Jual, keranjang, Bayar tunai, dan Tutup kasir).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiAction {
    Login {
        user_id: Vec<u8>,
        pin: String,
    },
    Logout,
    OpenSession {
        opening_cash: i64,
    },
    Navigate {
        screen: FfiScreen,
    },
    Scan {
        barcode: String,
    },
    Search {
        query: String,
        page: u32,
    },
    AddItem {
        product_id: Vec<u8>,
        qty_milli: i64,
    },
    SetQty {
        line_no: i64,
        qty_milli: i64,
        revision: i64,
    },
    RemoveLine {
        line_no: i64,
        revision: i64,
    },
    HoldCart {
        cart_id: Vec<u8>,
        revision: i64,
    },
    ResumeCart {
        cart_id: Vec<u8>,
        revision: i64,
    },
    DropCart {
        cart_id: Vec<u8>,
        revision: i64,
    },
    PayCash {
        cart_id: Vec<u8>,
        revision: i64,
        paid: i64,
    },
    CloseSession {
        counted_cash: i64,
        deposited_cash: i64,
        pin: String,
    },
    /// Menutup layar ringkasan hasil tutup kasir tanpa mengubah data kas atau sesi.
    DismissLastClose,
}

/// Status keranjang yang diekspor ke UI platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusKeranjang {
    Open,
    Held,
    Paid,
    Dropped,
}

/// Satu baris barang di dalam [`FfiCartView`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiCartLineView {
    pub line_no: i64,
    pub product_id: Vec<u8>,
    pub name: String,
    pub qty_milli: i64,
    pub unit_price: i64,
    pub discount: i64,
    pub gross_amount: i64,
    pub line_total: i64,
}

/// Keadaan keranjang aktif yang seluruh nilainya sudah dihitung oleh `ata-core`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiCartView {
    pub cart_id: Vec<u8>,
    pub sale_id: Vec<u8>,
    pub revision: i64,
    pub state: FfiStatusKeranjang,
    pub lines: Vec<FfiCartLineView>,
    pub subtotal: i64,
    pub discount_line: i64,
    pub discount_cart: i64,
    pub total_discount: i64,
    pub tax: i64,
    pub total: i64,
    pub has_discount: bool,
    pub has_tax: bool,
    pub has_adjustment: bool,
    pub ready_to_pay: bool,
}

/// Ringkasan keranjang yang sedang ditahan (`held`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHeldCartSummary {
    pub cart_id: Vec<u8>,
    pub revision: i64,
    pub line_count: u32,
    pub total: i64,
}

/// Satu item hasil pencarian produk.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSearchItemView {
    pub product_id: Vec<u8>,
    pub sku: String,
    pub name: String,
    pub price: Option<i64>,
}

/// Satu halaman hasil pencarian produk.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSearchView {
    pub query: String,
    pub page: u32,
    pub page_size: u32,
    pub has_next: bool,
    pub items: Vec<FfiSearchItemView>,
}

/// Ringkasan pengguna aktif untuk layar Masuk (tanpa `pin_hash`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiUserSummary {
    pub user_id: Vec<u8>,
    pub name: String,
    pub role: FfiPeran,
    pub is_locked: bool,
    pub locked_until_ms: Option<i64>,
}

/// Informasi kasir yang sedang login.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiCashierView {
    pub user_id: Vec<u8>,
    pub name: String,
    pub role: FfiPeran,
    pub hanya_tutup_shift: bool,
    pub boleh_kembali_ke_jual: bool,
}

/// Informasi sesi kasir yang sedang terbuka.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSessionView {
    pub session_id: Vec<u8>,
    pub business_date: u32,
    pub opening_cash: i64,
    pub expected_cash: i64,
}

/// Klasifikasi selisih kas fisik terhadap kas seharusnya saat tutup kasir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusSelisihKas {
    Pas,
    Lebih,
    Kurang,
}

/// Ringkasan hasil tutup kasir terakhir (seluruh nilai dihitung oleh `ata-core`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLastCloseView {
    pub session_id: Vec<u8>,
    pub expected_cash: i64,
    pub counted_cash: i64,
    pub difference: i64,
    pub difference_status: FfiStatusSelisihKas,
    pub difference_label: String,
    pub difference_text: String,
    pub deposited_cash: i64,
}

/// Status sinkronisasi saat ini.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSyncView {
    pub online: bool,
    pub connected: bool,
    pub sent_seq: u64,
    pub durable_seq: u64,
    pub unsent_count: u64,
    pub undurable_count: u64,
    pub last_sync_at_ms: Option<i64>,
    pub held_status: Option<String>,
    pub last_error_code: Option<String>,
    pub device_registered: bool,
    pub initial_sync_done: bool,
    pub downlink_in_progress: bool,
    pub downlink_last_at_ms: Option<i64>,
    pub downlink_last_error_code: Option<String>,
    pub downlink_pages_done: u64,
    pub downlink_changes_done: u64,
    pub downlink_resyncing: bool,
    pub downlink_update_required: bool,
    pub connection_label: String,
    pub connection_positive: bool,
    pub held_message: Option<String>,
    pub show_connection_error_hint: bool,
    pub downlink_status_label: String,
    pub downlink_banner_message: Option<String>,
}

/// Satu baris barang pada struk penjualan yang sudah disimpan.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiReceiptLineView {
    pub line_no: i64,
    pub product_id: Vec<u8>,
    pub name: String,
    pub qty_milli: i64,
    pub unit_price: i64,
    pub discount: i64,
    pub has_discount: bool,
    pub tax: i64,
    pub line_total: i64,
    pub unit_name: Option<String>,
}

/// Hasil pembayaran tunai terakhir beserta rincian struk.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPaymentView {
    pub sale_id: Vec<u8>,
    pub receipt_no: String,
    pub created_at_ms: i64,
    pub total: i64,
    pub paid: i64,
    pub change_due: i64,
    pub already_paid: bool,
    pub lines: Vec<FfiReceiptLineView>,
}

/// Status pekerjaan cetak struk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusCetak {
    Waiting,
    Done,
    Failed,
}

/// Satu pekerjaan cetak struk dalam antrean.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPrintJobView {
    pub job_id: Vec<u8>,
    pub sale_id: Vec<u8>,
    pub receipt_no: String,
    pub state: FfiStatusCetak,
}

/// Pemberitahuan perubahan harga satu produk saat keranjang `held` dilanjutkan.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPriceChangeView {
    pub product_id: Vec<u8>,
    pub name: String,
    pub old_price: i64,
    pub new_price: i64,
}

/// Keadaan layar yang dikembalikan `ata-core` ke UI platform.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiViewState {
    pub versi_kontrak: u32,
    pub screen: FfiScreen,
    pub store_code: String,
    pub device_code: String,
    pub users: Vec<FfiUserSummary>,
    pub cashier: Option<FfiCashierView>,
    pub session: Option<FfiSessionView>,
    pub last_close: Option<FfiLastCloseView>,
    pub cart: Option<FfiCartView>,
    pub held_carts: Vec<FfiHeldCartSummary>,
    pub price_changes: Vec<FfiPriceChangeView>,
    pub open_cart_count: u64,
    pub payment: Option<FfiPaymentView>,
    pub search: FfiSearchView,
    pub sync: FfiSyncView,
    pub alerts: Vec<FfiAlertItem>,
    pub print_queue: Vec<FfiPrintJobView>,
}

/// Pembungkus UniFFI untuk [`MesinKasir`].
#[derive(uniffi::Object)]
pub struct FfiMesinKasir {
    mesin: MesinKasir,
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Membuka database SQLCipher dari file memakai kunci 32 byte dari platform.
    ///
    /// # Errors
    /// Mengembalikan [`FfiUiError`] bila panjang kunci bukan 32 byte atau database gagal dibuka.
    #[uniffi::constructor]
    pub fn buka(
        jalur_db: String,
        mut kunci_db: Vec<u8>,
        jam: Arc<dyn FfiSumberJam>,
        id_gen: Arc<dyn FfiPembuatId>,
        catalog_version: u64,
    ) -> Result<Arc<Self>, FfiUiError> {
        let mut kunci_array = match <[u8; 32]>::try_from(kunci_db.as_slice()) {
            Ok(arr) => arr,
            Err(_) => {
                hapus_sementara_vec(&mut kunci_db);
                return Err(FfiUiError::dari(
                    FfiUiErrorCode::InvalidInput,
                    Some("kunci_db_harus_32_byte".to_owned()),
                ));
            }
        };
        hapus_sementara_vec(&mut kunci_db);

        let kunci = KunciDb::dari_bytes(kunci_array);
        hapus_sementara_array(&mut kunci_array);

        let mesin = MesinKasir::buka(
            Path::new(&jalur_db),
            &kunci,
            Arc::new(AdaptorJam(jam)),
            Arc::new(AdaptorId(id_gen)),
            catalog_version,
        )
        .map_err(peta_error)?;

        Ok(Arc::new(Self { mesin }))
    }

    /// Membaca potret [`FfiViewState`] saat ini.
    ///
    /// # Errors
    /// Mengembalikan [`FfiUiError`] bila gagal membaca state.
    pub fn state_saat_ini(&self) -> Result<FfiViewState, FfiUiError> {
        self.mesin
            .state_saat_ini()
            .map(peta_view_state)
            .map_err(peta_error)
    }

    /// Memproses satu aksi UI dan mengembalikan [`FfiViewState`] terbaru.
    ///
    /// # Errors
    /// Mengembalikan [`FfiUiError`] bila masukan tidak valid atau aturan `ata-core` menolak aksi.
    pub fn dispatch(&self, action: FfiAction) -> Result<FfiViewState, FfiUiError> {
        let core_action = match action {
            FfiAction::Login { user_id, pin } => Action::Login {
                user_id: parse_id_16(&user_id, "user_id_harus_16_byte")?,
                pin,
            },
            FfiAction::Logout => Action::Logout,
            FfiAction::OpenSession { opening_cash } => Action::OpenSession { opening_cash },
            FfiAction::Navigate { screen } => Action::Navigate(peta_screen_ke_core(screen)),
            FfiAction::Scan { barcode } => Action::Scan { barcode },
            FfiAction::Search { query, page } => Action::Search { query, page },
            FfiAction::AddItem {
                product_id,
                qty_milli,
            } => Action::AddItem {
                product_id: parse_id_16(&product_id, "product_id_harus_16_byte")?,
                qty_milli,
            },
            FfiAction::SetQty {
                line_no,
                qty_milli,
                revision,
            } => Action::SetQty {
                line_no,
                qty_milli,
                revision,
            },
            FfiAction::RemoveLine { line_no, revision } => Action::RemoveLine { line_no, revision },
            FfiAction::HoldCart { cart_id, revision } => Action::HoldCart {
                cart_id: parse_id_16(&cart_id, "cart_id_harus_16_byte")?,
                revision,
            },
            FfiAction::ResumeCart { cart_id, revision } => Action::ResumeCart {
                cart_id: parse_id_16(&cart_id, "cart_id_harus_16_byte")?,
                revision,
            },
            FfiAction::DropCart { cart_id, revision } => Action::DropCart {
                cart_id: parse_id_16(&cart_id, "cart_id_harus_16_byte")?,
                revision,
            },
            FfiAction::PayCash {
                cart_id,
                revision,
                paid,
            } => Action::PayCash {
                cart_id: parse_id_16(&cart_id, "cart_id_harus_16_byte")?,
                revision,
                paid,
            },
            FfiAction::CloseSession {
                counted_cash,
                deposited_cash,
                pin,
            } => Action::CloseSession {
                counted_cash,
                deposited_cash,
                pin,
            },
            FfiAction::DismissLastClose => Action::DismissLastClose,
        };

        self.mesin
            .dispatch(core_action)
            .map(peta_view_state)
            .map_err(peta_error)
    }
}

fn parse_id_16(bytes: &[u8], kode_detail: &'static str) -> Result<[u8; 16], FfiUiError> {
    <[u8; 16]>::try_from(bytes)
        .map_err(|_| FfiUiError::dari(FfiUiErrorCode::InvalidInput, Some(kode_detail.to_owned())))
}

/// Memastikan ada pengguna login aktif (atau pemilik shift terbuka bila diizinkan)
/// dengan memeriksa ulang kolom `active` dari database (`ADR-0036`).
pub(crate) fn pastikan_login_ffi(
    mesin: &FfiMesinKasir,
    boleh_hanya_tutup_shift: bool,
) -> Result<(), FfiUiError> {
    let Some(pengguna) = mesin.mesin.pengguna_login().map_err(peta_error)? else {
        return Err(FfiUiError::dari(FfiUiErrorCode::Unauthorized, None));
    };
    if pengguna.hanya_tutup_shift && !boleh_hanya_tutup_shift {
        return Err(FfiUiError::dari(FfiUiErrorCode::Unauthorized, None));
    }
    let user_id = pengguna.user_id;
    let aktif_dan_sah = mesin
        .mesin
        .dengan_db(|db| {
            let conn = db.conn();
            let active: Option<i64> = conn
                .query_row(
                    "SELECT active FROM app_user WHERE user_id = ?1",
                    [&user_id[..]],
                    |r| r.get(0),
                )
                .ok();
            if active == Some(1) {
                return Ok(true);
            }
            if !boleh_hanya_tutup_shift {
                return Ok(false);
            }
            let pemilik_shift: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM cash_session WHERE closed_at IS NULL AND cashier_id = ?1 LIMIT 1",
                    [&user_id[..]],
                    |r| r.get(0),
                )
                .ok();
            Ok(pemilik_shift.is_some())
        })
        .map_err(peta_error)?;
    if !aktif_dan_sah {
        return Err(FfiUiError::dari(FfiUiErrorCode::Unauthorized, None));
    }
    Ok(())
}

#[cfg(feature = "dev-seed")]
#[uniffi::export]
impl FfiMesinKasir {
    /// Mengisi data contoh khusus mode pengembangan (`dev-seed`). Tidak ada pada build rilis.
    ///
    /// # Errors
    /// Mengembalikan [`FfiUiError`] jika gagal menulis data contoh ke database lokal.
    pub fn isi_data_contoh_dev(&self) -> Result<(), FfiUiError> {
        self.mesin.isi_data_contoh_dev().map_err(peta_error)
    }
}

/// Menimpa buffer sementara dengan nol memakai `zeroize` (`BUG-0045`).
fn hapus_sementara_vec(buf: &mut [u8]) {
    buf.zeroize();
}

fn hapus_sementara_array(buf: &mut [u8; 32]) {
    buf.zeroize();
}

fn peta_view_state(s: ViewState) -> FfiViewState {
    FfiViewState {
        versi_kontrak: s.versi_kontrak,
        screen: peta_screen(s.screen),
        store_code: s.store_code,
        device_code: s.device_code,
        users: s.users.into_iter().map(peta_user).collect(),
        cashier: s.cashier.map(peta_cashier),
        session: s.session.map(peta_session),
        last_close: s.last_close.map(peta_last_close),
        cart: s.cart.map(peta_cart),
        held_carts: s.held_carts.into_iter().map(peta_held_cart).collect(),
        price_changes: s
            .price_changes
            .into_iter()
            .map(|p| FfiPriceChangeView {
                product_id: p.product_id.to_vec(),
                name: p.name,
                old_price: p.old_price,
                new_price: p.new_price,
            })
            .collect(),
        open_cart_count: s.open_cart_count,
        payment: s.payment.map(peta_payment),
        search: peta_search(s.search),
        sync: peta_sync(s.sync),
        alerts: s.alerts.into_iter().map(peta_alert).collect(),
        print_queue: s.print_queue.into_iter().map(peta_print_job).collect(),
    }
}

fn peta_receipt_line(l: ReceiptLineView) -> FfiReceiptLineView {
    FfiReceiptLineView {
        line_no: l.line_no,
        product_id: l.product_id.to_vec(),
        name: l.name,
        qty_milli: l.qty_milli,
        unit_price: l.unit_price,
        discount: l.discount,
        has_discount: l.has_discount,
        tax: l.tax,
        line_total: l.line_total,
        unit_name: l.unit_name,
    }
}

fn peta_payment(p: PaymentView) -> FfiPaymentView {
    FfiPaymentView {
        sale_id: p.sale_id.to_vec(),
        receipt_no: p.receipt_no,
        created_at_ms: p.created_at_ms,
        total: p.total,
        paid: p.paid,
        change_due: p.change_due,
        already_paid: p.already_paid,
        lines: p.lines.into_iter().map(peta_receipt_line).collect(),
    }
}

const fn peta_status_cetak(s: StatusCetak) -> FfiStatusCetak {
    match s {
        StatusCetak::Waiting => FfiStatusCetak::Waiting,
        StatusCetak::Done => FfiStatusCetak::Done,
        StatusCetak::Failed => FfiStatusCetak::Failed,
    }
}

fn peta_print_job(j: PrintJobView) -> FfiPrintJobView {
    FfiPrintJobView {
        job_id: j.job_id.to_vec(),
        sale_id: j.sale_id.to_vec(),
        receipt_no: j.receipt_no,
        state: peta_status_cetak(j.state),
    }
}

const fn peta_status_keranjang(s: StatusKeranjang) -> FfiStatusKeranjang {
    match s {
        StatusKeranjang::Open => FfiStatusKeranjang::Open,
        StatusKeranjang::Held => FfiStatusKeranjang::Held,
        StatusKeranjang::Paid => FfiStatusKeranjang::Paid,
        StatusKeranjang::Dropped => FfiStatusKeranjang::Dropped,
    }
}

fn peta_cart_line(l: CartLineView) -> FfiCartLineView {
    FfiCartLineView {
        line_no: l.line_no,
        product_id: l.product_id.to_vec(),
        name: l.name,
        qty_milli: l.qty_milli,
        unit_price: l.unit_price,
        discount: l.discount,
        gross_amount: l.gross_amount,
        line_total: l.line_total,
    }
}

fn peta_cart(c: CartView) -> FfiCartView {
    FfiCartView {
        cart_id: c.cart_id.to_vec(),
        sale_id: c.sale_id.to_vec(),
        revision: c.revision,
        state: peta_status_keranjang(c.state),
        lines: c.lines.into_iter().map(peta_cart_line).collect(),
        subtotal: c.subtotal,
        discount_line: c.discount_line,
        discount_cart: c.discount_cart,
        total_discount: c.total_discount,
        tax: c.tax,
        total: c.total,
        has_discount: c.has_discount,
        has_tax: c.has_tax,
        has_adjustment: c.has_adjustment,
        ready_to_pay: c.ready_to_pay,
    }
}

fn peta_held_cart(h: HeldCartSummary) -> FfiHeldCartSummary {
    FfiHeldCartSummary {
        cart_id: h.cart_id.to_vec(),
        revision: h.revision,
        line_count: h.line_count,
        total: h.total,
    }
}

fn peta_search_item(item: SearchItemView) -> FfiSearchItemView {
    FfiSearchItemView {
        product_id: item.product_id.to_vec(),
        sku: item.sku,
        name: item.name,
        price: item.price,
    }
}

fn peta_search(s: SearchView) -> FfiSearchView {
    FfiSearchView {
        query: s.query,
        page: s.page,
        page_size: s.page_size,
        has_next: s.has_next,
        items: s.items.into_iter().map(peta_search_item).collect(),
    }
}

const fn peta_screen(s: Screen) -> FfiScreen {
    match s {
        Screen::Masuk => FfiScreen::Masuk,
        Screen::BukaKasir => FfiScreen::BukaKasir,
        Screen::Jual => FfiScreen::Jual,
        Screen::Bayar => FfiScreen::Bayar,
        Screen::TutupKasir => FfiScreen::TutupKasir,
        Screen::StatusSinkron => FfiScreen::StatusSinkron,
    }
}

const fn peta_screen_ke_core(s: FfiScreen) -> Screen {
    match s {
        FfiScreen::Masuk => Screen::Masuk,
        FfiScreen::BukaKasir => Screen::BukaKasir,
        FfiScreen::Jual => Screen::Jual,
        FfiScreen::Bayar => Screen::Bayar,
        FfiScreen::TutupKasir => Screen::TutupKasir,
        FfiScreen::StatusSinkron => Screen::StatusSinkron,
    }
}

const fn peta_peran(p: Peran) -> FfiPeran {
    match p {
        Peran::Cashier => FfiPeran::Cashier,
        Peran::Supervisor => FfiPeran::Supervisor,
        Peran::Manager => FfiPeran::Manager,
        Peran::Owner => FfiPeran::Owner,
    }
}

fn peta_user(u: UserSummary) -> FfiUserSummary {
    FfiUserSummary {
        user_id: u.user_id.to_vec(),
        name: u.name,
        role: peta_peran(u.role),
        is_locked: u.is_locked,
        locked_until_ms: u.locked_until_ms,
    }
}

fn peta_cashier(c: CashierView) -> FfiCashierView {
    FfiCashierView {
        user_id: c.user_id.to_vec(),
        name: c.name,
        role: peta_peran(c.role),
        hanya_tutup_shift: c.hanya_tutup_shift,
        boleh_kembali_ke_jual: c.boleh_kembali_ke_jual,
    }
}

fn peta_session(s: SessionView) -> FfiSessionView {
    FfiSessionView {
        session_id: s.session_id.to_vec(),
        business_date: s.business_date,
        opening_cash: s.opening_cash,
        expected_cash: s.expected_cash,
    }
}

fn peta_last_close(c: LastCloseView) -> FfiLastCloseView {
    let difference_status = match c.difference_status {
        StatusSelisihKas::Pas => FfiStatusSelisihKas::Pas,
        StatusSelisihKas::Lebih => FfiStatusSelisihKas::Lebih,
        StatusSelisihKas::Kurang => FfiStatusSelisihKas::Kurang,
    };
    FfiLastCloseView {
        session_id: c.session_id.to_vec(),
        expected_cash: c.expected_cash,
        counted_cash: c.counted_cash,
        difference: c.difference,
        difference_status,
        difference_label: c.difference_label,
        difference_text: c.difference_text,
        deposited_cash: c.deposited_cash,
    }
}

fn peta_sync(s: SyncView) -> FfiSyncView {
    FfiSyncView {
        online: s.online,
        connected: s.connected,
        sent_seq: s.sent_seq,
        durable_seq: s.durable_seq,
        unsent_count: s.unsent_count,
        undurable_count: s.undurable_count,
        last_sync_at_ms: s.last_sync_at_ms,
        held_status: s.held_status,
        last_error_code: s.last_error_code,
        device_registered: s.device_registered,
        initial_sync_done: s.initial_sync_done,
        downlink_in_progress: s.downlink_in_progress,
        downlink_last_at_ms: s.downlink_last_at_ms,
        downlink_last_error_code: s.downlink_last_error_code,
        downlink_pages_done: s.downlink_pages_done,
        downlink_changes_done: s.downlink_changes_done,
        downlink_resyncing: s.downlink_resyncing,
        downlink_update_required: s.downlink_update_required,
        connection_label: s.connection_label,
        connection_positive: s.connection_positive,
        held_message: s.held_message,
        show_connection_error_hint: s.show_connection_error_hint,
        downlink_status_label: s.downlink_status_label,
        downlink_banner_message: s.downlink_banner_message,
    }
}

const fn peta_alert(a: AlertItem) -> FfiAlertItem {
    let level = match a.level {
        AlertLevel::Info => FfiAlertLevel::Info,
        AlertLevel::Warning => FfiAlertLevel::Warning,
        AlertLevel::Critical => FfiAlertLevel::Critical,
    };
    let code = match a.code {
        AlertCode::OfflineMode => FfiAlertCode::OfflineMode,
        AlertCode::UnsentCommands => FfiAlertCode::UnsentCommands,
        AlertCode::SyncHeld => FfiAlertCode::SyncHeld,
        AlertCode::PrintFailed => FfiAlertCode::PrintFailed,
    };
    FfiAlertItem { level, code }
}

fn peta_error(err: UiError) -> FfiUiError {
    let code = match err.code {
        UiErrorCode::InvalidPin => FfiUiErrorCode::InvalidPin,
        UiErrorCode::UserNotFound => FfiUiErrorCode::UserNotFound,
        UiErrorCode::UserInactive => FfiUiErrorCode::UserInactive,
        UiErrorCode::UserLocked => FfiUiErrorCode::UserLocked,
        UiErrorCode::Unauthorized => FfiUiErrorCode::Unauthorized,
        UiErrorCode::SessionAlreadyOpen => FfiUiErrorCode::SessionAlreadyOpen,
        UiErrorCode::NoOpenSession => FfiUiErrorCode::NoOpenSession,
        UiErrorCode::StaleCart => FfiUiErrorCode::StaleCart,
        UiErrorCode::CartNotFound => FfiUiErrorCode::CartNotFound,
        UiErrorCode::CartNotOpen => FfiUiErrorCode::CartNotOpen,
        UiErrorCode::CartNotHeld => FfiUiErrorCode::CartNotHeld,
        UiErrorCode::CartEmpty => FfiUiErrorCode::CartEmpty,
        UiErrorCode::ProductNotFound => FfiUiErrorCode::ProductNotFound,
        UiErrorCode::ProductInactive => FfiUiErrorCode::ProductInactive,
        UiErrorCode::UnitInactive => FfiUiErrorCode::UnitInactive,
        UiErrorCode::UnitConversionChanged => FfiUiErrorCode::UnitConversionChanged,
        UiErrorCode::UnitProductMismatch => FfiUiErrorCode::UnitProductMismatch,
        UiErrorCode::UnitNominalNotAllowed => FfiUiErrorCode::UnitNominalNotAllowed,
        UiErrorCode::UnitFractionNotAllowed => FfiUiErrorCode::UnitFractionNotAllowed,
        UiErrorCode::ForbiddenCostField => FfiUiErrorCode::ForbiddenCostField,
        UiErrorCode::NonPositiveAmount => FfiUiErrorCode::NonPositiveAmount,
        UiErrorCode::PriceNotFound => FfiUiErrorCode::PriceNotFound,
        UiErrorCode::InsufficientPayment => FfiUiErrorCode::InsufficientPayment,
        UiErrorCode::InvalidInput => FfiUiErrorCode::InvalidInput,
        UiErrorCode::PrintJobNotFound => FfiUiErrorCode::PrintJobNotFound,
        UiErrorCode::SaleNotFound => FfiUiErrorCode::SaleNotFound,
        UiErrorCode::FeatureNotAvailable => FfiUiErrorCode::FeatureNotAvailable,
        UiErrorCode::DeviceNotReady => FfiUiErrorCode::DeviceNotReady,
        UiErrorCode::AlreadyRegistered => FfiUiErrorCode::AlreadyRegistered,
        UiErrorCode::ArithmeticOverflow => FfiUiErrorCode::ArithmeticOverflow,
        UiErrorCode::InternalLock => FfiUiErrorCode::InternalLock,
        UiErrorCode::DbError => FfiUiErrorCode::DbError,
    };

    // Jangan pernah meneruskan pesan SQL atau path file mentah ke UI.
    let detail = if code == FfiUiErrorCode::DbError {
        None
    } else {
        err.detail
    };

    FfiUiError::Kode {
        code,
        detail,
        sisa_percobaan: err.sisa_percobaan,
        locked_until_ms: err.locked_until_ms,
    }
}

/// Hasil pembuatan bukti pendaftaran perangkat (`public_key` 32 byte dan `proof_signature` 64 byte).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBuktiDaftarEd25519 {
    pub public_key: Vec<u8>,
    pub proof_signature: Vec<u8>,
}

fn decode_kode_daftar_hex(input: &str) -> Result<Zeroizing<[u8; 16]>, FfiUiError> {
    let bersih = input.trim();
    if bersih.len() != 32 {
        return Err(FfiUiError::dari(
            FfiUiErrorCode::InvalidInput,
            Some("enrollment_code wajib tepat 32 karakter hex".to_owned()),
        ));
    }
    let mut out = Zeroizing::new([0_u8; 16]);
    let bytes = bersih.as_bytes();
    for i in 0..16 {
        let hi = (bytes[i * 2] as char).to_digit(16).ok_or_else(|| {
            FfiUiError::dari(
                FfiUiErrorCode::InvalidInput,
                Some("enrollment_code bukan format hex valid".to_owned()),
            )
        })?;
        let lo = (bytes[i * 2 + 1] as char).to_digit(16).ok_or_else(|| {
            FfiUiError::dari(
                FfiUiErrorCode::InvalidInput,
                Some("enrollment_code bukan format hex valid".to_owned()),
            )
        })?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Ok(out)
}

/// Menyusun kunci publik dan tanda tangan *proof of possession* pendaftaran perangkat (`BUG-0039`).
///
/// Seed privat Ed25519 cukup melintasi batas FFI satu kali dan dibersihkan otomatis oleh `Zeroizing`.
#[uniffi::export]
pub fn buat_bukti_daftar_ed25519(
    seed: Vec<u8>,
    tenant_id: Vec<u8>,
    enrollment_code: String,
) -> Result<FfiBuktiDaftarEd25519, FfiUiError> {
    use ed25519_dalek::Signer;
    let seed = Zeroizing::new(seed);
    let seed_arr: Zeroizing<[u8; 32]> =
        Zeroizing::new(seed.as_slice().try_into().map_err(|_| {
            FfiUiError::dari(
                FfiUiErrorCode::InvalidInput,
                Some("seed Ed25519 wajib 32 byte".to_owned()),
            )
        })?);
    let tenant_arr: [u8; 16] = tenant_id.as_slice().try_into().map_err(|_| {
        FfiUiError::dari(
            FfiUiErrorCode::InvalidInput,
            Some("tenant_id wajib 16 byte".to_owned()),
        )
    })?;
    let kode_raw = decode_kode_daftar_hex(&enrollment_code)?;
    let code_hash = hash_kode_daftar(&kode_raw);

    let signing = ed25519_dalek::SigningKey::from_bytes(&seed_arr);
    let public_key = signing.verifying_key().to_bytes();
    let pesan = pesan_bukti_kunci(&tenant_arr, &code_hash, &public_key);
    let sig = signing.sign(&pesan).to_bytes();

    Ok(FfiBuktiDaftarEd25519 {
        public_key: public_key.to_vec(),
        proof_signature: sig.to_vec(),
    })
}

/// Menurunkan kunci publik Ed25519 (32 byte) dari seed privat 32 byte memakai `ed25519-dalek` 3.0.0.
///
/// Seed sementara selalu dihapus otomatis oleh `Zeroizing` (`BUG-0045`).
#[uniffi::export]
pub fn ed25519_public_key(seed: Vec<u8>) -> Result<Vec<u8>, FfiUiError> {
    let seed = Zeroizing::new(seed);
    let seed_arr: Zeroizing<[u8; 32]> =
        Zeroizing::new(seed.as_slice().try_into().map_err(|_| {
            FfiUiError::dari(
                FfiUiErrorCode::InvalidInput,
                Some("seed Ed25519 wajib 32 byte".to_owned()),
            )
        })?);
    let signing = ed25519_dalek::SigningKey::from_bytes(&seed_arr);
    Ok(signing.verifying_key().to_bytes().to_vec())
}

/// Menandatangani pesan memakai seed privat Ed25519 (32 byte) dengan `ed25519-dalek` 3.0.0.
///
/// Seed sementara selalu dihapus otomatis oleh `Zeroizing` (`BUG-0045`).
#[uniffi::export]
pub fn ed25519_sign(seed: Vec<u8>, message: Vec<u8>) -> Result<Vec<u8>, FfiUiError> {
    use ed25519_dalek::Signer;
    let seed = Zeroizing::new(seed);
    let seed_arr: Zeroizing<[u8; 32]> =
        Zeroizing::new(seed.as_slice().try_into().map_err(|_| {
            FfiUiError::dari(
                FfiUiErrorCode::InvalidInput,
                Some("seed Ed25519 wajib 32 byte".to_owned()),
            )
        })?);
    let signing = ed25519_dalek::SigningKey::from_bytes(&seed_arr);
    Ok(signing.sign(&message).to_bytes().to_vec())
}

/// Identitas perangkat hasil pendaftaran server (`POST /v1/devices/enroll`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiIdentitasPerangkatBaru {
    pub tenant_id: Vec<u8>,
    pub store_id: Vec<u8>,
    pub device_id: Vec<u8>,
    pub store_code: String,
    pub device_code: String,
}

/// Hasil penerapan satu halaman unduhan arah turun.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiHasilTerapUnduh {
    Diterapkan {
        jumlah_perubahan: u64,
        sync_cursor: i64,
        has_more: bool,
    },
    SudahDiterapkan {
        sync_cursor: i64,
    },
    TidakAdaPerubahan {
        sync_cursor: i64,
    },
}

/// Error yang boleh dilempar callback pengunduh Kotlin/Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum FfiErrorUnduhJaringan {
    Sementara {
        pesan: String,
    },
    ResyncRequired {
        server_epoch: Vec<u8>,
        pesan: String,
    },
    UpdateRequired {
        pesan: String,
    },
}

impl core::fmt::Display for FfiErrorUnduhJaringan {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Sementara { pesan } => write!(f, "{pesan}"),
            Self::ResyncRequired { pesan, .. } => write!(f, "{pesan}"),
            Self::UpdateRequired { pesan } => write!(f, "{pesan}"),
        }
    }
}

/// Callback Kotlin/Android untuk mengunduh satu halaman byte mentah Protobuf `DownlinkEnvelope`.
///
/// Seluruh penguraian dan verifikasi byte Protobuf tetap dilakukan di `ata-core`
/// (`SumberPaket::Online`), bukan di Kotlin.
#[uniffi::export(with_foreign)]
pub trait FfiPengunduhSinkron: Send + Sync {
    fn unduh_halaman(
        &self,
        tenant_id: Vec<u8>,
        store_id: Vec<u8>,
        cursor: i64,
        limit: u32,
        epoch: Option<Vec<u8>>,
        cursor_token: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, FfiErrorUnduhJaringan>;

    /// Mengambil *trust anchor* Ed25519 (32 byte) lewat TLS (`GET /v1/devices/trust-anchor`).
    /// Mengembalikan `Ok(None)` hanya bila server membalas `503 TRUST_ANCHOR_NOT_CONFIGURED`.
    fn ambil_trust_anchor(
        &self,
        tenant_id: Vec<u8>,
        device_id: Vec<u8>,
    ) -> Result<Option<Vec<u8>>, FfiErrorUnduhJaringan>;
}

struct AdaptorPengunduh {
    inner: Arc<dyn FfiPengunduhSinkron>,
}

impl ata_core::sinkron_turun::PengunduhSinkron for AdaptorPengunduh {
    fn unduh_halaman(
        &self,
        tenant_id: [u8; 16],
        store_id: [u8; 16],
        cursor: i64,
        limit: u32,
        epoch: Option<[u8; 16]>,
        cursor_token: Option<[u8; 16]>,
    ) -> Result<Vec<u8>, ata_core::sinkron_turun::ErrorUnduhJaringan> {
        self.inner
            .unduh_halaman(
                tenant_id.to_vec(),
                store_id.to_vec(),
                cursor,
                limit,
                epoch.map(|e| e.to_vec()),
                cursor_token.map(|t| t.to_vec()),
            )
            .map_err(|e| match e {
                FfiErrorUnduhJaringan::Sementara { pesan } => {
                    ata_core::sinkron_turun::ErrorUnduhJaringan::Sementara(pesan)
                }
                FfiErrorUnduhJaringan::ResyncRequired {
                    server_epoch,
                    pesan,
                } => match <[u8; 16]>::try_from(server_epoch.as_slice()) {
                    Ok(ep) if ep != [0_u8; 16] => {
                        ata_core::sinkron_turun::ErrorUnduhJaringan::ResyncRequired {
                            server_epoch: ep,
                            pesan,
                        }
                    }
                    _ => ata_core::sinkron_turun::ErrorUnduhJaringan::Sementara(
                        "server_epoch pada balasan 409 tidak valid".to_owned(),
                    ),
                },
                FfiErrorUnduhJaringan::UpdateRequired { pesan } => {
                    ata_core::sinkron_turun::ErrorUnduhJaringan::UpdateRequired(pesan)
                }
            })
    }

    fn ambil_trust_anchor(
        &self,
        tenant_id: [u8; 16],
        device_id: [u8; 16],
    ) -> Result<Option<[u8; 32]>, ata_core::sinkron_turun::ErrorUnduhJaringan> {
        let hasil = self
            .inner
            .ambil_trust_anchor(tenant_id.to_vec(), device_id.to_vec())
            .map_err(|e| match e {
                FfiErrorUnduhJaringan::Sementara { pesan }
                | FfiErrorUnduhJaringan::UpdateRequired { pesan }
                | FfiErrorUnduhJaringan::ResyncRequired { pesan, .. } => {
                    ata_core::sinkron_turun::ErrorUnduhJaringan::Sementara(pesan)
                }
            })?;
        match hasil {
            None => Ok(None),
            Some(bytes) => {
                let key: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
                    ata_core::sinkron_turun::ErrorUnduhJaringan::Sementara(
                        "panjang verify_key_ed25519 dari server wajib 32 byte".to_owned(),
                    )
                })?;
                Ok(Some(key))
            }
        }
    }
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Menyimpan identitas perangkat baru ke `device_state` dengan `initial_sync_done = 0`.
    pub fn simpan_identitas_perangkat(
        &self,
        input: FfiIdentitasPerangkatBaru,
    ) -> Result<FfiViewState, FfiUiError> {
        self.simpan_identitas_perangkat_dengan_trust_anchor(input, None)
    }

    /// Menyimpan identitas perangkat baru dan (opsional) *trust anchor* Ed25519 (32 byte)
    /// dalam satu transaksi SQLite atomik (`ADR-0044`).
    pub fn simpan_identitas_perangkat_dengan_trust_anchor(
        &self,
        input: FfiIdentitasPerangkatBaru,
        verify_key_ed25519: Option<Vec<u8>>,
    ) -> Result<FfiViewState, FfiUiError> {
        let core_input = ata_core::sinkron_turun::IdentitasPerangkatBaru {
            tenant_id: parse_id_16(&input.tenant_id, "tenant_id")?,
            store_id: parse_id_16(&input.store_id, "store_id")?,
            device_id: parse_id_16(&input.device_id, "device_id")?,
            store_code: input.store_code,
            device_code: input.device_code,
        };
        let vk_opt = match verify_key_ed25519 {
            None => None,
            Some(bytes) => {
                let arr: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
                    FfiUiError::dari(
                        FfiUiErrorCode::InvalidInput,
                        Some("verify_key_ed25519 wajib tepat 32 byte".to_owned()),
                    )
                })?;
                Some(arr)
            }
        };
        self.mesin
            .simpan_identitas_perangkat_dengan_trust_anchor(&core_input, vk_opt.as_ref())
            .map(peta_view_state)
            .map_err(peta_error)
    }

    /// Menerapkan satu paket byte Protobuf unduhan online (`SumberPaket::Online`) secara atomik.
    pub fn terapkan_paket_unduh(
        &self,
        bytes_amplop: Vec<u8>,
    ) -> Result<FfiHasilTerapUnduh, FfiUiError> {
        use ata_core::sinkron_turun::HasilTerapUnduh;
        let hasil = self
            .mesin
            .terapkan_paket_unduh_online(&bytes_amplop)
            .map_err(peta_error)?;
        Ok(match hasil {
            HasilTerapUnduh::Diterapkan {
                jumlah_perubahan,
                sync_cursor,
                has_more,
            } => FfiHasilTerapUnduh::Diterapkan {
                jumlah_perubahan: jumlah_perubahan as u64,
                sync_cursor,
                has_more,
            },
            HasilTerapUnduh::SudahDiterapkan { sync_cursor } => {
                FfiHasilTerapUnduh::SudahDiterapkan { sync_cursor }
            }
            HasilTerapUnduh::TidakAdaPerubahan { sync_cursor } => {
                FfiHasilTerapUnduh::TidakAdaPerubahan { sync_cursor }
            }
        })
    }

    /// Memasang callback pengunduh arah turun dari Kotlin/Android.
    pub fn pasang_pengunduh_sinkron(&self, pengunduh: Arc<dyn FfiPengunduhSinkron>) {
        self.mesin
            .pasang_pengunduh_sinkron(Arc::new(AdaptorPengunduh { inner: pengunduh }));
    }

    /// Memicu pekerja unduh latar secara non-blocking.
    pub fn picu_unduh(&self) -> Result<(), FfiUiError> {
        self.mesin.picu_unduh().map_err(peta_error)
    }

    /// Memicu pekerja unduh latar saat aplikasi dibuka (boleh melewati jeda backoff).
    pub fn picu_unduh_aplikasi_dibuka(&self) -> Result<(), FfiUiError> {
        self.mesin
            .picu_unduh_dengan_pemicu(ata_core::ui::PemicuUnduh::AplikasiDibuka)
            .map_err(peta_error)
    }

    /// Menjeda pekerja unduh latar (mis. saat aplikasi Android masuk latar belakang / `onStop`).
    pub fn jeda_unduh(&self) -> Result<(), FfiUiError> {
        self.mesin.jeda_unduh().map_err(peta_error)
    }

    /// Melanjutkan kembali pekerja unduh latar (mis. saat aplikasi kembali ke depan / `onStart`).
    pub fn lanjutkan_unduh(&self) -> Result<(), FfiUiError> {
        self.mesin.lanjutkan_unduh().map_err(peta_error)
    }

    /// Menunggu pekerja unduh latar selesai hingga batas milidetik tertentu.
    pub fn tunggu_unduh_selesai(&self, batas_ms: u64) -> bool {
        self.mesin
            .tunggu_unduh_selesai(std::time::Duration::from_millis(batas_ms))
    }

    /// Memasang callback pengirim sinkronisasi arah naik dari Kotlin/Android.
    pub fn pasang_pengirim_sinkron(&self, pengirim: Arc<dyn FfiPengirimSinkron>) {
        self.mesin
            .pasang_pengirim_sinkron(Arc::new(AdaptorPengirim { inner: pengirim }));
    }

    /// Menjalankan satu siklus sinkronisasi arah naik secara non-blocking terhadap kunci state/DB.
    ///
    /// Pemanggil Android wajib menjalankan metode ini di luar Main thread.
    pub fn picu_sinkron(
        &self,
        pemicu: FfiPemicuSinkron,
    ) -> Result<FfiRingkasanSinkron, FfiUiError> {
        self.mesin
            .picu_sinkron(peta_pemicu_ke_core(pemicu))
            .map(peta_ringkasan_sinkron)
            .map_err(peta_error)
    }

    /// Mendaftarkan pengamat perubahan [`FfiViewState`] dan mengembalikan ID langganan.
    pub fn subscribe(&self, pengamat: Arc<dyn FfiPengamatState>) -> u64 {
        self.mesin
            .subscribe(Arc::new(AdaptorPengamat { inner: pengamat }))
    }

    /// Menghapus langganan pengamat berdasarkan ID dari [`Self::subscribe`].
    pub fn unsubscribe(&self, id: u64) {
        self.mesin.unsubscribe(id);
    }

    /// Menunggu pekerja sinkron naik selesai hingga batas milidetik tertentu.
    pub fn tunggu_sinkron_selesai(&self, batas_ms: u64) -> bool {
        self.mesin
            .tunggu_sinkron_selesai(std::time::Duration::from_millis(batas_ms))
    }

    /// Memberi sinyal berhenti ke pekerja latar secara non-blocking (tanpa `join()`).
    ///
    /// Aman dipanggil dari main/UI thread Android (misalnya pada `ViewModel.onCleared()`).
    pub fn minta_berhenti(&self) {
        self.mesin.minta_berhenti();
    }
}

/// Callback Kotlin/Android untuk menerima perubahan [`FfiViewState`] dari pekerja latar.
#[uniffi::export(with_foreign)]
pub trait FfiPengamatState: Send + Sync {
    fn saat_berubah(&self, state: FfiViewState);
}

struct AdaptorPengamat {
    inner: Arc<dyn FfiPengamatState>,
}

impl ata_core::ui::PengamatState for AdaptorPengamat {
    fn saat_berubah(&self, state: ViewState) {
        self.inner.saat_berubah(peta_view_state(state));
    }
}

/// Pemicu pelaksanaan sinkronisasi arah naik.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiPemicuSinkron {
    Manual,
    SaatAplikasiDibuka,
    SetelahTransaksi,
    Berkala,
}

/// Status balasan dari `POST /v1/commands`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusBalasanPerintah {
    Accepted,
    Duplicate,
    Gap,
    HashMismatch,
    Quarantined,
    DeviceRejected,
    UnsupportedVersion,
}

/// Status perangkat dari `GET /v1/devices/status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusPerangkat {
    Active,
    Draining,
    Revoked,
    Lost,
}

/// Hasil satu siklus sinkronisasi arah naik.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStatusHasilSinkron {
    Selesai,
    DilewatiBelumWaktunya,
    DilewatiSedangBerjalan,
    DilewatiOffline,
    Tertahan,
    GagalSementara,
}

/// Satu perintah berantai yang siap dikirim ke `POST /v1/commands`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPerintahKirim {
    pub device_seq: u64,
    pub command_id: Vec<u8>,
    pub header: Vec<u8>,
    pub body: Vec<u8>,
    pub prev_hash: Vec<u8>,
    pub hash: Vec<u8>,
}

/// Balasan terstruktur dari `POST /v1/commands`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBalasanKirim {
    pub status: FfiStatusBalasanPerintah,
    pub last_seq: u64,
    pub durable_seq: u64,
    pub detail: Option<String>,
}

/// Balasan terstruktur dari `GET /v1/devices/status`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiBalasanStatusServer {
    pub device_id: Vec<u8>,
    pub status: FfiStatusPerangkat,
    pub last_seq: u64,
    pub durable_seq: u64,
}

/// Ringkasan hasil satu siklus sinkronisasi arah naik.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiRingkasanSinkron {
    pub status: FfiStatusHasilSinkron,
    pub terkirim: u32,
    pub sent_seq: u64,
    pub durable_seq: u64,
    pub dibuang: u64,
    pub held_status: Option<String>,
    pub last_error_code: Option<String>,
    pub next_retry_at_ms: Option<i64>,
}

/// Error yang boleh dilempar callback pengirim Kotlin/Android.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum FfiErrorKirimJaringan {
    Jaringan { pesan: String },
    Timeout { pesan: String },
    ServerSementara { pesan: String },
    BalasanRusak { pesan: String },
}

impl fmt::Display for FfiErrorKirimJaringan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Jaringan { pesan }
            | Self::Timeout { pesan }
            | Self::ServerSementara { pesan }
            | Self::BalasanRusak { pesan } => write!(f, "{pesan}"),
        }
    }
}

/// Callback Kotlin/Android untuk sinkronisasi arah naik (`GET /v1/devices/status` & `POST /v1/commands`).
#[uniffi::export(with_foreign)]
pub trait FfiPengirimSinkron: Send + Sync {
    fn tanya_status(
        &self,
        tenant_id: Vec<u8>,
        device_id: Vec<u8>,
    ) -> Result<FfiBalasanStatusServer, FfiErrorKirimJaringan>;

    fn kirim_perintah(
        &self,
        perintah: FfiPerintahKirim,
    ) -> Result<FfiBalasanKirim, FfiErrorKirimJaringan>;
}

struct AdaptorPengirim {
    inner: Arc<dyn FfiPengirimSinkron>,
}

impl ata_core::sinkron_naik::PengirimSinkron for AdaptorPengirim {
    fn tanya_status(
        &self,
        tenant_id: &[u8; 16],
        device_id: &[u8; 16],
    ) -> Result<ata_core::sinkron_naik::BalasanStatusServer, ata_core::sinkron_naik::ErrorKirim>
    {
        let balasan = self
            .inner
            .tanya_status(tenant_id.to_vec(), device_id.to_vec())
            .map_err(peta_error_kirim_ke_core)?;
        let device_id_arr = <[u8; 16]>::try_from(balasan.device_id.as_slice()).map_err(|_| {
            ata_core::sinkron_naik::ErrorKirim::BalasanRusak(
                "device_id balasan wajib 16 byte".to_owned(),
            )
        })?;
        Ok(ata_core::sinkron_naik::BalasanStatusServer {
            device_id: device_id_arr,
            status: peta_status_perangkat_ke_core(balasan.status),
            last_seq: balasan.last_seq,
            durable_seq: balasan.durable_seq,
        })
    }

    fn kirim_perintah(
        &self,
        perintah: &ata_core::sinkron_naik::PerintahKirim,
    ) -> Result<ata_core::sinkron_naik::BalasanKirim, ata_core::sinkron_naik::ErrorKirim> {
        let req = FfiPerintahKirim {
            device_seq: perintah.device_seq,
            command_id: perintah.command_id.to_vec(),
            header: perintah.header.clone(),
            body: perintah.body.clone(),
            prev_hash: perintah.prev_hash.to_vec(),
            hash: perintah.hash.to_vec(),
        };
        let balasan = self
            .inner
            .kirim_perintah(req)
            .map_err(peta_error_kirim_ke_core)?;
        Ok(ata_core::sinkron_naik::BalasanKirim {
            status: peta_status_balasan_ke_core(balasan.status),
            last_seq: balasan.last_seq,
            durable_seq: balasan.durable_seq,
            detail: balasan.detail,
        })
    }
}

const fn peta_pemicu_ke_core(p: FfiPemicuSinkron) -> ata_core::sinkron_naik::PemicuSinkron {
    match p {
        FfiPemicuSinkron::Manual => ata_core::sinkron_naik::PemicuSinkron::Manual,
        FfiPemicuSinkron::SaatAplikasiDibuka => {
            ata_core::sinkron_naik::PemicuSinkron::SaatAplikasiDibuka
        }
        FfiPemicuSinkron::SetelahTransaksi => {
            ata_core::sinkron_naik::PemicuSinkron::SetelahTransaksi
        }
        FfiPemicuSinkron::Berkala => ata_core::sinkron_naik::PemicuSinkron::Berkala,
    }
}

const fn peta_status_perangkat_ke_core(
    s: FfiStatusPerangkat,
) -> ata_core::sinkron_naik::StatusPerangkatServer {
    match s {
        FfiStatusPerangkat::Active => ata_core::sinkron_naik::StatusPerangkatServer::Active,
        FfiStatusPerangkat::Draining => ata_core::sinkron_naik::StatusPerangkatServer::Draining,
        FfiStatusPerangkat::Revoked => ata_core::sinkron_naik::StatusPerangkatServer::Revoked,
        FfiStatusPerangkat::Lost => ata_core::sinkron_naik::StatusPerangkatServer::Lost,
    }
}

const fn peta_status_balasan_ke_core(
    s: FfiStatusBalasanPerintah,
) -> ata_core::sinkron_naik::StatusBalasanServer {
    match s {
        FfiStatusBalasanPerintah::Accepted => ata_core::sinkron_naik::StatusBalasanServer::Accepted,
        FfiStatusBalasanPerintah::Duplicate => {
            ata_core::sinkron_naik::StatusBalasanServer::Duplicate
        }
        FfiStatusBalasanPerintah::Gap => ata_core::sinkron_naik::StatusBalasanServer::Gap,
        FfiStatusBalasanPerintah::HashMismatch => {
            ata_core::sinkron_naik::StatusBalasanServer::HashMismatch
        }
        FfiStatusBalasanPerintah::Quarantined => {
            ata_core::sinkron_naik::StatusBalasanServer::Quarantined
        }
        FfiStatusBalasanPerintah::DeviceRejected => {
            ata_core::sinkron_naik::StatusBalasanServer::DeviceRejected
        }
        FfiStatusBalasanPerintah::UnsupportedVersion => {
            ata_core::sinkron_naik::StatusBalasanServer::UnsupportedVersion
        }
    }
}

fn peta_error_kirim_ke_core(e: FfiErrorKirimJaringan) -> ata_core::sinkron_naik::ErrorKirim {
    match e {
        FfiErrorKirimJaringan::Jaringan { pesan } => {
            ata_core::sinkron_naik::ErrorKirim::Jaringan(pesan)
        }
        FfiErrorKirimJaringan::Timeout { pesan } => {
            ata_core::sinkron_naik::ErrorKirim::Timeout(pesan)
        }
        FfiErrorKirimJaringan::ServerSementara { pesan } => {
            ata_core::sinkron_naik::ErrorKirim::ServerSementara(pesan)
        }
        FfiErrorKirimJaringan::BalasanRusak { pesan } => {
            ata_core::sinkron_naik::ErrorKirim::BalasanRusak(pesan)
        }
    }
}

fn peta_ringkasan_sinkron(r: ata_core::sinkron_naik::RingkasanSinkron) -> FfiRingkasanSinkron {
    let status = match r.status {
        ata_core::sinkron_naik::StatusHasilSinkron::Selesai => FfiStatusHasilSinkron::Selesai,
        ata_core::sinkron_naik::StatusHasilSinkron::DilewatiBelumWaktunya => {
            FfiStatusHasilSinkron::DilewatiBelumWaktunya
        }
        ata_core::sinkron_naik::StatusHasilSinkron::DilewatiSedangBerjalan => {
            FfiStatusHasilSinkron::DilewatiSedangBerjalan
        }
        ata_core::sinkron_naik::StatusHasilSinkron::DilewatiOffline => {
            FfiStatusHasilSinkron::DilewatiOffline
        }
        ata_core::sinkron_naik::StatusHasilSinkron::Tertahan => FfiStatusHasilSinkron::Tertahan,
        ata_core::sinkron_naik::StatusHasilSinkron::GagalSementara => {
            FfiStatusHasilSinkron::GagalSementara
        }
    };
    FfiRingkasanSinkron {
        status,
        terkirim: r.terkirim,
        sent_seq: r.sent_seq,
        durable_seq: r.durable_seq,
        dibuang: r.dibuang,
        held_status: r.held_status.map(|s| s.ke_str().to_owned()),
        last_error_code: r.last_error_code,
        next_retry_at_ms: r.next_retry_at_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};

    #[test]
    fn ed25519_tanda_tangan_dari_seed_32_byte_valid() {
        let seed = vec![0x42_u8; 32];
        let pesan = b"ata-enroll-proof-test".to_vec();

        let pub_bytes = ed25519_public_key(seed.clone()).ok();
        let sig_bytes = ed25519_sign(seed, pesan.clone()).ok();

        assert!(pub_bytes.is_some());
        assert!(sig_bytes.is_some());

        let (Some(pub_vec), Some(sig_vec)) = (pub_bytes, sig_bytes) else {
            return;
        };
        let pub_arr: Result<[u8; 32], _> = pub_vec.try_into();
        let sig_arr: Result<[u8; 64], _> = sig_vec.try_into();
        assert!(pub_arr.is_ok());
        assert!(sig_arr.is_ok());

        if let (Ok(p), Ok(s)) = (pub_arr, sig_arr) {
            let vk = VerifyingKey::from_bytes(&p);
            assert!(vk.is_ok());
            if let Ok(key) = vk {
                let sig = Signature::from_bytes(&s);
                assert!(key.verify(&pesan, &sig).is_ok());
                assert!(key.verify(b"pesan-berbeda", &sig).is_err());
            }
        }
    }

    #[test]
    fn ed25519_menolak_seed_bukan_32_byte() {
        assert!(ed25519_public_key(vec![1_u8; 16]).is_err());
        assert!(ed25519_sign(vec![1_u8; 31], b"x".to_vec()).is_err());
    }

    struct JamFfi;
    impl FfiSumberJam for JamFfi {
        fn sekarang_ms(&self) -> i64 {
            1_760_000_000_000
        }
        fn tanggal_bisnis(&self) -> u32 {
            20_261_227
        }
    }

    struct IdFfi(std::sync::atomic::AtomicU64);
    impl FfiPembuatId for IdFfi {
        fn id_baru(&self) -> Vec<u8> {
            let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut out = vec![0u8; 16];
            out[8..].copy_from_slice(&n.to_be_bytes());
            out
        }
    }

    struct PengamatFfiHitung(std::sync::atomic::AtomicUsize);
    impl FfiPengamatState for PengamatFfiHitung {
        fn saat_berubah(&self, _state: FfiViewState) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    struct PengirimFfiTiruan {
        gagal: std::sync::atomic::AtomicBool,
    }

    impl FfiPengirimSinkron for PengirimFfiTiruan {
        fn tanya_status(
            &self,
            _tenant_id: Vec<u8>,
            device_id: Vec<u8>,
        ) -> Result<FfiBalasanStatusServer, FfiErrorKirimJaringan> {
            if self.gagal.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(FfiErrorKirimJaringan::Jaringan {
                    pesan: "offline".to_owned(),
                });
            }
            Ok(FfiBalasanStatusServer {
                device_id,
                status: FfiStatusPerangkat::Active,
                last_seq: 0,
                durable_seq: 0,
            })
        }

        fn kirim_perintah(
            &self,
            perintah: FfiPerintahKirim,
        ) -> Result<FfiBalasanKirim, FfiErrorKirimJaringan> {
            Ok(FfiBalasanKirim {
                status: FfiStatusBalasanPerintah::Accepted,
                last_seq: perintah.device_seq,
                durable_seq: 0,
                detail: None,
            })
        }
    }

    #[test]
    fn ffi_subscribe_unsubscribe_pengirim_sinkron_dan_jeda_unduh() {
        let dir = std::env::temp_dir().join(format!(
            "ata_ffi_42b4_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::create_dir_all(&dir);
        let db_path = dir.join("ffi.db");

        let mesin = match FfiMesinKasir::buka(
            db_path.to_string_lossy().into_owned(),
            vec![0x33u8; 32],
            Arc::new(JamFfi),
            Arc::new(IdFfi(std::sync::atomic::AtomicU64::new(1))),
            1,
        ) {
            Ok(m) => m,
            Err(e) => panic!("gagal membuka FfiMesinKasir: {e}"),
        };

        let awal = match mesin.state_saat_ini() {
            Ok(s) => s,
            Err(e) => panic!("gagal baca state awal: {e}"),
        };
        assert!(!awal.sync.device_registered);
        assert!(!awal.sync.connected);

        let hitung = Arc::new(PengamatFfiHitung(std::sync::atomic::AtomicUsize::new(0)));
        let id = mesin.subscribe(Arc::clone(&hitung) as Arc<dyn FfiPengamatState>);

        let sesudah = match mesin.simpan_identitas_perangkat(FfiIdentitasPerangkatBaru {
            tenant_id: vec![1u8; 16],
            store_id: vec![2u8; 16],
            device_id: vec![3u8; 16],
            store_code: "T01".to_owned(),
            device_code: "K01".to_owned(),
        }) {
            Ok(s) => s,
            Err(e) => panic!("gagal simpan identitas: {e}"),
        };
        assert!(sesudah.sync.device_registered);
        assert!(!sesudah.sync.initial_sync_done);
        assert_eq!(hitung.0.load(std::sync::atomic::Ordering::SeqCst), 1);

        mesin.unsubscribe(id);

        let pengirim = Arc::new(PengirimFfiTiruan {
            gagal: std::sync::atomic::AtomicBool::new(false),
        });
        mesin.pasang_pengirim_sinkron(Arc::clone(&pengirim) as Arc<dyn FfiPengirimSinkron>);

        let ringkasan_ok = match mesin.picu_sinkron(FfiPemicuSinkron::Manual) {
            Ok(r) => r,
            Err(e) => panic!("picu_sinkron sukses gagal: {e}"),
        };
        assert_eq!(ringkasan_ok.status, FfiStatusHasilSinkron::Selesai);

        pengirim
            .gagal
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let ringkasan_gagal = match mesin.picu_sinkron(FfiPemicuSinkron::Manual) {
            Ok(r) => r,
            Err(e) => panic!("picu_sinkron gagal mengembalikan Err: {e}"),
        };
        assert_eq!(
            ringkasan_gagal.status,
            FfiStatusHasilSinkron::GagalSementara
        );
        assert_eq!(
            ringkasan_gagal.last_error_code.as_deref(),
            Some("NETWORK_ERROR")
        );

        assert!(mesin.jeda_unduh().is_ok());
        assert!(mesin.lanjutkan_unduh().is_ok());
        // Setelah unsubscribe, hitungan tidak naik lagi.
        assert_eq!(hitung.0.load(std::sync::atomic::Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn peta_sync_meneruskan_enam_field_status_baru() {
        let isi = SyncView {
            online: true,
            connected: false,
            sent_seq: 1,
            durable_seq: 1,
            unsent_count: 0,
            undurable_count: 0,
            last_sync_at_ms: Some(1_700_000_000_000),
            held_status: Some("DEVICE_REJECTED".to_owned()),
            last_error_code: Some("TIMEOUT".to_owned()),
            device_registered: true,
            initial_sync_done: true,
            downlink_in_progress: false,
            downlink_last_at_ms: Some(1_700_000_000_000),
            downlink_last_error_code: None,
            downlink_pages_done: 2,
            downlink_changes_done: 3,
            downlink_resyncing: true,
            downlink_update_required: true,
            connection_label: "Belum terhubung ke pusat Ata".to_owned(),
            connection_positive: true,
            held_message: Some(
                "Perangkat perlu didaftarkan ulang. Data di HP tetap aman dan tidak hilang."
                    .to_owned(),
            ),
            show_connection_error_hint: true,
            downlink_status_label:
                "Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."
                    .to_owned(),
            downlink_banner_message: Some(
                "Aplikasi perlu diperbarui agar bisa mengambil data terbaru dari pusat Ata. Penjualan tetap tersimpan aman."
                    .to_owned(),
            ),
        };
        let ffi = peta_sync(isi);
        assert_eq!(ffi.connection_label, "Belum terhubung ke pusat Ata");
        assert!(ffi.connection_positive);
        assert_eq!(
            ffi.held_message.as_deref(),
            Some("Perangkat perlu didaftarkan ulang. Data di HP tetap aman dan tidak hilang.")
        );
        assert!(ffi.show_connection_error_hint);
        assert_eq!(
            ffi.downlink_status_label,
            "Sedang menyegarkan data barang dari pusat Ata. Beberapa harga mungkin berubah."
        );
        assert_eq!(
            ffi.downlink_banner_message.as_deref(),
            Some(
                "Aplikasi perlu diperbarui agar bisa mengambil data terbaru dari pusat Ata. Penjualan tetap tersimpan aman."
            )
        );

        let kosong = SyncView {
            online: false,
            connected: false,
            sent_seq: 0,
            durable_seq: 0,
            unsent_count: 0,
            undurable_count: 0,
            last_sync_at_ms: None,
            held_status: None,
            last_error_code: None,
            device_registered: false,
            initial_sync_done: false,
            downlink_in_progress: false,
            downlink_last_at_ms: None,
            downlink_last_error_code: None,
            downlink_pages_done: 0,
            downlink_changes_done: 0,
            downlink_resyncing: false,
            downlink_update_required: false,
            connection_label: "Belum terhubung ke pusat Ata".to_owned(),
            connection_positive: false,
            held_message: None,
            show_connection_error_hint: false,
            downlink_status_label: "Menunggu pendaftaran perangkat".to_owned(),
            downlink_banner_message: None,
        };
        let ffi_kosong = peta_sync(kosong);
        assert_eq!(ffi_kosong.connection_label, "Belum terhubung ke pusat Ata");
        assert!(!ffi_kosong.connection_positive);
        assert_eq!(ffi_kosong.held_message, None);
        assert!(!ffi_kosong.show_connection_error_hint);
        assert_eq!(
            ffi_kosong.downlink_status_label,
            "Menunggu pendaftaran perangkat"
        );
        assert_eq!(ffi_kosong.downlink_banner_message, None);
    }
}
