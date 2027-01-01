//! Tes unit tipis `ata-ffi` untuk memastikan penerusan `format_qty_milli_ffi`
//! cocok dengan `ata-core` (tanpa fungsi pembantu angka mentah di FFI).

use ata_ffi::tampilan_thin_ui::format_qty_milli_ffi;

#[test]
fn format_qty_milli_meneruskan_ke_ata_core() {
    assert_eq!(format_qty_milli_ffi(1_000), "1");
    assert_eq!(format_qty_milli_ffi(1_500), "1,5");
    assert_eq!(format_qty_milli_ffi(278), "0,278");
    assert_eq!(format_qty_milli_ffi(25_000), "25");
}
