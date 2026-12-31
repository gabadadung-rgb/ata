//! Tes `ata-ffi` untuk aturan PR-2.7 (diperbarui ke 6 digit oleh ADR-0046):
//! - `validasi_input_pin_ffi` (panjang <= 6 dan hanya digit ASCII).
//! - `buat_uuid_v7_baru_ffi` (16 byte, versi 7, varian RFC 9562, monotonik).
//! - `satuan_bawaan_ffi` (nilai sama persis dengan `LayarJualSatuan.kt` di `main`).

use ata_ffi::tampilan_thin_ui::{buat_uuid_v7_baru_ffi, satuan_bawaan_ffi, validasi_input_pin_ffi};

#[test]
fn validasi_input_pin_ffi_meneruskan_ke_ata_core() {
    assert!(validasi_input_pin_ffi(String::new()));
    assert!(validasi_input_pin_ffi("123456".to_owned()));
    assert!(!validasi_input_pin_ffi("1234567".to_owned()));
    assert!(!validasi_input_pin_ffi("123456789012".to_owned()));
    assert!(!validasi_input_pin_ffi("12a4".to_owned()));
    assert!(!validasi_input_pin_ffi("12 34".to_owned()));
    assert!(!validasi_input_pin_ffi("١٢٣٤".to_owned()));
}

#[test]
fn buat_uuid_v7_baru_ffi_valid_dan_monotonik() {
    let mut hasil = Vec::new();
    for _ in 0..50 {
        let bytes = buat_uuid_v7_baru_ffi(1_766_672_000_000).expect("buat uuidv7 berhasil");
        assert_eq!(bytes.len(), 16);
        assert_eq!((bytes[6] & 0xF0) >> 4, 7);
        assert_eq!((bytes[8] & 0xC0) >> 6, 2);
        hasil.push(bytes);
    }
    for pasangan in hasil.windows(2) {
        assert!(pasangan[0] < pasangan[1], "UUIDv7 FFI wajib urut naik");
    }
}

#[test]
fn satuan_bawaan_ffi_cocok_dengan_kotlin_main() {
    let s = satuan_bawaan_ffi();
    assert_eq!(s.nama, "Kg");
    assert_eq!(s.isi_dasar, 1);
    assert_eq!(s.harga_jual_rp, 18_000);
    assert!(s.adalah_dasar);
    assert!(s.boleh_pecahan);
}
