//! Format JSON satu baris (`1A`), validasi URL HTTPS (`2A`), dan render QR terminal (`4A`)
//! untuk CLI internal `ata-buat-kode-daftar` (`ADR-0029`).
//!
//! Mode warna QR terminal:
//! - Mode bawaan (`invert = false`): **untuk terminal terang** (quiet zone = spasi `' '`,
//!   modul gelap = blok terisi).
//! - Mode `--invert` (`invert = true`): **untuk terminal gelap** (quiet zone = blok penuh
//!   putih `'█'`, modul gelap = spasi `' '`).

use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;
use serde::Serialize;
use uuid::Uuid;

/// Batas ukuran maksimum teks JSON QR pendaftaran.
pub const MAKS_PANJANG_TEKS_QR: usize = 1_024;

/// Peringatan standar saat `ata-buat-kode-daftar` dijalankan tanpa `--server-url`.
pub const PERINGATAN_TANPA_SERVER_URL: &str =
    "PERINGATAN: QR dan qr_text tidak dibuat karena --server-url tidak diisi.";

/// Payload JSON satu baris (`1A`) untuk QR dan cadangan tempel teks pendaftaran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct PayloadQrDaftar<'a> {
    v: u32,
    url: &'a str,
    tenant_id: String,
    code: &'a str,
}

/// Hasil pembuatan teks cadangan dan gambar QR Unicode terminal dari string yang sama persis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaketQrDaftar {
    pub teks_cadangan: String,
    pub qr_terminal: String,
}

/// Memvalidasi alamat server pendaftaran sesuai aturan `validasiBaseUrlHttps` di Android:
/// - wajib tidak kosong setelah `trim()`,
/// - tidak boleh mengandung spasi atau karakter kontrol,
/// - skema wajib `https` (tidak peka huruf besar/kecil),
/// - host wajib tidak kosong,
/// - tanpa kredensial (`user:pass@`), tanpa *query* (`?`), dan tanpa *fragment* (`#`),
/// - *path* diperbolehkan; tanda `/` di akhir dirapikan.
pub fn validasi_server_url_https(raw: &str) -> Result<String, String> {
    if raw.chars().any(char::is_control) {
        return Err("server_url mengandung karakter kontrol".to_owned());
    }
    let nilai = raw.trim();
    if nilai.is_empty() {
        return Err("server_url tidak boleh kosong".to_owned());
    }
    if nilai.chars().any(char::is_whitespace) {
        return Err("server_url mengandung karakter tidak valid".to_owned());
    }

    let (skema, sisa) = nilai
        .split_once("://")
        .ok_or_else(|| "server_url wajib menggunakan https://".to_owned())?;
    if !skema.eq_ignore_ascii_case("https") {
        return Err("server_url wajib menggunakan https://".to_owned());
    }
    if sisa.contains('?') {
        return Err("server_url tidak boleh memuat query".to_owned());
    }
    if sisa.contains('#') {
        return Err("server_url tidak boleh memuat fragment".to_owned());
    }

    let otoritas = sisa.split('/').next().unwrap_or("");
    if otoritas.contains('@') {
        return Err("server_url tidak boleh memuat kredensial".to_owned());
    }
    let host = pisah_host_dari_otoritas(otoritas)?;
    if host.is_empty() {
        return Err("server_url wajib memiliki host".to_owned());
    }

    Ok(nilai.trim_end_matches('/').to_owned())
}

fn pisah_host_dari_otoritas(otoritas: &str) -> Result<&str, String> {
    if otoritas.is_empty() {
        return Err("server_url wajib memiliki host".to_owned());
    }
    if let Some(sisa_ipv6) = otoritas.strip_prefix('[') {
        let (host, setelah) = sisa_ipv6
            .split_once(']')
            .ok_or_else(|| "format host IPv6 pada server_url tidak valid".to_owned())?;
        if let Some(port) = setelah.strip_prefix(':') {
            validasi_port(port)?;
        } else if !setelah.is_empty() {
            return Err("format port pada server_url tidak valid".to_owned());
        }
        return Ok(host);
    }

    if let Some((host, port)) = otoritas.split_once(':') {
        if port.contains(':') {
            return Err("format host/port pada server_url tidak valid".to_owned());
        }
        validasi_port(port)?;
        return Ok(host);
    }

    Ok(otoritas)
}

fn validasi_port(port: &str) -> Result<(), String> {
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err("port pada server_url tidak valid".to_owned());
    }
    let angka: u16 = port
        .parse()
        .map_err(|_| "port pada server_url di luar rentang 1..=65535".to_owned())?;
    if angka == 0 {
        return Err("port pada server_url tidak boleh 0".to_owned());
    }
    Ok(())
}

/// Menyusun teks cadangan JSON satu baris (`1A`) dan QR Unicode terminal dari string yang sama.
pub fn buat_paket_qr_daftar(
    server_url: &str,
    tenant_id: Uuid,
    enrollment_code: &str,
    invert: bool,
) -> Result<PaketQrDaftar, String> {
    let url = validasi_server_url_https(server_url)?;
    let code = enrollment_code.trim();
    if code.len() != 32 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("enrollment_code wajib tepat 32 karakter hex".to_owned());
    }

    let payload = PayloadQrDaftar {
        v: 1,
        url: &url,
        tenant_id: tenant_id.to_string(),
        code,
    };
    let teks_cadangan = serde_json::to_string(&payload)
        .map_err(|e| format!("gagal menyusun JSON QR pendaftaran: {e}"))?;
    if teks_cadangan.len() > MAKS_PANJANG_TEKS_QR {
        return Err(format!(
            "ukuran teks QR melebihi batas {MAKS_PANJANG_TEKS_QR} byte"
        ));
    }

    let qr_terminal = render_qr_terminal(&teks_cadangan, invert)?;
    Ok(PaketQrDaftar {
        teks_cadangan,
        qr_terminal,
    })
}

/// Merender string menjadi QR Unicode terminal (`Dense1x2`) dengan *quiet zone*.
///
/// - `invert = false` (bawaan): untuk **terminal terang** (*quiet zone* = `' '`).
/// - `invert = true` (`--invert`): untuk **terminal gelap** (*quiet zone* = `'█'`).
pub fn render_qr_terminal(isi: &str, invert: bool) -> Result<String, String> {
    let qr = QrCode::new(isi.as_bytes()).map_err(|e| format!("gagal membuat QR code: {e}"))?;
    let (gelap, terang) = if invert {
        // Terminal gelap: warna terang (blok putih '█') menjadi latar/quiet zone.
        (Dense1x2::Light, Dense1x2::Dark)
    } else {
        // Terminal terang: warna terang (spasi ' ') menjadi latar/quiet zone.
        (Dense1x2::Dark, Dense1x2::Light)
    };
    let hasil = qr
        .render::<Dense1x2>()
        .dark_color(gelap)
        .light_color(terang)
        .quiet_zone(true)
        .build();
    Ok(hasil)
}
