//! Lapisan sambungan UniFFI antara `ata-core` dan aplikasi platform (Android/iOS).
//!
//! Crate ini sengaja dipisahkan dari `ata-core` agar `ata-core` tetap bebas `unsafe`
//! dan tidak bergantung pada pustaka lintas bahasa.

use std::fmt;
use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;

use ata_core::db::KunciDb;
use ata_core::penjualan::StatusKeranjang;
use ata_core::sesi::Peran;
use ata_core::ui::{
    Action, AlertCode, AlertItem, AlertLevel, CartLineView, CartView, CashierView, HeldCartSummary,
    LastCloseView, MesinKasir, PaymentView, PembuatId, PrintJobView, ReceiptLineView, Screen,
    SearchItemView, SearchView, SessionView, StatusCetak, SumberJam, SyncView, UiError,
    UiErrorCode, UserSummary, ViewState,
};

uniffi::setup_scaffolding!();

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
    PriceNotFound,
    InsufficientPayment,
    InvalidInput,
    PrintJobNotFound,
    SaleNotFound,
    FeatureNotAvailable,
    DeviceNotReady,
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
    },
}

impl FfiUiError {
    #[must_use]
    const fn dari(code: FfiUiErrorCode, detail: Option<String>) -> Self {
        Self::Kode { code, detail }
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
}

impl fmt::Display for FfiUiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Kode {
                code,
                detail: Some(detail),
            } => write!(f, "{code:?}: {detail}"),
            Self::Kode { code, detail: None } => write!(f, "{code:?}"),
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
    },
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
}

/// Informasi sesi kasir yang sedang terbuka.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSessionView {
    pub session_id: Vec<u8>,
    pub business_date: u32,
    pub opening_cash: i64,
    pub expected_cash: i64,
}

/// Ringkasan hasil tutup kasir terakhir (seluruh nilai dihitung oleh `ata-core`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLastCloseView {
    pub session_id: Vec<u8>,
    pub expected_cash: i64,
    pub counted_cash: i64,
    pub difference: i64,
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
    pub tax: i64,
    pub line_total: i64,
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
            } => Action::CloseSession {
                counted_cash,
                deposited_cash,
            },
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

/// Menimpa buffer sementara dengan nol agar sisa kunci tidak tertinggal di memori.
///
/// Menggunakan `core::hint::black_box` tanpa `unsafe` dan tanpa menambah crate baru.
fn hapus_sementara_vec(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        *b = 0;
    }
    let _ = black_box(buf);
}

fn hapus_sementara_array(buf: &mut [u8; 32]) {
    for b in buf.iter_mut() {
        *b = 0;
    }
    let _ = black_box(buf);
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
        tax: l.tax,
        line_total: l.line_total,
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
    FfiLastCloseView {
        session_id: c.session_id.to_vec(),
        expected_cash: c.expected_cash,
        counted_cash: c.counted_cash,
        difference: c.difference,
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
        UiErrorCode::PriceNotFound => FfiUiErrorCode::PriceNotFound,
        UiErrorCode::InsufficientPayment => FfiUiErrorCode::InsufficientPayment,
        UiErrorCode::InvalidInput => FfiUiErrorCode::InvalidInput,
        UiErrorCode::PrintJobNotFound => FfiUiErrorCode::PrintJobNotFound,
        UiErrorCode::SaleNotFound => FfiUiErrorCode::SaleNotFound,
        UiErrorCode::FeatureNotAvailable => FfiUiErrorCode::FeatureNotAvailable,
        UiErrorCode::DeviceNotReady => FfiUiErrorCode::DeviceNotReady,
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

    FfiUiError::dari(code, detail)
}
