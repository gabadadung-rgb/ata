//! Tes unit helper format API `ata-server` (tanpa database).

use ata_server::proto_api::{
    BalasanPerintah, DURABLE_SEQ_AWAL, StatusBalasan, decode_hex, encode_hex, format_qty_milli,
    format_tanggal_bisnis,
};

#[test]
fn hex_bolak_balik_akurat() {
    let data = [0x00, 0x0f, 0x1a, 0xab, 0xff];
    let hex = encode_hex(&data);
    assert_eq!(hex, "000f1aabff");
    assert_eq!(decode_hex(&hex), Ok(data.to_vec()));
    assert_eq!(decode_hex("000F1AABFF"), Ok(data.to_vec()));
}

#[test]
fn hex_rusak_ditolak() {
    assert!(decode_hex("abc").is_err());
    assert!(decode_hex("zz").is_err());
}

#[test]
fn format_qty_milli_tanpa_float() {
    assert_eq!(format_qty_milli(0), "0.000");
    assert_eq!(format_qty_milli(1500), "1.500");
    assert_eq!(format_qty_milli(-1500), "-1.500");
    assert_eq!(format_qty_milli(7), "0.007");
    assert_eq!(format_qty_milli(-7), "-0.007");
    assert_eq!(format_qty_milli(i64::MIN), "-9223372036854775.808");
}

#[test]
fn format_tanggal_bisnis_valid_dan_tidak_valid() {
    assert_eq!(format_tanggal_bisnis(20261226), Ok("2026-12-26".to_owned()));
    assert!(format_tanggal_bisnis(19991231).is_err());
    assert!(format_tanggal_bisnis(20261301).is_err());
    assert!(format_tanggal_bisnis(20260100).is_err());
}

#[test]
fn durable_seq_selalu_nol_sebelum_backup_aktif() {
    assert_eq!(DURABLE_SEQ_AWAL, 0);
    let b = BalasanPerintah::accepted(5);
    assert_eq!(b.status, StatusBalasan::Accepted);
    assert_eq!(b.last_seq, 5);
    assert_eq!(b.durable_seq, 0);
}
