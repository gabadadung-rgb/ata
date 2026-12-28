//! Pintu tunggal antara antarmuka pengguna (UI) dan `ata-core`.
//!
//! Mengikuti `docs/Rancangan_Ata_teknis.md` bagian 4 (`dispatch`, `ViewState`,
//! `UiError`, `subscribe`) dan `ADR-0007`.
//!
//! UI hanya mengirim [`Action`] dan menampilkan [`ViewState`]; seluruh aturan
//! uang, stok, izin, dan rantai hash tetap dijalankan di `ata-core`.

use core::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::OptionalExtension;

use crate::db::{Database, DbError, KunciDb, buka_db, buka_db_memori};
use crate::penjualan::{
    ErrorPenjualan, InfoKeranjang, InputAturDiskonBaris, InputAturDiskonKeranjang, InputBayarTunai,
    InputBuatKeranjang, InputHapusBaris, InputTambahBarang, InputUbahJumlah,
    InputUbahStatusKeranjang, StatusKeranjang, atur_diskon_baris, atur_diskon_keranjang,
    baca_keranjang, batalkan_keranjang, bayar_tunai, buat_keranjang, hapus_baris,
    lanjutkan_keranjang_segar, tahan_keranjang, tambah_barang, ubah_jumlah_baris,
};
use crate::perintah::{CashMoveCategory, PANJANG_ID};
use crate::sesi::{
    ErrorSesi, InputBukaKasir, InputKasGerak, InputTutupKasir, PenggunaAktif, Peran, buka_kasir,
    catat_kas, login_pin, tutup_kasir,
};
use crate::sinkron_naik::{
    HasilSiapkanTanya, HasilTerapkanPerintah, HasilTerapkanStatus, PemicuSinkron, PengirimSinkron,
    RingkasanSinkron, StatusHasilSinkron, baca_status_sinkron_lokal, catat_error_sinkron_sementara,
    siapkan_tanya_status, terapkan_balasan_perintah, terapkan_status_server_dan_ambil_batch,
};
use crate::sinkron_turun::{
    ErrorUnduh, ErrorUnduhJaringan, HasilTerapStaging, HasilTerapUnduh, IdentitasPerangkatBaru,
    JEDA_MAKS_UNDUH_DENGAN_JITTER_MS, KODE_ERROR_RESYNC_KOSONG, PemverifikasiTandaTangan,
    PengunduhSinkron, SumberPaket, catat_error_unduh, mulai_atau_ulang_unduh_ulang,
    siapkan_unduh_lanjutan, simpan_identitas_perangkat as simpan_identitas_db,
    terapkan_paket_staging_bytes, terapkan_unduh_online,
};
use crate::uang::{
    BarisKeranjang, Diskon, ErrorUang, JumlahMilli, Rupiah, SKALA_MILLI, hitung_rincian_baris,
};

/// Versi kontrak antarmuka UI ↔ `ata-core` saat ini.
pub const VERSI_KONTRAK_UI: u32 = 1;

/// Jumlah hasil pencarian produk per halaman.
pub const UKURAN_HALAMAN_CARI: u32 = 20;

/// Sumber waktu yang disediakan platform (atau jam tiruan saat pengujian).
pub trait SumberJam: Send + Sync {
    /// Waktu saat ini dalam milidetik sejak epoch UTC.
    fn sekarang_ms(&self) -> i64;
    /// Tanggal bisnis lokal dalam format `YYYYMMDD`.
    fn tanggal_bisnis(&self) -> u32;
}

/// Pembuat ID unik 16 byte (misalnya UUIDv7 dari platform atau generator tes).
pub trait PembuatId: Send + Sync {
    /// Menghasilkan ID unik baru sepanjang 16 byte.
    fn id_baru(&self) -> [u8; PANJANG_ID];
}

/// Pengamat perubahan [`ViewState`] yang dapat didaftarkan lewat [`MesinKasir::subscribe`].
///
/// Dirancang agar mudah dipetakan ke *callback interface* UniFFI tanpa kode `unsafe`.
pub trait PengamatState: Send + Sync {
    /// Dipanggil setelah kunci internal dilepas setiap kali keadaan layar berubah.
    fn saat_berubah(&self, state: ViewState);
}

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
}

impl UiError {
    #[must_use]
    const fn kode(code: UiErrorCode) -> Self {
        Self { code, detail: None }
    }

    #[must_use]
    fn dengan_detail(code: UiErrorCode, detail: String) -> Self {
        Self {
            code,
            detail: Some(detail),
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

struct KonteksDalam {
    db: Database,
    catalog_version: u64,
    screen: Screen,
    cashier: Option<PenggunaAktif>,
    active_cart_id: Option<[u8; PANJANG_ID]>,
    last_price_changes: Vec<PriceChangeView>,
    last_payment: Option<PaymentView>,
    last_close: Option<LastCloseView>,
    last_search: SearchView,
    has_print_failure: bool,
    connected_sync: bool,
    downlink_in_progress: bool,
    /// Jumlah halaman unduhan yang berhasil diterapkan sejak `MesinKasir` dibuka (tidak reset per gelombang).
    downlink_pages_done: u64,
    /// Jumlah perubahan data yang berhasil diterapkan sejak `MesinKasir` dibuka (tidak reset per gelombang).
    downlink_changes_done: u64,
    /// Fallback kode error unduh jika penulisan ke database sendiri gagal (mencegah BUG-0028).
    downlink_error_memori: Option<String>,
    /// Nomor urut state monotonik: naik setiap mutasi `dispatch` maupun langkah tulis sinkron.
    state_seq: u64,
}

struct DaftarPengamat {
    berikutnya_id: u64,
    items: Vec<(u64, Arc<dyn PengamatState>)>,
}

/// Keadaan pengirim notifikasi tunggal agar state lama tidak pernah menyalip state baru
/// dan seluruh kunci selalu dilepas saat memanggil callback pengamat (`ADR-0023`).
struct KeadaanNotif {
    sedang_kirim: bool,
    terakhir_seq: u64,
    tertunda: Option<(u64, ViewState)>,
}

/// RAII guard untuk `KeadaanNotif.sedang_kirim`.
///
/// Sesuai syarat #1 `ADR-0023`: dinonaktifkan (`aktif = false`) pada jalur selesai normal,
/// sehingga `Drop` hanya mereset `sedang_kirim = false` ketika terjadi panic/unwind.
struct PenjagaNotif<'a> {
    notif: &'a Mutex<KeadaanNotif>,
    aktif: bool,
}

impl<'a> PenjagaNotif<'a> {
    const fn baru(notif: &'a Mutex<KeadaanNotif>) -> Self {
        Self { notif, aktif: true }
    }

    const fn nonaktifkan(&mut self) {
        self.aktif = false;
    }
}

impl Drop for PenjagaNotif<'_> {
    fn drop(&mut self) {
        if self.aktif
            && let Ok(mut k) = self.notif.lock()
        {
            k.sedang_kirim = false;
        }
    }
}

/// Koordinasi tunggal antara pekerja latar belakang dan `picu_sinkron` / `SyncNow` (`ADR-0023`).
struct KoordSinkron {
    berjalan: bool,
    perlu_jalan: bool,
    pemicu_tertunda: Option<PemicuSinkron>,
    berhenti: bool,
}

const fn prioritas_pemicu(p: PemicuSinkron) -> u8 {
    match p {
        PemicuSinkron::Manual => 3,
        PemicuSinkron::SetelahTransaksi => 2,
        PemicuSinkron::SaatAplikasiDibuka => 1,
        PemicuSinkron::Berkala => 0,
    }
}

fn gabung_pemicu(lama: Option<PemicuSinkron>, baru: PemicuSinkron) -> PemicuSinkron {
    match lama {
        Some(l) if prioritas_pemicu(l) >= prioritas_pemicu(baru) => l,
        _ => baru,
    }
}

/// RAII guard untuk `KoordSinkron.berjalan`; selalu melepas flag dan membangunkan penunggu.
struct PenjagaKoord<'a> {
    koord: &'a Mutex<KoordSinkron>,
    cv: &'a Condvar,
}

impl Drop for PenjagaKoord<'_> {
    fn drop(&mut self) {
        if let Ok(mut k) = self.koord.lock() {
            k.berjalan = false;
            self.cv.notify_all();
        }
    }
}

/// Pemicu siklus unduhan arah turun (`ADR-0027`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PemicuUnduh {
    /// Pemicu berkala atau sesudah pendaftaran (menghormati jeda backoff).
    Otomatis,
    /// Pemicu saat aplikasi dibuka kembali ke depan (boleh melewati jeda backoff).
    AplikasiDibuka,
}

/// Jumlah maksimum halaman yang diunduh dalam satu gelombang pekerja sebelum lanjut otomatis.
const MAKS_HALAMAN_PER_GELOMBANG_UNDUH: u32 = 50;

struct KoordUnduh {
    berjalan: bool,
    perlu_jalan: bool,
    lewati_backoff: bool,
    jadwal_bangun_ms: Option<i64>,
    dijeda: bool,
    berhenti: bool,
}

struct PenjagaKoordUnduh<'a> {
    koord: &'a Mutex<KoordUnduh>,
    cv: &'a Condvar,
}

impl Drop for PenjagaKoordUnduh<'_> {
    fn drop(&mut self) {
        if let Ok(mut k) = self.koord.lock() {
            k.berjalan = false;
            self.cv.notify_all();
        }
    }
}

struct IntiMesin {
    dalam: Mutex<KonteksDalam>,
    pengamat: Mutex<DaftarPengamat>,
    notif: Mutex<KeadaanNotif>,
    pengirim_sinkron: Mutex<Option<Arc<dyn PengirimSinkron>>>,
    pengunduh_sinkron: Mutex<Option<Arc<dyn PengunduhSinkron>>>,
    pemverifikasi_unduh: Mutex<Option<Arc<dyn PemverifikasiTandaTangan + Send + Sync>>>,
    koord: Mutex<KoordSinkron>,
    cv: Condvar,
    koord_unduh: Mutex<KoordUnduh>,
    cv_unduh: Condvar,
    jam: Arc<dyn SumberJam>,
    id_gen: Arc<dyn PembuatId>,
}

impl IntiMesin {
    fn ambil_snapshot_berurut(&self) -> Result<(u64, ViewState), UiError> {
        let dalam = self
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        let state = susun_view_state(&dalam, self.jam.sekarang_ms())?;
        Ok((dalam.state_seq, state))
    }

    fn naikkan_seq_dan_snapshot(&self) -> Result<(u64, ViewState), UiError> {
        let mut dalam = self
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        dalam.state_seq = dalam.state_seq.saturating_add(1);
        let state = susun_view_state(&dalam, self.jam.sekarang_ms())?;
        Ok((dalam.state_seq, state))
    }

    fn kirim_ke_pengamat(&self, seq: u64, state: &ViewState) {
        let mut kini = {
            let Ok(mut notif) = self.notif.lock() else {
                return;
            };
            if seq <= notif.terakhir_seq {
                return;
            }
            if notif.sedang_kirim {
                let lebih_baru = notif.tertunda.as_ref().is_none_or(|(s, _)| seq > *s);
                if lebih_baru {
                    notif.tertunda = Some((seq, state.clone()));
                }
                return;
            }
            notif.sedang_kirim = true;
            notif.terakhir_seq = seq;
            (seq, state.clone())
        };

        // Guard hanya aktif untuk jalur panic; dinonaktifkan saat selesai normal.
        let mut penjaga = PenjagaNotif::baru(&self.notif);
        loop {
            // Salin daftar Arc lalu lepas kunci sebelum memanggil callback.
            let penerima: Vec<Arc<dyn PengamatState>> = match self.pengamat.lock() {
                Ok(daftar) => daftar
                    .items
                    .iter()
                    .map(|(_, obs)| Arc::clone(obs))
                    .collect(),
                Err(_) => break,
            };
            for obs in penerima {
                let state_salin = kini.1.clone();
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    obs.saat_berubah(state_salin);
                }));
            }

            let lanjut = {
                let Ok(mut notif) = self.notif.lock() else {
                    break;
                };
                match notif.tertunda.take() {
                    Some((next_seq, next_state)) if next_seq > notif.terakhir_seq => {
                        notif.terakhir_seq = next_seq;
                        Some((next_seq, next_state))
                    }
                    _ => {
                        notif.sedang_kirim = false;
                        penjaga.nonaktifkan();
                        None
                    }
                }
            };
            match lanjut {
                Some(berikut) => kini = berikut,
                None => break,
            }
        }
    }

    fn sedang_berhenti(&self) -> bool {
        self.koord.lock().map(|k| k.berhenti).unwrap_or(true)
    }

    fn jalankan_siklus_langkah_pendek(
        &self,
        pengirim: &dyn PengirimSinkron,
        pemicu: PemicuSinkron,
    ) -> Result<RingkasanSinkron, UiError> {
        let sekarang_ms = self.jam.sekarang_ms();
        let jitter_seed = u64::from_ne_bytes(sekarang_ms.to_ne_bytes());

        // Langkah 1: kunci DB singkat untuk baca status & jadwal.
        let rencana = {
            let dalam = self
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            match siapkan_tanya_status(dalam.db.conn(), pemicu, sekarang_ms)
                .map_err(|e| UiError::dengan_detail(UiErrorCode::DbError, e.to_string()))?
            {
                HasilSiapkanTanya::Lanjut(r) => r,
                HasilSiapkanTanya::Berhenti(ringkasan) => return Ok(ringkasan),
            }
        };

        if self.sedang_berhenti() {
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiOffline,
                terkirim: 0,
                sent_seq: rencana.awal.sent_seq,
                durable_seq: rencana.awal.durable_seq,
                dibuang: 0,
                held_status: rencana.awal.held_status,
                last_error_code: rencana.awal.last_error_code,
                next_retry_at_ms: rencana.awal.next_retry_at_ms,
            });
        }

        // Panggilan jaringan 1: TANPA memegang kunci self.dalam.
        let hasil_status = pengirim.tanya_status(&rencana.tenant_id, &rencana.device_id);
        if self.sedang_berhenti() {
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiOffline,
                terkirim: 0,
                sent_seq: rencana.awal.sent_seq,
                durable_seq: rencana.awal.durable_seq,
                dibuang: 0,
                held_status: rencana.awal.held_status,
                last_error_code: rencana.awal.last_error_code,
                next_retry_at_ms: rencana.awal.next_retry_at_ms,
            });
        }

        // Langkah 2: kunci DB singkat untuk menerapkan hasil tanya_status & mengambil batch.
        let (mut kemajuan, batch) = {
            let mut dalam = self
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            let hasil = terapkan_status_server_dan_ambil_batch(
                dalam.db.conn(),
                &rencana,
                hasil_status,
                sekarang_ms,
                jitter_seed,
            )
            .map_err(|e| UiError::dengan_detail(UiErrorCode::DbError, e.to_string()))?;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            match hasil {
                HasilTerapkanStatus::Lanjut { kemajuan, batch } => (kemajuan, batch),
                HasilTerapkanStatus::Berhenti(ringkasan) => {
                    let seq = dalam.state_seq;
                    let state = susun_view_state(&dalam, self.jam.sekarang_ms());
                    drop(dalam);
                    if let Ok(s) = state {
                        self.kirim_ke_pengamat(seq, &s);
                    }
                    return Ok(ringkasan);
                }
            }
        };

        for perintah in batch {
            if self.sedang_berhenti() {
                return Ok(RingkasanSinkron {
                    status: StatusHasilSinkron::DilewatiOffline,
                    terkirim: kemajuan.terkirim,
                    sent_seq: kemajuan.sent_seq,
                    durable_seq: kemajuan.durable_seq,
                    dibuang: kemajuan.dibuang,
                    held_status: None,
                    last_error_code: None,
                    next_retry_at_ms: None,
                });
            }
            // Panggilan jaringan 2: TANPA memegang kunci self.dalam.
            let hasil_balasan = pengirim.kirim_perintah(&perintah);
            if self.sedang_berhenti() {
                return Ok(RingkasanSinkron {
                    status: StatusHasilSinkron::DilewatiOffline,
                    terkirim: kemajuan.terkirim,
                    sent_seq: kemajuan.sent_seq,
                    durable_seq: kemajuan.durable_seq,
                    dibuang: kemajuan.dibuang,
                    held_status: None,
                    last_error_code: None,
                    next_retry_at_ms: None,
                });
            }

            // Langkah 3: kunci DB singkat untuk menerapkan balasan satu perintah.
            let langkah = {
                let mut dalam = self
                    .dalam
                    .lock()
                    .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
                let hasil = terapkan_balasan_perintah(
                    dalam.db.conn(),
                    perintah.device_seq,
                    kemajuan.clone(),
                    hasil_balasan,
                    sekarang_ms,
                    jitter_seed,
                )
                .map_err(|e| UiError::dengan_detail(UiErrorCode::DbError, e.to_string()))?;
                dalam.state_seq = dalam.state_seq.saturating_add(1);
                match hasil {
                    HasilTerapkanPerintah::Lanjut(baru) => {
                        kemajuan = baru;
                        None
                    }
                    HasilTerapkanPerintah::Berhenti(ringkasan) => {
                        let seq = dalam.state_seq;
                        let state = susun_view_state(&dalam, self.jam.sekarang_ms());
                        Some((ringkasan, seq, state))
                    }
                }
            };
            if let Some((ringkasan, seq, state)) = langkah {
                if !self.sedang_berhenti()
                    && let Ok(s) = state
                {
                    self.kirim_ke_pengamat(seq, &s);
                }
                return Ok(ringkasan);
            }
        }

        if self.sedang_berhenti() {
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiOffline,
                terkirim: kemajuan.terkirim,
                sent_seq: kemajuan.sent_seq,
                durable_seq: kemajuan.durable_seq,
                dibuang: kemajuan.dibuang,
                held_status: None,
                last_error_code: None,
                next_retry_at_ms: None,
            });
        }
        if let Ok((seq, state)) = self.naikkan_seq_dan_snapshot()
            && !self.sedang_berhenti()
        {
            self.kirim_ke_pengamat(seq, &state);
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

    fn catat_panic_pengirim(&self) {
        let sekarang_ms = self.jam.sekarang_ms();
        let jitter_seed = u64::from_ne_bytes(sekarang_ms.to_ne_bytes());
        let snap = {
            let Ok(mut dalam) = self.dalam.lock() else {
                return;
            };
            let _ = catat_error_sinkron_sementara(
                dalam.db.conn(),
                "SENDER_PANIC",
                sekarang_ms,
                jitter_seed,
            );
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            let seq = dalam.state_seq;
            susun_view_state(&dalam, self.jam.sekarang_ms()).map(|s| (seq, s))
        };
        if let Ok((seq, state)) = snap {
            self.kirim_ke_pengamat(seq, &state);
        }
    }

    fn minta_sinkron_latar(&self, pemicu: PemicuSinkron) {
        if let Ok(mut k) = self.koord.lock() {
            if k.berhenti {
                return;
            }
            k.perlu_jalan = true;
            k.pemicu_tertunda = Some(gabung_pemicu(k.pemicu_tertunda, pemicu));
            self.cv.notify_all();
        }
    }
}

fn jalankan_pekerja_sinkron(inti: Arc<IntiMesin>) {
    loop {
        let pemicu = {
            let Ok(mut koord) = inti.koord.lock() else {
                return;
            };
            while !koord.berhenti && (!koord.perlu_jalan || koord.berjalan) {
                koord = match inti.cv.wait(koord) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if koord.berhenti {
                return;
            }
            let pemicu = koord
                .pemicu_tertunda
                .take()
                .unwrap_or(PemicuSinkron::Berkala);
            koord.perlu_jalan = false;
            koord.berjalan = true;
            pemicu
        };

        // Guard baru dilepas SETELAH SENDER_PANIC selesai dicatat (ADR-0023 syarat #4).
        let _penjaga = PenjagaKoord {
            koord: &inti.koord,
            cv: &inti.cv,
        };

        let pengirim = inti
            .pengirim_sinkron
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(Arc::clone));
        let Some(pengirim) = pengirim else {
            continue;
        };

        let hasil = catch_unwind(AssertUnwindSafe(|| {
            inti.jalankan_siklus_langkah_pendek(pengirim.as_ref(), pemicu)
        }));
        if hasil.is_err() && !inti.sedang_berhenti() {
            inti.catat_panic_pengirim();
        }
    }
}

/// Mesin keadaan kasir yang menyediakan pintu tunggal `dispatch`, `subscribe`, dan `state_saat_ini`.
pub struct MesinKasir {
    inti: Arc<IntiMesin>,
}

enum HasilSiklusUnduh {
    Selesai,
    LanjutGelombang,
    TungguBackoff(i64),
}

fn jalankan_pekerja_unduh(inti: Arc<IntiMesin>) {
    loop {
        let lewati_backoff = {
            let Ok(mut k) = inti.koord_unduh.lock() else {
                return;
            };
            while !k.berhenti && (k.dijeda || !k.perlu_jalan || k.berjalan) {
                if k.dijeda {
                    match inti.cv_unduh.wait(k) {
                        Ok(guard) => k = guard,
                        Err(_) => return,
                    }
                    continue;
                }
                if let Some(jadwal_ms) = k.jadwal_bangun_ms {
                    let sekarang_ms = inti.jam.sekarang_ms();
                    let sisa_ms = jadwal_ms.saturating_sub(sekarang_ms);
                    // Jam HP mundur jauh atau jadwal sudah tiba -> langsung coba ulang.
                    if sisa_ms <= 0 || sisa_ms > JEDA_MAKS_UNDUH_DENGAN_JITTER_MS {
                        k.jadwal_bangun_ms = None;
                        k.perlu_jalan = true;
                        break;
                    }
                    let durasi = Duration::from_millis(
                        u64::try_from(sisa_ms).unwrap_or(1).clamp(1, 300_000),
                    );
                    match inti.cv_unduh.wait_timeout(k, durasi) {
                        Ok((guard, _)) => {
                            k = guard;
                        }
                        Err(_) => return,
                    }
                } else {
                    match inti.cv_unduh.wait(k) {
                        Ok(guard) => k = guard,
                        Err(_) => return,
                    }
                }
            }
            if k.berhenti {
                return;
            }
            let lewati = k.lewati_backoff;
            k.perlu_jalan = false;
            k.lewati_backoff = false;
            k.jadwal_bangun_ms = None;
            k.berjalan = true;
            lewati
        };

        let penjaga = PenjagaKoordUnduh {
            koord: &inti.koord_unduh,
            cv: &inti.cv_unduh,
        };
        let inti_siklus = Arc::clone(&inti);
        let hasil = catch_unwind(AssertUnwindSafe(move || {
            inti_siklus.jalankan_siklus_unduh_pendek(lewati_backoff)
        }));

        // Jangan menelan error Ok(Err(..)) maupun panic callback (syarat #4 & #6).
        // Kunci database (self.dalam) selalu sudah dilepas sebelum mengunci koord_unduh.
        let (lanjut_gelombang, jadwal_berikut) = match hasil {
            Ok(Ok(HasilSiklusUnduh::Selesai)) => (false, None),
            Ok(Ok(HasilSiklusUnduh::LanjutGelombang)) => (true, None),
            Ok(Ok(HasilSiklusUnduh::TungguBackoff(next_ms))) => (false, Some(next_ms)),
            Ok(Err(kode)) => (false, inti.catat_error_unduh_dan_notif(&kode)),
            Err(_) => (false, inti.catat_error_unduh_dan_notif("DOWNLOADER_PANIC")),
        };
        inti.setel_unduh_berjalan(false);

        if let Ok(mut k) = inti.koord_unduh.lock() {
            if lanjut_gelombang && !k.berhenti {
                k.perlu_jalan = true;
            } else if jadwal_berikut.is_some() && !k.perlu_jalan && !k.berhenti {
                k.jadwal_bangun_ms = jadwal_berikut;
            }
        }
        drop(penjaga);
    }
}

impl IntiMesin {
    fn sedang_berhenti_unduh(&self) -> bool {
        self.koord_unduh.lock().is_ok_and(|k| k.berhenti)
    }

    fn sedang_dijeda_unduh(&self) -> bool {
        self.koord_unduh.lock().is_ok_and(|k| k.dijeda)
    }

    fn setel_unduh_berjalan(&self, berjalan: bool) {
        let snap = {
            let Ok(mut dalam) = self.dalam.lock() else {
                return;
            };
            if dalam.downlink_in_progress == berjalan {
                return;
            }
            dalam.downlink_in_progress = berjalan;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            susun_view_state(&dalam, self.jam.sekarang_ms())
                .ok()
                .map(|s| (dalam.state_seq, s))
        };
        if let Some((seq, state)) = snap
            && !self.sedang_berhenti_unduh()
        {
            self.kirim_ke_pengamat(seq, &state);
        }
    }

    fn catat_error_unduh_dan_notif(&self, kode_error: &str) -> Option<i64> {
        let (next_retry, snap) = {
            let Ok(mut dalam) = self.dalam.lock() else {
                return None;
            };
            dalam.downlink_in_progress = false;
            dalam.downlink_error_memori = Some(kode_error.to_owned());
            let next = catat_error_unduh(dalam.db.conn(), kode_error, self.jam.sekarang_ms()).ok();
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            let snap = susun_view_state(&dalam, self.jam.sekarang_ms())
                .ok()
                .map(|s| (dalam.state_seq, s));
            (next, snap)
        };
        if let Some((seq, state)) = snap
            && !self.sedang_berhenti_unduh()
        {
            self.kirim_ke_pengamat(seq, &state);
        }
        next_retry
    }

    fn jalankan_siklus_unduh_pendek(
        &self,
        lewati_backoff: bool,
    ) -> Result<HasilSiklusUnduh, String> {
        let pengunduh = self
            .pengunduh_sinkron
            .lock()
            .map_err(|_| "INTERNAL_LOCK".to_owned())?
            .clone();
        let Some(pengunduh) = pengunduh else {
            return Ok(HasilSiklusUnduh::Selesai);
        };
        let pemverifikasi = self
            .pemverifikasi_unduh
            .lock()
            .map_err(|_| "INTERNAL_LOCK".to_owned())?
            .clone();

        const MAKS_RESTART_RESYNC_PER_GELOMBANG: u32 = 2;
        self.setel_unduh_berjalan(true);
        let mut iterasi: u32 = 0;
        let mut restart_resync: u32 = 0;

        loop {
            if self.sedang_berhenti_unduh() {
                return Ok(HasilSiklusUnduh::Selesai);
            }
            if self.sedang_dijeda_unduh() {
                return Ok(HasilSiklusUnduh::LanjutGelombang);
            }
            // Kunci DB singkat: baca parameter unduh terkini termasuk epoch/token/staging.
            let permintaan = {
                let dalam = self.dalam.lock().map_err(|_| "INTERNAL_LOCK".to_owned())?;
                siapkan_unduh_lanjutan(dalam.db.conn()).map_err(|_| "DB_ERROR".to_owned())?
            };
            let Some(req) = permintaan else {
                return Ok(HasilSiklusUnduh::Selesai);
            };
            let sekarang_ms = self.jam.sekarang_ms();
            if !lewati_backoff && let Some(next_ms) = req.next_retry_at_ms {
                let sisa_ms = next_ms.saturating_sub(sekarang_ms);
                // Hanya hormati backoff bila sisa waktu wajar; bila jam mundur, langsung coba ulang.
                if sisa_ms > 0 && sisa_ms <= JEDA_MAKS_UNDUH_DENGAN_JITTER_MS {
                    return Ok(HasilSiklusUnduh::TungguBackoff(next_ms));
                }
            }

            // Seluruh kunci dilepas selama menunggu jaringan.
            let bytes = match pengunduh.unduh_halaman(
                req.tenant_id,
                req.store_id,
                req.cursor,
                req.limit,
                req.epoch,
                req.cursor_token,
            ) {
                Ok(b) => b,
                Err(ErrorUnduhJaringan::ResyncRequired { server_epoch, .. }) => {
                    restart_resync = restart_resync.saturating_add(1);
                    let mut dalam = self.dalam.lock().map_err(|_| "INTERNAL_LOCK".to_owned())?;
                    let _ = mulai_atau_ulang_unduh_ulang(dalam.db.conn_mut(), server_epoch);
                    dalam.state_seq = dalam.state_seq.saturating_add(1);
                    let snap = susun_view_state(&dalam, self.jam.sekarang_ms())
                        .ok()
                        .map(|s| (dalam.state_seq, s));
                    drop(dalam);
                    if let Some((seq, state)) = snap
                        && !self.sedang_berhenti_unduh()
                    {
                        self.kirim_ke_pengamat(seq, &state);
                    }
                    if restart_resync > MAKS_RESTART_RESYNC_PER_GELOMBANG {
                        return Err("RESYNC_LOOP_LIMIT".to_owned());
                    }
                    continue;
                }
                Err(ErrorUnduhJaringan::UpdateRequired(_)) => {
                    return Err("UPDATE_REQUIRED".to_owned());
                }
                Err(ErrorUnduhJaringan::Sementara(_)) => {
                    return Err("NETWORK_ERROR".to_owned());
                }
            };

            if self.sedang_berhenti_unduh() {
                return Ok(HasilSiklusUnduh::Selesai);
            }

            enum HasilLangkah {
                Lanjut { cursor_baru: i64 },
                UlangResync { err_kode: &'static str },
                Selesai,
                Gagal(&'static str),
            }

            // Kunci DB singkat: terapkan paket byte protobuf (jalur staging atau normal).
            let (langkah, snap) = {
                let mut dalam = self.dalam.lock().map_err(|_| "INTERNAL_LOCK".to_owned())?;
                let verifier_opt = pemverifikasi
                    .as_deref()
                    .map(|v| v as &dyn PemverifikasiTandaTangan);
                let langkah = if req.sedang_unduh_ulang {
                    match terapkan_paket_staging_bytes(
                        dalam.db.conn_mut(),
                        &bytes,
                        SumberPaket::Online,
                        verifier_opt,
                        self.jam.sekarang_ms(),
                    ) {
                        Ok(HasilTerapStaging::HalamanDisimpan {
                            jumlah_perubahan,
                            resync_cursor,
                        }) => {
                            dalam.downlink_error_memori = None;
                            dalam.downlink_pages_done = dalam.downlink_pages_done.saturating_add(1);
                            dalam.downlink_changes_done = dalam
                                .downlink_changes_done
                                .saturating_add(jumlah_perubahan as u64);
                            HasilLangkah::Lanjut {
                                cursor_baru: resync_cursor,
                            }
                        }
                        Ok(HasilTerapStaging::SelesaiDitukar {
                            jumlah_perubahan, ..
                        }) => {
                            dalam.downlink_error_memori = None;
                            dalam.downlink_pages_done = dalam.downlink_pages_done.saturating_add(1);
                            dalam.downlink_changes_done = dalam
                                .downlink_changes_done
                                .saturating_add(jumlah_perubahan as u64);
                            let _ = segarkan_status_kasir_aktif(&mut dalam);
                            HasilLangkah::Selesai
                        }
                        Ok(HasilTerapStaging::DitolakKosong { .. }) => {
                            dalam.downlink_error_memori = Some(KODE_ERROR_RESYNC_KOSONG.to_owned());
                            dalam.downlink_in_progress = false;
                            // Berhenti pada siklus ini; backoff sudah disimpan oleh terapkan_paket_staging.
                            HasilLangkah::Selesai
                        }
                        Ok(HasilTerapStaging::SudahDiterapkan { .. }) => {
                            if !req.initial_sync_done {
                                HasilLangkah::Gagal("STALE_PACKET")
                            } else {
                                HasilLangkah::Selesai
                            }
                        }
                        Err(ErrorUnduh::EpochTidakCocok { diterima, .. }) => {
                            let _ = mulai_atau_ulang_unduh_ulang(dalam.db.conn_mut(), diterima);
                            HasilLangkah::UlangResync {
                                err_kode: "RESYNC_LOOP_LIMIT",
                            }
                        }
                        Err(ErrorUnduh::PaketTidakKonsisten(pesan))
                            if pesan.contains("cursor tidak maju")
                                || pesan.contains("cursor staging tidak maju") =>
                        {
                            HasilLangkah::Gagal("CURSOR_STALLED")
                        }
                        Err(ErrorUnduh::Database(_)) => HasilLangkah::Gagal("DB_ERROR"),
                        Err(_) => HasilLangkah::Gagal("INVALID_PACKET"),
                    }
                } else {
                    match terapkan_unduh_online(
                        dalam.db.conn_mut(),
                        &bytes,
                        self.jam.sekarang_ms(),
                        verifier_opt,
                    ) {
                        Ok(HasilTerapUnduh::Diterapkan {
                            jumlah_perubahan,
                            sync_cursor,
                            has_more,
                        }) => {
                            dalam.downlink_error_memori = None;
                            dalam.downlink_pages_done = dalam.downlink_pages_done.saturating_add(1);
                            dalam.downlink_changes_done = dalam
                                .downlink_changes_done
                                .saturating_add(jumlah_perubahan as u64);
                            let _ = segarkan_status_kasir_aktif(&mut dalam);
                            if has_more {
                                HasilLangkah::Lanjut {
                                    cursor_baru: sync_cursor,
                                }
                            } else {
                                HasilLangkah::Selesai
                            }
                        }
                        Ok(HasilTerapUnduh::SudahDiterapkan { .. }) => {
                            dalam.downlink_error_memori = None;
                            if !req.initial_sync_done {
                                HasilLangkah::Gagal("STALE_PACKET")
                            } else {
                                HasilLangkah::Selesai
                            }
                        }
                        Ok(HasilTerapUnduh::TidakAdaPerubahan { .. }) => {
                            dalam.downlink_error_memori = None;
                            HasilLangkah::Selesai
                        }
                        Err(ErrorUnduh::EpochLokalKosong) => HasilLangkah::UlangResync {
                            err_kode: "EPOCH_LOCAL_MISSING",
                        },
                        Err(ErrorUnduh::EpochTidakCocok { diterima, .. }) => {
                            let _ = mulai_atau_ulang_unduh_ulang(dalam.db.conn_mut(), diterima);
                            HasilLangkah::UlangResync {
                                err_kode: "RESYNC_LOOP_LIMIT",
                            }
                        }
                        Err(ErrorUnduh::SedangUnduhUlang) => HasilLangkah::UlangResync {
                            err_kode: "RESYNC_LOOP_LIMIT",
                        },
                        Err(ErrorUnduh::PaketTidakKonsisten(pesan))
                            if pesan.contains("cursor tidak maju") =>
                        {
                            HasilLangkah::Gagal("CURSOR_STALLED")
                        }
                        Err(ErrorUnduh::Database(_)) => HasilLangkah::Gagal("DB_ERROR"),
                        Err(_) => HasilLangkah::Gagal("INVALID_PACKET"),
                    }
                };
                dalam.state_seq = dalam.state_seq.saturating_add(1);
                let snap = susun_view_state(&dalam, self.jam.sekarang_ms())
                    .ok()
                    .map(|s| (dalam.state_seq, s));
                (langkah, snap)
            };

            if let Some((seq, state)) = snap
                && !self.sedang_berhenti_unduh()
            {
                self.kirim_ke_pengamat(seq, &state);
            }

            match langkah {
                HasilLangkah::Lanjut { cursor_baru } => {
                    if cursor_baru <= req.cursor {
                        return Err("CURSOR_STALLED".to_owned());
                    }
                    iterasi = iterasi.saturating_add(1);
                    if iterasi >= MAKS_HALAMAN_PER_GELOMBANG_UNDUH {
                        return Ok(HasilSiklusUnduh::LanjutGelombang);
                    }
                }
                HasilLangkah::UlangResync { err_kode } => {
                    restart_resync = restart_resync.saturating_add(1);
                    if restart_resync > MAKS_RESTART_RESYNC_PER_GELOMBANG {
                        return Err(err_kode.to_owned());
                    }
                }
                HasilLangkah::Selesai => {
                    return Ok(HasilSiklusUnduh::Selesai);
                }
                HasilLangkah::Gagal(kode) => {
                    return Err(kode.to_owned());
                }
            }
        }
    }
}

impl Drop for MesinKasir {
    fn drop(&mut self) {
        if let Ok(mut k) = self.inti.koord.lock() {
            k.berhenti = true;
            self.inti.cv.notify_all();
        }
        if let Ok(mut k) = self.inti.koord_unduh.lock() {
            k.berhenti = true;
            self.inti.cv_unduh.notify_all();
        }
    }
}

impl MesinKasir {
    /// Membuka database SQLCipher dari file dan memulihkan konteks sesi/keranjang terbuka.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] jika file database tidak dapat dibuka atau kunci salah.
    pub fn buka(
        jalur: &Path,
        kunci: &KunciDb,
        jam: Arc<dyn SumberJam>,
        id_gen: Arc<dyn PembuatId>,
        catalog_version: u64,
    ) -> Result<Self, UiError> {
        let db = buka_db(jalur, kunci).map_err(peta_error_db)?;
        Self::dari_database(db, jam, id_gen, catalog_version)
    }

    /// Membuka database SQLCipher di memori (untuk pengujian cepat).
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] jika inisialisasi database gagal.
    pub fn buka_memori(
        kunci: &KunciDb,
        jam: Arc<dyn SumberJam>,
        id_gen: Arc<dyn PembuatId>,
        catalog_version: u64,
    ) -> Result<Self, UiError> {
        let db = buka_db_memori(kunci).map_err(peta_error_db)?;
        Self::dari_database(db, jam, id_gen, catalog_version)
    }

    fn dari_database(
        db: Database,
        jam: Arc<dyn SumberJam>,
        id_gen: Arc<dyn PembuatId>,
        catalog_version: u64,
    ) -> Result<Self, UiError> {
        let active_cart_id = cari_keranjang_terbuka_terbaru(db.conn())?;
        let has_print_failure = ada_cetak_gagal(db.conn())?;
        let konteks = KonteksDalam {
            db,
            catalog_version,
            screen: Screen::Masuk,
            cashier: None,
            active_cart_id,
            last_price_changes: Vec::new(),
            last_payment: None,
            last_close: None,
            last_search: SearchView {
                query: String::new(),
                page: 0,
                page_size: UKURAN_HALAMAN_CARI,
                has_next: false,
                items: Vec::new(),
            },
            has_print_failure,
            connected_sync: false,
            downlink_in_progress: false,
            downlink_pages_done: 0,
            downlink_changes_done: 0,
            downlink_error_memori: None,
            state_seq: 0,
        };
        let inti = Arc::new(IntiMesin {
            dalam: Mutex::new(konteks),
            pengamat: Mutex::new(DaftarPengamat {
                berikutnya_id: 1,
                items: Vec::new(),
            }),
            notif: Mutex::new(KeadaanNotif {
                sedang_kirim: false,
                terakhir_seq: 0,
                tertunda: None,
            }),
            pengirim_sinkron: Mutex::new(None),
            pengunduh_sinkron: Mutex::new(None),
            pemverifikasi_unduh: Mutex::new(None),
            koord: Mutex::new(KoordSinkron {
                berjalan: false,
                perlu_jalan: false,
                pemicu_tertunda: None,
                berhenti: false,
            }),
            cv: Condvar::new(),
            koord_unduh: Mutex::new(KoordUnduh {
                berjalan: false,
                perlu_jalan: false,
                lewati_backoff: false,
                jadwal_bangun_ms: None,
                dijeda: false,
                berhenti: false,
            }),
            cv_unduh: Condvar::new(),
            jam,
            id_gen,
        });
        let inti_pekerja = Arc::clone(&inti);
        thread::Builder::new()
            .name("ata-sync-worker".to_owned())
            .spawn(move || jalankan_pekerja_sinkron(inti_pekerja))
            .map_err(|e| {
                UiError::dengan_detail(
                    UiErrorCode::DeviceNotReady,
                    format!("gagal membuat thread pekerja sinkronisasi: {e}"),
                )
            })?;
        let inti_unduh = Arc::clone(&inti);
        thread::Builder::new()
            .name("ata-downlink-worker".to_owned())
            .spawn(move || jalankan_pekerja_unduh(inti_unduh))
            .map_err(|e| {
                UiError::dengan_detail(
                    UiErrorCode::DeviceNotReady,
                    format!("gagal membuat thread pekerja unduhan: {e}"),
                )
            })?;
        Ok(Self { inti })
    }

    /// Memasang implementasi transport sinkronisasi (mis. klien HTTPS platform atau tiruan tes).
    /// Memasang implementasi pengunduh arah turun (callback Android/HTTPS atau pengunduh tes).
    pub fn pasang_pengunduh_sinkron(&self, pengunduh: Arc<dyn PengunduhSinkron>) {
        if let Ok(mut slot) = self.inti.pengunduh_sinkron.lock() {
            *slot = Some(pengunduh);
        }
    }

    /// Memasang pemverifikasi tanda tangan Ed25519 untuk amplop unduhan online.
    pub fn pasang_pemverifikasi_unduh(
        &self,
        pemverifikasi: Arc<dyn PemverifikasiTandaTangan + Send + Sync>,
    ) {
        if let Ok(mut slot) = self.inti.pemverifikasi_unduh.lock() {
            *slot = Some(pemverifikasi);
        }
    }

    /// Memicu pekerja unduh latar secara non-blocking (menghormati jeda backoff).
    pub fn picu_unduh(&self) -> Result<(), UiError> {
        self.picu_unduh_dengan_pemicu(PemicuUnduh::Otomatis)
    }

    /// Memicu pekerja unduh latar sesuai jenis pemicu (`AplikasiDibuka` melewati jeda backoff).
    pub fn picu_unduh_dengan_pemicu(&self, pemicu: PemicuUnduh) -> Result<(), UiError> {
        let mut k = self
            .inti
            .koord_unduh
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        k.perlu_jalan = true;
        if matches!(pemicu, PemicuUnduh::AplikasiDibuka) {
            k.lewati_backoff = true;
            k.jadwal_bangun_ms = None;
        }
        self.inti.cv_unduh.notify_all();
        Ok(())
    }

    /// Menjeda pekerja unduh latar (mis. saat aplikasi Android masuk latar belakang / `onStop`).
    ///
    /// Selama dijeda, tidak ada percobaan ulang backoff maupun gelombang baru yang dimulai.
    pub fn jeda_unduh(&self) -> Result<(), UiError> {
        let mut k = self
            .inti
            .koord_unduh
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        k.dijeda = true;
        self.inti.cv_unduh.notify_all();
        Ok(())
    }

    /// Melanjutkan kembali pekerja unduh latar (mis. saat aplikasi kembali ke depan / `onStart`).
    pub fn lanjutkan_unduh(&self) -> Result<(), UiError> {
        let mut k = self
            .inti
            .koord_unduh
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        k.dijeda = false;
        self.inti.cv_unduh.notify_all();
        Ok(())
    }

    /// Menunggu hingga pekerja unduh latar selesai (`!berjalan && !perlu_jalan`) atau batas waktu habis.
    #[must_use]
    pub fn tunggu_unduh_selesai(&self, batas: Duration) -> bool {
        let tenggat = Instant::now() + batas;
        let Ok(mut k) = self.inti.koord_unduh.lock() else {
            return false;
        };
        while k.berjalan || k.perlu_jalan {
            let sisa = tenggat.saturating_duration_since(Instant::now());
            if sisa.is_zero() {
                return false;
            }
            match self.inti.cv_unduh.wait_timeout(k, sisa) {
                Ok((guard, _)) => k = guard,
                Err(_) => return false,
            }
        }
        true
    }

    /// Menyimpan identitas perangkat baru ke `device_state` dengan `initial_sync_done = 0`.
    pub fn simpan_identitas_perangkat(
        &self,
        input: &IdentitasPerangkatBaru,
    ) -> Result<ViewState, UiError> {
        let (seq, state) = {
            let mut dalam = self
                .inti
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            simpan_identitas_db(dalam.db.conn_mut(), input).map_err(|e| match e {
                ErrorUnduh::FormatRusak(pesan) => {
                    UiError::dengan_detail(UiErrorCode::InvalidInput, pesan)
                }
                ErrorUnduh::PerangkatSudahTerdaftar => {
                    UiError::kode(UiErrorCode::AlreadyRegistered)
                }
                ErrorUnduh::Database(_) => UiError::kode(UiErrorCode::DbError),
                _ => UiError::kode(UiErrorCode::InvalidInput),
            })?;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            let s = susun_view_state(&dalam, self.inti.jam.sekarang_ms())?;
            (dalam.state_seq, s)
        };
        self.inti.kirim_ke_pengamat(seq, &state);
        Ok(state)
    }

    /// Menerapkan satu paket byte Protobuf unduhan online (`SumberPaket::Online`) secara atomik.
    pub fn terapkan_paket_unduh_online(
        &self,
        bytes_amplop: &[u8],
    ) -> Result<HasilTerapUnduh, UiError> {
        let pemverifikasi = self
            .inti
            .pemverifikasi_unduh
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?
            .clone();
        let (hasil, seq, state) = {
            let mut dalam = self
                .inti
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            let hasil = terapkan_unduh_online(
                dalam.db.conn_mut(),
                bytes_amplop,
                self.inti.jam.sekarang_ms(),
                pemverifikasi
                    .as_deref()
                    .map(|v| v as &dyn PemverifikasiTandaTangan),
            )
            .map_err(|e| UiError::dengan_detail(UiErrorCode::DbError, e.to_string()))?;
            dalam.downlink_error_memori = None;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            let s = susun_view_state(&dalam, self.inti.jam.sekarang_ms())?;
            (hasil, dalam.state_seq, s)
        };
        self.inti.kirim_ke_pengamat(seq, &state);
        Ok(hasil)
    }

    pub fn pasang_pengirim_sinkron(&self, pengirim: Arc<dyn PengirimSinkron>) {
        if let Ok(mut slot) = self.inti.pengirim_sinkron.lock() {
            *slot = Some(pengirim);
        }
        if let Ok(mut dalam) = self.inti.dalam.lock() {
            dalam.connected_sync = true;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
        }
    }

    /// Menunggu pekerja sinkronisasi selesai sepenuhnya (`!berjalan && !perlu_jalan`).
    /// Mengembalikan `false` jika melewati `batas` waktu (`ADR-0023` syarat #2).
    #[must_use]
    pub fn tunggu_sinkron_selesai(&self, batas: Duration) -> bool {
        let tenggat = Instant::now() + batas;
        let Ok(mut koord) = self.inti.koord.lock() else {
            return false;
        };
        while koord.berjalan || koord.perlu_jalan {
            let Some(sisa) = tenggat.checked_duration_since(Instant::now()) else {
                return false;
            };
            if sisa.is_zero() {
                return false;
            }
            let (baru, timeout) = match self.inti.cv.wait_timeout(koord, sisa) {
                Ok(hasil) => hasil,
                Err(_) => return false,
            };
            koord = baru;
            if timeout.timed_out() && (koord.berjalan || koord.perlu_jalan) {
                return false;
            }
        }
        true
    }

    /// Menjalankan satu siklus sinkronisasi naik memakai `KoordSinkron` yang sama
    /// tanpa menahan kunci `self.dalam` selama menunggu jaringan (`ADR-0023`).
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila gagal mengunci state atau membaca/menulis database lokal.
    pub fn picu_sinkron(&self, pemicu: PemicuSinkron) -> Result<RingkasanSinkron, UiError> {
        let pengirim = {
            let slot = self
                .inti
                .pengirim_sinkron
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            slot.as_ref().map(Arc::clone)
        };
        let Some(pengirim) = pengirim else {
            let lokal = {
                let dalam = self
                    .inti
                    .dalam
                    .lock()
                    .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
                baca_status_sinkron_lokal(dalam.db.conn()).map_err(peta_error_db)?
            };
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiOffline,
                terkirim: 0,
                sent_seq: lokal.sent_seq,
                durable_seq: lokal.durable_seq,
                dibuang: 0,
                held_status: lokal.held_status,
                last_error_code: lokal.last_error_code,
                next_retry_at_ms: lokal.next_retry_at_ms,
            });
        };

        let dapat_guard = {
            let mut koord = self
                .inti
                .koord
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            if koord.berjalan {
                koord.perlu_jalan = true;
                koord.pemicu_tertunda = Some(gabung_pemicu(koord.pemicu_tertunda, pemicu));
                self.inti.cv.notify_all();
                false
            } else {
                koord.berjalan = true;
                true
            }
        };

        if !dapat_guard {
            let lokal = {
                let dalam = self
                    .inti
                    .dalam
                    .lock()
                    .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
                baca_status_sinkron_lokal(dalam.db.conn()).map_err(peta_error_db)?
            };
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiSedangBerjalan,
                terkirim: 0,
                sent_seq: lokal.sent_seq,
                durable_seq: lokal.durable_seq,
                dibuang: 0,
                held_status: lokal.held_status,
                last_error_code: lokal.last_error_code,
                next_retry_at_ms: lokal.next_retry_at_ms,
            });
        }

        let _penjaga = PenjagaKoord {
            koord: &self.inti.koord,
            cv: &self.inti.cv,
        };
        self.inti
            .jalankan_siklus_langkah_pendek(pengirim.as_ref(), pemicu)
    }

    /// Menjalankan fungsi pembaca/penulis database lokal untuk kebutuhan pengujian atau alat internal.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila gagal mengunci state atau closure mengembalikan error.
    pub fn dengan_db<T>(
        &self,
        f: impl FnOnce(&mut Database) -> Result<T, UiError>,
    ) -> Result<T, UiError> {
        let mut dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        f(&mut dalam.db)
    }

    /// Mendaftarkan pengamat perubahan `ViewState` dan mengembalikan ID langganan.
    #[must_use]
    pub fn subscribe(&self, observer: Arc<dyn PengamatState>) -> u64 {
        let Ok(mut daftar) = self.inti.pengamat.lock() else {
            return 0;
        };
        let id = daftar.berikutnya_id;
        daftar.berikutnya_id = daftar.berikutnya_id.saturating_add(1);
        daftar.items.push((id, observer));
        id
    }

    /// Menghapus langganan pengamat berdasarkan ID yang dikembalikan [`Self::subscribe`].
    pub fn unsubscribe(&self, id: u64) {
        if let Ok(mut daftar) = self.inti.pengamat.lock() {
            daftar.items.retain(|(item_id, _)| *item_id != id);
        }
    }

    /// Membaca potret [`ViewState`] saat ini tanpa mengubah data.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila gagal mengunci state atau membaca database.
    pub fn state_saat_ini(&self) -> Result<ViewState, UiError> {
        let (_, state) = self.inti.ambil_snapshot_berurut()?;
        Ok(state)
    }

    /// Mengisi data contoh toko, perangkat, dan dua akun uji untuk mode pengembangan saja.
    ///
    /// Bersifat idempoten: bila `device_state` sudah ada, tidak mengubah apa pun.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] jika gagal mengunci state, membuat hash PIN, atau menulis database.
    #[cfg(feature = "dev-seed")]
    pub fn isi_data_contoh_dev(&self) -> Result<(), UiError> {
        let dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        let conn = dalam.db.conn();
        let sudah_ada: Option<i64> = conn
            .query_row("SELECT 1 FROM device_state WHERE one = 1", [], |r| r.get(0))
            .optional()
            .map_err(peta_error_sqlite)?;
        if sudah_ada.is_none() {
            let tenant_id: [u8; PANJANG_ID] = [1u8; PANJANG_ID];
            let store_id: [u8; PANJANG_ID] = [2u8; PANJANG_ID];
            let device_id: [u8; PANJANG_ID] = [3u8; PANJANG_ID];
            let head_hash = crate::perintah::hash_awal(&tenant_id, &device_id);
            conn.execute(
                "INSERT INTO device_state
                 (one, tenant_id, store_id, device_id, device_code, store_code, next_seq, head_hash, sent_seq, durable_seq, sync_cursor)
                 VALUES (1, ?1, ?2, ?3, 'KASIR-01', 'TOKO-CONTOH', 1, ?4, 0, 0, 0)",
                (&tenant_id[..], &store_id[..], &device_id[..], &head_hash[..]),
            )
            .map_err(peta_error_sqlite)?;

            let id_siti: [u8; PANJANG_ID] = [0x10; PANJANG_ID];
            let hash_siti = crate::sesi::buat_hash_pin("123456").map_err(peta_error_sesi)?;
            conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Siti (Contoh)', 'cashier', ?2, 1)",
                (&id_siti[..], &hash_siti),
            )
            .map_err(peta_error_sqlite)?;

            let id_budi: [u8; PANJANG_ID] = [0x20; PANJANG_ID];
            let hash_budi = crate::sesi::buat_hash_pin("654321").map_err(peta_error_sesi)?;
            conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Budi (Contoh)', 'supervisor', ?2, 1)",
                (&id_budi[..], &hash_budi),
            )
            .map_err(peta_error_sqlite)?;
        }

        // Isi produk contoh bila tabel product masih kosong (mendukung perangkat dari tugas 2.2).
        let ada_produk: Option<i64> = conn
            .query_row("SELECT 1 FROM product LIMIT 1", [], |r| r.get(0))
            .optional()
            .map_err(peta_error_sqlite)?;
        if ada_produk.is_none() {
            const PRODUK_CONTOH: &[(u8, &str, &str, &str, i64)] = &[
                (
                    0x31,
                    "KOP-01",
                    "Kopi Sachet (Contoh)",
                    "8991001000011",
                    2_500,
                ),
                (
                    0x32,
                    "GUL-01",
                    "Gula Pasir 1kg (Contoh)",
                    "8991001000028",
                    17_000,
                ),
                (
                    0x33,
                    "BRS-01",
                    "Beras Premium 1kg (Contoh)",
                    "8991001000035",
                    15_000,
                ),
                (
                    0x34,
                    "MIN-01",
                    "Minyak Goreng 1L (Contoh)",
                    "8991001000042",
                    18_000,
                ),
                (
                    0x35,
                    "MIE-01",
                    "Mi Instan Goreng (Contoh)",
                    "8991001000059",
                    3_500,
                ),
                (
                    0x36,
                    "AIR-01",
                    "Air Mineral 600ml (Contoh)",
                    "8991001000066",
                    4_000,
                ),
                (
                    0x37,
                    "TEH-01",
                    "Teh Celup Kotak (Contoh)",
                    "8991001000073",
                    8_000,
                ),
                (
                    0x38,
                    "SBK-01",
                    "Sabun Mandi (Contoh)",
                    "8991001000080",
                    5_500,
                ),
            ];
            for (tag, sku, nama, kode_barcode, harga) in PRODUK_CONTOH {
                let product_id = [*tag; PANJANG_ID];
                conn.execute(
                    "INSERT INTO product (product_id, sku, name, active)
                     VALUES (?1, ?2, ?3, 1)",
                    (&product_id[..], *sku, *nama),
                )
                .map_err(peta_error_sqlite)?;
                conn.execute(
                    "INSERT INTO barcode (code, product_id) VALUES (?1, ?2)",
                    (*kode_barcode, &product_id[..]),
                )
                .map_err(peta_error_sqlite)?;
                conn.execute(
                    "INSERT INTO price (product_id, valid_from, valid_to, amount)
                     VALUES (?1, 0, NULL, ?2)",
                    (&product_id[..], *harga),
                )
                .map_err(peta_error_sqlite)?;
            }
        }

        Ok(())
    }

    /// Pencarian tepat barcode pada primary key `barcode`.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila gagal membaca database.
    pub fn cari_barcode_tepat(&self, barcode: &str) -> Result<Option<HasilCariBarcode>, UiError> {
        let dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        cari_barcode_conn(dalam.db.conn(), barcode, self.inti.jam.sekarang_ms())
    }

    /// Memproses satu [`Action`] dari UI, mengembalikan [`ViewState`] terbaru atau [`UiError`].
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] dengan kode tetap apabila aksi ditolak atau gagal.
    pub fn dispatch(&self, action: Action) -> Result<ViewState, UiError> {
        if matches!(action, Action::SyncNow) {
            let ada_pengirim = self
                .inti
                .pengirim_sinkron
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?
                .is_some();
            if !ada_pengirim {
                return Err(UiError::kode(UiErrorCode::FeatureNotAvailable));
            }
            let _ = self.picu_sinkron(PemicuSinkron::Manual)?;
            return self.state_saat_ini();
        }

        let adalah_bayar = matches!(action, Action::PayCash { .. });
        let (hasil, berubah, seq) = {
            let mut dalam = self
                .inti
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            let perlu_notif = jalankan_aksi(
                &mut dalam,
                action,
                self.inti.jam.as_ref(),
                self.inti.id_gen.as_ref(),
            )?;
            if perlu_notif {
                dalam.state_seq = dalam.state_seq.saturating_add(1);
            }
            let seq = dalam.state_seq;
            (
                susun_view_state(&dalam, self.inti.jam.sekarang_ms()),
                perlu_notif,
                seq,
            )
        };

        let state = hasil?;
        if adalah_bayar
            && self
                .inti
                .pengirim_sinkron
                .lock()
                .is_ok_and(|slot| slot.is_some())
        {
            // Sinyal non-blocking ke pekerja latar belakang; tombol Bayar tidak pernah menunggu server.
            self.inti
                .minta_sinkron_latar(PemicuSinkron::SetelahTransaksi);
        }
        if berubah {
            self.inti.kirim_ke_pengamat(seq, &state);
        }
        Ok(state)
    }
}

fn pastikan_unduhan_awal_selesai(conn: &rusqlite::Connection) -> Result<(), UiError> {
    let done: Option<i64> = conn
        .query_row(
            "SELECT initial_sync_done FROM device_state WHERE one = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    if matches!(done, Some(0)) {
        return Err(UiError::dengan_detail(
            UiErrorCode::DeviceNotReady,
            "Menyiapkan data toko...".to_owned(),
        ));
    }
    Ok(())
}

fn jalankan_aksi(
    dalam: &mut KonteksDalam,
    action: Action,
    jam: &dyn SumberJam,
    id_gen: &dyn PembuatId,
) -> Result<bool, UiError> {
    if matches!(
        action,
        Action::Login { .. }
            | Action::OpenSession { .. }
            | Action::AddItem { .. }
            | Action::PayCash { .. }
    ) {
        pastikan_unduhan_awal_selesai(dalam.db.conn())?;
    }

    // ADR-0036 syarat 2: segarkan status active kasir sedang login dari DB sebelum aksi.
    if !matches!(action, Action::Login { .. } | Action::Logout) {
        segarkan_status_kasir_aktif(dalam)?;
    }

    if let Some(kasir) = dalam.cashier.as_ref()
        && kasir.hanya_tutup_shift
    {
        let boleh = matches!(
            action,
            Action::CloseSession { .. }
                | Action::Logout
                | Action::Navigate(Screen::TutupKasir | Screen::Masuk)
        );
        if !boleh {
            return Err(UiError::kode(UiErrorCode::Unauthorized));
        }
    }

    match action {
        Action::Approve { .. } | Action::SyncNow => {
            Err(UiError::kode(UiErrorCode::FeatureNotAvailable))
        }
        Action::Login { user_id, pin } => {
            let pengguna = login_pin(&mut dalam.db, &user_id, &pin, jam.sekarang_ms())
                .map_err(peta_error_sesi)?;
            let terbatas = pengguna.hanya_tutup_shift;
            dalam.cashier = Some(pengguna);
            dalam.last_price_changes.clear();
            dalam.last_payment = None;
            if terbatas {
                dalam.active_cart_id = None;
                dalam.screen = Screen::TutupKasir;
            } else if ada_sesi_terbuka_conn(dalam.db.conn())? {
                dalam.active_cart_id = cari_keranjang_terbuka_terbaru(dalam.db.conn())?;
                dalam.screen = Screen::Jual;
            } else {
                dalam.active_cart_id = None;
                dalam.screen = Screen::BukaKasir;
            }
            Ok(true)
        }
        Action::Logout => {
            dalam.cashier = None;
            dalam.last_price_changes.clear();
            dalam.screen = Screen::Masuk;
            Ok(true)
        }
        Action::Navigate(tujuan) => {
            validasi_navigasi(dalam, tujuan)?;
            dalam.screen = tujuan;
            Ok(true)
        }
        Action::OpenSession { opening_cash } => {
            let actor_user_id = wajib_login(dalam)?;
            let hasil = buka_kasir(
                &mut dalam.db,
                &InputBukaKasir {
                    command_id: id_gen.id_baru(),
                    session_id: id_gen.id_baru(),
                    actor_user_id,
                    business_date: jam.tanggal_bisnis(),
                    occurred_at_ms: jam.sekarang_ms(),
                    catalog_version: dalam.catalog_version,
                    opening_cash,
                },
            )
            .map_err(peta_error_sesi)?;
            let _ = hasil;
            dalam.active_cart_id = None;
            dalam.last_price_changes.clear();
            dalam.last_close = None;
            dalam.last_payment = None;
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::Scan { barcode } => {
            let _ = wajib_login(dalam)?;
            let trimmed = barcode.trim();
            if trimmed.is_empty() {
                return Err(UiError::kode(UiErrorCode::InvalidInput));
            }
            let sekarang = jam.sekarang_ms();
            let Some(produk) = cari_barcode_conn(dalam.db.conn(), trimmed, sekarang)? else {
                return Err(UiError::kode(UiErrorCode::ProductNotFound));
            };
            if !produk.active {
                return Err(UiError::kode(UiErrorCode::ProductInactive));
            }
            if produk.price.is_none() {
                return Err(UiError::kode(UiErrorCode::PriceNotFound));
            }
            tambah_ke_keranjang_aktif(dalam, produk.product_id, SKALA_MILLI, jam, id_gen)?;
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::Search { query, page } => {
            let _ = wajib_login(dalam)?;
            let hasil = cari_produk_berhalaman(dalam.db.conn(), &query, page, jam.sekarang_ms())?;
            dalam.last_search = hasil;
            Ok(true)
        }
        Action::AddItem {
            product_id,
            qty_milli,
        } => {
            let _ = wajib_login(dalam)?;
            tambah_ke_keranjang_aktif(dalam, product_id, qty_milli, jam, id_gen)?;
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::SetQty {
            line_no,
            qty_milli,
            revision,
        } => {
            let _ = wajib_login(dalam)?;
            let cart_id = wajib_keranjang_aktif(dalam)?;
            ubah_jumlah_baris(
                &mut dalam.db,
                &InputUbahJumlah {
                    cart_id,
                    expected_revision: revision,
                    line_no,
                    qty_milli,
                },
            )
            .map_err(peta_error_penjualan)?;
            Ok(true)
        }
        Action::RemoveLine { line_no, revision } => {
            let _ = wajib_login(dalam)?;
            let cart_id = wajib_keranjang_aktif(dalam)?;
            hapus_baris(
                &mut dalam.db,
                &InputHapusBaris {
                    cart_id,
                    expected_revision: revision,
                    line_no,
                },
            )
            .map_err(peta_error_penjualan)?;
            Ok(true)
        }
        Action::SetLineDiscount {
            line_no,
            discount,
            revision,
        } => {
            let _ = wajib_login(dalam)?;
            let cart_id = wajib_keranjang_aktif(dalam)?;
            atur_diskon_baris(
                &mut dalam.db,
                &InputAturDiskonBaris {
                    cart_id,
                    expected_revision: revision,
                    line_no,
                    diskon: discount,
                },
            )
            .map_err(peta_error_penjualan)?;
            Ok(true)
        }
        Action::SetCartDiscount { discount, revision } => {
            let _ = wajib_login(dalam)?;
            let cart_id = wajib_keranjang_aktif(dalam)?;
            atur_diskon_keranjang(
                &mut dalam.db,
                &InputAturDiskonKeranjang {
                    cart_id,
                    expected_revision: revision,
                    diskon: discount,
                },
            )
            .map_err(peta_error_penjualan)?;
            Ok(true)
        }
        Action::HoldCart { cart_id, revision } => {
            let _ = wajib_login(dalam)?;
            tahan_keranjang(
                &mut dalam.db,
                &InputUbahStatusKeranjang {
                    cart_id,
                    expected_revision: revision,
                },
            )
            .map_err(peta_error_penjualan)?;
            if dalam.active_cart_id == Some(cart_id) {
                dalam.active_cart_id = None;
            }
            dalam.last_price_changes.clear();
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::ResumeCart { cart_id, revision } => {
            let _ = wajib_login(dalam)?;
            let hasil = lanjutkan_keranjang_segar(
                &mut dalam.db,
                &InputUbahStatusKeranjang {
                    cart_id,
                    expected_revision: revision,
                },
                jam.sekarang_ms(),
            )
            .map_err(peta_error_penjualan)?;
            dalam.active_cart_id = Some(cart_id);
            dalam.last_price_changes = hasil
                .perubahan_harga
                .into_iter()
                .map(|p| PriceChangeView {
                    product_id: p.product_id,
                    name: p.name,
                    old_price: p.old_price,
                    new_price: p.new_price,
                })
                .collect();
            dalam.last_payment = None;
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::DropCart { cart_id, revision } => {
            let _ = wajib_login(dalam)?;
            batalkan_keranjang(
                &mut dalam.db,
                &InputUbahStatusKeranjang {
                    cart_id,
                    expected_revision: revision,
                },
            )
            .map_err(peta_error_penjualan)?;
            if dalam.active_cart_id == Some(cart_id) {
                dalam.active_cart_id = None;
            }
            dalam.last_price_changes.clear();
            dalam.screen = Screen::Jual;
            Ok(true)
        }
        Action::PayCash {
            cart_id,
            revision,
            paid,
        } => {
            let actor_user_id = wajib_login(dalam)?;
            let hasil = bayar_tunai(
                &mut dalam.db,
                &InputBayarTunai {
                    command_id: id_gen.id_baru(),
                    payment_id: id_gen.id_baru(),
                    print_job_id: id_gen.id_baru(),
                    cart_id,
                    expected_revision: revision,
                    actor_user_id,
                    occurred_at_ms: jam.sekarang_ms(),
                    catalog_version: dalam.catalog_version,
                    paid,
                },
            )
            .map_err(peta_error_penjualan)?;
            if dalam.active_cart_id == Some(cart_id) {
                dalam.active_cart_id = None;
            }
            dalam.last_price_changes.clear();
            let (created_at_ms, lines) = baca_struk_view(dalam.db.conn(), &hasil.sale_id)?;
            dalam.last_payment = Some(PaymentView {
                sale_id: hasil.sale_id,
                receipt_no: hasil.receipt_no,
                created_at_ms,
                total: hasil.total,
                paid: hasil.paid,
                change_due: hasil.change_due,
                already_paid: hasil.sudah_dibayar,
                lines,
            });
            dalam.screen = Screen::Bayar;
            Ok(true)
        }
        Action::CashMove {
            amount,
            category,
            reason,
        } => {
            let actor_user_id = wajib_login(dalam)?;
            let _ = catat_kas(
                &mut dalam.db,
                &InputKasGerak {
                    command_id: id_gen.id_baru(),
                    movement_id: id_gen.id_baru(),
                    actor_user_id,
                    occurred_at_ms: jam.sekarang_ms(),
                    catalog_version: dalam.catalog_version,
                    amount,
                    category,
                    reason,
                },
            )
            .map_err(peta_error_sesi)?;
            Ok(true)
        }
        Action::CloseSession {
            counted_cash,
            deposited_cash,
        } => {
            let actor_user_id = wajib_login(dalam)?;
            let terbatas = dalam.cashier.as_ref().is_some_and(|c| c.hanya_tutup_shift);
            let hasil = tutup_kasir(
                &mut dalam.db,
                &InputTutupKasir {
                    command_id: id_gen.id_baru(),
                    actor_user_id,
                    occurred_at_ms: jam.sekarang_ms(),
                    catalog_version: dalam.catalog_version,
                    counted_cash,
                    deposited_cash,
                },
            )
            .map_err(peta_error_sesi)?;
            dalam.active_cart_id = None;
            dalam.last_price_changes.clear();
            dalam.last_payment = None;
            dalam.last_close = Some(LastCloseView {
                session_id: hasil.session_id,
                expected_cash: hasil.expected_cash,
                counted_cash: hasil.counted_cash,
                difference: hasil.difference,
                deposited_cash: hasil.deposited_cash,
            });
            if terbatas {
                dalam.cashier = None;
                dalam.screen = Screen::Masuk;
            } else {
                dalam.screen = Screen::BukaKasir;
            }
            Ok(true)
        }
        Action::Reprint { sale_id } => {
            let _ = wajib_login(dalam)?;
            let ada_sale: Option<i64> = dalam
                .db
                .conn()
                .query_row(
                    "SELECT 1 FROM sale WHERE sale_id = ?1 LIMIT 1",
                    [&sale_id[..]],
                    |r| r.get(0),
                )
                .optional()
                .map_err(peta_error_sqlite)?;
            if ada_sale.is_none() {
                return Err(UiError::kode(UiErrorCode::SaleNotFound));
            }
            let job_id = id_gen.id_baru();
            dalam
                .db
                .conn()
                .execute(
                    "INSERT INTO print_job (job_id, sale_id, state) VALUES (?1, ?2, 'waiting')",
                    (&job_id[..], &sale_id[..]),
                )
                .map_err(peta_error_sqlite)?;
            Ok(true)
        }
        Action::PrintResult { job_id, success } => {
            let _ = wajib_login(dalam)?;
            let state_baru = if success { "done" } else { "failed" };
            let berubah = dalam
                .db
                .conn()
                .execute(
                    "UPDATE print_job SET state = ?1 WHERE job_id = ?2",
                    (state_baru, &job_id[..]),
                )
                .map_err(peta_error_sqlite)?;
            if berubah == 0 {
                return Err(UiError::kode(UiErrorCode::PrintJobNotFound));
            }
            dalam.has_print_failure = ada_cetak_gagal(dalam.db.conn())?;
            Ok(true)
        }
    }
}

fn wajib_login(dalam: &KonteksDalam) -> Result<[u8; PANJANG_ID], UiError> {
    dalam
        .cashier
        .as_ref()
        .map(|p| p.user_id)
        .ok_or_else(|| UiError::kode(UiErrorCode::Unauthorized))
}

fn wajib_keranjang_aktif(dalam: &KonteksDalam) -> Result<[u8; PANJANG_ID], UiError> {
    dalam
        .active_cart_id
        .ok_or_else(|| UiError::kode(UiErrorCode::CartNotFound))
}

fn validasi_navigasi(dalam: &KonteksDalam, tujuan: Screen) -> Result<(), UiError> {
    if tujuan == Screen::Masuk {
        return Ok(());
    }
    let _ = wajib_login(dalam)?;
    match tujuan {
        Screen::Masuk | Screen::StatusSinkron | Screen::BukaKasir => Ok(()),
        Screen::Jual | Screen::TutupKasir => {
            if !ada_sesi_terbuka_conn(dalam.db.conn())? {
                return Err(UiError::kode(UiErrorCode::NoOpenSession));
            }
            Ok(())
        }
        Screen::Bayar => {
            if !ada_sesi_terbuka_conn(dalam.db.conn())? {
                return Err(UiError::kode(UiErrorCode::NoOpenSession));
            }
            let cart_id = dalam
                .active_cart_id
                .ok_or_else(|| UiError::kode(UiErrorCode::CartEmpty))?;
            let info = baca_keranjang(&dalam.db, &cart_id).map_err(peta_error_penjualan)?;
            if info.lines.is_empty() {
                return Err(UiError::kode(UiErrorCode::CartEmpty));
            }
            Ok(())
        }
    }
}

fn tambah_ke_keranjang_aktif(
    dalam: &mut KonteksDalam,
    product_id: [u8; PANJANG_ID],
    qty_milli: i64,
    jam: &dyn SumberJam,
    id_gen: &dyn PembuatId,
) -> Result<(), UiError> {
    let (cart_id, revision) = if let Some(id) = dalam.active_cart_id {
        let info = baca_keranjang(&dalam.db, &id).map_err(peta_error_penjualan)?;
        if info.state == StatusKeranjang::Open {
            (id, info.revision)
        } else {
            let baru = buat_keranjang(
                &mut dalam.db,
                &InputBuatKeranjang {
                    cart_id: id_gen.id_baru(),
                    sale_id: id_gen.id_baru(),
                },
            )
            .map_err(peta_error_penjualan)?;
            dalam.active_cart_id = Some(baru.cart_id);
            (baru.cart_id, baru.revision)
        }
    } else {
        let baru = buat_keranjang(
            &mut dalam.db,
            &InputBuatKeranjang {
                cart_id: id_gen.id_baru(),
                sale_id: id_gen.id_baru(),
            },
        )
        .map_err(peta_error_penjualan)?;
        dalam.active_cart_id = Some(baru.cart_id);
        (baru.cart_id, baru.revision)
    };

    tambah_barang(
        &mut dalam.db,
        &InputTambahBarang {
            cart_id,
            expected_revision: revision,
            product_id,
            qty_milli,
            sekarang_ms: jam.sekarang_ms(),
        },
    )
    .map_err(peta_error_penjualan)?;
    dalam.last_payment = None;
    Ok(())
}

fn susun_view_state(dalam: &KonteksDalam, sekarang_ms: i64) -> Result<ViewState, UiError> {
    let conn = dalam.db.conn();
    let (store_code, device_code) = baca_identitas_perangkat(conn)?;
    let users = baca_daftar_pengguna_aktif(conn, sekarang_ms)?;
    let cashier = dalam.cashier.as_ref().map(|p| CashierView {
        user_id: p.user_id,
        name: p.name.clone(),
        role: p.role,
        hanya_tutup_shift: p.hanya_tutup_shift,
    });
    let session = baca_sesi_view(conn)?;
    let cart = match dalam.active_cart_id {
        Some(cart_id) => match baca_keranjang(&dalam.db, &cart_id) {
            Ok(info) if info.state == StatusKeranjang::Open => Some(ke_cart_view(info)),
            Ok(_) | Err(ErrorPenjualan::KeranjangTidakDitemukan) => None,
            Err(err) => return Err(peta_error_penjualan(err)),
        },
        None => None,
    };
    let held_carts = baca_daftar_keranjang_held(&dalam.db)?;
    let open_cart_count = hitung_keranjang_terbuka(conn)?;
    let status_sync = baca_status_sinkron_lokal(conn).map_err(peta_error_db)?;
    let print_queue = baca_antrean_cetak(conn)?;
    let online = dalam.connected_sync && status_sync.last_error_code.is_none();

    let mut alerts = Vec::new();
    if !online {
        alerts.push(AlertItem {
            level: AlertLevel::Info,
            code: AlertCode::OfflineMode,
        });
    }
    if status_sync.unsent_count > 0 {
        alerts.push(AlertItem {
            level: AlertLevel::Warning,
            code: AlertCode::UnsentCommands,
        });
    }
    if status_sync.held_status.is_some() {
        alerts.push(AlertItem {
            level: AlertLevel::Critical,
            code: AlertCode::SyncHeld,
        });
    }
    if dalam.has_print_failure {
        alerts.push(AlertItem {
            level: AlertLevel::Warning,
            code: AlertCode::PrintFailed,
        });
    }

    Ok(ViewState {
        versi_kontrak: VERSI_KONTRAK_UI,
        screen: dalam.screen,
        store_code,
        device_code,
        users,
        cashier,
        session,
        last_close: dalam.last_close.clone(),
        cart,
        held_carts,
        price_changes: dalam.last_price_changes.clone(),
        open_cart_count,
        payment: dalam.last_payment.clone(),
        search: dalam.last_search.clone(),
        sync: {
            let st_unduh = baca_status_unduh_lokal(dalam.db.conn())?;
            let err_unduh = st_unduh
                .downlink_last_error_db
                .or_else(|| dalam.downlink_error_memori.clone());
            let downlink_update_required = err_unduh.as_deref() == Some("UPDATE_REQUIRED");
            SyncView {
                online,
                connected: dalam.connected_sync,
                sent_seq: status_sync.sent_seq,
                durable_seq: status_sync.durable_seq,
                unsent_count: status_sync.unsent_count,
                undurable_count: status_sync.undurable_count,
                last_sync_at_ms: status_sync.last_sync_at_ms,
                held_status: status_sync.held_status.map(|s| s.ke_str().to_owned()),
                last_error_code: status_sync.last_error_code,
                device_registered: st_unduh.device_registered,
                initial_sync_done: st_unduh.initial_sync_done,
                downlink_in_progress: dalam.downlink_in_progress,
                downlink_last_at_ms: st_unduh.downlink_last_at_ms,
                downlink_last_error_code: err_unduh,
                downlink_pages_done: dalam.downlink_pages_done,
                downlink_changes_done: dalam.downlink_changes_done,
                downlink_resyncing: st_unduh.downlink_resyncing,
                downlink_update_required,
            }
        },
        alerts,
        print_queue,
    })
}

struct StatusUnduhLokal {
    device_registered: bool,
    initial_sync_done: bool,
    downlink_last_at_ms: Option<i64>,
    downlink_last_error_db: Option<String>,
    downlink_resyncing: bool,
}

fn baca_status_unduh_lokal(conn: &rusqlite::Connection) -> Result<StatusUnduhLokal, UiError> {
    struct BarisRaw {
        done: i64,
        last_at: Option<i64>,
        err_code: Option<String>,
        sync_cursor: i64,
        epoch_lokal: Option<Vec<u8>>,
        resync_target: Option<Vec<u8>>,
    }
    let baris: Option<BarisRaw> = conn
        .query_row(
            "SELECT initial_sync_done, downlink_last_at_ms, downlink_last_error_code, \
                    sync_cursor, server_restore_epoch, resync_target_epoch \
             FROM device_state WHERE one = 1",
            [],
            |r| {
                Ok(BarisRaw {
                    done: r.get(0)?,
                    last_at: r.get(1)?,
                    err_code: r.get(2)?,
                    sync_cursor: r.get(3)?,
                    epoch_lokal: r.get(4)?,
                    resync_target: r.get(5)?,
                })
            },
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    Ok(match baris {
        Some(b) => StatusUnduhLokal {
            device_registered: true,
            initial_sync_done: b.done != 0,
            downlink_last_at_ms: b.last_at,
            downlink_last_error_db: b.err_code,
            downlink_resyncing: b.resync_target.is_some()
                || (b.sync_cursor > 0 && b.epoch_lokal.is_none()),
        },
        None => StatusUnduhLokal {
            device_registered: false,
            initial_sync_done: false,
            downlink_last_at_ms: None,
            downlink_last_error_db: None,
            downlink_resyncing: false,
        },
    })
}

/// Menyegarkan status `active` kasir yang sedang login dari DB (`ADR-0036` syarat 2).
///
/// - Jika `active == 0` dan ia pemilik shift terbuka: paksa masuk mode `hanya_tutup_shift = true`
///   di `Screen::TutupKasir`.
/// - Jika `active == 0` (atau pengguna tidak ditemukan) dan ia bukan pemilik shift terbuka:
///   langsung logout ke `Screen::Masuk`.
fn segarkan_status_kasir_aktif(dalam: &mut KonteksDalam) -> Result<(), UiError> {
    let Some(user_id) = dalam.cashier.as_ref().map(|c| c.user_id) else {
        return Ok(());
    };
    let active: Option<i64> = dalam
        .db
        .conn()
        .query_row(
            "SELECT active FROM app_user WHERE user_id = ?1",
            [&user_id[..]],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;

    if active == Some(1) {
        if let Some(kasir) = dalam.cashier.as_mut() {
            kasir.hanya_tutup_shift = false;
        }
        return Ok(());
    }

    let pemilik_shift: Option<i64> = dalam
        .db
        .conn()
        .query_row(
            "SELECT 1 FROM cash_session WHERE closed_at IS NULL AND cashier_id = ?1 LIMIT 1",
            [&user_id[..]],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;

    if pemilik_shift.is_some() {
        if let Some(kasir) = dalam.cashier.as_mut() {
            kasir.hanya_tutup_shift = true;
        }
        dalam.active_cart_id = None;
        dalam.screen = Screen::TutupKasir;
    } else {
        dalam.cashier = None;
        dalam.active_cart_id = None;
        dalam.last_price_changes.clear();
        dalam.screen = Screen::Masuk;
    }
    Ok(())
}

fn hitung_keranjang_terbuka(conn: &rusqlite::Connection) -> Result<u64, UiError> {
    let jumlah: i64 = conn
        .query_row("SELECT COUNT(*) FROM cart WHERE state = 'open'", [], |r| {
            r.get(0)
        })
        .map_err(peta_error_sqlite)?;
    u64::try_from(jumlah).map_err(|_| UiError::kode(UiErrorCode::DbError))
}

fn baca_identitas_perangkat(conn: &rusqlite::Connection) -> Result<(String, String), UiError> {
    let baris: Option<(String, String)> = conn
        .query_row(
            "SELECT store_code, device_code FROM device_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    Ok(baris.unwrap_or_else(|| (String::new(), String::new())))
}

fn baca_daftar_pengguna_aktif(
    conn: &rusqlite::Connection,
    sekarang_ms: i64,
) -> Result<Vec<UserSummary>, UiError> {
    // ADR-0036 syarat 1: sertakan pengguna active = 0 khusus bila ia pemilik shift terbuka.
    let mut stmt = conn
        .prepare(
            "SELECT u.user_id, u.name, u.role, u.locked_until, u.active
             FROM app_user u
             WHERE u.active = 1
                OR EXISTS (
                     SELECT 1 FROM cash_session cs
                     WHERE cs.closed_at IS NULL AND cs.cashier_id = u.user_id
                   )
             ORDER BY u.name COLLATE NOCASE ASC, u.user_id ASC",
        )
        .map_err(peta_error_sqlite)?;

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .map_err(peta_error_sqlite)?;

    let mut hasil = Vec::new();
    for row in rows {
        let (uid_vec, name, role_str, locked_until_ms, active) = row.map_err(peta_error_sqlite)?;
        let user_id = vec_ke_16(&uid_vec)?;
        let role = if active == 0 {
            Peran::dari_str_baku(&role_str).unwrap_or(Peran::Cashier)
        } else {
            Peran::dari_str_baku(&role_str).ok_or_else(|| UiError::kode(UiErrorCode::DbError))?
        };
        let is_locked = locked_until_ms.is_some_and(|batas| sekarang_ms < batas);
        hasil.push(UserSummary {
            user_id,
            name,
            role,
            is_locked,
            locked_until_ms: if is_locked { locked_until_ms } else { None },
        });
    }
    Ok(hasil)
}

fn ke_cart_view(info: InfoKeranjang) -> CartView {
    let lines = info
        .lines
        .into_iter()
        .map(|l| CartLineView {
            line_no: l.line_no,
            product_id: l.product_id,
            name: l.name,
            qty_milli: l.qty_milli,
            unit_price: l.unit_price,
            discount: l.discount,
            gross_amount: l.nilai_kotor,
            line_total: l.total_baris,
        })
        .collect();
    CartView {
        cart_id: info.cart_id,
        sale_id: info.sale_id,
        revision: info.revision,
        state: info.state,
        lines,
        subtotal: info.ringkasan.subtotal.nilai(),
        discount_line: info.ringkasan.diskon_baris.nilai(),
        discount_cart: info.ringkasan.diskon_keranjang.nilai(),
        total_discount: info.ringkasan.total_diskon.nilai(),
        tax: 0,
        total: info.ringkasan.total.nilai(),
    }
}

fn ada_sesi_terbuka_conn(conn: &rusqlite::Connection) -> Result<bool, UiError> {
    let ada: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM cash_session WHERE closed_at IS NULL LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    Ok(ada.is_some())
}

fn baca_sesi_view(conn: &rusqlite::Connection) -> Result<Option<SessionView>, UiError> {
    let baris: Option<(Vec<u8>, i64, i64)> = conn
        .query_row(
            "SELECT session_id, business_date, opening_cash
             FROM cash_session WHERE closed_at IS NULL LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    let Some((session_vec, business_date_i64, opening_cash)) = baris else {
        return Ok(None);
    };
    let session_id = vec_ke_16(&session_vec)?;
    let business_date =
        u32::try_from(business_date_i64).map_err(|_| UiError::kode(UiErrorCode::DbError))?;

    let total_sale: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(total), 0) FROM sale WHERE session_id = ?1",
            [&session_id[..]],
            |r| r.get(0),
        )
        .map_err(peta_error_sqlite)?;
    let total_kas: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM cash_movement WHERE session_id = ?1",
            [&session_id[..]],
            |r| r.get(0),
        )
        .map_err(peta_error_sqlite)?;
    let expected_cash = opening_cash
        .checked_add(total_sale)
        .and_then(|v| v.checked_add(total_kas))
        .ok_or_else(|| UiError::kode(UiErrorCode::ArithmeticOverflow))?;

    Ok(Some(SessionView {
        session_id,
        business_date,
        opening_cash,
        expected_cash,
    }))
}

fn cari_keranjang_terbuka_terbaru(
    conn: &rusqlite::Connection,
) -> Result<Option<[u8; PANJANG_ID]>, UiError> {
    let baris: Option<Vec<u8>> = conn
        .query_row(
            "SELECT cart_id FROM cart WHERE state = 'open' ORDER BY rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    match baris {
        Some(v) => Ok(Some(vec_ke_16(&v)?)),
        None => Ok(None),
    }
}

fn baca_daftar_keranjang_held(db: &Database) -> Result<Vec<HeldCartSummary>, UiError> {
    let mut stmt = db
        .conn()
        .prepare("SELECT cart_id FROM cart WHERE state = 'held' ORDER BY rowid ASC")
        .map_err(peta_error_sqlite)?;
    let ids: Vec<Vec<u8>> = stmt
        .query_map([], |r| r.get(0))
        .map_err(peta_error_sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(peta_error_sqlite)?;

    let mut hasil = Vec::with_capacity(ids.len());
    for v in ids {
        let cart_id = vec_ke_16(&v)?;
        let info = baca_keranjang(db, &cart_id).map_err(peta_error_penjualan)?;
        let line_count =
            u32::try_from(info.lines.len()).map_err(|_| UiError::kode(UiErrorCode::DbError))?;
        hasil.push(HeldCartSummary {
            cart_id,
            revision: info.revision,
            line_count,
            total: info.ringkasan.total.nilai(),
        });
    }
    Ok(hasil)
}

fn cari_barcode_conn(
    conn: &rusqlite::Connection,
    barcode: &str,
    sekarang_ms: i64,
) -> Result<Option<HasilCariBarcode>, UiError> {
    struct BarisBarcode {
        pid_vec: Vec<u8>,
        sku: String,
        name: String,
        active: i64,
        price: Option<i64>,
    }

    let baris: Option<BarisBarcode> = conn
        .query_row(
            "SELECT p.product_id, p.sku, p.name, p.active,
                    (SELECT pr.amount FROM price pr
                     WHERE pr.product_id = p.product_id
                       AND pr.valid_from <= ?2
                       AND (pr.valid_to IS NULL OR ?2 < pr.valid_to)
                     ORDER BY pr.valid_from DESC
                     LIMIT 1)
             FROM barcode b
             JOIN product p ON p.product_id = b.product_id
             WHERE b.code = ?1",
            (barcode, sekarang_ms),
            |r| {
                Ok(BarisBarcode {
                    pid_vec: r.get(0)?,
                    sku: r.get(1)?,
                    name: r.get(2)?,
                    active: r.get(3)?,
                    price: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(peta_error_sqlite)?;

    let Some(b) = baris else {
        return Ok(None);
    };
    Ok(Some(HasilCariBarcode {
        product_id: vec_ke_16(&b.pid_vec)?,
        sku: b.sku,
        name: b.name,
        active: b.active != 0,
        price: b.price,
    }))
}

fn cari_produk_berhalaman(
    conn: &rusqlite::Connection,
    query: &str,
    page: u32,
    sekarang_ms: i64,
) -> Result<SearchView, UiError> {
    let pola = format!("%{}%", query.trim());
    let limit = i64::from(UKURAN_HALAMAN_CARI) + 1;
    let offset = i64::from(page)
        .checked_mul(i64::from(UKURAN_HALAMAN_CARI))
        .ok_or_else(|| UiError::kode(UiErrorCode::ArithmeticOverflow))?;

    let mut stmt = conn
        .prepare(
            "SELECT p.product_id, p.sku, p.name,
                    (SELECT pr.amount FROM price pr
                     WHERE pr.product_id = p.product_id
                       AND pr.valid_from <= ?2
                       AND (pr.valid_to IS NULL OR ?2 < pr.valid_to)
                     ORDER BY pr.valid_from DESC
                     LIMIT 1)
             FROM product p
             WHERE p.active = 1
               AND (p.name LIKE ?1 COLLATE NOCASE OR p.sku LIKE ?1 COLLATE NOCASE)
             ORDER BY p.name COLLATE NOCASE ASC, p.sku ASC
             LIMIT ?3 OFFSET ?4",
        )
        .map_err(peta_error_sqlite)?;

    let rows = stmt
        .query_map((&pola, sekarang_ms, limit, offset), |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<i64>>(3)?,
            ))
        })
        .map_err(peta_error_sqlite)?;

    let mut items = Vec::with_capacity(usize::try_from(limit).unwrap_or(21));
    for row in rows {
        let (pid_vec, sku, name, price) = row.map_err(peta_error_sqlite)?;
        items.push(SearchItemView {
            product_id: vec_ke_16(&pid_vec)?,
            sku,
            name,
            price,
        });
    }

    let batas = usize::try_from(UKURAN_HALAMAN_CARI).unwrap_or(20);
    let has_next = items.len() > batas;
    if has_next {
        items.truncate(batas);
    }

    Ok(SearchView {
        query: query.to_owned(),
        page,
        page_size: UKURAN_HALAMAN_CARI,
        has_next,
        items,
    })
}

fn baca_antrean_cetak(conn: &rusqlite::Connection) -> Result<Vec<PrintJobView>, UiError> {
    let mut stmt = conn
        .prepare(
            "SELECT pj.job_id, pj.sale_id, s.receipt_no, pj.state
             FROM print_job pj
             JOIN sale s ON s.sale_id = pj.sale_id
             WHERE pj.state = 'waiting'
             ORDER BY pj.rowid ASC",
        )
        .map_err(peta_error_sqlite)?;

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(peta_error_sqlite)?;

    let mut hasil = Vec::new();
    for row in rows {
        let (job_vec, sale_vec, receipt_no, state_str) = row.map_err(peta_error_sqlite)?;
        let state = match state_str.as_str() {
            "waiting" => StatusCetak::Waiting,
            "done" => StatusCetak::Done,
            "failed" => StatusCetak::Failed,
            _ => return Err(UiError::kode(UiErrorCode::DbError)),
        };
        hasil.push(PrintJobView {
            job_id: vec_ke_16(&job_vec)?,
            sale_id: vec_ke_16(&sale_vec)?,
            receipt_no,
            state,
        });
    }
    Ok(hasil)
}

fn baca_struk_view(
    conn: &rusqlite::Connection,
    sale_id: &[u8; PANJANG_ID],
) -> Result<(i64, Vec<ReceiptLineView>), UiError> {
    let created_at_ms: i64 = conn
        .query_row(
            "SELECT created_at FROM sale WHERE sale_id = ?1 LIMIT 1",
            [&sale_id[..]],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?
        .ok_or_else(|| UiError::kode(UiErrorCode::SaleNotFound))?;

    let mut stmt = conn
        .prepare(
            "SELECT line_no, product_id, name, qty_milli, unit_price, discount, tax
             FROM sale_line
             WHERE sale_id = ?1
             ORDER BY line_no ASC",
        )
        .map_err(peta_error_sqlite)?;

    let rows = stmt
        .query_map([&sale_id[..]], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })
        .map_err(peta_error_sqlite)?;

    let mut lines = Vec::new();
    for row in rows {
        let (line_no, pid_vec, name, qty_milli, unit_price, discount, tax) =
            row.map_err(peta_error_sqlite)?;
        let rincian = hitung_rincian_baris(BarisKeranjang {
            jumlah: JumlahMilli::dari_i64(qty_milli),
            harga_satuan: Rupiah::dari_i64(unit_price),
            diskon: Diskon::Nominal(Rupiah::dari_i64(discount)),
        })
        .map_err(peta_error_uang)?;
        let line_total = rincian
            .total_baris
            .nilai()
            .checked_add(tax)
            .ok_or_else(|| UiError::kode(UiErrorCode::ArithmeticOverflow))?;
        lines.push(ReceiptLineView {
            line_no,
            product_id: vec_ke_16(&pid_vec)?,
            name,
            qty_milli,
            unit_price,
            discount,
            tax,
            line_total,
        });
    }

    Ok((created_at_ms, lines))
}

fn ada_cetak_gagal(conn: &rusqlite::Connection) -> Result<bool, UiError> {
    let ada: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM print_job WHERE state = 'failed' LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(peta_error_sqlite)?;
    Ok(ada.is_some())
}

fn vec_ke_16(slice: &[u8]) -> Result<[u8; PANJANG_ID], UiError> {
    <[u8; PANJANG_ID]>::try_from(slice).map_err(|_| UiError::kode(UiErrorCode::DbError))
}

fn peta_error_db(err: DbError) -> UiError {
    UiError::dengan_detail(UiErrorCode::DbError, err.to_string())
}

fn peta_error_sqlite(err: rusqlite::Error) -> UiError {
    UiError::dengan_detail(UiErrorCode::DbError, err.to_string())
}

fn peta_error_sesi(err: ErrorSesi) -> UiError {
    match err {
        ErrorSesi::PinSalah { sisa_percobaan } => UiError::dengan_detail(
            UiErrorCode::InvalidPin,
            format!("sisa_percobaan={sisa_percobaan}"),
        ),
        ErrorSesi::PenggunaTidakDitemukan => UiError::kode(UiErrorCode::UserNotFound),
        ErrorSesi::AkunNonaktif => UiError::kode(UiErrorCode::UserInactive),
        ErrorSesi::AkunTerkunci { terkunci_sampai_ms } => UiError::dengan_detail(
            UiErrorCode::UserLocked,
            format!("locked_until_ms={terkunci_sampai_ms}"),
        ),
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
        ErrorSesi::HashPinRusak(d)
        | ErrorSesi::PeranTidakDikenal(d)
        | ErrorSesi::DataPerangkatRusak(d) => UiError::dengan_detail(UiErrorCode::DbError, d),
        ErrorSesi::Perintah(e) => UiError::dengan_detail(UiErrorCode::InvalidInput, e.to_string()),
        ErrorSesi::Sqlite(e) => peta_error_sqlite(e),
    }
}

fn peta_error_uang(err: ErrorUang) -> UiError {
    match err {
        ErrorUang::UangKurang { total, diterima } => UiError::dengan_detail(
            UiErrorCode::InsufficientPayment,
            format!("total={total},paid={diterima}"),
        ),
        ErrorUang::Overflow => UiError::kode(UiErrorCode::ArithmeticOverflow),
        lain => UiError::dengan_detail(UiErrorCode::InvalidInput, lain.to_string()),
    }
}

fn peta_error_penjualan(err: ErrorPenjualan) -> UiError {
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
        ErrorPenjualan::HargaTidakDitemukan => UiError::kode(UiErrorCode::PriceNotFound),
        ErrorPenjualan::KodeTokoKosong => UiError::kode(UiErrorCode::DeviceNotReady),
        ErrorPenjualan::LuapanAritmetika => UiError::kode(UiErrorCode::ArithmeticOverflow),
        ErrorPenjualan::DataRusak(d) => UiError::dengan_detail(UiErrorCode::DbError, d),
        ErrorPenjualan::Sqlite(e) => peta_error_sqlite(e),
    }
}
