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
    Barang,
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
        pin: String,
    },
    /// Menutup layar ringkasan hasil tutup kasir tanpa mengubah data kas atau sesi.
    /// Diabaikan jika sedang tidak berada di layar `Screen::BukaKasir`.
    DismissLastClose,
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
    pub locked_remaining_minutes: Option<i64>,
}

/// Informasi kasir yang sedang login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashierView {
    pub user_id: [u8; PANJANG_ID],
    pub name: String,
    pub role: Peran,
    pub hanya_tutup_shift: bool,
    pub boleh_kembali_ke_jual: bool,
    pub boleh_kelola_barang: bool,
}

/// Informasi sesi kasir yang sedang terbuka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionView {
    pub session_id: [u8; PANJANG_ID],
    pub business_date: u32,
    pub opening_cash: i64,
    pub expected_cash: i64,
}

/// Klasifikasi selisih kas fisik terhadap kas seharusnya saat tutup kasir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusSelisihKas {
    Pas,
    Lebih,
    Kurang,
}

/// Ringkasan selisih kas siap tampil untuk UI tipis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingkasanSelisihKas {
    pub status: StatusSelisihKas,
    pub label: String,
    pub teks: String,
}

/// Format bilangan bulat tak bertanda dengan pemisah ribuan titik (`2000` -> `"2.000"`).
fn format_ribuan_u64(nilai: u64) -> String {
    let s = nilai.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let bytes = s.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(*b as char);
    }
    out
}

/// Menghitung status, label (`Pas`/`Lebih`/`Kurang`), dan teks rupiah selisih kas.
/// Aman untuk nilai ekstrem seperti `i64::MIN` karena memakai `unsigned_abs()`.
#[must_use]
pub fn ringkasan_selisih_kas(difference: i64) -> RingkasanSelisihKas {
    if difference == 0 {
        RingkasanSelisihKas {
            status: StatusSelisihKas::Pas,
            label: "Pas".to_owned(),
            teks: "Rp 0".to_owned(),
        }
    } else if difference > 0 {
        let nominal = format_ribuan_u64(difference.unsigned_abs());
        RingkasanSelisihKas {
            status: StatusSelisihKas::Lebih,
            label: "Lebih".to_owned(),
            teks: format!("+Rp {nominal}"),
        }
    } else {
        let nominal = format_ribuan_u64(difference.unsigned_abs());
        RingkasanSelisihKas {
            status: StatusSelisihKas::Kurang,
            label: "Kurang".to_owned(),
            teks: format!("-Rp {nominal}"),
        }
    }
}

/// Ringkasan hasil tutup kasir terakhir agar UI dapat menampilkan laporan singkat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCloseView {
    pub session_id: [u8; PANJANG_ID],
    pub expected_cash: i64,
    pub counted_cash: i64,
    pub difference: i64,
    pub difference_status: StatusSelisihKas,
    pub difference_label: String,
    pub difference_text: String,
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
    pub has_discount: bool,
    pub has_tax: bool,
    pub has_adjustment: bool,
    pub ready_to_pay: bool,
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
    pub has_discount: bool,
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
    pub connection_label: String,
    pub connection_positive: bool,
    pub held_message: Option<String>,
    pub show_connection_error_hint: bool,
    pub downlink_status_label: String,
    pub downlink_banner_message: Option<String>,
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

#[cfg(test)]
mod tests {
    use super::{StatusSelisihKas, ringkasan_selisih_kas};

    #[test]
    fn ringkasan_selisih_kas_pas_lebih_kurang_dan_ekstrem() {
        let pas = ringkasan_selisih_kas(0);
        assert_eq!(pas.status, StatusSelisihKas::Pas);
        assert_eq!(pas.label, "Pas");
        assert_eq!(pas.teks, "Rp 0");

        let lebih = ringkasan_selisih_kas(2_000);
        assert_eq!(lebih.status, StatusSelisihKas::Lebih);
        assert_eq!(lebih.label, "Lebih");
        assert_eq!(lebih.teks, "+Rp 2.000");

        let kurang = ringkasan_selisih_kas(-3_000);
        assert_eq!(kurang.status, StatusSelisihKas::Kurang);
        assert_eq!(kurang.label, "Kurang");
        assert_eq!(kurang.teks, "-Rp 3.000");

        let min = ringkasan_selisih_kas(i64::MIN);
        assert_eq!(min.status, StatusSelisihKas::Kurang);
        assert_eq!(min.label, "Kurang");
        assert_eq!(min.teks, "-Rp 9.223.372.036.854.775.808");
    }
}
