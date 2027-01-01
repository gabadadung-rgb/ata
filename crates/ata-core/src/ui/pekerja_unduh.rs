use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::IntiMesin;
use super::baca::segarkan_status_kasir_aktif;
use super::tampilan::susun_view_state;
use crate::sinkron_turun::{
    ErrorUnduh, ErrorUnduhJaringan, HasilTerapStaging, HasilTerapUnduh,
    JEDA_MAKS_UNDUH_DENGAN_JITTER_MS, KODE_ERROR_RESYNC_KOSONG, PemverifikasiTandaTangan,
    SumberPaket, catat_error_unduh, mulai_atau_ulang_unduh_ulang, siapkan_unduh_lanjutan,
    terapkan_paket_staging_bytes, terapkan_unduh_online,
};

/// Jumlah maksimum halaman yang diunduh dalam satu gelombang pekerja sebelum lanjut otomatis.
pub(super) const MAKS_HALAMAN_PER_GELOMBANG_UNDUH: u32 = 50;

pub(super) struct KoordUnduh {
    pub(super) berjalan: bool,
    pub(super) perlu_jalan: bool,
    pub(super) lewati_backoff: bool,
    pub(super) jadwal_bangun_ms: Option<i64>,
    pub(super) dijeda: bool,
    pub(super) berhenti: bool,
}

pub(super) struct PenjagaKoordUnduh<'a> {
    pub(super) koord: &'a Mutex<KoordUnduh>,
    pub(super) cv: &'a Condvar,
}

impl Drop for PenjagaKoordUnduh<'_> {
    fn drop(&mut self) {
        if let Ok(mut k) = self.koord.lock() {
            k.berjalan = false;
            self.cv.notify_all();
        }
    }
}

pub(super) enum HasilSiklusUnduh {
    Selesai,
    LanjutGelombang,
    TungguBackoff(i64),
}

pub(super) fn jalankan_pekerja_unduh(inti: Arc<IntiMesin>) {
    loop {
        let lewati_backoff = {
            let Ok(mut k) = inti.koord_unduh.lock() else {
                return;
            };
            while !k.berhenti && (k.dijeda || !k.perlu_jalan || k.berjalan) {
                if k.dijeda {
                    match inti.cv_unduh.wait(k) {
                        Ok(guard) => k = guard,
                        Err(_) => return,
                    }
                    continue;
                }
                if let Some(jadwal_ms) = k.jadwal_bangun_ms {
                    let Ok(sekarang_ms) = inti.jam.sekarang_ms() else {
                        k.jadwal_bangun_ms = None;
                        k.perlu_jalan = true;
                        break;
                    };
                    let sisa_ms = jadwal_ms.saturating_sub(sekarang_ms);
                    // Jam HP mundur jauh atau jadwal sudah tiba -> langsung coba ulang.
                    if sisa_ms <= 0 || sisa_ms > JEDA_MAKS_UNDUH_DENGAN_JITTER_MS {
                        k.jadwal_bangun_ms = None;
                        k.perlu_jalan = true;
                        break;
                    }
                    let durasi = Duration::from_millis(
                        u64::try_from(sisa_ms).unwrap_or(1).clamp(1, 300_000),
                    );
                    match inti.cv_unduh.wait_timeout(k, durasi) {
                        Ok((guard, _)) => {
                            k = guard;
                        }
                        Err(_) => return,
                    }
                } else {
                    match inti.cv_unduh.wait(k) {
                        Ok(guard) => k = guard,
                        Err(_) => return,
                    }
                }
            }
            if k.berhenti {
                return;
            }
            let lewati = k.lewati_backoff;
            k.perlu_jalan = false;
            k.lewati_backoff = false;
            k.jadwal_bangun_ms = None;
            k.berjalan = true;
            lewati
        };

        let penjaga = PenjagaKoordUnduh {
            koord: &inti.koord_unduh,
            cv: &inti.cv_unduh,
        };
        let inti_siklus = Arc::clone(&inti);
        let hasil = catch_unwind(AssertUnwindSafe(move || {
            inti_siklus.jalankan_siklus_unduh_pendek(lewati_backoff)
        }));

        // Jangan menelan error Ok(Err(..)) maupun panic callback (syarat #4 & #6).
        // Kunci database (self.dalam) selalu sudah dilepas sebelum mengunci koord_unduh.
        let (lanjut_gelombang, jadwal_berikut) = match hasil {
            Ok(Ok(HasilSiklusUnduh::Selesai)) => (false, None),
            Ok(Ok(HasilSiklusUnduh::LanjutGelombang)) => (true, None),
            Ok(Ok(HasilSiklusUnduh::TungguBackoff(next_ms))) => (false, Some(next_ms)),
            Ok(Err(kode)) => (false, inti.catat_error_unduh_dan_notif(&kode)),
            Err(_) => (false, inti.catat_error_unduh_dan_notif("DOWNLOADER_PANIC")),
        };
        inti.setel_unduh_berjalan(false);

        if let Ok(mut k) = inti.koord_unduh.lock() {
            if lanjut_gelombang && !k.berhenti {
                k.perlu_jalan = true;
            } else if jadwal_berikut.is_some() && !k.perlu_jalan && !k.berhenti {
                k.jadwal_bangun_ms = jadwal_berikut;
            }
        }
        drop(penjaga);
    }
}

impl IntiMesin {
    pub(super) fn sedang_berhenti_unduh(&self) -> bool {
        self.koord_unduh.lock().is_ok_and(|k| k.berhenti)
    }

    pub(super) fn sedang_dijeda_unduh(&self) -> bool {
        self.koord_unduh.lock().is_ok_and(|k| k.dijeda)
    }

    pub(super) fn setel_unduh_berjalan(&self, berjalan: bool) {
        let snap = {
            let Ok(mut dalam) = self.dalam.lock() else {
                return;
            };
            if dalam.downlink_in_progress == berjalan {
                return;
            }
            dalam.downlink_in_progress = berjalan;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            susun_view_state(&dalam, &*self.jam)
                .ok()
                .map(|s| (dalam.state_seq, s))
        };
        if let Some((seq, state)) = snap
            && !self.sedang_berhenti_unduh()
        {
            self.kirim_ke_pengamat(seq, &state);
        }
    }

    pub(super) fn catat_error_unduh_dan_notif(&self, kode_error: &str) -> Option<i64> {
        let (next_retry, snap) = {
            let Ok(mut dalam) = self.dalam.lock() else {
                return None;
            };
            dalam.downlink_in_progress = false;
            dalam.downlink_error_memori = Some(kode_error.to_owned());
            let next = match self.jam.sekarang_ms() {
                Ok(ms) => catat_error_unduh(dalam.db.conn(), kode_error, ms).ok(),
                Err(_) => None,
            };
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            let snap = susun_view_state(&dalam, &*self.jam)
                .ok()
                .map(|s| (dalam.state_seq, s));
            (next, snap)
        };
        if let Some((seq, state)) = snap
            && !self.sedang_berhenti_unduh()
        {
            self.kirim_ke_pengamat(seq, &state);
        }
        next_retry
    }

    pub(super) fn jalankan_siklus_unduh_pendek(
        &self,
        lewati_backoff: bool,
    ) -> Result<HasilSiklusUnduh, String> {
        let pengunduh = self
            .pengunduh_sinkron
            .lock()
            .map_err(|_| "INTERNAL_LOCK".to_owned())?
            .clone();
        let Some(pengunduh) = pengunduh else {
            return Ok(HasilSiklusUnduh::Selesai);
        };
        let pemverifikasi = self
            .pemverifikasi_unduh
            .lock()
            .map_err(|_| "INTERNAL_LOCK".to_owned())?
            .clone();

        const MAKS_RESTART_RESYNC_PER_GELOMBANG: u32 = 2;
        self.setel_unduh_berjalan(true);
        let mut iterasi: u32 = 0;
        let mut restart_resync: u32 = 0;

        loop {
            if self.sedang_berhenti_unduh() {
                return Ok(HasilSiklusUnduh::Selesai);
            }
            if self.sedang_dijeda_unduh() {
                return Ok(HasilSiklusUnduh::LanjutGelombang);
            }
            // Kunci DB singkat: baca parameter unduh terkini termasuk epoch/token/staging.
            let permintaan = {
                let dalam = self.dalam.lock().map_err(|_| "INTERNAL_LOCK".to_owned())?;
                siapkan_unduh_lanjutan(dalam.db.conn()).map_err(|_| "DB_ERROR".to_owned())?
            };
            let Some(req) = permintaan else {
                return Ok(HasilSiklusUnduh::Selesai);
            };
            let sekarang_ms = self
                .jam
                .sekarang_ms()
                .map_err(|_| "CLOCK_ERROR".to_owned())?;
            if !lewati_backoff && let Some(next_ms) = req.next_retry_at_ms {
                let sisa_ms = next_ms.saturating_sub(sekarang_ms);
                // Hanya hormati backoff bila sisa waktu wajar; bila jam mundur, langsung coba ulang.
                if sisa_ms > 0 && sisa_ms <= JEDA_MAKS_UNDUH_DENGAN_JITTER_MS {
                    return Ok(HasilSiklusUnduh::TungguBackoff(next_ms));
                }
            }

            // Pastikan trust anchor sudah terpasang sebelum downlink berjalan.
            // Bila belum ada dan gagal diambil dari server, seluruh downlink menunggu
            // tanpa memajukan cursor (penjualan dan uplink tetap berjalan di worker terpisah).
            let ada_trust_anchor = {
                let dalam = self.dalam.lock().map_err(|_| "INTERNAL_LOCK".to_owned())?;
                crate::kunci_server_lokal::muat_trust_anchor(dalam.db.conn())
                    .map_err(|_| "DB_ERROR".to_owned())?
                    .is_some()
            };
            if !ada_trust_anchor {
                match pengunduh.ambil_trust_anchor(req.tenant_id, req.device_id) {
                    Ok(Some(verify_key)) => {
                        let ts_ms = self
                            .jam
                            .sekarang_ms()
                            .map_err(|_| "CLOCK_ERROR".to_owned())?;
                        let dalam = self.dalam.lock().map_err(|_| "INTERNAL_LOCK".to_owned())?;
                        crate::kunci_server_lokal::simpan_trust_anchor(
                            dalam.db.conn(),
                            &req.tenant_id,
                            &verify_key,
                            ts_ms,
                        )
                        .map_err(|_| "DB_ERROR".to_owned())?;
                    }
                    Ok(None) => {
                        // Server/penguji belum mengaktifkan fitur trust anchor.
                        // Bila paket ternyata memuat ServerEncKeyChange, inti akan tetap
                        // menolak dengan ErrorUnduh::TrustAnchorBelumAda tanpa memajukan cursor.
                    }
                    Err(_) => {
                        return Err("TRUST_ANCHOR_MISSING".to_owned());
                    }
                }
            }

            // Seluruh kunci dilepas selama menunggu jaringan.
            let bytes = match pengunduh.unduh_halaman(
                req.tenant_id,
                req.store_id,
                req.cursor,
                req.limit,
                req.epoch,
                req.cursor_token,
            ) {
                Ok(b) => b,
                Err(ErrorUnduhJaringan::ResyncRequired { server_epoch, .. }) => {
                    restart_resync = restart_resync.saturating_add(1);
                    let mut dalam = self.dalam.lock().map_err(|_| "INTERNAL_LOCK".to_owned())?;
                    let _ = mulai_atau_ulang_unduh_ulang(dalam.db.conn_mut(), server_epoch);
                    dalam.state_seq = dalam.state_seq.saturating_add(1);
                    let snap = susun_view_state(&dalam, &*self.jam)
                        .ok()
                        .map(|s| (dalam.state_seq, s));
                    drop(dalam);
                    if let Some((seq, state)) = snap
                        && !self.sedang_berhenti_unduh()
                    {
                        self.kirim_ke_pengamat(seq, &state);
                    }
                    if restart_resync > MAKS_RESTART_RESYNC_PER_GELOMBANG {
                        return Err("RESYNC_LOOP_LIMIT".to_owned());
                    }
                    continue;
                }
                Err(ErrorUnduhJaringan::UpdateRequired(_)) => {
                    return Err("UPDATE_REQUIRED".to_owned());
                }
                Err(ErrorUnduhJaringan::Sementara(_)) => {
                    return Err("NETWORK_ERROR".to_owned());
                }
            };

            if self.sedang_berhenti_unduh() {
                return Ok(HasilSiklusUnduh::Selesai);
            }

            enum HasilLangkah {
                Lanjut { cursor_baru: i64 },
                UlangResync { err_kode: &'static str },
                Selesai,
                Gagal(&'static str),
            }

            // Kunci DB singkat: terapkan paket byte protobuf (jalur staging atau normal).
            let (langkah, snap) = {
                let mut dalam = self.dalam.lock().map_err(|_| "INTERNAL_LOCK".to_owned())?;
                let verifier_opt = pemverifikasi
                    .as_deref()
                    .map(|v| v as &dyn PemverifikasiTandaTangan);
                let ts_terap = self
                    .jam
                    .sekarang_ms()
                    .map_err(|_| "CLOCK_ERROR".to_owned())?;
                let langkah = if req.sedang_unduh_ulang {
                    match terapkan_paket_staging_bytes(
                        dalam.db.conn_mut(),
                        &bytes,
                        SumberPaket::Online,
                        verifier_opt,
                        ts_terap,
                    ) {
                        Ok(HasilTerapStaging::HalamanDisimpan {
                            jumlah_perubahan,
                            resync_cursor,
                        }) => {
                            dalam.downlink_error_memori = None;
                            dalam.downlink_pages_done = dalam.downlink_pages_done.saturating_add(1);
                            dalam.downlink_changes_done = dalam
                                .downlink_changes_done
                                .saturating_add(jumlah_perubahan as u64);
                            HasilLangkah::Lanjut {
                                cursor_baru: resync_cursor,
                            }
                        }
                        Ok(HasilTerapStaging::SelesaiDitukar {
                            jumlah_perubahan, ..
                        }) => {
                            dalam.downlink_error_memori = None;
                            dalam.downlink_pages_done = dalam.downlink_pages_done.saturating_add(1);
                            dalam.downlink_changes_done = dalam
                                .downlink_changes_done
                                .saturating_add(jumlah_perubahan as u64);
                            let _ = segarkan_status_kasir_aktif(&mut dalam);
                            HasilLangkah::Selesai
                        }
                        Ok(HasilTerapStaging::DitolakKosong { .. }) => {
                            dalam.downlink_error_memori = Some(KODE_ERROR_RESYNC_KOSONG.to_owned());
                            dalam.downlink_in_progress = false;
                            // Berhenti pada siklus ini; backoff sudah disimpan oleh terapkan_paket_staging.
                            HasilLangkah::Selesai
                        }
                        Ok(HasilTerapStaging::SudahDiterapkan { .. }) => {
                            if !req.initial_sync_done {
                                HasilLangkah::Gagal("STALE_PACKET")
                            } else {
                                HasilLangkah::Selesai
                            }
                        }
                        Err(ErrorUnduh::EpochTidakCocok { diterima, .. }) => {
                            let _ = mulai_atau_ulang_unduh_ulang(dalam.db.conn_mut(), diterima);
                            HasilLangkah::UlangResync {
                                err_kode: "RESYNC_LOOP_LIMIT",
                            }
                        }
                        Err(ErrorUnduh::PaketTidakKonsisten(pesan))
                            if pesan.contains("cursor tidak maju")
                                || pesan.contains("cursor staging tidak maju") =>
                        {
                            HasilLangkah::Gagal("CURSOR_STALLED")
                        }
                        Err(ErrorUnduh::TrustAnchorBelumAda) => {
                            HasilLangkah::Gagal("TRUST_ANCHOR_MISSING")
                        }
                        Err(ErrorUnduh::Database(_)) => HasilLangkah::Gagal("DB_ERROR"),
                        Err(_) => HasilLangkah::Gagal("INVALID_PACKET"),
                    }
                } else {
                    match terapkan_unduh_online(dalam.db.conn_mut(), &bytes, ts_terap, verifier_opt)
                    {
                        Ok(HasilTerapUnduh::Diterapkan {
                            jumlah_perubahan,
                            sync_cursor,
                            has_more,
                        }) => {
                            dalam.downlink_error_memori = None;
                            dalam.downlink_pages_done = dalam.downlink_pages_done.saturating_add(1);
                            dalam.downlink_changes_done = dalam
                                .downlink_changes_done
                                .saturating_add(jumlah_perubahan as u64);
                            let _ = segarkan_status_kasir_aktif(&mut dalam);
                            if has_more {
                                HasilLangkah::Lanjut {
                                    cursor_baru: sync_cursor,
                                }
                            } else {
                                HasilLangkah::Selesai
                            }
                        }
                        Ok(HasilTerapUnduh::SudahDiterapkan { .. }) => {
                            dalam.downlink_error_memori = None;
                            if !req.initial_sync_done {
                                HasilLangkah::Gagal("STALE_PACKET")
                            } else {
                                HasilLangkah::Selesai
                            }
                        }
                        Ok(HasilTerapUnduh::TidakAdaPerubahan { .. }) => {
                            dalam.downlink_error_memori = None;
                            HasilLangkah::Selesai
                        }
                        Err(ErrorUnduh::EpochLokalKosong) => HasilLangkah::UlangResync {
                            err_kode: "EPOCH_LOCAL_MISSING",
                        },
                        Err(ErrorUnduh::EpochTidakCocok { diterima, .. }) => {
                            let _ = mulai_atau_ulang_unduh_ulang(dalam.db.conn_mut(), diterima);
                            HasilLangkah::UlangResync {
                                err_kode: "RESYNC_LOOP_LIMIT",
                            }
                        }
                        Err(ErrorUnduh::SedangUnduhUlang) => HasilLangkah::UlangResync {
                            err_kode: "RESYNC_LOOP_LIMIT",
                        },
                        Err(ErrorUnduh::PaketTidakKonsisten(pesan))
                            if pesan.contains("cursor tidak maju") =>
                        {
                            HasilLangkah::Gagal("CURSOR_STALLED")
                        }
                        Err(ErrorUnduh::TrustAnchorBelumAda) => {
                            HasilLangkah::Gagal("TRUST_ANCHOR_MISSING")
                        }
                        Err(ErrorUnduh::Database(_)) => HasilLangkah::Gagal("DB_ERROR"),
                        Err(_) => HasilLangkah::Gagal("INVALID_PACKET"),
                    }
                };
                dalam.state_seq = dalam.state_seq.saturating_add(1);
                let snap = susun_view_state(&dalam, &*self.jam)
                    .ok()
                    .map(|s| (dalam.state_seq, s));
                (langkah, snap)
            };

            if let Some((seq, state)) = snap
                && !self.sedang_berhenti_unduh()
            {
                self.kirim_ke_pengamat(seq, &state);
            }

            match langkah {
                HasilLangkah::Lanjut { cursor_baru } => {
                    if cursor_baru <= req.cursor {
                        return Err("CURSOR_STALLED".to_owned());
                    }
                    iterasi = iterasi.saturating_add(1);
                    if iterasi >= MAKS_HALAMAN_PER_GELOMBANG_UNDUH {
                        return Ok(HasilSiklusUnduh::LanjutGelombang);
                    }
                }
                HasilLangkah::UlangResync { err_kode } => {
                    restart_resync = restart_resync.saturating_add(1);
                    if restart_resync > MAKS_RESTART_RESYNC_PER_GELOMBANG {
                        return Err(err_kode.to_owned());
                    }
                }
                HasilLangkah::Selesai => {
                    return Ok(HasilSiklusUnduh::Selesai);
                }
                HasilLangkah::Gagal(kode) => {
                    return Err(kode.to_owned());
                }
            }
        }
    }
}
