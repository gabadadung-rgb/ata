//! Pintu tunggal antara antarmuka pengguna (UI) dan `ata-core`.
//!
//! Mengikuti `docs/Rancangan_Ata_teknis.md` bagian 4 (`dispatch`, `ViewState`,
//! `UiError`, `subscribe`) dan `ADR-0007`.
//!
//! UI hanya mengirim [`Action`] dan menampilkan [`ViewState`]; seluruh aturan
//! uang, stok, izin, dan rantai hash tetap dijalankan di `ata-core`.

mod aksi;
mod baca;
#[cfg(feature = "dev-seed")]
mod contoh_dev;
#[cfg(feature = "daftar-lokal")]
mod daftar_lokal;
mod error;
mod navigasi;
mod notif;
mod pekerja_sinkron;
mod pekerja_unduh;
mod tampilan;
mod tipe;

pub use error::{
    UiError, UiErrorCode, peta_error_buat_barang, peta_error_penjualan, peta_error_satuan,
};
pub use navigasi::{
    apakah_barang_titipan, boleh_kembali_ke_pilihan_awal_di_layar,
    harus_keluar_menyiapkan_data_toko, urutkan_barang_punya_satuan_dulu,
};
pub use tampilan::boleh_pasang_klien_sinkron;
pub use tipe::{
    Action, AlertCode, AlertItem, AlertLevel, CartLineView, CartView, CashierView,
    HasilCariBarcode, HeldCartSummary, LastCloseView, PaymentView, PemicuUnduh, PriceChangeView,
    PrintJobView, ReceiptLineView, RingkasanSelisihKas, Screen, SearchItemView, SearchView,
    SessionView, StatusCetak, StatusSelisihKas, SyncView, UserSummary, ViewState,
    ringkasan_selisih_kas,
};

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use aksi::jalankan_aksi;
use baca::{ada_cetak_gagal, cari_barcode_conn, cari_keranjang_terbuka_terbaru};
use error::peta_error_db;
use notif::{DaftarPengamat, KeadaanNotif};
use pekerja_sinkron::{KoordSinkron, PenjagaKoord, gabung_pemicu, jalankan_pekerja_sinkron};
use pekerja_unduh::{KoordUnduh, jalankan_pekerja_unduh};
use tampilan::susun_view_state;

use crate::db::{Database, KunciDb, buka_db, buka_db_memori};
use crate::perintah::PANJANG_ID;
use crate::sesi::PenggunaAktif;
use crate::sinkron_naik::{
    PemicuSinkron, PengirimSinkron, RingkasanSinkron, StatusHasilSinkron, baca_status_sinkron_lokal,
};
use crate::sinkron_turun::{
    ErrorUnduh, HasilTerapUnduh, IdentitasPerangkatBaru, PemverifikasiTandaTangan,
    PengunduhSinkron, terapkan_unduh_online,
};

/// Versi kontrak antarmuka UI ↔ `ata-core` saat ini.
pub const VERSI_KONTRAK_UI: u32 = 1;

/// Jumlah hasil pencarian produk per halaman.
pub const UKURAN_HALAMAN_CARI: u32 = 20;

/// Sumber waktu yang disediakan platform (atau jam tiruan saat pengujian).
pub trait SumberJam: Send + Sync {
    /// Waktu saat ini dalam milidetik sejak epoch UTC.
    ///
    /// # Errors
    /// Mengembalikan [`crate::jam_sistem::ErrorJam`] bila jam dinding tidak valid.
    fn sekarang_ms(&self) -> Result<i64, crate::jam_sistem::ErrorJam>;
    /// Tanggal bisnis lokal dalam format `YYYYMMDD`.
    ///
    /// # Errors
    /// Mengembalikan [`crate::jam_sistem::ErrorJam`] bila jam dinding tidak valid.
    fn tanggal_bisnis(&self) -> Result<u32, crate::jam_sistem::ErrorJam>;
    /// Waktu monotonik `CLOCK_BOOTTIME` (ms) yang tetap berjalan saat HP tidur.
    ///
    /// # Errors
    /// Mengembalikan [`crate::jam_sistem::ErrorJam`] bila jam monotonik gagal dibaca.
    fn boot_ms(&self) -> Result<i64, crate::jam_sistem::ErrorJam>;
}

/// Pembuat ID unik 16 byte (misalnya UUIDv7 dari platform atau generator tes).
pub trait PembuatId: Send + Sync {
    /// Menghasilkan ID unik baru sepanjang 16 byte.
    ///
    /// # Errors
    /// Mengembalikan [`crate::id_uuid::ErrorUuid`] bila sumber acak atau jam gagal.
    fn id_baru(&self) -> Result<[u8; PANJANG_ID], crate::id_uuid::ErrorUuid>;
}

pub(super) fn baca_wall_ms(jam: &dyn SumberJam) -> Result<i64, UiError> {
    jam.sekarang_ms().map_err(|_| {
        UiError::dengan_detail(UiErrorCode::DeviceNotReady, "jam_dinding_gagal".to_owned())
    })
}

pub(super) fn baca_boot_ms(jam: &dyn SumberJam) -> Result<i64, UiError> {
    jam.boot_ms().map_err(|_| {
        UiError::dengan_detail(
            UiErrorCode::DeviceNotReady,
            "jam_monotonik_gagal".to_owned(),
        )
    })
}

pub(super) fn baca_tanggal_bisnis(jam: &dyn SumberJam) -> Result<u32, UiError> {
    jam.tanggal_bisnis().map_err(|_| {
        UiError::dengan_detail(UiErrorCode::DeviceNotReady, "jam_dinding_gagal".to_owned())
    })
}

pub(super) fn buat_id_baru(id_gen: &dyn PembuatId) -> Result<[u8; PANJANG_ID], UiError> {
    id_gen.id_baru().map_err(|_| {
        UiError::dengan_detail(UiErrorCode::DeviceNotReady, "pembuat_id_gagal".to_owned())
    })
}

/// Pengamat perubahan [`ViewState`] yang dapat didaftarkan lewat [`MesinKasir::subscribe`].
///
/// Dirancang agar mudah dipetakan ke *callback interface* UniFFI tanpa kode `unsafe`.
pub trait PengamatState: Send + Sync {
    /// Dipanggil setelah kunci internal dilepas setiap kali keadaan layar berubah.
    fn saat_berubah(&self, state: ViewState);
}

pub(super) struct KonteksDalam {
    pub(super) db: Database,
    pub(super) catalog_version: u64,
    pub(super) screen: Screen,
    pub(super) cashier: Option<PenggunaAktif>,
    pub(super) sesi_kelola_barang: crate::sesi_kelola_barang::SesiKelolaBarang,
    pub(super) active_cart_id: Option<[u8; PANJANG_ID]>,
    pub(super) last_price_changes: Vec<PriceChangeView>,
    pub(super) last_payment: Option<PaymentView>,
    pub(super) last_close: Option<LastCloseView>,
    pub(super) last_search: SearchView,
    pub(super) has_print_failure: bool,
    pub(super) connected_sync: bool,
    pub(super) downlink_in_progress: bool,
    /// Jumlah halaman unduhan yang berhasil diterapkan sejak `MesinKasir` dibuka (tidak reset per gelombang).
    pub(super) downlink_pages_done: u64,
    /// Jumlah perubahan data yang berhasil diterapkan sejak `MesinKasir` dibuka (tidak reset per gelombang).
    pub(super) downlink_changes_done: u64,
    /// Fallback kode error unduh jika penulisan ke database sendiri gagal (mencegah BUG-0028).
    pub(super) downlink_error_memori: Option<String>,
    /// Nomor urut state monotonik: naik setiap mutasi `dispatch` maupun langkah tulis sinkron.
    pub(super) state_seq: u64,
}

struct IntiMesin {
    dalam: Mutex<KonteksDalam>,
    pengamat: Mutex<DaftarPengamat>,
    notif: Mutex<KeadaanNotif>,
    pengirim_sinkron: Mutex<Option<Arc<dyn PengirimSinkron>>>,
    pengunduh_sinkron: Mutex<Option<Arc<dyn PengunduhSinkron>>>,
    pemverifikasi_unduh: Mutex<Option<Arc<dyn PemverifikasiTandaTangan + Send + Sync>>>,
    koord: Mutex<KoordSinkron>,
    cv: Condvar,
    koord_unduh: Mutex<KoordUnduh>,
    cv_unduh: Condvar,
    jam: Arc<dyn SumberJam>,
    id_gen: Arc<dyn PembuatId>,
}

/// Mesin keadaan kasir yang menyediakan pintu tunggal `dispatch`, `subscribe`, dan `state_saat_ini`.
pub struct MesinKasir {
    inti: Arc<IntiMesin>,
    pekerja_sinkron: Option<thread::JoinHandle<()>>,
    pekerja_unduh: Option<thread::JoinHandle<()>>,
}

impl Drop for MesinKasir {
    fn drop(&mut self) {
        // Beri sinyal berhenti terlebih dahulu agar kedua thread segera bangun dan keluar.
        self.minta_berhenti();

        // Tunggu thread pekerja selesai (hindari self-deadlock jika drop dipanggil dari callback).
        // Catatan: pada Android, `join()` tidak boleh dipanggil di main/UI thread.
        let id_sekarang = thread::current().id();
        if let Some(handle) = self.pekerja_sinkron.take()
            && handle.thread().id() != id_sekarang
        {
            let _ = handle.join();
        }
        if let Some(handle) = self.pekerja_unduh.take()
            && handle.thread().id() != id_sekarang
        {
            let _ = handle.join();
        }
    }
}

impl MesinKasir {
    /// Memberi sinyal berhenti ke kedua pekerja latar secara **non-blocking** (tanpa `join()`).
    ///
    /// Aman dipanggil dari main/UI thread Android (misalnya di `onCleared()`).
    pub fn minta_berhenti(&self) {
        if let Ok(mut k) = self.inti.koord.lock() {
            k.berhenti = true;
            self.inti.cv.notify_all();
        }
        if let Ok(mut k) = self.inti.koord_unduh.lock() {
            k.berhenti = true;
            self.inti.cv_unduh.notify_all();
        }
    }

    /// Membuka database SQLCipher dari file dan memulihkan konteks sesi/keranjang terbuka.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] jika file database tidak dapat dibuka atau kunci salah.
    pub fn buka(
        jalur: &Path,
        kunci: &KunciDb,
        jam: Arc<dyn SumberJam>,
        id_gen: Arc<dyn PembuatId>,
        catalog_version: u64,
    ) -> Result<Self, UiError> {
        let db = buka_db(jalur, kunci).map_err(peta_error_db)?;
        Self::dari_database(db, jam, id_gen, catalog_version)
    }

    /// Membuka database SQLCipher di memori (untuk pengujian cepat).
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] jika inisialisasi database gagal.
    pub fn buka_memori(
        kunci: &KunciDb,
        jam: Arc<dyn SumberJam>,
        id_gen: Arc<dyn PembuatId>,
        catalog_version: u64,
    ) -> Result<Self, UiError> {
        let db = buka_db_memori(kunci).map_err(peta_error_db)?;
        Self::dari_database(db, jam, id_gen, catalog_version)
    }

    fn dari_database(
        db: Database,
        jam: Arc<dyn SumberJam>,
        id_gen: Arc<dyn PembuatId>,
        catalog_version: u64,
    ) -> Result<Self, UiError> {
        baca::selaraskan_jangkar_kunci_awal(db.conn(), &*jam)?;
        let active_cart_id = cari_keranjang_terbuka_terbaru(db.conn())?;
        let has_print_failure = ada_cetak_gagal(db.conn())?;
        let konteks = KonteksDalam {
            db,
            catalog_version,
            screen: Screen::Masuk,
            cashier: None,
            sesi_kelola_barang: crate::sesi_kelola_barang::SesiKelolaBarang::baru(),
            active_cart_id,
            last_price_changes: Vec::new(),
            last_payment: None,
            last_close: None,
            last_search: SearchView {
                query: String::new(),
                page: 0,
                page_size: UKURAN_HALAMAN_CARI,
                has_next: false,
                items: Vec::new(),
            },
            has_print_failure,
            connected_sync: false,
            downlink_in_progress: false,
            downlink_pages_done: 0,
            downlink_changes_done: 0,
            downlink_error_memori: None,
            state_seq: 0,
        };
        let inti = Arc::new(IntiMesin {
            dalam: Mutex::new(konteks),
            pengamat: Mutex::new(DaftarPengamat {
                berikutnya_id: 1,
                items: Vec::new(),
            }),
            notif: Mutex::new(KeadaanNotif {
                sedang_kirim: false,
                terakhir_seq: 0,
                tertunda: None,
            }),
            pengirim_sinkron: Mutex::new(None),
            pengunduh_sinkron: Mutex::new(None),
            pemverifikasi_unduh: Mutex::new(None),
            koord: Mutex::new(KoordSinkron {
                berjalan: false,
                perlu_jalan: false,
                pemicu_tertunda: None,
                berhenti: false,
            }),
            cv: Condvar::new(),
            koord_unduh: Mutex::new(KoordUnduh {
                berjalan: false,
                perlu_jalan: false,
                lewati_backoff: false,
                jadwal_bangun_ms: None,
                dijeda: false,
                berhenti: false,
            }),
            cv_unduh: Condvar::new(),
            jam,
            id_gen,
        });
        let inti_pekerja = Arc::clone(&inti);
        let handle_sinkron = thread::Builder::new()
            .name("ata-sync-worker".to_owned())
            .spawn(move || jalankan_pekerja_sinkron(inti_pekerja))
            .map_err(|e| {
                UiError::dengan_detail(
                    UiErrorCode::DeviceNotReady,
                    format!("gagal membuat thread pekerja sinkronisasi: {e}"),
                )
            })?;
        let inti_unduh = Arc::clone(&inti);
        let handle_unduh = match thread::Builder::new()
            .name("ata-downlink-worker".to_owned())
            .spawn(move || jalankan_pekerja_unduh(inti_unduh))
        {
            Ok(h) => h,
            Err(e) => {
                if let Ok(mut k) = inti.koord.lock() {
                    k.berhenti = true;
                    inti.cv.notify_all();
                }
                let _ = handle_sinkron.join();
                return Err(UiError::dengan_detail(
                    UiErrorCode::DeviceNotReady,
                    format!("gagal membuat thread pekerja unduhan: {e}"),
                ));
            }
        };
        Ok(Self {
            inti,
            pekerja_sinkron: Some(handle_sinkron),
            pekerja_unduh: Some(handle_unduh),
        })
    }

    /// Memasang implementasi transport sinkronisasi (mis. klien HTTPS platform atau tiruan tes).
    /// Memasang implementasi pengunduh arah turun (callback Android/HTTPS atau pengunduh tes).
    pub fn pasang_pengunduh_sinkron(&self, pengunduh: Arc<dyn PengunduhSinkron>) {
        if let Ok(mut slot) = self.inti.pengunduh_sinkron.lock() {
            *slot = Some(pengunduh);
        }
    }

    /// Memasang pemverifikasi tanda tangan Ed25519 untuk amplop unduhan online.
    pub fn pasang_pemverifikasi_unduh(
        &self,
        pemverifikasi: Arc<dyn PemverifikasiTandaTangan + Send + Sync>,
    ) {
        if let Ok(mut slot) = self.inti.pemverifikasi_unduh.lock() {
            *slot = Some(pemverifikasi);
        }
    }

    /// Memicu pekerja unduh latar secara non-blocking (menghormati jeda backoff).
    pub fn picu_unduh(&self) -> Result<(), UiError> {
        self.picu_unduh_dengan_pemicu(PemicuUnduh::Otomatis)
    }

    /// Memicu pekerja unduh latar sesuai jenis pemicu (`AplikasiDibuka` melewati jeda backoff).
    pub fn picu_unduh_dengan_pemicu(&self, pemicu: PemicuUnduh) -> Result<(), UiError> {
        let mut k = self
            .inti
            .koord_unduh
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        k.perlu_jalan = true;
        if matches!(pemicu, PemicuUnduh::AplikasiDibuka) {
            k.lewati_backoff = true;
            k.jadwal_bangun_ms = None;
        }
        self.inti.cv_unduh.notify_all();
        Ok(())
    }

    /// Menjeda pekerja unduh latar (mis. saat aplikasi Android masuk latar belakang / `onStop`).
    ///
    /// Selama dijeda, tidak ada percobaan ulang backoff maupun gelombang baru yang dimulai.
    pub fn jeda_unduh(&self) -> Result<(), UiError> {
        let mut k = self
            .inti
            .koord_unduh
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        k.dijeda = true;
        self.inti.cv_unduh.notify_all();
        Ok(())
    }

    /// Melanjutkan kembali pekerja unduh latar (mis. saat aplikasi kembali ke depan / `onStart`).
    pub fn lanjutkan_unduh(&self) -> Result<(), UiError> {
        let mut k = self
            .inti
            .koord_unduh
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        k.dijeda = false;
        self.inti.cv_unduh.notify_all();
        Ok(())
    }

    /// Menunggu hingga pekerja unduh latar selesai (`!berjalan && !perlu_jalan`) atau batas waktu habis.
    #[must_use]
    pub fn tunggu_unduh_selesai(&self, batas: Duration) -> bool {
        let tenggat = Instant::now() + batas;
        let Ok(mut k) = self.inti.koord_unduh.lock() else {
            return false;
        };
        while k.berjalan || k.perlu_jalan {
            let sisa = tenggat.saturating_duration_since(Instant::now());
            if sisa.is_zero() {
                return false;
            }
            match self.inti.cv_unduh.wait_timeout(k, sisa) {
                Ok((guard, _)) => k = guard,
                Err(_) => return false,
            }
        }
        true
    }

    /// Menyimpan identitas perangkat baru ke `device_state` dengan `initial_sync_done = 0`.
    pub fn simpan_identitas_perangkat(
        &self,
        input: &IdentitasPerangkatBaru,
    ) -> Result<ViewState, UiError> {
        self.simpan_identitas_perangkat_dengan_trust_anchor(input, None)
    }

    /// Menyimpan identitas perangkat baru dan (opsional) *trust anchor* Ed25519
    /// dalam satu transaksi SQLite atomik (`ADR-0044`).
    pub fn simpan_identitas_perangkat_dengan_trust_anchor(
        &self,
        input: &IdentitasPerangkatBaru,
        verify_key_ed25519: Option<&[u8; 32]>,
    ) -> Result<ViewState, UiError> {
        let sekarang_ms = baca_wall_ms(&*self.inti.jam)?;
        let (seq, state) = {
            let mut dalam = self
                .inti
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            crate::sinkron_turun::simpan_identitas_perangkat_dengan_trust_anchor(
                dalam.db.conn_mut(),
                input,
                verify_key_ed25519,
                sekarang_ms,
            )
            .map_err(|e| match e {
                ErrorUnduh::FormatRusak(pesan) => {
                    UiError::dengan_detail(UiErrorCode::InvalidInput, pesan)
                }
                ErrorUnduh::PerangkatSudahTerdaftar => {
                    UiError::kode(UiErrorCode::AlreadyRegistered)
                }
                ErrorUnduh::Database(_) => UiError::kode(UiErrorCode::DbError),
                _ => UiError::kode(UiErrorCode::InvalidInput),
            })?;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            let s = susun_view_state(&dalam, &*self.inti.jam)?;
            (dalam.state_seq, s)
        };
        self.inti.kirim_ke_pengamat(seq, &state);
        Ok(state)
    }

    /// Menerapkan satu paket byte Protobuf unduhan online (`SumberPaket::Online`) secara atomik.
    pub fn terapkan_paket_unduh_online(
        &self,
        bytes_amplop: &[u8],
    ) -> Result<HasilTerapUnduh, UiError> {
        let pemverifikasi = self
            .inti
            .pemverifikasi_unduh
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?
            .clone();
        let sekarang_ms = baca_wall_ms(&*self.inti.jam)?;
        let (hasil, seq, state) = {
            let mut dalam = self
                .inti
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            let hasil = terapkan_unduh_online(
                dalam.db.conn_mut(),
                bytes_amplop,
                sekarang_ms,
                pemverifikasi
                    .as_deref()
                    .map(|v| v as &dyn PemverifikasiTandaTangan),
            )
            .map_err(|e| UiError::dengan_detail(UiErrorCode::DbError, e.to_string()))?;
            dalam.downlink_error_memori = None;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            let s = susun_view_state(&dalam, &*self.inti.jam)?;
            (hasil, dalam.state_seq, s)
        };
        self.inti.kirim_ke_pengamat(seq, &state);
        Ok(hasil)
    }

    pub fn pasang_pengirim_sinkron(&self, pengirim: Arc<dyn PengirimSinkron>) {
        if let Ok(mut slot) = self.inti.pengirim_sinkron.lock() {
            *slot = Some(pengirim);
        }
        if let Ok(mut dalam) = self.inti.dalam.lock() {
            dalam.connected_sync = true;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
        }
    }

    /// Menunggu pekerja sinkronisasi selesai sepenuhnya (`!berjalan && !perlu_jalan`).
    /// Mengembalikan `false` jika melewati `batas` waktu (`ADR-0023` syarat #2).
    #[must_use]
    pub fn tunggu_sinkron_selesai(&self, batas: Duration) -> bool {
        let tenggat = Instant::now() + batas;
        let Ok(mut koord) = self.inti.koord.lock() else {
            return false;
        };
        while koord.berjalan || koord.perlu_jalan {
            let Some(sisa) = tenggat.checked_duration_since(Instant::now()) else {
                return false;
            };
            if sisa.is_zero() {
                return false;
            }
            let (baru, timeout) = match self.inti.cv.wait_timeout(koord, sisa) {
                Ok(hasil) => hasil,
                Err(_) => return false,
            };
            koord = baru;
            if timeout.timed_out() && (koord.berjalan || koord.perlu_jalan) {
                return false;
            }
        }
        true
    }

    /// Menjalankan satu siklus sinkronisasi naik memakai `KoordSinkron` yang sama
    /// tanpa menahan kunci `self.dalam` selama menunggu jaringan (`ADR-0023`).
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila gagal mengunci state atau membaca/menulis database lokal.
    pub fn picu_sinkron(&self, pemicu: PemicuSinkron) -> Result<RingkasanSinkron, UiError> {
        let pengirim = {
            let slot = self
                .inti
                .pengirim_sinkron
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            slot.as_ref().map(Arc::clone)
        };
        let Some(pengirim) = pengirim else {
            let lokal = {
                let dalam = self
                    .inti
                    .dalam
                    .lock()
                    .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
                baca_status_sinkron_lokal(dalam.db.conn()).map_err(peta_error_db)?
            };
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiOffline,
                terkirim: 0,
                sent_seq: lokal.sent_seq,
                durable_seq: lokal.durable_seq,
                dibuang: 0,
                held_status: lokal.held_status,
                last_error_code: lokal.last_error_code,
                next_retry_at_ms: lokal.next_retry_at_ms,
            });
        };

        let dapat_guard = {
            let mut koord = self
                .inti
                .koord
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            if koord.berjalan {
                koord.perlu_jalan = true;
                koord.pemicu_tertunda = Some(gabung_pemicu(koord.pemicu_tertunda, pemicu));
                self.inti.cv.notify_all();
                false
            } else {
                koord.berjalan = true;
                true
            }
        };

        if !dapat_guard {
            let lokal = {
                let dalam = self
                    .inti
                    .dalam
                    .lock()
                    .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
                baca_status_sinkron_lokal(dalam.db.conn()).map_err(peta_error_db)?
            };
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiSedangBerjalan,
                terkirim: 0,
                sent_seq: lokal.sent_seq,
                durable_seq: lokal.durable_seq,
                dibuang: 0,
                held_status: lokal.held_status,
                last_error_code: lokal.last_error_code,
                next_retry_at_ms: lokal.next_retry_at_ms,
            });
        }

        let _penjaga = PenjagaKoord {
            koord: &self.inti.koord,
            cv: &self.inti.cv,
        };
        self.inti
            .jalankan_siklus_langkah_pendek(pengirim.as_ref(), pemicu)
    }

    /// Menjalankan fungsi pembaca/penulis database lokal untuk kebutuhan pengujian atau alat internal.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila gagal mengunci state atau closure mengembalikan error.
    pub fn dengan_db<T>(
        &self,
        f: impl FnOnce(&mut Database) -> Result<T, UiError>,
    ) -> Result<T, UiError> {
        let mut dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        f(&mut dalam.db)
    }

    /// Menetapkan `cart_id` sebagai keranjang aktif pada state `MesinKasir`.
    pub fn pilih_keranjang_aktif(&self, cart_id: [u8; PANJANG_ID]) -> Result<(), UiError> {
        let mut dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        dalam.active_cart_id = Some(cart_id);
        Ok(())
    }

    /// Membaca `cart_id` keranjang aktif saat ini pada `MesinKasir`.
    pub fn keranjang_aktif(&self) -> Result<Option<[u8; PANJANG_ID]>, UiError> {
        let dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        Ok(dalam.active_cart_id)
    }

    /// Membaca ringkasan pengguna yang sedang login (tanpa mengubah database).
    pub fn pengguna_login(&self) -> Result<Option<PenggunaAktif>, UiError> {
        let dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        Ok(dalam.cashier.clone())
    }

    /// Membuka sesi Kelola Barang (`ADR-0050`) setelah pemanggil menerbitkan `TiketAksi<TambahBarang>`.
    pub fn buka_sesi_kelola_barang(
        &self,
        tiket: crate::otorisasi::TiketAksi<crate::otorisasi::TambahBarang>,
    ) -> Result<(), UiError> {
        let mut dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        let boot_ms = self
            .inti
            .jam
            .boot_ms()
            .map_err(|_| UiError::kode(UiErrorCode::DeviceNotReady))?;
        let pengguna = dalam.cashier.clone();
        if let Some(ref p) = pengguna {
            dalam
                .sesi_kelola_barang
                .buka(&tiket, p, boot_ms)
                .map_err(|e| {
                    error::peta_error_buat_barang(crate::buat_barang::ErrorBuatBarang::Otorisasi(e))
                })?;
            Ok(())
        } else {
            Err(UiError::kode(UiErrorCode::Unauthorized))
        }
    }

    /// Mengunci sesi Kelola Barang seketika (dipanggil saat keluar menu, ON_STOP, atau logout).
    pub fn kunci_sesi_kelola_barang(&self) -> Result<(), UiError> {
        let mut dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        dalam.sesi_kelola_barang.kunci();
        Ok(())
    }

    /// Memeriksa apakah sesi Kelola Barang masih aktif berbasis jam monotonik Rust (`ADR-0050`).
    pub fn sesi_kelola_barang_aktif(&self) -> Result<bool, UiError> {
        let mut dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        let boot_ms = self
            .inti
            .jam
            .boot_ms()
            .map_err(|_| UiError::kode(UiErrorCode::DeviceNotReady))?;
        let pengguna = dalam.cashier.clone();
        Ok(dalam
            .sesi_kelola_barang
            .apakah_aktif(pengguna.as_ref(), boot_ms))
    }

    /// Menerbitkan tiket `TiketAksi<TambahBarang>` bila sesi Kelola Barang masih aktif dan valid (`ADR-0050`).
    pub fn ambil_tiket_sesi_kelola_barang(
        &self,
    ) -> Result<crate::otorisasi::TiketAksi<crate::otorisasi::TambahBarang>, UiError> {
        let mut dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        let boot_ms = self
            .inti
            .jam
            .boot_ms()
            .map_err(|_| UiError::kode(UiErrorCode::DeviceNotReady))?;
        let pengguna = dalam.cashier.clone();
        let Some(bukti) = dalam
            .sesi_kelola_barang
            .ambil_bukti_dan_sentuh(pengguna.as_ref(), boot_ms)
        else {
            return Err(UiError::kode(UiErrorCode::Unauthorized));
        };
        crate::otorisasi::terbitkan_tiket_tambah_barang_dari_sesi(
            &mut dalam.db,
            &bukti,
            self.inti.jam.as_ref(),
        )
        .map_err(|e| {
            error::peta_error_buat_barang(crate::buat_barang::ErrorBuatBarang::Otorisasi(e))
        })
    }

    /// Menyimpan barang sederhana dengan `TiketAksi<TambahBarang>` sah sekaligus membuka/menyegarkan sesi.
    pub fn simpan_barang_sederhana_sesi_wo(
        &self,
        input: &crate::barang_katalog::InputBarangSederhana,
        tiket: crate::otorisasi::TiketAksi<crate::otorisasi::TambahBarang>,
    ) -> Result<crate::barang_katalog::StatusSimpanBarang, crate::barang_katalog::ErrorBarangKatalog>
    {
        use crate::barang_katalog::ErrorBarangKatalog;
        use crate::harga_beli_wo::ErrorHargaBeliWo;

        let mut dalam =
            self.inti.dalam.lock().map_err(|_| {
                ErrorBarangKatalog::Database("kunci internal mesin rusak".to_owned())
            })?;
        let boot_ms =
            self.inti.jam.boot_ms().map_err(|e| {
                ErrorBarangKatalog::Database(format!("gagal baca jam monotonik: {e}"))
            })?;
        let pengguna = dalam.cashier.clone();
        if let Some(ref p) = pengguna {
            dalam
                .sesi_kelola_barang
                .buka(&tiket, p, boot_ms)
                .map_err(|e| ErrorBarangKatalog::HargaBeliWo(ErrorHargaBeliWo::Otorisasi(e)))?;
        }
        let hasil = crate::barang_katalog::simpan_barang_sederhana_wo(
            &mut dalam.db,
            tiket,
            self.inti.jam.as_ref(),
            input,
        )?;
        if let Some(ref p) = pengguna {
            let _ = dalam
                .sesi_kelola_barang
                .ambil_bukti_dan_sentuh(Some(p), boot_ms);
        }
        Ok(hasil)
    }

    /// Mengembalikan sumber jam internal yang digunakan `MesinKasir`.
    #[must_use]
    pub fn jam(&self) -> Arc<dyn SumberJam> {
        Arc::clone(&self.inti.jam)
    }

    /// Mendaftarkan pengamat perubahan `ViewState` dan mengembalikan ID langganan.
    #[must_use]
    pub fn subscribe(&self, observer: Arc<dyn PengamatState>) -> u64 {
        let Ok(mut daftar) = self.inti.pengamat.lock() else {
            return 0;
        };
        let id = daftar.berikutnya_id;
        daftar.berikutnya_id = daftar.berikutnya_id.saturating_add(1);
        daftar.items.push((id, observer));
        id
    }

    /// Menghapus langganan pengamat berdasarkan ID yang dikembalikan [`Self::subscribe`].
    pub fn unsubscribe(&self, id: u64) {
        if let Ok(mut daftar) = self.inti.pengamat.lock() {
            daftar.items.retain(|(item_id, _)| *item_id != id);
        }
    }

    /// Membaca potret [`ViewState`] saat ini tanpa mengubah data.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila gagal mengunci state atau membaca database.
    pub fn state_saat_ini(&self) -> Result<ViewState, UiError> {
        let (_, state) = self.inti.ambil_snapshot_berurut()?;
        Ok(state)
    }

    /// Pencarian tepat barcode pada primary key `barcode`.
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] bila gagal membaca database.
    pub fn cari_barcode_tepat(&self, barcode: &str) -> Result<Option<HasilCariBarcode>, UiError> {
        let sekarang_ms = baca_wall_ms(&*self.inti.jam)?;
        let dalam = self
            .inti
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        cari_barcode_conn(dalam.db.conn(), barcode, sekarang_ms)
    }

    /// Memproses satu [`Action`] dari UI, mengembalikan [`ViewState`] terbaru atau [`UiError`].
    ///
    /// # Errors
    /// Mengembalikan [`UiError`] dengan kode tetap apabila aksi ditolak atau gagal.
    pub fn dispatch(&self, action: Action) -> Result<ViewState, UiError> {
        if matches!(action, Action::SyncNow) {
            let ada_pengirim = self
                .inti
                .pengirim_sinkron
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?
                .is_some();
            if !ada_pengirim {
                return Err(UiError::kode(UiErrorCode::FeatureNotAvailable));
            }
            let _ = self.picu_sinkron(PemicuSinkron::Manual)?;
            return self.state_saat_ini();
        }

        let adalah_bayar = matches!(action, Action::PayCash { .. });
        let (hasil, berubah, seq) = {
            let mut dalam = self
                .inti
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            let perlu_notif = jalankan_aksi(
                &mut dalam,
                action,
                self.inti.jam.as_ref(),
                self.inti.id_gen.as_ref(),
            )?;
            if perlu_notif {
                dalam.state_seq = dalam.state_seq.saturating_add(1);
            }
            let seq = dalam.state_seq;
            (susun_view_state(&dalam, &*self.inti.jam), perlu_notif, seq)
        };

        let state = hasil?;
        if adalah_bayar
            && self
                .inti
                .pengirim_sinkron
                .lock()
                .is_ok_and(|slot| slot.is_some())
        {
            // Sinyal non-blocking ke pekerja latar belakang; tombol Bayar tidak pernah menunggu server.
            self.inti
                .minta_sinkron_latar(PemicuSinkron::SetelahTransaksi);
        }
        if berubah {
            self.inti.kirim_ke_pengamat(seq, &state);
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests_sesi_barang {
    use super::*;

    #[test]
    fn simpan_barang_sederhana_sesi_wo_memiliki_tanda_tangan_tiket() {
        type FnSimpanSesi = fn(
            &MesinKasir,
            &crate::barang_katalog::InputBarangSederhana,
            crate::otorisasi::TiketAksi<crate::otorisasi::TambahBarang>,
        ) -> Result<
            crate::barang_katalog::StatusSimpanBarang,
            crate::barang_katalog::ErrorBarangKatalog,
        >;
        let _f: FnSimpanSesi = MesinKasir::simpan_barang_sederhana_sesi_wo;
    }
}
