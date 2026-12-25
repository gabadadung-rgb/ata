#[test]
fn versi_core_ffi_sama_dengan_ata_core() {
    let dari_ffi = ata_ffi::versi_core();
    let dari_core = ata_core::versi_core();
    assert!(!dari_ffi.is_empty());
    assert_eq!(dari_ffi, dari_core);
}
