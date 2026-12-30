use crate::penjualan::StatusKeranjang;
use crate::perintah::{CashMoveCategory, PANJANG_ID};
use crate::sesi::Peran;
use crate::uang::Diskon;

/// Layar aplikasi kasir MVP sesuai `docs/Rancangan_Ata_teknis.md` bagian 4.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Masuk,
    BukaKasir,
    Jual,
    Bayar,
    TutupKasir,
    StatusSinkron,
}

/// Tingkat peringatan pada `ViewState.alerts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertLevel {
    Info,
    Warning,
    Critical,
}

/// Kode peringatan tetap tanpa teks bahasa UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertCode {
    /// Perangkat bekerja dalam mode offline atau belum terhubung ke server.
    OfflineMode,
    /// Ada transaksi/perintah yang belum terkirim ke server pusat.
    UnsentCommands,
    /// Ada perintah yang ditahan server/kasir (mis. hash tidak cocok, karantina, ditolak).
    SyncHeld,
    /// Ada pekerjaan cetak struk yang gagal.
    PrintFailed,
}

/// Satu peringatan untuk ditampilkan UI berdasarkan kode tetap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlertItem {
    pub level: AlertLevel,
    pub code: AlertCode,
}

/// Status pekerjaan cetak struk pada tabel `print_job`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusCetak {
    Waiting,
    Done,
    Failed,
}

/// Perintah dari UI ke `ata-core` sesuai `docs/Rancangan_Ata_teknis.md` bagian 4.1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Login {
        user_id: [u8; PANJANG_ID],
        pin: String,
    },
    Logout,
    Navigate(Screen),
    OpenSession {
        opening_cash: i64,
    },
    Scan {
        barcode: String,
    },
    Search {
        query: String,
        page: u32,
    },
    AddItem {
        product_id: [u8; PANJANG_ID],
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
    SetLineDiscount {
        line_no: i64,
        discount: Diskon,
        revision: i64,
    },
    SetCartDiscount {
        discount: Diskon,
        revision: i64,
    },
    HoldCart {
        cart_id: [u8; PANJANG_ID],
        revision: i64,
    },
    ResumeCart {
        cart_id: [u8; PANJANG_ID],
        revision: i64,
    },
    DropCart {
        cart_id: [u8; PANJANG_ID],
        revision: i64,
    },
    /// Belum tersedia di Fase 1 (retur/batal/diskon di atas batas).
    Approve {
        supervisor_id: [u8; PANJANG_ID],
        supervisor_pin: String,
        reason: String,
    },
    PayCash {
        cart_id: [u8; PANJANG_ID],
        revision: i64,
        paid: i64,
    },
    CashMove {
        amount: i64,
        category: CashMoveCategory,
        reason: String,
    },
    CloseSession {
        counted_cash: i64,
        deposited_cash: i64,
    },
    Reprint {
        sale_id: [u8; PANJANG_ID],
    },
    PrintResult {
        job_id: [u8; PANJANG_ID],
        success: bool,
    },
    /// Belum tersedia di Fase 1 (sinkronisasi menunggu Fase 4).
    SyncNow,
}

/// Ringkasan pengguna aktif untuk layar Masuk (tanpa `pin_hash`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSummary {
    pub user_id: [u8; PANJANG_ID],
    pub name: String,
    pub role: Peran,
    pub is_locked: bool,
    pub locked_until_ms: Option<i64>,
}

/// Informasi kasir yang sedang login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashierView {
    pub user_id: [u8; PANJANG_ID],
    pub name: String,
    pub role: Peran,
    pub hanya_tutup_shift: bool,
}

/// Informasi sesi kasir yang sedang terbuka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionView {
    pub session_id: [u8; PANJANG_ID],
    pub business_date: u32,
    pub opening_cash: i64,
    pub expected_cash: i64,
}

/// Ringkasan hasil tutup kasir terakhir agar UI dapat menampilkan laporan singkat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCloseView {
    pub session_id: [u8; PANJANG_ID],
    pub expected_cash: i64,
    pub counted_cash: i64,
    pub difference: i64,
    pub deposited_cash: i64,
}

/// Satu baris barang di dalam `CartView`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartLineView {
    pub line_no: i64,
    pub product_id: [u8; PANJANG_ID],
    pub name: String,
    pub qty_milli: i64,
    pub unit_price: i64,
    pub discount: i64,
    pub gross_amount: i64,
    pub line_total: i64,
}

/// Keadaan keranjang aktif yang sudah dihitung `ata-core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartView {
    pub cart_id: [u8; PANJANG_ID],
    pub sale_id: [u8; PANJANG_ID],
    pub revision: i64,
    pub state: StatusKeranjang,
    pub lines: Vec<CartLineView>,
    pub subtotal: i64,
    pub discount_line: i64,
    pub discount_cart: i64,
    pub total_discount: i64,
    /// Pajak masih `0` di MVP sampai keputusan akuntan ditetapkan.
    pub tax: i64,
    pub total: i64,
}

/// Ringkasan keranjang yang sedang ditahan (`held`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldCartSummary {
    pub cart_id: [u8; PANJANG_ID],
    pub revision: i64,
    pub line_count: u32,
    pub total: i64,
}

/// Satu baris barang pada struk penjualan yang sudah disimpan di database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptLineView {
    pub line_no: i64,
    pub product_id: [u8; PANJANG_ID],
    pub name: String,
    pub qty_milli: i64,
    pub unit_price: i64,
    pub discount: i64,
    pub tax: i64,
    pub line_total: i64,
    pub unit_name: Option<String>,
}

/// Hasil pembayaran tunai terakhir beserta rincian struk dari tabel `sale` dan `sale_line`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentView {
    pub sale_id: [u8; PANJANG_ID],
    pub receipt_no: String,
    pub created_at_ms: i64,
    pub total: i64,
    pub paid: i64,
    pub change_due: i64,
    pub already_paid: bool,
    pub lines: Vec<ReceiptLineView>,
}

/// Satu item hasil pencarian produk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchItemView {
    pub product_id: [u8; PANJANG_ID],
    pub sku: String,
    pub name: String,
    pub price: Option<i64>,
}

/// Satu halaman hasil pencarian produk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchView {
    pub query: String,
    pub page: u32,
    pub page_size: u32,
    pub has_next: bool,
    pub items: Vec<SearchItemView>,
}

/// Keadaan sinkronisasi saat ini.
///
/// Memisahkan perintah **belum terkirim** (`device_seq > sent_seq`) dari
/// perintah **belum aman tersalin** (`device_seq > durable_seq`) sesuai `ADR-0022`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncView {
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
}

/// Satu pekerjaan cetak struk dalam antrean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintJobView {
    pub job_id: [u8; PANJANG_ID],
    pub sale_id: [u8; PANJANG_ID],
    pub receipt_no: String,
    pub state: StatusCetak,
}

/// Pemberitahuan perubahan harga satu produk saat keranjang `held` dilanjutkan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceChangeView {
    pub product_id: [u8; PANJANG_ID],
    pub name: String,
    pub old_price: i64,
    pub new_price: i64,
}

/// Keadaan lengkap layar yang dikembalikan `ata-core` ke UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewState {
    pub versi_kontrak: u32,
    pub screen: Screen,
    pub store_code: String,
    pub device_code: String,
    pub users: Vec<UserSummary>,
    pub cashier: Option<CashierView>,
    pub session: Option<SessionView>,
    pub last_close: Option<LastCloseView>,
    pub cart: Option<CartView>,
    pub held_carts: Vec<HeldCartSummary>,
    /// Daftar harga yang berubah saat `ResumeCart` terakhir dijalankan.
    pub price_changes: Vec<PriceChangeView>,
    /// Jumlah keranjang berstatus `open` di database lokal saat ini.
    pub open_cart_count: u64,
    pub payment: Option<PaymentView>,
    pub search: SearchView,
    pub sync: SyncView,
    pub alerts: Vec<AlertItem>,
    pub print_queue: Vec<PrintJobView>,
}

/// Hasil pencarian barcode tepat untuk keperluan pemindai maupun pengukuran performa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilCariBarcode {
    pub product_id: [u8; PANJANG_ID],
    pub sku: String,
    pub name: String,
    pub active: bool,
    pub price: Option<i64>,
}

/// Pemicu siklus unduhan arah turun (`ADR-0027`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PemicuUnduh {
    /// Pemicu berkala atau sesudah pendaftaran (menghormati jeda backoff).
    Otomatis,
    /// Pemicu saat aplikasi dibuka kembali ke depan (boleh melewati jeda backoff).
    AplikasiDibuka,
}
