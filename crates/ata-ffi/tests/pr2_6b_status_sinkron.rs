//! Tes `ata-ffi` untuk aturan boleh pasang klien sinkron (PR-2.6b).

use ata_ffi::tampilan_thin_ui::boleh_pasang_klien_sinkron_ffi;

#[test]
fn boleh_pasang_klien_sinkron_meneruskan_ke_ata_core() {
    assert!(!boleh_pasang_klien_sinkron_ffi(true, false));
    assert!(!boleh_pasang_klien_sinkron_ffi(true, true));
    assert!(!boleh_pasang_klien_sinkron_ffi(false, false));
    assert!(boleh_pasang_klien_sinkron_ffi(false, true));
}
