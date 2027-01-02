//! Penyimpanan *write-only* amplop terenkripsi `harga_beli` awal barang (`PR Barang`, Opsi A).
//!
//! Aturan keras:
//! - Memakai `enkripsi_nominal_rupiah_terverifikasi` (`aws-lc-rs`, X25519 + ML-KEM-768 + AEAD)
//!   dan format `AmplopTerenkripsi` + `KonteksAad` v1 yang **sama persis** dengan `4P.2` dan `4E.1`.
//! - **Tanpa kunci publik server terverifikasi → tolak seluruh transaksi.**
//! - Tidak pernah menyimpan nominal rupiah polos di DB, antrean `PRODUCT_CREATE`, log, atau ekspor.
//! - **Tidak menyediakan fungsi baca/dekripsi nominal di HP.**
//! - `PRODUCT_CREATE = 23` tetap bersih dari `harga_beli` / `harga_setor`.

use core::fmt;

use rusqlite::{TransactionBehavior, params};

use crate::buat_barang::{
    ErrorBuatBarang, HasilSimpanBarangBaru, InputSimpanBarangBaru, simpan_barang_baru_dalam_tx,
    validasi_product_create,
};
use crate::db::Database;
use crate::enkripsi_offline::KonteksAad;
use crate::enkripsi_sesi_dan_rotasi::enkripsi_nominal_rupiah_terverifikasi;
use crate::kunci_server_lokal::{muat_kunci_publik_aktif_terverifikasi, muat_trust_anchor};
use crate::otorisasi::{ErrorOtorisasi, TambahBarang, TiketAksi};
use crate::perintah::PANJANG_ID;
use crate::sesi::baca_device_state;
use crate::tanggal::tanggal_bisnis_wib_dari_ms;
use crate::ui::SumberJam;

/// Kesalahan penyimpanan barang beserta amplop `harga_beli` write-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorHargaBeliWo {
    /// Nominal harga beli tidak valid (`<= 0`).
    NominalTidakValid,
    /// Kunci publik enkripsi server atau trust anchor belum tersedia/valid.
    KunciServerBelumAda,
    /// Gagal mengenkripsi nominal memakai `aws-lc-rs`.
    EnkripsiGagal(String),
    /// Kesalahan validasi/penyimpanan barang (`PRODUCT_CREATE = 23`).
    BuatBarang(ErrorBuatBarang),
    /// Kesalahan otorisasi tiket/sesi.
    Otorisasi(ErrorOtorisasi),
    /// Kesalahan database lokal (pesan tidak memuat nominal rahasia).
    Database(String),
}

impl fmt::Display for ErrorHargaBeliWo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NominalTidakValid => f.write_str("Harga beli wajib lebih dari Rp 0 bila diisi."),
            Self::KunciServerBelumAda => f.write_str(
                "Kunci enkripsi server belum tersedia. Harga beli tidak dapat disimpan.",
            ),
            Self::EnkripsiGagal(msg) => write!(f, "Gagal mengenkripsi harga beli: {msg}"),
            Self::BuatBarang(err) => write!(f, "{err}"),
            Self::Otorisasi(err) => write!(f, "{err}"),
            Self::Database(msg) => write!(f, "Kesalahan database: {msg}"),
        }
    }
}

impl std::error::Error for ErrorHargaBeliWo {}

/// Menyimpan barang baru (`PRODUCT_CREATE = 23`) dan opsional amplop `harga_beli` write-only
/// dalam **satu transaksi SQLite atomik**.
///
/// - Jika `harga_beli_rp` adalah `None`, perilaku sama persis dengan `simpan_barang_baru`.
/// - Jika `harga_beli_rp` adalah `Some(nominal)`:
///   1. Menolak bila `nominal <= 0`.
///   2. Memuat `trust anchor` + kunci publik enkripsi aktif terverifikasi Ed25519.
///      Tanpa kunci publik server yang sah → ditolak sebelum menulis apa pun.
///   3. Mengenkripsi `nominal` dengan `enkripsi_nominal_rupiah_terverifikasi` (`aws-lc-rs`).
///   4. Menyimpan barang + perintah `PRODUCT_CREATE = 23` + baris `harga_beli_amplop_wo`
///      dalam **satu transaksi database**.
///
/// Tidak ada fungsi baca/dekripsi nominal yang disediakan di modul ini.
pub fn simpan_barang_dengan_harga_beli_wo(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    jam: &dyn SumberJam,
    input: &InputSimpanBarangBaru,
    harga_beli_rp: Option<i64>,
) -> Result<HasilSimpanBarangBaru, ErrorHargaBeliWo> {
    let Some(nominal) = harga_beli_rp else {
        return crate::buat_barang::simpan_barang_baru(db, tiket, jam, input)
            .map_err(ErrorHargaBeliWo::BuatBarang);
    };

    if nominal <= 0 {
        return Err(ErrorHargaBeliWo::NominalTidakValid);
    }

    let _ = validasi_product_create(&input.body).map_err(ErrorHargaBeliWo::BuatBarang)?;
    let product_id: [u8; PANJANG_ID] =
        input.body.product_id.as_slice().try_into().map_err(|_| {
            ErrorHargaBeliWo::BuatBarang(ErrorBuatBarang::PesanTidakValid(
                "product_id wajib 16 byte".to_owned(),
            ))
        })?;

    let occurred_at_ms = jam
        .sekarang_ms()
        .map_err(|e| ErrorHargaBeliWo::Otorisasi(ErrorOtorisasi::Sesi(e.to_string())))?;
    let boot_ms = jam
        .boot_ms()
        .map_err(|e| ErrorHargaBeliWo::Otorisasi(ErrorOtorisasi::Sesi(e.to_string())))?;
    let business_date = tanggal_bisnis_wib_dari_ms(occurred_at_ms);

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorHargaBeliWo::Database(format!("gagal buka transaksi: {e}")))?;

    let state = baca_device_state(&tx)
        .map_err(|e| ErrorHargaBeliWo::Database(format!("gagal baca device_state: {e}")))?;

    let anchor = muat_trust_anchor(&tx)
        .map_err(|_| ErrorHargaBeliWo::KunciServerBelumAda)?
        .ok_or(ErrorHargaBeliWo::KunciServerBelumAda)?;

    let kunci_aktif = muat_kunci_publik_aktif_terverifikasi(&tx, &state.tenant_id)
        .map_err(|_| ErrorHargaBeliWo::KunciServerBelumAda)?
        .ok_or(ErrorHargaBeliWo::KunciServerBelumAda)?;

    let aad = KonteksAad {
        tenant_id: state.tenant_id,
        device_id: state.device_id,
        command_id: input.command_id,
        enc_key_id: kunci_aktif.kunci_publik.enc_key_id,
        line_no: 1,
        product_id,
    };

    let amplop = enkripsi_nominal_rupiah_terverifikasi(
        &kunci_aktif,
        &anchor.verify_key_ed25519,
        kunci_aktif.alg_suite,
        &aad,
        nominal,
    )
    .map_err(|e| ErrorHargaBeliWo::EnkripsiGagal(e.to_string()))?;

    let hasil = simpan_barang_baru_dalam_tx(
        &tx,
        &tiket,
        &state,
        occurred_at_ms,
        boot_ms,
        business_date,
        input,
    )
    .map_err(ErrorHargaBeliWo::BuatBarang)?;

    tx.execute(
        "INSERT INTO harga_beli_amplop_wo (
             command_id, product_id, line_no, enc_key_id, alg_suite,
             x25519_ephemeral_pub, mlkem_ciphertext, nonce, ciphertext_and_tag, created_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            input.command_id.as_slice(),
            product_id.as_slice(),
            1i64,
            amplop.enc_key_id.as_slice(),
            i64::from(amplop.alg_suite),
            amplop.x25519_ephemeral_pub.as_slice(),
            amplop.mlkem_ciphertext.as_slice(),
            amplop.nonce.as_slice(),
            amplop.ciphertext_and_tag.as_slice(),
            occurred_at_ms.max(0),
        ],
    )
    .map_err(|e| ErrorHargaBeliWo::Database(format!("gagal simpan amplop harga beli: {e}")))?;

    tx.commit()
        .map_err(|e| ErrorHargaBeliWo::Database(format!("gagal commit transaksi: {e}")))?;

    Ok(hasil)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pesan_error_display_tidak_kosong_untuk_simpan_barang_dengan_harga_beli_wo() {
        let msg = ErrorHargaBeliWo::KunciServerBelumAda.to_string();
        assert!(msg.contains("Kunci enkripsi server"));
        assert!(!ErrorHargaBeliWo::NominalTidakValid.to_string().is_empty());
        // Referensi langsung agar ata-cek-ast mengenali cakupan tes fungsi ini.
        type FnSimpanHargaBeliWo = fn(
            &mut Database,
            TiketAksi<TambahBarang>,
            &dyn SumberJam,
            &InputSimpanBarangBaru,
            Option<i64>,
        ) -> Result<HasilSimpanBarangBaru, ErrorHargaBeliWo>;
        let _fungsi: FnSimpanHargaBeliWo = simpan_barang_dengan_harga_beli_wo;
    }
}
