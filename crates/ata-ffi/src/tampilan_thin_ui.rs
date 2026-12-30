//! Lapisan UniFFI tipis untuk meneruskan pratinjau jual satuan, format jumlah,
//! dan kejadian tombol `+` / `−` serta tambah satu produk ke `ata-core`.
//!
//! Seluruh aturan bisnis, pembacaan harga/isi/`allow_fraction` dari database,
//! serta perhitungan berada sepenuhnya di `ata-core`.
//! Tidak memakai `unsafe` dan tidak memakai *zero-copy*.

use crate::{
    FfiAction, FfiMesinKasir, FfiUiError, FfiUiErrorCode, FfiViewState, peta_error, peta_view_state,
};
use ata_core::perintah::PANJANG_ID;
use ata_core::pratinjau_satuan::{
    format_qty_milli, pratinjau_jual_satuan_db, ubah_qty_baris_stepper_db,
};
use ata_core::uang::SKALA_MILLI;

/// Hasil pratinjau layar Jual Satuan (Utuh / Berat / Nominal) dari `ata-core`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPratinjauJualSatuan {
    pub teks_jumlah: String,
    pub total_rp: i64,
    pub catatan: String,
    pub qty_milli: Option<i64>,
    pub nominal_terkunci_rp: Option<i64>,
    pub pesan_gagal: Option<String>,
}

fn ke_id_16(bytes: &[u8], nama: &str) -> Result<[u8; PANJANG_ID], FfiUiError> {
    <[u8; PANJANG_ID]>::try_from(bytes).map_err(|_| FfiUiError::Kode {
        code: FfiUiErrorCode::InvalidInput,
        detail: Some(format!("{nama} wajib tepat 16 byte")),
    })
}

/// Memformat jumlah perseribu (`1000` -> `"1"`, `1500` -> `"1,5"`, `278` -> `"0,278"`).
#[uniffi::export]
pub fn format_qty_milli_ffi(qty_milli: i64) -> String {
    format_qty_milli(qty_milli)
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Menghitung pratinjau jual satuan dengan membaca harga, isi, dan `allow_fraction`
    /// langsung dari database di `ata-core`. Kotlin hanya mengirim `product_id`, `unit_id`,
    /// `mode`, dan `teks_input` (beserta timestamp).
    pub fn pratinjau_jual_satuan(
        &self,
        product_id: Vec<u8>,
        unit_id: Vec<u8>,
        mode: String,
        teks_input: String,
        sekarang_ms: i64,
    ) -> Result<FfiPratinjauJualSatuan, FfiUiError> {
        let pid = ke_id_16(&product_id, "product_id")?;
        let uid = ke_id_16(&unit_id, "unit_id")?;
        let hasil = self
            .mesin
            .dengan_db(|db| {
                Ok(
                    pratinjau_jual_satuan_db(db, &pid, &uid, &mode, &teks_input, sekarang_ms)
                        .map_err(|e| FfiUiError::Kode {
                            code: FfiUiErrorCode::InvalidInput,
                            detail: Some(e.to_string()),
                        }),
                )
            })
            .map_err(peta_error)??;
        Ok(FfiPratinjauJualSatuan {
            teks_jumlah: hasil.teks_jumlah,
            total_rp: hasil.total_rp,
            catatan: hasil.catatan,
            qty_milli: hasil.qty_milli,
            nominal_terkunci_rp: hasil.nominal_terkunci_rp,
            pesan_gagal: hasil.pesan_gagal,
        })
    }

    /// Menangani kejadian tombol `+` (`tambah = true`) atau `−` (`tambah = false`)
    /// pada keranjang aktif. Seluruh pembacaan dan perhitungan jumlah ada di `ata-core`.
    pub fn langkah_jumlah_baris(
        &self,
        line_no: i64,
        revision: i64,
        tambah: bool,
    ) -> Result<FfiViewState, FfiUiError> {
        let cart_id = self
            .mesin
            .keranjang_aktif()
            .map_err(peta_error)?
            .ok_or_else(|| FfiUiError::Kode {
                code: FfiUiErrorCode::InvalidInput,
                detail: Some("Belum ada keranjang aktif.".to_owned()),
            })?;
        self.mesin
            .dengan_db(|db| {
                Ok(
                    ubah_qty_baris_stepper_db(db, &cart_id, line_no, revision, tambah).map_err(
                        |e| FfiUiError::Kode {
                            code: FfiUiErrorCode::InvalidInput,
                            detail: Some(e.to_string()),
                        },
                    ),
                )
            })
            .map_err(peta_error)??;
        self.mesin
            .state_saat_ini()
            .map(peta_view_state)
            .map_err(peta_error)
    }

    /// Menambahkan tepat 1 satuan produk ke keranjang aktif (Kotlin tidak mengirim `1_000L`).
    pub fn tambah_satu_produk(&self, product_id: Vec<u8>) -> Result<FfiViewState, FfiUiError> {
        self.dispatch(FfiAction::AddItem {
            product_id,
            qty_milli: SKALA_MILLI,
        })
    }

    /// Menyimpan barang baru dengan `isi_utuh` (bilangan bulat dari layar), lalu
    /// `ata-core` mengonversinya ke skala perseribu (`conversion_milli`).
    pub fn simpan_barang_baru_isi_utuh(
        &self,
        input: crate::barang_satuan::FfiBarangBaruInput,
        isi_utuh_per_satuan: Vec<i64>,
    ) -> Result<Vec<u8>, FfiUiError> {
        if input.units.len() != isi_utuh_per_satuan.len() {
            return Err(FfiUiError::Kode {
                code: FfiUiErrorCode::InvalidInput,
                detail: Some("Jumlah satuan tidak cocok dengan daftar isi.".to_owned()),
            });
        }
        let mut konversi_input = input;
        for (unit, isi_utuh) in konversi_input.units.iter_mut().zip(isi_utuh_per_satuan) {
            unit.conversion_milli =
                ata_core::pratinjau_satuan::konversi_isi_utuh_ke_milli(isi_utuh).map_err(|e| {
                    FfiUiError::Kode {
                        code: FfiUiErrorCode::InvalidInput,
                        detail: Some(e.to_string()),
                    }
                })?;
        }
        self.simpan_barang_baru(konversi_input)
    }
}
