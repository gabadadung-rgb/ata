//! Tes unit logika QR pendaftaran (`4.2b.5b`, `ADR-0029`) — ditulis dulu sebelum kode produksi.
//!
//! Tidak membutuhkan PostgreSQL. Mencakup:
//! - validasi `--server-url` identik dengan `validasiBaseUrlHttps` di Android,
//! - isi QR sama persis dengan `qr_text` JSON satu baris (`1A`),
//! - warna *quiet zone* untuk terminal terang (bawaan) vs terminal gelap (`--invert`),
//! - peringatan saat `--server-url` tidak diisi.

use ata_server::qr_daftar::{
    PERINGATAN_TANPA_SERVER_URL, buat_paket_qr_daftar, render_qr_terminal,
    validasi_server_url_https,
};
use serde_json::Value;
use uuid::Uuid;

#[test]
fn validasi_server_url_ketat_dengan_contoh_bersama_android() {
    // Daftar kasus tidak valid selaras dengan KlienSinkronHttpsTest.kt.
    // Catatan: CLI sengaja lebih ketat karena menolak karakter kontrol sebelum trim().
    let tidak_valid = [
        "",
        "   ",
        "http://example.com",
        "ftp://example.com",
        "https://",
        "https://user:pass@example.com",
        "https://example.com?foo=bar",
        "https://example.com#frag",
        "https://toko.contoh.id/{x}",
        "https://toko.contoh.id/a|b",
        "https://toko.contoh.id/%zz",
        "https://-toko.id",
        "https://toko-.id",
        "https://toko_contoh.id",
        "https://tökö.id",
        "https://toko.contoh.id/kafé",
        "https://toko..contoh.id",
        "https://.toko.contoh.id",
        "https://192.168.1.300",
        "https://999.999.999.999",
        "https://1.2.3",
        "https://toko.123",
        "https://[abc]",
        "https://[:::]",
        "https://[1.2.3.4]",
        "https://example.com/a b",
        "https://example.com\n",
        "https://example.com/path\t",
    ];
    for url in tidak_valid {
        assert!(
            validasi_server_url_https(url).is_err(),
            "URL harus ditolak: '{url}'"
        );
    }

    // Skema tidak peka huruf besar/kecil, path & port diperbolehkan, trailing '/' dirapikan.
    assert_eq!(
        validasi_server_url_https("https://toko.contoh.id").ok(),
        Some("https://toko.contoh.id".to_owned())
    );
    assert_eq!(
        validasi_server_url_https("  HTTPS://toko.contoh.id/  ").ok(),
        Some("HTTPS://toko.contoh.id".to_owned())
    );
    assert_eq!(
        validasi_server_url_https("Https://toko.contoh.id/ata/v1/").ok(),
        Some("Https://toko.contoh.id/ata/v1".to_owned())
    );
    assert_eq!(
        validasi_server_url_https("https://toko.contoh.id:8443/ata/toko_1").ok(),
        Some("https://toko.contoh.id:8443/ata/toko_1".to_owned())
    );
    assert_eq!(
        validasi_server_url_https("https://toko.contoh.id/ata%20toko").ok(),
        Some("https://toko.contoh.id/ata%20toko".to_owned())
    );
    assert_eq!(
        validasi_server_url_https("https://192.168.1.10").ok(),
        Some("https://192.168.1.10".to_owned())
    );
    assert_eq!(
        validasi_server_url_https("https://[::1]").ok(),
        Some("https://[::1]".to_owned())
    );
    assert_eq!(
        validasi_server_url_https("https://[::1]:8443/ata").ok(),
        Some("https://[::1]:8443/ata".to_owned())
    );
}

#[test]
fn validasi_panjang_teks_qr_menolak_url_terlalu_panjang() {
    let tenant_id = Uuid::from_bytes([0x12; 16]);
    let url_panjang = format!("https://toko.contoh.id/{}", "a".repeat(1_000));
    assert!(
        ata_server::qr_daftar::validasi_panjang_teks_qr(&url_panjang, tenant_id).is_err(),
        "URL panjang yang menghasilkan JSON > 1024 byte wajib ditolak sebelum masuk DB"
    );
}

#[test]
fn isi_qr_sama_persis_dengan_teks_cadangan_dan_json_valid() {
    let tenant_id = Uuid::from_bytes([0x12; 16]);
    let code = "0123456789abcdef0123456789abcdef";

    let paket = buat_paket_qr_daftar("https://toko.contoh.id/ata/", tenant_id, code, false)
        .expect("paket QR valid");

    assert!(!paket.teks_cadangan.contains('\n'));
    assert!(paket.teks_cadangan.len() <= 1_024);

    let obj: Value = serde_json::from_str(&paket.teks_cadangan).expect("JSON satu baris valid");
    assert_eq!(obj.get("v").and_then(Value::as_u64), Some(1));
    assert_eq!(
        obj.get("url").and_then(Value::as_str),
        Some("https://toko.contoh.id/ata")
    );
    assert_eq!(
        obj.get("tenant_id").and_then(Value::as_str),
        Some(tenant_id.to_string().as_str())
    );
    assert_eq!(obj.get("code").and_then(Value::as_str), Some(code));

    // Render ulang langsung dari teks_cadangan harus identik byte-per-byte.
    let qr_ulang = render_qr_terminal(&paket.teks_cadangan, false).expect("render QR valid");
    assert_eq!(paket.qr_terminal, qr_ulang);
}

#[test]
fn warna_quiet_zone_terminal_terang_dan_gelap_invert() {
    let isi = r#"{"v":1,"url":"https://toko.contoh.id","tenant_id":"12121212-1212-1212-1212-121212121212","code":"0123456789abcdef0123456789abcdef"}"#;

    let terang = render_qr_terminal(isi, false).expect("render terminal terang valid");
    let gelap = render_qr_terminal(isi, true).expect("render terminal gelap invert valid");

    let baris_awal_terang = terang.lines().next().expect("baris pertama terang ada");
    let baris_awal_gelap = gelap.lines().next().expect("baris pertama gelap ada");

    assert!(!baris_awal_terang.is_empty());
    assert!(!baris_awal_gelap.is_empty());

    // Terminal terang: quiet zone memakai spasi kosong (latar terang terminal).
    assert!(
        baris_awal_terang.chars().all(|c| c == ' '),
        "quiet zone terminal terang wajib spasi kosong, ditemukan: {baris_awal_terang:?}"
    );
    // Terminal gelap (--invert): quiet zone memakai blok penuh putih (foreground terang).
    assert!(
        baris_awal_gelap.chars().all(|c| c == '█'),
        "quiet zone terminal gelap (--invert) wajib blok penuh '█', ditemukan: {baris_awal_gelap:?}"
    );
}

#[test]
fn peringatan_tanpa_server_url_menjelaskan_qr_tidak_dibuat() {
    let teks = PERINGATAN_TANPA_SERVER_URL.to_lowercase();
    assert!(teks.contains("qr"));
    assert!(teks.contains("tidak"));
    assert!(teks.contains("--server-url"));
}

#[test]
fn tolak_kode_daftar_bukan_32_hex() {
    let tenant_id = Uuid::from_bytes([0x12; 16]);
    assert!(buat_paket_qr_daftar("https://toko.contoh.id", tenant_id, "abcd", false).is_err());
    assert!(
        buat_paket_qr_daftar(
            "https://toko.contoh.id",
            tenant_id,
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
            false
        )
        .is_err()
    );
}
