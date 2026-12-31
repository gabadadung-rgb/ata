//! Tes `ata-ffi` untuk validasi uang bulat rupiah non-negatif (PR-2.5).

use ata_ffi::tampilan_thin_ui::parse_rupiah_non_negatif_ffi;
use ata_ffi::{FfiUiError, FfiUiErrorCode};

#[test]
fn parse_rupiah_valid_diteruskan_ke_ata_core() {
    assert_eq!(
        parse_rupiah_non_negatif_ffi("0".to_owned(), "modal awal".to_owned()),
        Ok(0)
    );
    assert_eq!(
        parse_rupiah_non_negatif_ffi("250000".to_owned(), "modal awal".to_owned()),
        Ok(250_000)
    );
}

#[test]
fn parse_rupiah_gagal_mengembalikan_detail_awam_tanpa_prefix_teknis() {
    let err = parse_rupiah_non_negatif_ffi("-500".to_owned(), "uang diterima".to_owned())
        .expect_err("negatif wajib ditolak");
    match err {
        FfiUiError::Kode { code, detail, .. } => {
            assert_eq!(code, FfiUiErrorCode::InvalidInput);
            let teks = detail.expect("detail wajib ada");
            assert_eq!(teks, "Masukkan uang diterima berupa angka bulat rupiah.");
            assert!(!teks.contains("code="));
            assert!(!teks.contains("detail="));
        }
    }
}
