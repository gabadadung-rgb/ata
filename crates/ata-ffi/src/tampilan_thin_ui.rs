//! Lapisan UniFFI tipis untuk meneruskan pratinjau jual satuan, format jumlah,
//! dan kejadian tombol `+` / `−` serta tambah satu produk ke `ata-core`.
//!
//! Seluruh aturan bisnis, pembacaan harga/isi/`allow_fraction` dari database,
//! serta perhitungan berada sepenuhnya di `ata-core`.
//! Tidak memakai `unsafe` dan tidak memakai *zero-copy*.

use crate::{
    FfiAction, FfiMesinKasir, FfiScreen, FfiUiError, FfiUiErrorCode, FfiViewState, peta_error,
    peta_view_state,
};
use ata_core::perintah::PANJANG_ID;
use ata_core::pratinjau_satuan::{
    ModeJualSatuan, format_qty_milli, mode_jual_yang_diizinkan, pratinjau_jual_satuan_db,
    ubah_qty_baris_stepper_db,
};
use ata_core::uang::SKALA_MILLI;
use ata_core::ui::{
    Screen, boleh_kembali_ke_pilihan_awal_di_layar, harus_keluar_menyiapkan_data_toko,
};

/// Mode penjualan satuan lewat UniFFI (enum, bukan teks bebas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiModeJualSatuan {
    Utuh,
    Berat,
    Nominal,
}

const fn dari_ffi_mode_jual(mode: FfiModeJualSatuan) -> ModeJualSatuan {
    match mode {
        FfiModeJualSatuan::Utuh => ModeJualSatuan::Utuh,
        FfiModeJualSatuan::Berat => ModeJualSatuan::Berat,
        FfiModeJualSatuan::Nominal => ModeJualSatuan::Nominal,
    }
}

const fn ke_ffi_mode_jual(mode: ModeJualSatuan) -> FfiModeJualSatuan {
    match mode {
        ModeJualSatuan::Utuh => FfiModeJualSatuan::Utuh,
        ModeJualSatuan::Berat => FfiModeJualSatuan::Berat,
        ModeJualSatuan::Nominal => FfiModeJualSatuan::Nominal,
    }
}

const fn dari_ffi_screen(screen: FfiScreen) -> Screen {
    match screen {
        FfiScreen::Masuk => Screen::Masuk,
        FfiScreen::BukaKasir => Screen::BukaKasir,
        FfiScreen::Jual => Screen::Jual,
        FfiScreen::Bayar => Screen::Bayar,
        FfiScreen::TutupKasir => Screen::TutupKasir,
        FfiScreen::StatusSinkron => Screen::StatusSinkron,
        FfiScreen::Barang => Screen::Barang,
    }
}

/// Menentukan mode jual efektif berdasarkan `boleh_pecahan` di `ata-core`.
#[uniffi::export]
pub fn mode_jual_yang_diizinkan_ffi(
    mode_diminta: FfiModeJualSatuan,
    boleh_pecahan: bool,
) -> FfiModeJualSatuan {
    ke_ffi_mode_jual(mode_jual_yang_diizinkan(
        dari_ffi_mode_jual(mode_diminta),
        boleh_pecahan,
    ))
}

/// Menentukan apakah tombol Kembali HP pada layar utama harus kembali ke Pilihan Awal.
#[uniffi::export]
pub fn boleh_kembali_ke_pilihan_awal_di_layar_ffi(screen: FfiScreen, boleh_kembali: bool) -> bool {
    boleh_kembali_ke_pilihan_awal_di_layar(dari_ffi_screen(screen), boleh_kembali)
}

/// Menentukan apakah layar `MenyiapkanDataToko` harus langsung berpindah ke `Siap`.
#[uniffi::export]
pub fn harus_keluar_menyiapkan_data_toko_ffi(initial_sync_done: bool) -> bool {
    harus_keluar_menyiapkan_data_toko(initial_sync_done)
}

/// Memeriksa apakah input PIN yang sedang diketik hanya berisi digit ASCII dengan panjang <= 6.
#[uniffi::export]
pub fn validasi_input_pin_ffi(input: String) -> bool {
    ata_core::pin_dan_bawaan::validasi_input_pin_sedang_diketik(&input)
}

/// Membentuk UUIDv7 16 byte monotonik (RFC 9562) di `ata-core` memakai jam internal Rust.
#[uniffi::export]
pub fn buat_uuid_v7_baru_ffi() -> Result<Vec<u8>, FfiUiError> {
    let sekarang_ms = ata_core::jam_sistem::sekarang_wall_ms().map_err(|e| FfiUiError::Kode {
        code: FfiUiErrorCode::DeviceNotReady,
        detail: Some(e.to_string()),
        sisa_percobaan: None,
        locked_until_ms: None,
    })?;
    ata_core::id_uuid::buat_uuid_v7_baru(sekarang_ms)
        .map(|b| b.to_vec())
        .map_err(|e| FfiUiError::Kode {
            code: FfiUiErrorCode::InvalidInput,
            detail: Some(e.to_string()),
            sisa_percobaan: None,
            locked_until_ms: None,
        })
}

/// Data satuan bawaan dari `ata-core` bila indeks satuan layar jual di luar daftar.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSatuanBawaan {
    pub nama: String,
    pub isi_dasar: i64,
    pub harga_jual_rp: i64,
    pub adalah_dasar: bool,
    pub boleh_pecahan: bool,
}

/// Mengembalikan satuan bawaan resmi dari `ata-core` (`"Kg"`, isi `1`, harga `18_000`, dasar, pecahan).
#[uniffi::export]
pub fn satuan_bawaan_ffi() -> FfiSatuanBawaan {
    let s = ata_core::pin_dan_bawaan::satuan_bawaan();
    FfiSatuanBawaan {
        nama: s.nama.to_owned(),
        isi_dasar: s.isi_dasar,
        harga_jual_rp: s.harga_jual_rp,
        adalah_dasar: s.adalah_dasar,
        boleh_pecahan: s.boleh_pecahan,
    }
}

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
        sisa_percobaan: None,
        locked_until_ms: None,
    })
}

/// Memformat jumlah perseribu (`1000` -> `"1"`, `1500` -> `"1,5"`, `278` -> `"0,278"`).
#[uniffi::export]
pub fn format_qty_milli_ffi(qty_milli: i64) -> String {
    format_qty_milli(qty_milli)
}

/// Memvalidasi teks nominal uang bulat rupiah non-negatif dari layar kasir di `ata-core`.
#[uniffi::export]
pub fn parse_rupiah_non_negatif_ffi(teks: String, nama_kolom: String) -> Result<i64, FfiUiError> {
    ata_core::uang::parse_rupiah_non_negatif(&teks, &nama_kolom).map_err(|pesan| FfiUiError::Kode {
        code: FfiUiErrorCode::InvalidInput,
        detail: Some(pesan),
        sisa_percobaan: None,
        locked_until_ms: None,
    })
}

/// Memformat bilangan bulat rupiah dengan pemisah ribuan titik (`'.'`) di `ata-core`.
#[uniffi::export]
#[must_use]
pub fn format_rupiah_ribuan_ffi(nilai: i64) -> String {
    ata_core::uang::format_rupiah_ribuan(nilai)
}

/// Menentukan apakah klien sinkronisasi boleh dipasang ke mesin kasir di `ata-core`.
#[uniffi::export]
pub fn boleh_pasang_klien_sinkron_ffi(sedang_mode_latihan: bool, device_registered: bool) -> bool {
    ata_core::ui::boleh_pasang_klien_sinkron(sedang_mode_latihan, device_registered)
}

/// Satuan tambahan yang dikirim dari layar untuk divalidasi ulang saat simpan.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSatuanTambahanFormInput {
    pub nama: String,
    pub isi_dasar: i64,
    pub harga_jual_rp: i64,
    pub boleh_pecahan: bool,
}

/// Masukan teks mentah dari layar `LayarTambahBarang.kt`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiInputFormBarang {
    pub nama: String,
    pub kode: String,
    pub rak_utama: String,
    pub rak_cadangan: String,
    pub barang_titipan: bool,
    pub pantau_kedaluwarsa: bool,
    pub teks_pengingat_hari: String,
    pub nama_dasar: String,
    pub teks_harga_dasar: String,
    pub boleh_pecahan_dasar: bool,
    pub satuan_tambahan: Vec<FfiSatuanTambahanFormInput>,
}

/// Hasil validasi satu satuan tambahan dari `ata-core`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSatuanFormValid {
    pub nama: String,
    pub isi_dasar: i64,
    pub conversion_milli: i64,
    pub harga_jual_rp: i64,
    pub boleh_pecahan: bool,
}

/// Hasil validasi form tambah barang dari `ata-core`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiFormBarangValid {
    pub nama: String,
    pub kode: String,
    pub rak_utama: String,
    pub rak_cadangan: String,
    pub barang_titipan: bool,
    pub pantau_kedaluwarsa: bool,
    pub pengingat_hari: i32,
    pub nama_dasar: String,
    pub harga_dasar_rp: i64,
    pub boleh_pecahan_dasar: bool,
    pub satuan_tambahan: Vec<FfiSatuanFormValid>,
}

/// Meneruskan validasi satu baris satuan tambahan ke `ata-core`.
#[uniffi::export]
pub fn validasi_satuan_tambahan_ffi(
    nama: String,
    teks_isi: String,
    teks_harga: String,
    boleh_pecahan: bool,
) -> Result<FfiSatuanFormValid, FfiUiError> {
    let hasil = ata_core::validasi_form_barang::validasi_satuan_tambahan(
        &nama,
        &teks_isi,
        &teks_harga,
        boleh_pecahan,
    )
    .map_err(|e| FfiUiError::Kode {
        code: FfiUiErrorCode::InvalidInput,
        detail: Some(e.to_string()),
        sisa_percobaan: None,
        locked_until_ms: None,
    })?;
    Ok(FfiSatuanFormValid {
        nama: hasil.nama,
        isi_dasar: hasil.isi_dasar,
        conversion_milli: hasil.conversion_milli,
        harga_jual_rp: hasil.harga_jual_rp,
        boleh_pecahan: hasil.boleh_pecahan,
    })
}

/// Meneruskan validasi form tambah barang ke `ata-core` (memakai aturan jalur simpan yang sama).
#[uniffi::export]
pub fn validasi_form_barang_ffi(
    input: FfiInputFormBarang,
) -> Result<FfiFormBarangValid, FfiUiError> {
    let core_input = ata_core::validasi_form_barang::InputFormBarang {
        nama: input.nama,
        kode: input.kode,
        rak_utama: input.rak_utama,
        rak_cadangan: input.rak_cadangan,
        barang_titipan: input.barang_titipan,
        pantau_kedaluwarsa: input.pantau_kedaluwarsa,
        teks_pengingat_hari: input.teks_pengingat_hari,
        nama_dasar: input.nama_dasar,
        teks_harga_dasar: input.teks_harga_dasar,
        boleh_pecahan_dasar: input.boleh_pecahan_dasar,
        satuan_tambahan: input
            .satuan_tambahan
            .into_iter()
            .map(|s| ata_core::validasi_form_barang::SatuanTambahanInput {
                nama: s.nama,
                isi_dasar: s.isi_dasar,
                harga_jual_rp: s.harga_jual_rp,
                boleh_pecahan: s.boleh_pecahan,
            })
            .collect(),
    };
    let hasil = ata_core::validasi_form_barang::validasi_form_barang(&core_input).map_err(|e| {
        FfiUiError::Kode {
            code: FfiUiErrorCode::InvalidInput,
            detail: Some(e.to_string()),
            sisa_percobaan: None,
            locked_until_ms: None,
        }
    })?;
    Ok(FfiFormBarangValid {
        nama: hasil.nama,
        kode: hasil.kode,
        rak_utama: hasil.rak_utama,
        rak_cadangan: hasil.rak_cadangan,
        barang_titipan: hasil.barang_titipan,
        pantau_kedaluwarsa: hasil.pantau_kedaluwarsa,
        pengingat_hari: hasil.pengingat_hari,
        nama_dasar: hasil.nama_dasar,
        harga_dasar_rp: hasil.harga_dasar_rp,
        boleh_pecahan_dasar: hasil.boleh_pecahan_dasar,
        satuan_tambahan: hasil
            .satuan_tambahan
            .into_iter()
            .map(|s| FfiSatuanFormValid {
                nama: s.nama,
                isi_dasar: s.isi_dasar,
                conversion_milli: s.conversion_milli,
                harga_jual_rp: s.harga_jual_rp,
                boleh_pecahan: s.boleh_pecahan,
            })
            .collect(),
    })
}

#[uniffi::export]
impl FfiMesinKasir {
    /// Menghitung pratinjau jual satuan dengan membaca harga, isi, dan `allow_fraction`
    /// langsung dari database di `ata-core`. Kotlin hanya mengirim `product_id`, `unit_id`,
    /// `mode`, dan `teks_input`; waktu diambil dari jam internal Rust.
    pub fn pratinjau_jual_satuan(
        &self,
        product_id: Vec<u8>,
        unit_id: Vec<u8>,
        mode: FfiModeJualSatuan,
        teks_input: String,
    ) -> Result<FfiPratinjauJualSatuan, FfiUiError> {
        crate::pastikan_login_ffi(self, false)?;
        let pid = ke_id_16(&product_id, "product_id")?;
        let uid = ke_id_16(&unit_id, "unit_id")?;
        let mode_core = dari_ffi_mode_jual(mode);
        let sekarang_ms = self
            .mesin
            .jam()
            .sekarang_ms()
            .map_err(|_| FfiUiError::Kode {
                code: FfiUiErrorCode::DeviceNotReady,
                detail: Some("jam_dinding_gagal".to_owned()),
                sisa_percobaan: None,
                locked_until_ms: None,
            })?;
        let hasil = self
            .mesin
            .dengan_db(|db| {
                Ok(
                    pratinjau_jual_satuan_db(db, &pid, &uid, mode_core, &teks_input, sekarang_ms)
                        .map_err(|e| FfiUiError::Kode {
                            code: FfiUiErrorCode::InvalidInput,
                            detail: Some(e.to_string()),
                            sisa_percobaan: None,
                            locked_until_ms: None,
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
        crate::pastikan_login_ffi(self, false)?;
        let cart_id = self
            .mesin
            .keranjang_aktif()
            .map_err(peta_error)?
            .ok_or_else(|| FfiUiError::Kode {
                code: FfiUiErrorCode::InvalidInput,
                detail: Some("Belum ada keranjang aktif.".to_owned()),
                sisa_percobaan: None,
                locked_until_ms: None,
            })?;
        self.mesin
            .dengan_db(|db| {
                Ok(
                    ubah_qty_baris_stepper_db(db, &cart_id, line_no, revision, tambah)
                        .map_err(|e| peta_error(ata_core::ui::peta_error_penjualan(e))),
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
        pin: String,
    ) -> Result<Vec<u8>, FfiUiError> {
        if input.units.len() != isi_utuh_per_satuan.len() {
            return Err(FfiUiError::Kode {
                code: FfiUiErrorCode::InvalidInput,
                detail: Some("Jumlah satuan tidak cocok dengan daftar isi.".to_owned()),
                sisa_percobaan: None,
                locked_until_ms: None,
            });
        }
        let mut konversi_input = input;
        for (unit, isi_utuh) in konversi_input.units.iter_mut().zip(isi_utuh_per_satuan) {
            unit.conversion_milli =
                ata_core::pratinjau_satuan::konversi_isi_utuh_ke_milli(isi_utuh)
                    .map_err(|e| peta_error(ata_core::ui::peta_error_penjualan(e)))?;
        }
        self.simpan_barang_baru(konversi_input, pin)
    }

    /// Menyimpan barang baru dengan `isi_utuh` dan amplop `harga_beli` *write-only*.
    pub fn simpan_barang_baru_isi_utuh_wo(
        &self,
        input: crate::barang_satuan::FfiBarangBaruInput,
        isi_utuh_per_satuan: Vec<i64>,
        harga_beli_rp: Option<i64>,
        pin: String,
    ) -> Result<Vec<u8>, FfiUiError> {
        if input.units.len() != isi_utuh_per_satuan.len() {
            return Err(FfiUiError::Kode {
                code: FfiUiErrorCode::InvalidInput,
                detail: Some("Jumlah satuan tidak cocok dengan daftar isi.".to_owned()),
                sisa_percobaan: None,
                locked_until_ms: None,
            });
        }
        let mut konversi_input = input;
        for (unit, isi_utuh) in konversi_input.units.iter_mut().zip(isi_utuh_per_satuan) {
            unit.conversion_milli =
                ata_core::pratinjau_satuan::konversi_isi_utuh_ke_milli(isi_utuh)
                    .map_err(|e| peta_error(ata_core::ui::peta_error_penjualan(e)))?;
        }
        self.simpan_barang_baru_dengan_harga_beli_wo(konversi_input, harga_beli_rp, pin)
    }
}
