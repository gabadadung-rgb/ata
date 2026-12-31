//! Tes `ata-ffi` untuk PR-2.9a:
//! - `validasi_base_url_https_ffi`
//! - `format_uuid_dari_bytes_ffi` & `parse_uuid_ke_bytes_ffi`
//! - `ke_hex_kecil_ffi` & `parse_hex_32_bytes_ffi`

use ata_ffi::qr_dan_status_daftar::parse_uuid_ke_bytes_ffi;
use ata_ffi::url_uuid_hex::{
    format_uuid_dari_bytes_ffi, ke_hex_kecil_ffi, parse_hex_32_bytes_ffi,
    validasi_base_url_https_ffi,
};

#[test]
fn validasi_url_uuid_dan_hex_ffi() {
    assert_eq!(
        validasi_base_url_https_ffi("https://toko.contoh.id:8443/ata/".to_owned()).unwrap(),
        "https://toko.contoh.id:8443/ata"
    );
    assert!(validasi_base_url_https_ffi("http://example.com".to_owned()).is_err());
    assert!(validasi_base_url_https_ffi("https://toko.id:".to_owned()).is_err());
    assert!(validasi_base_url_https_ffi("https://[::1]:".to_owned()).is_err());
    assert!(validasi_base_url_https_ffi("https://01.02.03.04".to_owned()).is_err());
    assert!(validasi_base_url_https_ffi("https://[fe80::1%25eth0]".to_owned()).is_err());
    assert_eq!(
        validasi_base_url_https_ffi("https://[::ffff:192.168.1.1]".to_owned()).unwrap(),
        "https://[::ffff:192.168.1.1]"
    );

    let uuid_bytes = vec![
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f,
        0x10,
    ];
    let uuid_str = format_uuid_dari_bytes_ffi(uuid_bytes.clone()).unwrap();
    assert_eq!(uuid_str, "01020304-0506-0708-090a-0b0c0d0e0f10");
    assert_eq!(parse_uuid_ke_bytes_ffi(uuid_str), Some(uuid_bytes));
    assert_eq!(format_uuid_dari_bytes_ffi(vec![0u8; 4]), None);

    let key = vec![0x5Au8; 32];
    let hex = ke_hex_kecil_ffi(key.clone());
    assert_eq!(hex.len(), 64);
    assert_eq!(parse_hex_32_bytes_ffi(hex), Some(key));
    assert_eq!(parse_hex_32_bytes_ffi("pendek".to_owned()), None);
}
