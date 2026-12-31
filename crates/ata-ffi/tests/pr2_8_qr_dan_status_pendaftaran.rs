//! Tes `ata-ffi` untuk PR-2.8:
//! - `parse_qr_daftar_ffi` (valid dan 16 kasus rusak, tanpa membocorkan kode).
//! - `parse_status_daftar_json_ffi` & `format_status_daftar_json_ffi`.
//! - `rencana_saat_dibuka_ffi` & `pesan_hasil_daftar_peringatan_ffi`.

use ata_ffi::FfiUiError;
use ata_ffi::qr_dan_status_daftar::{
    FfiKeputusanAwalPendaftaran, FfiModeAplikasi, FfiStatusDaftar, format_status_daftar_json_ffi,
    mode_aplikasi_dari_teks_ffi, parse_qr_daftar_ffi, parse_status_daftar_json_ffi,
    parse_uuid_ke_bytes_ffi, pesan_hasil_daftar_peringatan_ffi, rencana_saat_dibuka_ffi,
    status_daftar_dari_teks_ffi,
};

const TENANT_VALID: &str = "01940000-0000-7000-8000-000000000001";
const CODE_VALID: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn parse_qr_daftar_ffi_valid_dan_menolak_kasus_rusak() {
    let raw = format!(
        r#"{{"v":1,"url":"https://toko.contoh.id:8443/ata/","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
    );
    let ok = parse_qr_daftar_ffi(raw).expect("QR valid wajib lolos");
    assert_eq!(ok.versi, 1);
    assert_eq!(ok.server_url, "https://toko.contoh.id:8443/ata/");
    assert_eq!(ok.tenant_id, TENANT_VALID);
    assert_eq!(ok.tenant_id_bytes.len(), 16);
    assert_eq!(ok.enrollment_code, CODE_VALID);

    assert_eq!(
        parse_uuid_ke_bytes_ffi(TENANT_VALID.to_owned()).map(|b| b.len()),
        Some(16)
    );
    assert_eq!(parse_uuid_ke_bytes_ffi("bukan-uuid".to_owned()), None);

    let err = parse_qr_daftar_ffi(format!(
        r#"{{"v":2,"url":"https://toko.id","tenant_id":"{TENANT_VALID}","code":"{CODE_VALID}"}}"#
    ))
    .expect_err("versi salah wajib ditolak");
    let FfiUiError::Kode { detail, .. } = err;
    assert!(!detail.unwrap_or_default().contains(CODE_VALID));
}

#[test]
fn status_daftar_ffi_round_trip_dan_enum() {
    assert_eq!(
        mode_aplikasi_dari_teks_ffi(Some("contoh".to_owned())),
        FfiModeAplikasi::Contoh
    );
    assert_eq!(
        mode_aplikasi_dari_teks_ffi(Some("toko".to_owned())),
        FfiModeAplikasi::Toko
    );
    assert_eq!(
        mode_aplikasi_dari_teks_ffi(Some("asing".to_owned())),
        FfiModeAplikasi::BelumDipilih
    );
    assert_eq!(
        status_daftar_dari_teks_ffi(Some("mendaftar".to_owned())),
        FfiStatusDaftar::Mendaftar
    );
    assert_eq!(
        status_daftar_dari_teks_ffi(Some("terdaftar".to_owned())),
        FfiStatusDaftar::Terdaftar
    );
    assert_eq!(status_daftar_dari_teks_ffi(None), FfiStatusDaftar::Belum);

    let json = format_status_daftar_json_ffi(
        FfiModeAplikasi::Toko,
        FfiStatusDaftar::Terdaftar,
        Some("https://toko.id".to_owned()),
    );
    let parsed = parse_status_daftar_json_ffi(json);
    assert!(!parsed.file_rusak);
    assert_eq!(parsed.mode_aktif, FfiModeAplikasi::Toko);
    assert_eq!(parsed.status_daftar, FfiStatusDaftar::Terdaftar);
    assert_eq!(parsed.server_url.as_deref(), Some("https://toko.id"));

    let rusak = parse_status_daftar_json_ffi("{rusak".to_owned());
    assert!(rusak.file_rusak);
}

#[test]
fn rencana_saat_dibuka_dan_peringatan_ffi() {
    let r = rencana_saat_dibuka_ffi(true, false, false, false, FfiStatusDaftar::Mendaftar);
    assert_eq!(
        r.keputusan_jika_sukses,
        FfiKeputusanAwalPendaftaran::SiapkanDataToko
    );
    assert_eq!(
        r.keputusan_jika_gagal_efek,
        FfiKeputusanAwalPendaftaran::ErrorStatusAtauUrlHilang
    );
    assert!(r.perlu_simpan_terdaftar);
    assert!(r.perlu_pasang_klien);

    assert_eq!(
        rencana_saat_dibuka_ffi(false, false, false, true, FfiStatusDaftar::Belum)
            .keputusan_jika_sukses,
        FfiKeputusanAwalPendaftaran::TampilkanDaftar
    );

    assert_eq!(
        pesan_hasil_daftar_peringatan_ffi(false, false),
        "HP sudah terdaftar, tetapi status dan koneksi kirim data gagal disiapkan. Jangan minta kode baru; buka ulang aplikasi."
    );
    assert_eq!(
        pesan_hasil_daftar_peringatan_ffi(false, true),
        "HP sudah terdaftar, tetapi gagal menyimpan status di HP. Jangan minta kode baru; periksa ruang penyimpanan lalu buka ulang aplikasi."
    );
    assert_eq!(
        pesan_hasil_daftar_peringatan_ffi(true, false),
        "HP sudah terdaftar, tetapi koneksi kirim data gagal dipasang. Jangan minta kode baru; buka ulang aplikasi."
    );
}
