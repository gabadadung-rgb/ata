use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use super::error::{UiError, UiErrorCode};
use super::tampilan::susun_view_state;
use super::tipe::ViewState;
use super::{IntiMesin, PengamatState};

pub(super) struct DaftarPengamat {
    pub(super) berikutnya_id: u64,
    pub(super) items: Vec<(u64, Arc<dyn PengamatState>)>,
}

/// Keadaan pengirim notifikasi tunggal agar state lama tidak pernah menyalip state baru
/// dan seluruh kunci selalu dilepas saat memanggil callback pengamat (`ADR-0023`).
pub(super) struct KeadaanNotif {
    pub(super) sedang_kirim: bool,
    pub(super) terakhir_seq: u64,
    pub(super) tertunda: Option<(u64, ViewState)>,
}

/// RAII guard untuk `KeadaanNotif.sedang_kirim`.
///
/// Sesuai syarat #1 `ADR-0023`: dinonaktifkan (`aktif = false`) pada jalur selesai normal,
/// sehingga `Drop` hanya mereset `sedang_kirim = false` ketika terjadi panic/unwind.
pub(super) struct PenjagaNotif<'a> {
    pub(super) notif: &'a Mutex<KeadaanNotif>,
    pub(super) aktif: bool,
}

impl<'a> PenjagaNotif<'a> {
    const fn baru(notif: &'a Mutex<KeadaanNotif>) -> Self {
        Self { notif, aktif: true }
    }

    const fn nonaktifkan(&mut self) {
        self.aktif = false;
    }
}

impl Drop for PenjagaNotif<'_> {
    fn drop(&mut self) {
        if self.aktif
            && let Ok(mut k) = self.notif.lock()
        {
            k.sedang_kirim = false;
        }
    }
}

impl IntiMesin {
    pub(super) fn ambil_snapshot_berurut(&self) -> Result<(u64, ViewState), UiError> {
        let dalam = self
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        let state = susun_view_state(&dalam, self.jam.sekarang_ms())?;
        Ok((dalam.state_seq, state))
    }

    pub(super) fn naikkan_seq_dan_snapshot(&self) -> Result<(u64, ViewState), UiError> {
        let mut dalam = self
            .dalam
            .lock()
            .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
        dalam.state_seq = dalam.state_seq.saturating_add(1);
        let state = susun_view_state(&dalam, self.jam.sekarang_ms())?;
        Ok((dalam.state_seq, state))
    }

    pub(super) fn kirim_ke_pengamat(&self, seq: u64, state: &ViewState) {
        let mut kini = {
            let Ok(mut notif) = self.notif.lock() else {
                return;
            };
            if seq <= notif.terakhir_seq {
                return;
            }
            if notif.sedang_kirim {
                let lebih_baru = notif.tertunda.as_ref().is_none_or(|(s, _)| seq > *s);
                if lebih_baru {
                    notif.tertunda = Some((seq, state.clone()));
                }
                return;
            }
            notif.sedang_kirim = true;
            notif.terakhir_seq = seq;
            (seq, state.clone())
        };

        // Guard hanya aktif untuk jalur panic; dinonaktifkan saat selesai normal.
        let mut penjaga = PenjagaNotif::baru(&self.notif);
        loop {
            // Salin daftar Arc lalu lepas kunci sebelum memanggil callback.
            let penerima: Vec<Arc<dyn PengamatState>> = match self.pengamat.lock() {
                Ok(daftar) => daftar
                    .items
                    .iter()
                    .map(|(_, obs)| Arc::clone(obs))
                    .collect(),
                Err(_) => break,
            };
            for obs in penerima {
                let state_salin = kini.1.clone();
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    obs.saat_berubah(state_salin);
                }));
            }

            let lanjut = {
                let Ok(mut notif) = self.notif.lock() else {
                    break;
                };
                match notif.tertunda.take() {
                    Some((next_seq, next_state)) if next_seq > notif.terakhir_seq => {
                        notif.terakhir_seq = next_seq;
                        Some((next_seq, next_state))
                    }
                    _ => {
                        notif.sedang_kirim = false;
                        penjaga.nonaktifkan();
                        None
                    }
                }
            };
            match lanjut {
                Some(berikut) => kini = berikut,
                None => break,
            }
        }
    }
}
