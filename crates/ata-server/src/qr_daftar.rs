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

/// Memvalidasi alamat server pendaftaran (selaras dengan `validasiBaseUrlHttps` di Android,
/// dengan CLI sengaja lebih ketat karena menolak karakter kontrol sebelum `trim()`):
/// - menolak karakter kontrol di mana pun (termasuk di ujung input),
/// - wajib tidak kosong setelah `trim()`,
/// - tidak boleh mengandung spasi,
/// - skema wajib `https` (tidak peka huruf besar/kecil),
/// - host ASCII ketat (label `1..=63` huruf/angka/tanda hubung, tidak boleh diawali/diakhiri `-`,
///   tanpa `_`, tanpa non-ASCII; literal IPv6 `[...]` diizinkan),
/// - tanpa kredensial (`user:pass@`), tanpa *query* (`?`), dan tanpa *fragment* (`#`),
/// - *path* ASCII ketat (hanya karakter `pchar`/`/` dan escape `%XX` hex valid); tanda `/` di akhir dirapikan.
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
    if !nilai.is_ascii() {
        return Err("server_url wajib karakter ASCII saja".to_owned());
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

    let (otoritas, path) = match sisa.find('/') {
        Some(idx) => (&sisa[..idx], &sisa[idx..]),
        None => (sisa, ""),
    };
    if otoritas.contains('@') {
        return Err("server_url tidak boleh memuat kredensial".to_owned());
    }
    let host = pisah_host_dari_otoritas(otoritas)?;
    validasi_host_ketat(host)?;
    validasi_path_ascii(path)?;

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
        return Ok(otoritas
            .split_once(']')
            .map_or(host, |(awal, _)| &otoritas[..=awal.len()]));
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

fn validasi_host_ketat(host: &str) -> Result<(), String> {
    if host.is_empty() {
        return Err("server_url wajib memiliki host".to_owned());
    }
    if let Some(dalam) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if dalam.parse::<std::net::Ipv6Addr>().is_err() {
            return Err("format host IPv6 pada server_url tidak valid".to_owned());
        }
        return Ok(());
    }

    if host.len() > 253 {
        return Err("panjang host pada server_url melebihi batas 253 karakter".to_owned());
    }
    let labels: Vec<&str> = host.split('.').collect();
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return Err("label host pada server_url tidak valid".to_owned());
        }
        let bytes = label.as_bytes();
        let awal = bytes[0];
        let akhir = bytes[bytes.len() - 1];
        if !awal.is_ascii_alphanumeric() || !akhir.is_ascii_alphanumeric() {
            return Err("label host tidak boleh diawali atau diakhiri '-'".to_owned());
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        {
            return Err("label host hanya boleh huruf, angka, dan '-'".to_owned());
        }
    }

    let mirip_ipv4 = host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let label_akhir_angka = labels
        .last()
        .and_then(|l| l.bytes().next())
        .is_some_and(|b| b.is_ascii_digit());
    if (mirip_ipv4 || label_akhir_angka) && host.parse::<std::net::Ipv4Addr>().is_err() {
        return Err("alamat IPv4 pada server_url tidak valid".to_owned());
    }

    Ok(())
}

fn validasi_path_ascii(path: &str) -> Result<(), String> {
    let bytes = path.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            if i + 2 >= bytes.len()
                || !bytes[i + 1].is_ascii_hexdigit()
                || !bytes[i + 2].is_ascii_hexdigit()
            {
                return Err("percent-encoding pada path server_url tidak valid".to_owned());
            }
            i += 3;
            continue;
        }
        let aman = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b':'
                    | b'@'
                    | b'/'
            );
        if !aman {
            return Err("path pada server_url mengandung karakter tidak valid".to_owned());
        }
        i += 1;
    }
    Ok(())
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

/// Memvalidasi URL HTTPS sekaligus memastikan panjang JSON QR akhir `<= MAKS_PANJANG_TEKS_QR`
/// **sebelum** CLI membuka koneksi DB atau membuat kode daftar di database.
pub fn validasi_panjang_teks_qr(server_url: &str, tenant_id: Uuid) -> Result<String, String> {
    let url = validasi_server_url_https(server_url)?;
    let contoh_kode = "00000000000000000000000000000000";
    let payload = PayloadQrDaftar {
        v: 1,
        url: &url,
        tenant_id: tenant_id.to_string(),
        code: contoh_kode,
    };
    let teks = serde_json::to_string(&payload)
        .map_err(|e| format!("gagal menghitung panjang JSON QR pendaftaran: {e}"))?;
    if teks.len() > MAKS_PANJANG_TEKS_QR {
        return Err(format!(
            "ukuran teks QR melebihi batas {MAKS_PANJANG_TEKS_QR} byte"
        ));
    }
    Ok(url)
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
