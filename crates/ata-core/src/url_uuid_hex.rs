//! Aturan validasi URL dasar HTTPS, UUID, dan hex untuk `KlienSinkronHttps` (PR-2.9a).
//!
//! Dipindahkan dari `android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt` agar
//! hanya ada satu sumber aturan di `ata-core` (termasuk menyelesaikan `BUG-0069`).
//! Penyatuan validator URL milik server (`crates/ata-server/src/qr_daftar.rs`) tetap
//! dicatat terpisah pada `BUG-0068`.

/// Karakter hex huruf kecil untuk format UUID dan encoding byte.
const KARAKTER_HEX: [u8; 16] = *b"0123456789abcdef";

const fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Memvalidasi dan menormalkan URL dasar HTTPS (menghapus `/` di akhir).
///
/// Perilaku dan pesan kesalahan disamakan dengan `KlienSinkronHttps.validasiBaseUrlHttps`
/// di Kotlin `main`.
pub fn validasi_base_url_https(raw: &str) -> Result<String, &'static str> {
    let nilai = raw.trim();
    if nilai.is_empty() {
        return Err("baseUrl tidak boleh kosong");
    }
    if nilai.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("baseUrl mengandung karakter tidak valid");
    }
    if !nilai.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return Err("baseUrl wajib karakter ASCII saja");
    }
    let Some(pos_skema) = nilai.find("://") else {
        return Err("baseUrl wajib menggunakan https://");
    };
    let skema = &nilai[..pos_skema];
    if !skema.eq_ignore_ascii_case("https") {
        return Err("baseUrl wajib menggunakan https://");
    }

    let sisa = &nilai[pos_skema + 3..];
    let (sisa_tanpa_frag, frag_opt) = match sisa.find('#') {
        Some(idx) => (&sisa[..idx], Some(&sisa[idx + 1..])),
        None => (sisa, None),
    };
    let (sisa_tanpa_query, query_opt) = match sisa_tanpa_frag.find('?') {
        Some(idx) => (&sisa_tanpa_frag[..idx], Some(&sisa_tanpa_frag[idx + 1..])),
        None => (sisa_tanpa_frag, None),
    };
    let (raw_authority, raw_path) = match sisa_tanpa_query.find('/') {
        Some(idx) => (&sisa_tanpa_query[..idx], &sisa_tanpa_query[idx..]),
        None => (sisa_tanpa_query, ""),
    };

    if raw_authority.is_empty() {
        return Err("baseUrl wajib memiliki host");
    }
    if raw_authority.contains('@') {
        return Err("baseUrl tidak boleh memuat kredensial");
    }

    // Pisahkan host dan port dari authority.
    let host = if let Some(after_open) = raw_authority.strip_prefix('[') {
        let Some(tutup) = after_open.find(']') else {
            return Err("format host IPv6 pada baseUrl tidak valid");
        };
        let dalam = &after_open[..tutup];
        if !adalah_ipv6_sah(dalam) {
            return Err("format host IPv6 pada baseUrl tidak valid");
        }
        &raw_authority[..=tutup + 1]
    } else {
        let h = match raw_authority.find(':') {
            Some(idx) => &raw_authority[..idx],
            None => raw_authority,
        };
        if h.is_empty() {
            return Err("baseUrl wajib memiliki host");
        }
        if !h.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
            return Err("host wajib karakter ASCII saja");
        }
        if h.len() > 253 {
            return Err("panjang host melebihi 253 karakter");
        }
        let labels: Vec<&str> = h.split('.').collect();
        for label in &labels {
            if label.is_empty() || label.len() > 63 {
                return Err("label host tidak valid");
            }
            let lb = label.as_bytes();
            let awal = lb[0];
            let akhir = lb[lb.len() - 1];
            if !awal.is_ascii_alphanumeric() || !akhir.is_ascii_alphanumeric() {
                return Err("label host tidak boleh diawali atau diakhiri '-'");
            }
            if !lb.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-') {
                return Err("label host hanya boleh huruf, angka, dan '-'");
            }
        }
        let mirip_ipv4 = h.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        let label_akhir_angka = labels
            .last()
            .and_then(|l| l.as_bytes().first())
            .is_some_and(u8::is_ascii_digit);
        if (mirip_ipv4 || label_akhir_angka) && !adalah_ipv4_sah(h) {
            return Err("alamat IPv4 pada baseUrl tidak valid");
        }
        h
    };
    let _ = host;

    validasi_port_dari_authority(raw_authority)?;

    if query_opt.is_some() {
        return Err("baseUrl tidak boleh memuat query");
    }
    if frag_opt.is_some() {
        return Err("baseUrl tidak boleh memuat fragment");
    }

    let path_bytes = raw_path.as_bytes();
    let mut i = 0;
    while i < path_bytes.len() {
        let b = path_bytes[i];
        if b == b'%' {
            if i + 2 >= path_bytes.len()
                || hex_digit(path_bytes[i + 1]).is_none()
                || hex_digit(path_bytes[i + 2]).is_none()
            {
                return Err("percent-encoding pada path baseUrl tidak valid");
            }
            i += 3;
        } else {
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
                return Err("path pada baseUrl mengandung karakter tidak valid");
            }
            i += 1;
        }
    }

    Ok(nilai.trim_end_matches('/').to_owned())
}

fn validasi_port_dari_authority(raw_authority: &str) -> Result<(), &'static str> {
    if let Some(after_open) = raw_authority.strip_prefix('[') {
        let Some(tutup) = after_open.find(']') else {
            return Err("format host IPv6 pada baseUrl tidak valid");
        };
        if tutup == 0 {
            return Err("format host IPv6 pada baseUrl tidak valid");
        }
        let sisa = &after_open[tutup + 1..];
        if sisa.is_empty() {
            return Ok(());
        }
        let Some(port_str) = sisa.strip_prefix(':') else {
            return Err("format port pada baseUrl tidak valid");
        };
        return validasi_teks_port(port_str);
    }
    let Some(titik_dua) = raw_authority.find(':') else {
        return Ok(());
    };
    if raw_authority[titik_dua + 1..].contains(':') {
        return Err("format host/port pada baseUrl tidak valid");
    }
    let port_str = &raw_authority[titik_dua + 1..];
    validasi_teks_port(port_str)
}

fn validasi_teks_port(port_str: &str) -> Result<(), &'static str> {
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err("port pada baseUrl tidak valid");
    }
    let Ok(port) = port_str.parse::<i32>() else {
        return Err("port pada baseUrl wajib di rentang 1..65535");
    };
    if !(1..=65_535).contains(&port) {
        return Err("port pada baseUrl wajib di rentang 1..65535");
    }
    Ok(())
}

/// Memeriksa alamat IPv4 ketat (tanpa nol di depan pada tiap oktet).
#[must_use]
pub fn adalah_ipv4_sah(host: &str) -> bool {
    let bagian: Vec<&str> = host.split('.').collect();
    if bagian.len() != 4 {
        return false;
    }
    for oktet in bagian {
        if oktet.is_empty() || oktet.len() > 3 {
            return false;
        }
        if !oktet.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        if oktet.len() > 1 && oktet.starts_with('0') {
            return false;
        }
        let Ok(angka) = oktet.parse::<u16>() else {
            return false;
        };
        if angka > 255 {
            return false;
        }
    }
    true
}

/// Memeriksa alamat IPv6 ketat (tanpa *zone ID* `%`, mendukung kompresi `::` dan akhiran IPv4).
#[must_use]
pub fn adalah_ipv6_sah(alamat: &str) -> bool {
    if alamat.is_empty() || alamat.contains('%') {
        return false;
    }
    let indeks_ganda = alamat.find("::");
    let punya_kompresi = indeks_ganda.is_some();
    if let Some(idx) = indeks_ganda
        && alamat[idx + 2..].contains("::")
    {
        return false;
    }
    let (bagian_kiri, bagian_kanan) = match indeks_ganda {
        Some(idx) => (&alamat[..idx], &alamat[idx + 2..]),
        None => (alamat, ""),
    };
    let grup_kiri: Vec<&str> = if bagian_kiri.is_empty() {
        Vec::new()
    } else {
        bagian_kiri.split(':').collect()
    };
    let grup_kanan: Vec<&str> = if bagian_kanan.is_empty() {
        Vec::new()
    } else {
        bagian_kanan.split(':').collect()
    };

    if grup_kiri.iter().any(|g| g.is_empty()) || grup_kanan.iter().any(|g| g.is_empty()) {
        return false;
    }

    let Some(jumlah_kiri) = hitung_dan_validasi_grup_ipv6(&grup_kiri, !punya_kompresi) else {
        return false;
    };
    let Some(jumlah_kanan) = hitung_dan_validasi_grup_ipv6(&grup_kanan, true) else {
        return false;
    };
    let total = jumlah_kiri + jumlah_kanan;
    if punya_kompresi {
        total < 8
    } else {
        total == 8
    }
}

fn hitung_dan_validasi_grup_ipv6(grup: &[&str], boleh_ipv4_akhir: bool) -> Option<usize> {
    let mut jumlah = 0usize;
    for (i, g) in grup.iter().enumerate() {
        if g.contains('.') {
            if !boleh_ipv4_akhir || i + 1 != grup.len() || !adalah_ipv4_sah(g) {
                return None;
            }
            jumlah += 2;
        } else {
            if g.is_empty() || g.len() > 4 {
                return None;
            }
            if !g.bytes().all(|b| hex_digit(b).is_some()) {
                return None;
            }
            jumlah += 1;
        }
    }
    Some(jumlah)
}

/// Memformat 16 byte menjadi UUID huruf kecil kanonik (`8-4-4-4-12`).
#[must_use]
pub fn format_uuid_dari_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.len() != 16 {
        return None;
    }
    let mut out = String::with_capacity(36);
    for (i, &v) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push(KARAKTER_HEX[(v >> 4) as usize] as char);
        out.push(KARAKTER_HEX[(v & 0x0F) as usize] as char);
    }
    Some(out)
}

/// Mengurai UUID kanonik (`8-4-4-4-12`) menjadi 16 byte.
///
/// Satu-satunya sumber di `ata-core` (menyelesaikan `BUG-0069`).
#[must_use]
pub fn parse_uuid_ke_bytes(raw: &str) -> Option<[u8; 16]> {
    let bersih = raw.trim().to_ascii_lowercase();
    if bersih.len() != 36 {
        return None;
    }
    let bytes = bersih.as_bytes();
    if bytes[8] != b'-' || bytes[13] != b'-' || bytes[18] != b'-' || bytes[23] != b'-' {
        return None;
    }
    let hex: String = bersih.chars().filter(|&c| c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut hasil = [0u8; 16];
    let hb = hex.as_bytes();
    for (i, slot) in hasil.iter_mut().enumerate() {
        let hi = hex_digit(hb[i * 2])?;
        let lo = hex_digit(hb[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(hasil)
}

/// Mengubah slice byte menjadi string hex huruf kecil.
#[must_use]
pub fn ke_hex_kecil(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &v in bytes {
        out.push(KARAKTER_HEX[(v >> 4) as usize] as char);
        out.push(KARAKTER_HEX[(v & 0x0F) as usize] as char);
    }
    out
}

/// Mengurai tepat 64 karakter hex menjadi array 32 byte.
#[must_use]
pub fn parse_hex_32_bytes(raw: &str) -> Option<[u8; 32]> {
    let bersih = raw.trim().to_ascii_lowercase();
    if bersih.len() != 64 {
        return None;
    }
    let hb = bersih.as_bytes();
    let mut hasil = [0u8; 32];
    for (i, slot) in hasil.iter_mut().enumerate() {
        let hi = hex_digit(hb[i * 2])?;
        let lo = hex_digit(hb[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(hasil)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validasi_base_url_https_seluruh_kasus_klien_sinkron_https_test() {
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
            "https://toko.id:",
            "https://[::1]:",
            "https://toko.contoh.id:0",
            "https://toko.contoh.id:65536",
            "https://toko.contoh.id:99999",
            "https://toko.contoh.id:abc",
            "https://example.com/a b",
            "https://01.02.03.04",
            "https://[::ffff:192.168.01.1]",
            "https://[fe80::1%25eth0]",
        ];
        for url in tidak_valid {
            assert!(
                validasi_base_url_https(url).is_err(),
                "URL wajib ditolak: '{url}'"
            );
        }

        let valid = [
            ("https://192.168.1.10", "https://192.168.1.10"),
            ("https://[::1]", "https://[::1]"),
            (
                "https://[::ffff:192.168.1.1]",
                "https://[::ffff:192.168.1.1]",
            ),
            ("https://toko.contoh.id:443", "https://toko.contoh.id:443"),
            (
                "https://toko.contoh.id:8443/ata/",
                "https://toko.contoh.id:8443/ata",
            ),
            (
                "https://toko.contoh.id:8443/ata",
                "https://toko.contoh.id:8443/ata",
            ),
            ("HTTPS://TOKO.ID/", "HTTPS://TOKO.ID"),
        ];
        for (input, diharapkan) in valid {
            assert_eq!(validasi_base_url_https(input).unwrap(), diharapkan);
        }
    }

    #[test]
    fn uuid_dan_hex_round_trip_dan_kasus_rusak() {
        let bytes = [
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
            0x0f, 0x10,
        ];
        let uuid_str = format_uuid_dari_bytes(&bytes).unwrap();
        assert_eq!(uuid_str, "01020304-0506-0708-090a-0b0c0d0e0f10");
        assert_eq!(parse_uuid_ke_bytes(&uuid_str), Some(bytes));
        assert_eq!(
            parse_uuid_ke_bytes("  01020304-0506-0708-090A-0B0C0D0E0F10  "),
            Some(bytes)
        );
        assert_eq!(format_uuid_dari_bytes(&[0u8; 15]), None);
        assert_eq!(parse_uuid_ke_bytes("bukan-uuid"), None);

        let key = [0xABu8; 32];
        let hex = ke_hex_kecil(&key);
        assert_eq!(hex.len(), 64);
        assert_eq!(parse_hex_32_bytes(&hex), Some(key));
        assert_eq!(parse_hex_32_bytes(&hex.to_ascii_uppercase()), Some(key));
        assert_eq!(parse_hex_32_bytes("abcd"), None);
        assert_eq!(parse_hex_32_bytes(&"z".repeat(64)), None);
    }
}
