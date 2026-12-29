//! Tes verifikasi kontrak `4P.1` (`ADR-0043`):
//! - pembulatan setengah menjauhi nol (positif & negatif)
//! - hitung curah per nominal uang memakai skala `10^-3`
//! - penanganan pembagi nol dan overflow `i128` -> `i64`
//! - penomoran migrasi terbaru server (`0013`) dan lokal HP (`0008`)

use std::path::Path;

use ata_core::uang::{ErrorUang, SKALA_MILLI, bagi_bulat_setengah_jauh_dari_nol};

#[test]
fn pembulatan_setengah_menjauhi_nol_positif_dan_negatif() {
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(4_500, 1_000), Ok(5));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(-4_500, 1_000), Ok(-5));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(3_500, 1_000), Ok(4));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(-3_500, 1_000), Ok(-4));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(4_499, 1_000), Ok(4));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(-4_499, 1_000), Ok(-4));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(0, 1_000), Ok(0));
}

#[test]
fn pembulatan_penyebut_negatif_dan_error() {
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(4_500, -1_000), Ok(-5));
    assert_eq!(bagi_bulat_setengah_jauh_dari_nol(-4_500, -1_000), Ok(5));
    assert_eq!(
        bagi_bulat_setengah_jauh_dari_nol(100, 0),
        Err(ErrorUang::PembagiNol)
    );
    let lewat_batas = i128::from(i64::MAX) + 1;
    assert_eq!(
        bagi_bulat_setengah_jauh_dari_nol(lewat_batas, 1),
        Err(ErrorUang::Overflow)
    );
}

#[test]
fn contoh_beli_curah_nominal_uang_dengan_skala_milli() {
    // Contoh RFC-0019 bagian 8.1: gula Rp 5.000 pada harga Rp 17.500/kg.
    let nominal_rp = 5_000_i128;
    let harga_per_kg = 17_500_i128;
    let qty_milli =
        bagi_bulat_setengah_jauh_dari_nol(nominal_rp * i128::from(SKALA_MILLI), harga_per_kg);
    // 5.000.000 / 17.500 = 285,714... -> dibulatkan ke 286 milli (0,286 kg).
    assert_eq!(qty_milli, Ok(286));
}

#[test]
fn penomoran_migrasi_terbaru_sesuai_adr_0043() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let server_0013 = manifest_dir.join("../../server/migrations/0013_journal_retry_queue.sql");
    let local_0008 = manifest_dir.join("migrations/0008_restore_epoch_dan_staging.sql");

    assert!(
        server_0013.exists(),
        "migrasi server 0013 harus ada sehingga migrasi 4C-4G mulai dari 0014+"
    );
    assert!(
        local_0008.exists(),
        "migrasi lokal 0008 harus ada sehingga migrasi HP baru mulai dari 0009+"
    );
}
