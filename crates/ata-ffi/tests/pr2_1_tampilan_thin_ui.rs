//! Tes unit tipis `ata-ffi` untuk memastikan penerusan `format_qty_milli_ffi`
//! cocok dengan `ata-core` (tanpa fungsi pembantu angka mentah di FFI).

use ata_ffi::tampilan_thin_ui::{format_qty_milli_ffi, tanggal_bisnis_wib_ffi};

#[test]
fn format_qty_milli_meneruskan_ke_ata_core() {
    assert_eq!(format_qty_milli_ffi(1_000), "1");
    assert_eq!(format_qty_milli_ffi(1_500), "1,5");
    assert_eq!(format_qty_milli_ffi(278), "0,278");
    assert_eq!(format_qty_milli_ffi(25_000), "25");
}

#[test]
fn tanggal_bisnis_wib_meneruskan_ke_ata_core() {
    // 2026-12-30 17:00:00 UTC == 2026-12-31 00:00:00 WIB
    let ms = 1_798_650_000_000_i64;
    assert_eq!(
        tanggal_bisnis_wib_ffi(ms),
        ata_core::tanggal::tanggal_bisnis_wib_dari_ms(ms)
    );
    assert_eq!(tanggal_bisnis_wib_ffi(0), 19_700_101);
}
