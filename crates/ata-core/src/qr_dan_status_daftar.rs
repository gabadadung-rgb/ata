//! Parser QR pendaftaran, status pendaftaran lokal, dan keputusan awal perangkat (PR-2.8).
//!
//! Memakai `serde` dan `serde_json` (versi sama dengan `ata-server`) untuk membaca JSON ke
//! struct agar key ganda otomatis ditolak. Validasi URL HTTPS tetap dilakukan di Kotlin
//! (`KlienSinkronHttps.validasiBaseUrlHttps`) supaya tidak ada salinan aturan URL.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Batas ukuran teks QR pendaftaran dalam byte UTF-8.
pub const MAKS_UKURAN_BYTE_QR: usize = 1_024;
/// Versi format QR pendaftaran yang didukung.
pub const VERSI_QR_DIDUKUNG: i64 = 1;

/// Struct sementara untuk parsing QR pendaftaran agar `serde` menolak key ganda
/// sekaligus mengabaikan field tambahan (termasuk objek/array).
#[derive(Deserialize)]
struct RawQrPayload {
    #[serde(default)]
    v: Option<Value>,
    #[serde(default)]
    url: Option<Value>,
    #[serde(default)]
    tenant_id: Option<Value>,
    #[serde(default)]
    code: Option<Value>,
}

/// Mengurai UUID kanonik (`8-4-4-4-12`) menjadi 16 byte.
///
/// Sama persis dengan `KlienSinkronHttps.parseUuidKeBytes` di Kotlin `main`.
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

const fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Isi terverifikasi dari 1 QR atau 1 baris teks cadangan pendaftaran (`1A`, `ADR-0029`).
///
/// Catatan: `server_url` masih mentah (sudah dicek string tidak kosong) dan wajib divalidasi
/// oleh `KlienSinkronHttps.validasiBaseUrlHttps` di sisi Kotlin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataQrDaftar {
    pub versi: i32,
    pub server_url: String,
    pub tenant_id: String,
    pub tenant_id_bytes: [u8; 16],
    pub enrollment_code: String,
}

/// Mem-parse teks QR pendaftaran (`{"v":1,"url":"...","tenant_id":"...","code":"..."}`).
///
/// Isi mentah dan `code` tidak pernah dimasukkan ke pesan kesalahan.
pub fn parse_qr_daftar(raw: &str) -> Result<DataQrDaftar, String> {
    if raw.chars().any(char::is_control) {
        return Err("Teks pendaftaran mengandung karakter kontrol.".to_owned());
    }
    let bersih = raw.trim();
    if bersih.is_empty() {
        return Err("Teks pendaftaran tidak boleh kosong.".to_owned());
    }
    if bersih.len() > MAKS_UKURAN_BYTE_QR {
        return Err(format!(
            "Teks pendaftaran melebihi batas {MAKS_UKURAN_BYTE_QR} byte."
        ));
    }
    if !bersih.starts_with('{') || !bersih.ends_with('}') {
        return Err("Teks pendaftaran harus berupa objek JSON.".to_owned());
    }
    let obj: RawQrPayload = serde_json::from_str(bersih)
        .map_err(|_| "Format JSON pendaftaran tidak valid.".to_owned())?;

    let versi = match obj.v {
        None | Some(Value::Null) => {
            return Err("Field versi pendaftaran wajib ada.".to_owned());
        }
        Some(Value::Number(n)) => {
            // Hanya bilangan bulat (1.0 ditolak karena is_f64()).
            if n.is_f64() {
                return Err("Field versi pendaftaran harus berupa angka.".to_owned());
            }
            n.as_i64()
                .ok_or_else(|| "Versi format pendaftaran tidak didukung.".to_owned())?
        }
        Some(_) => {
            return Err("Field versi pendaftaran harus berupa angka.".to_owned());
        }
    };
    if versi != VERSI_QR_DIDUKUNG {
        return Err("Versi format pendaftaran tidak didukung.".to_owned());
    }

    let server_url = baca_string_wajib(obj.url.as_ref(), "url")?.to_owned();

    let tenant_id = baca_string_wajib(obj.tenant_id.as_ref(), "tenant_id")?
        .trim()
        .to_ascii_lowercase();
    let tenant_id_bytes = parse_uuid_ke_bytes(&tenant_id)
        .ok_or_else(|| "Field tenant_id bukan UUID valid.".to_owned())?;

    let code = baca_string_wajib(obj.code.as_ref(), "code")?
        .trim()
        .to_ascii_lowercase();
    if code.len() != 32 || !code.bytes().all(|b| hex_digit(b).is_some()) {
        return Err("Field code wajib tepat 32 karakter hex.".to_owned());
    }

    Ok(DataQrDaftar {
        versi: 1,
        server_url,
        tenant_id,
        tenant_id_bytes,
        enrollment_code: code,
    })
}

fn baca_string_wajib<'a>(val: Option<&'a Value>, nama: &str) -> Result<&'a str, String> {
    match val {
        None | Some(Value::Null) => Err(format!("Field '{nama}' pada teks pendaftaran wajib ada.")),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.as_str()),
        Some(_) => Err(format!("Field '{nama}' pada teks pendaftaran tidak valid.")),
    }
}

/// Mode penyimpanan aktif di perangkat (`ata.db` contoh vs `ata_toko.db` terdaftar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeAplikasi {
    BelumDipilih,
    Contoh,
    Toko,
}

impl ModeAplikasi {
    #[must_use]
    pub const fn nilai(self) -> &'static str {
        match self {
            Self::BelumDipilih => "belum_dipilih",
            Self::Contoh => "contoh",
            Self::Toko => "toko",
        }
    }

    #[must_use]
    pub fn dari_teks(raw: Option<&str>) -> Self {
        match raw {
            Some("contoh") => Self::Contoh,
            Some("toko") => Self::Toko,
            _ => Self::BelumDipilih,
        }
    }
}

/// Status tahan-mati-mendadak proses pendaftaran perangkat (`ADR-0029`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusDaftar {
    Belum,
    Mendaftar,
    Terdaftar,
}

impl StatusDaftar {
    #[must_use]
    pub const fn nilai(self) -> &'static str {
        match self {
            Self::Belum => "belum",
            Self::Mendaftar => "mendaftar",
            Self::Terdaftar => "terdaftar",
        }
    }

    #[must_use]
    pub fn dari_teks(raw: Option<&str>) -> Self {
        match raw {
            Some("mendaftar") => Self::Mendaftar,
            Some("terdaftar") => Self::Terdaftar,
            _ => Self::Belum,
        }
    }
}

/// Cuplikan status pendaftaran lokal hasil parsing `ata_enroll_state.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataStatusDaftar {
    pub mode_aktif: ModeAplikasi,
    pub server_url: Option<String>,
    pub status_daftar: StatusDaftar,
    pub file_rusak: bool,
}

#[derive(Deserialize)]
struct RawStatusDaftar {
    #[serde(default)]
    mode_aktif: Option<String>,
    #[serde(default)]
    server_url: Option<String>,
    #[serde(default)]
    status_daftar: Option<String>,
}

#[derive(Serialize)]
struct RawStatusDaftarOut<'a> {
    mode_aktif: &'static str,
    status_daftar: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_url: Option<&'a str>,
}

/// Mem-parse isi file `ata_enroll_state.json` secara *fail-closed*.
#[must_use]
pub fn parse_status_daftar_json(raw: &str) -> DataStatusDaftar {
    let Ok(obj) = serde_json::from_str::<RawStatusDaftar>(raw.trim()) else {
        return DataStatusDaftar {
            mode_aktif: ModeAplikasi::BelumDipilih,
            server_url: None,
            status_daftar: StatusDaftar::Belum,
            file_rusak: true,
        };
    };
    let mode_aktif = ModeAplikasi::dari_teks(obj.mode_aktif.as_deref());
    let server_url = obj.server_url.filter(|s| !s.trim().is_empty());
    let status_daftar = StatusDaftar::dari_teks(obj.status_daftar.as_deref());
    DataStatusDaftar {
        mode_aktif,
        server_url,
        status_daftar,
        file_rusak: false,
    }
}

/// Menyusun isi JSON `ata_enroll_state.json`.
#[must_use]
pub fn format_status_daftar_json(
    mode: ModeAplikasi,
    status: StatusDaftar,
    server_url: Option<&str>,
) -> String {
    let out = RawStatusDaftarOut {
        mode_aktif: mode.nilai(),
        status_daftar: status.nilai(),
        server_url,
    };
    serde_json::to_string(&out).unwrap_or_else(|_| {
        format!(
            "{{\"mode_aktif\":\"{}\",\"status_daftar\":\"{}\"}}",
            mode.nilai(),
            status.nilai()
        )
    })
}

/// Keputusan alur awal saat aplikasi dibuka.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeputusanAwalPendaftaran {
    TampilkanDaftar,
    PulihkanMintaKodeBaru,
    SiapkanDataToko,
    SiapMasuk,
    SiapMasukSinkronBerhenti,
    ErrorStatusAtauUrlHilang,
}

/// Rencana tindakan pemulihan saat aplikasi dibuka.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RencanaSaatDibuka {
    pub keputusan_jika_sukses: KeputusanAwalPendaftaran,
    pub keputusan_jika_gagal_efek: KeputusanAwalPendaftaran,
    pub perlu_simpan_terdaftar: bool,
    pub perlu_pasang_klien: bool,
}

/// Menghitung rencana tindakan saat aplikasi dibuka berdasarkan status lokal dan DB.
///
/// Sama persis dengan logika `PengaturDaftarPerangkat.evaluasiSaatDibuka` di Kotlin `main`.
#[must_use]
pub fn rencana_saat_dibuka(
    device_registered: bool,
    initial_sync_done: bool,
    file_rusak: bool,
    server_url_kosong: bool,
    status_daftar: StatusDaftar,
) -> RencanaSaatDibuka {
    if device_registered {
        let keputusan_rusak = if initial_sync_done {
            KeputusanAwalPendaftaran::SiapMasukSinkronBerhenti
        } else {
            KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang
        };
        if file_rusak || server_url_kosong {
            return RencanaSaatDibuka {
                keputusan_jika_sukses: keputusan_rusak,
                keputusan_jika_gagal_efek: keputusan_rusak,
                perlu_simpan_terdaftar: false,
                perlu_pasang_klien: false,
            };
        }
        let keputusan_ok = if initial_sync_done {
            KeputusanAwalPendaftaran::SiapMasuk
        } else {
            KeputusanAwalPendaftaran::SiapkanDataToko
        };
        return RencanaSaatDibuka {
            keputusan_jika_sukses: keputusan_ok,
            keputusan_jika_gagal_efek: keputusan_rusak,
            perlu_simpan_terdaftar: status_daftar != StatusDaftar::Terdaftar,
            perlu_pasang_klien: true,
        };
    }

    let keputusan = if file_rusak {
        KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang
    } else {
        match status_daftar {
            StatusDaftar::Belum => KeputusanAwalPendaftaran::TampilkanDaftar,
            StatusDaftar::Mendaftar | StatusDaftar::Terdaftar => {
                KeputusanAwalPendaftaran::PulihkanMintaKodeBaru
            }
        }
    };
    RencanaSaatDibuka {
        keputusan_jika_sukses: keputusan,
        keputusan_jika_gagal_efek: keputusan,
        perlu_simpan_terdaftar: false,
        perlu_pasang_klien: false,
    }
}

/// Pesan peringatan aman saat pendaftaran sudah tersimpan di DB tetapi langkah lanjutan gagal.
#[must_use]
pub const fn pesan_hasil_daftar_peringatan(
    status_tersimpan: bool,
    klien_terpasang: bool,
) -> &'static str {
    if !status_tersimpan && !klien_terpasang {
        "HP sudah terdaftar, tetapi status dan koneksi kirim data gagal disiapkan. Jangan minta kode baru; buka ulang aplikasi."
    } else if !status_tersimpan {
        "HP sudah terdaftar, tetapi gagal menyimpan status di HP. Jangan minta kode baru; periksa ruang penyimpanan lalu buka ulang aplikasi."
    } else {
        "HP sudah terdaftar, tetapi koneksi kirim data gagal dipasang. Jangan minta kode baru; buka ulang aplikasi."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TENANT_VALID: &str = "01940000-0000-7000-8000-000000000001";
    const CODE_VALID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn parse_qr_persis_format_keluaran_server() {
        // Format tepat yang dihasilkan PayloadQrDaftar di crates/ata-server/src/qr_daftar.rs.
        let raw_server = format!(
            r#"{{"v":1,"url":"https://toko.contoh.id:8443/ata","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
        );
        let hasil = parse_qr_daftar(&raw_server).unwrap();
        assert_eq!(hasil.versi, 1);
        assert_eq!(hasil.server_url, "https://toko.contoh.id:8443/ata");
        assert_eq!(hasil.tenant_id, TENANT_VALID);
        assert_eq!(hasil.tenant_id_bytes.len(), 16);
        assert_eq!(hasil.enrollment_code, CODE_VALID);
    }

    #[test]
    fn parse_qr_menolak_format_rusak_tanpa_membocorkan_kode() {
        let panjang = "a".repeat(1_025);
        let z32 = "z".repeat(32);
        let kasus = vec![
            String::new(),
            "   ".to_owned(),
            "{rusak".to_owned(),
            "[]".to_owned(),
            format!(
                r#"{{"v":2,"url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
            ),
            format!(
                r#"{{"v":1,"url":"https://toko.id","tenant_id":"bukan-uuid","code":"{CODE_VALID}"}}"#
            ),
            format!(
                r#"{{"v":1,"url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"abcd"}}"#
            ),
            format!(
                r#"{{"v":1,"url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"{z32}"}}"#
            ),
            format!(r#"{{"v":1,"url":"https://toko.id","tenant_id":"{TENANT_VALID}"}}"#),
            format!(
                "{{\"v\":1,\"url\":\"https://toko.id\",\"tenant_id\":\"{TENANT_VALID}\",\"code\":\"{CODE_VALID}\"}}\n"
            ),
            format!(
                r#"{{"v":1,"url":"https://toko.id/{panjang}","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
            ),
        ];

        for input in kasus {
            let err = parse_qr_daftar(&input).expect_err("input rusak wajib ditolak");
            assert!(
                !err.contains(CODE_VALID),
                "pesan error tidak boleh membocorkan kode daftar: {err}"
            );
        }
    }

    #[test]
    fn parse_qr_kasus_tepi_serde_json_dan_tipe_versi() {
        // 1) Escape "\/" dan "\uXXXX" di nilai.
        let esc = format!(
            r#"{{"v":1,"url":"https:\/\/toko.contoh.id\/at\u0061","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
        );
        let ok_esc = parse_qr_daftar(&esc).expect("escape valid wajib diterima");
        assert_eq!(ok_esc.server_url, "https://toko.contoh.id/ata");

        // 2) Field tambahan (termasuk objek dan array) diabaikan.
        let extra = format!(
            r#"{{"v":1,"url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}","extra_obj":{{"a":1,"b":"x"}},"extra_arr":[1,2,{{"c":true}}]}}"#
        );
        let ok_extra = parse_qr_daftar(&extra).expect("field tambahan wajib diterima");
        assert_eq!(ok_extra.server_url, "https://toko.id");

        // 3) Key ganda wajib ditolak oleh deserialisasi struct serde.
        let dup = format!(
            r#"{{"v":1,"v":1,"url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
        );
        let err_dup = parse_qr_daftar(&dup).expect_err("key ganda wajib ditolak");
        assert!(!err_dup.contains(CODE_VALID));

        // 4) Spasi antar token diterima (selama bukan karakter kontrol).
        let spasi = format!(
            r#"  {{ "v" : 1 , "url" : "https://toko.id" , "tenant_id" : "{TENANT_VALID}" , "code" : "{CODE_VALID}" }}  "#
        );
        assert_eq!(
            parse_qr_daftar(&spasi).unwrap().server_url,
            "https://toko.id"
        );

        // 5) Teks sisa setelah "}" ditolak.
        let sisa = format!(
            r#"{{"v":1,"url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}} sisa"#
        );
        let err_sisa = parse_qr_daftar(&sisa).expect_err("teks sisa setelah '}' wajib ditolak");
        assert!(!err_sisa.contains(CODE_VALID));

        // 6) Tanda kutip tunggal ditolak.
        let sq = format!(
            "{{'v':1,'url':'https://toko.id','tenant_id':'{TENANT_VALID}','code':'{CODE_VALID}'}}"
        );
        let err_sq = parse_qr_daftar(&sq).expect_err("kutip tunggal wajib ditolak");
        assert!(!err_sq.contains(CODE_VALID));

        // 7) "v" bernilai 1.0 atau "1" ditolak.
        let v_float = format!(
            r#"{{"v":1.0,"url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
        );
        assert_eq!(
            parse_qr_daftar(&v_float).unwrap_err(),
            "Field versi pendaftaran harus berupa angka."
        );

        let v_str = format!(
            r#"{{"v":"1","url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
        );
        assert_eq!(
            parse_qr_daftar(&v_str).unwrap_err(),
            "Field versi pendaftaran harus berupa angka."
        );
    }

    #[test]
    fn status_daftar_json_round_trip_dan_rusak() {
        let json = format_status_daftar_json(
            ModeAplikasi::Toko,
            StatusDaftar::Terdaftar,
            Some("https://toko.id"),
        );
        let st = parse_status_daftar_json(&json);
        assert!(!st.file_rusak);
        assert_eq!(st.mode_aktif, ModeAplikasi::Toko);
        assert_eq!(st.status_daftar, StatusDaftar::Terdaftar);
        assert_eq!(st.server_url.as_deref(), Some("https://toko.id"));

        let tanpa_url = format_status_daftar_json(ModeAplikasi::Contoh, StatusDaftar::Belum, None);
        let st2 = parse_status_daftar_json(&tanpa_url);
        assert!(!st2.file_rusak);
        assert_eq!(st2.mode_aktif, ModeAplikasi::Contoh);
        assert_eq!(st2.status_daftar, StatusDaftar::Belum);
        assert_eq!(st2.server_url, None);

        let rusak = parse_status_daftar_json("{rusak");
        assert!(rusak.file_rusak);
        assert_eq!(rusak.mode_aktif, ModeAplikasi::BelumDipilih);
        assert_eq!(rusak.status_daftar, StatusDaftar::Belum);
        assert_eq!(rusak.server_url, None);
    }

    #[test]
    fn rencana_saat_dibuka_semua_jalur_utama() {
        let r = rencana_saat_dibuka(true, true, true, false, StatusDaftar::Terdaftar);
        assert_eq!(
            r.keputusan_jika_sukses,
            KeputusanAwalPendaftaran::SiapMasukSinkronBerhenti
        );
        assert!(!r.perlu_pasang_klien);

        let r = rencana_saat_dibuka(true, false, false, true, StatusDaftar::Terdaftar);
        assert_eq!(
            r.keputusan_jika_sukses,
            KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang
        );
        assert!(!r.perlu_pasang_klien);

        let r = rencana_saat_dibuka(true, false, false, false, StatusDaftar::Mendaftar);
        assert_eq!(
            r.keputusan_jika_sukses,
            KeputusanAwalPendaftaran::SiapkanDataToko
        );
        assert_eq!(
            r.keputusan_jika_gagal_efek,
            KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang
        );
        assert!(r.perlu_simpan_terdaftar);
        assert!(r.perlu_pasang_klien);

        let r = rencana_saat_dibuka(true, true, false, false, StatusDaftar::Terdaftar);
        assert_eq!(r.keputusan_jika_sukses, KeputusanAwalPendaftaran::SiapMasuk);
        assert_eq!(
            r.keputusan_jika_gagal_efek,
            KeputusanAwalPendaftaran::SiapMasukSinkronBerhenti
        );
        assert!(!r.perlu_simpan_terdaftar);
        assert!(r.perlu_pasang_klien);

        assert_eq!(
            rencana_saat_dibuka(false, false, true, true, StatusDaftar::Belum)
                .keputusan_jika_sukses,
            KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang
        );
        assert_eq!(
            rencana_saat_dibuka(false, false, false, true, StatusDaftar::Belum)
                .keputusan_jika_sukses,
            KeputusanAwalPendaftaran::TampilkanDaftar
        );
        assert_eq!(
            rencana_saat_dibuka(false, false, false, true, StatusDaftar::Mendaftar)
                .keputusan_jika_sukses,
            KeputusanAwalPendaftaran::PulihkanMintaKodeBaru
        );
        assert_eq!(
            rencana_saat_dibuka(false, false, false, true, StatusDaftar::Terdaftar)
                .keputusan_jika_sukses,
            KeputusanAwalPendaftaran::PulihkanMintaKodeBaru
        );
    }

    #[test]
    fn pesan_hasil_daftar_peringatan_tiga_kombinasi() {
        assert_eq!(
            pesan_hasil_daftar_peringatan(false, false),
            "HP sudah terdaftar, tetapi status dan koneksi kirim data gagal disiapkan. Jangan minta kode baru; buka ulang aplikasi."
        );
        assert_eq!(
            pesan_hasil_daftar_peringatan(false, true),
            "HP sudah terdaftar, tetapi gagal menyimpan status di HP. Jangan minta kode baru; periksa ruang penyimpanan lalu buka ulang aplikasi."
        );
        assert_eq!(
            pesan_hasil_daftar_peringatan(true, false),
            "HP sudah terdaftar, tetapi koneksi kirim data gagal dipasang. Jangan minta kode baru; buka ulang aplikasi."
        );
    }

    #[test]
    fn rencana_saat_dibuka_empat_puluh_delapan_kombinasi() {
        let mut jumlah = 0usize;
        for device_registered in [false, true] {
            for initial_sync_done in [false, true] {
                for file_rusak in [false, true] {
                    for server_url_kosong in [false, true] {
                        for status_daftar in [
                            StatusDaftar::Belum,
                            StatusDaftar::Mendaftar,
                            StatusDaftar::Terdaftar,
                        ] {
                            jumlah += 1;
                            let aktual = rencana_saat_dibuka(
                                device_registered,
                                initial_sync_done,
                                file_rusak,
                                server_url_kosong,
                                status_daftar,
                            );

                            // Nilai harapan diambil langsung dari PengaturDaftarPerangkat.evaluasiSaatDibuka di Kotlin main.
                            let diharapkan = if device_registered {
                                let keputusan_rusak = if initial_sync_done {
                                    KeputusanAwalPendaftaran::SiapMasukSinkronBerhenti
                                } else {
                                    KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang
                                };
                                if file_rusak || server_url_kosong {
                                    RencanaSaatDibuka {
                                        keputusan_jika_sukses: keputusan_rusak,
                                        keputusan_jika_gagal_efek: keputusan_rusak,
                                        perlu_simpan_terdaftar: false,
                                        perlu_pasang_klien: false,
                                    }
                                } else {
                                    let keputusan_ok = if initial_sync_done {
                                        KeputusanAwalPendaftaran::SiapMasuk
                                    } else {
                                        KeputusanAwalPendaftaran::SiapkanDataToko
                                    };
                                    RencanaSaatDibuka {
                                        keputusan_jika_sukses: keputusan_ok,
                                        keputusan_jika_gagal_efek: keputusan_rusak,
                                        perlu_simpan_terdaftar: status_daftar
                                            != StatusDaftar::Terdaftar,
                                        perlu_pasang_klien: true,
                                    }
                                }
                            } else if file_rusak {
                                RencanaSaatDibuka {
                                    keputusan_jika_sukses:
                                        KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang,
                                    keputusan_jika_gagal_efek:
                                        KeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang,
                                    perlu_simpan_terdaftar: false,
                                    perlu_pasang_klien: false,
                                }
                            } else {
                                let k = match status_daftar {
                                    StatusDaftar::Belum => {
                                        KeputusanAwalPendaftaran::TampilkanDaftar
                                    }
                                    StatusDaftar::Mendaftar | StatusDaftar::Terdaftar => {
                                        KeputusanAwalPendaftaran::PulihkanMintaKodeBaru
                                    }
                                };
                                RencanaSaatDibuka {
                                    keputusan_jika_sukses: k,
                                    keputusan_jika_gagal_efek: k,
                                    perlu_simpan_terdaftar: false,
                                    perlu_pasang_klien: false,
                                }
                            };

                            assert_eq!(
                                aktual, diharapkan,
                                "mismatch pada dev={device_registered}, sync={initial_sync_done}, rusak={file_rusak}, url_kosong={server_url_kosong}, status={status_daftar:?}"
                            );
                        }
                    }
                }
            }
        }
        assert_eq!(jumlah, 48);
    }
}
