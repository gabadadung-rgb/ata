use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};

use super::IntiMesin;
use super::error::{UiError, UiErrorCode};
use super::tampilan::susun_view_state;
use crate::sinkron_naik::{
    HasilSiapkanTanya, HasilTerapkanPerintah, HasilTerapkanStatus, PemicuSinkron, PengirimSinkron,
    RingkasanSinkron, StatusHasilSinkron, catat_error_sinkron_sementara, siapkan_tanya_status,
    terapkan_balasan_perintah, terapkan_status_server_dan_ambil_batch,
};

/// Koordinasi tunggal antara pekerja latar belakang dan `picu_sinkron` / `SyncNow` (`ADR-0023`).
pub(super) struct KoordSinkron {
    pub(super) berjalan: bool,
    pub(super) perlu_jalan: bool,
    pub(super) pemicu_tertunda: Option<PemicuSinkron>,
    pub(super) berhenti: bool,
}

pub(super) const fn prioritas_pemicu(p: PemicuSinkron) -> u8 {
    match p {
        PemicuSinkron::Manual => 3,
        PemicuSinkron::SetelahTransaksi => 2,
        PemicuSinkron::SaatAplikasiDibuka => 1,
        PemicuSinkron::Berkala => 0,
    }
}

pub(super) fn gabung_pemicu(lama: Option<PemicuSinkron>, baru: PemicuSinkron) -> PemicuSinkron {
    match lama {
        Some(l) if prioritas_pemicu(l) >= prioritas_pemicu(baru) => l,
        _ => baru,
    }
}

/// RAII guard untuk `KoordSinkron.berjalan`; selalu melepas flag dan membangunkan penunggu.
pub(super) struct PenjagaKoord<'a> {
    pub(super) koord: &'a Mutex<KoordSinkron>,
    pub(super) cv: &'a Condvar,
}

impl Drop for PenjagaKoord<'_> {
    fn drop(&mut self) {
        if let Ok(mut k) = self.koord.lock() {
            k.berjalan = false;
            self.cv.notify_all();
        }
    }
}

impl IntiMesin {
    pub(super) fn sedang_berhenti(&self) -> bool {
        self.koord.lock().map(|k| k.berhenti).unwrap_or(true)
    }

    pub(super) fn jalankan_siklus_langkah_pendek(
        &self,
        pengirim: &dyn PengirimSinkron,
        pemicu: PemicuSinkron,
    ) -> Result<RingkasanSinkron, UiError> {
        let sekarang_ms = super::baca_wall_ms(&*self.jam)?;
        let jitter_seed = u64::from_ne_bytes(sekarang_ms.to_ne_bytes());

        // Langkah 1: kunci DB singkat untuk baca status & jadwal.
        let rencana = {
            let dalam = self
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            match siapkan_tanya_status(dalam.db.conn(), pemicu, sekarang_ms)
                .map_err(|e| UiError::dengan_detail(UiErrorCode::DbError, e.to_string()))?
            {
                HasilSiapkanTanya::Lanjut(r) => r,
                HasilSiapkanTanya::Berhenti(ringkasan) => return Ok(ringkasan),
            }
        };

        if self.sedang_berhenti() {
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiOffline,
                terkirim: 0,
                sent_seq: rencana.awal.sent_seq,
                durable_seq: rencana.awal.durable_seq,
                dibuang: 0,
                held_status: rencana.awal.held_status,
                last_error_code: rencana.awal.last_error_code,
                next_retry_at_ms: rencana.awal.next_retry_at_ms,
            });
        }

        // Panggilan jaringan 1: TANPA memegang kunci self.dalam.
        let hasil_status = pengirim.tanya_status(&rencana.tenant_id, &rencana.device_id);
        if self.sedang_berhenti() {
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiOffline,
                terkirim: 0,
                sent_seq: rencana.awal.sent_seq,
                durable_seq: rencana.awal.durable_seq,
                dibuang: 0,
                held_status: rencana.awal.held_status,
                last_error_code: rencana.awal.last_error_code,
                next_retry_at_ms: rencana.awal.next_retry_at_ms,
            });
        }

        // Langkah 2: kunci DB singkat untuk menerapkan hasil tanya_status & mengambil batch.
        let (mut kemajuan, batch) = {
            let mut dalam = self
                .dalam
                .lock()
                .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
            let hasil = terapkan_status_server_dan_ambil_batch(
                dalam.db.conn(),
                &rencana,
                hasil_status,
                sekarang_ms,
                jitter_seed,
            )
            .map_err(|e| UiError::dengan_detail(UiErrorCode::DbError, e.to_string()))?;
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            match hasil {
                HasilTerapkanStatus::Lanjut { kemajuan, batch } => (kemajuan, batch),
                HasilTerapkanStatus::Berhenti(ringkasan) => {
                    let seq = dalam.state_seq;
                    let state = susun_view_state(&dalam, &*self.jam);
                    drop(dalam);
                    if let Ok(s) = state {
                        self.kirim_ke_pengamat(seq, &s);
                    }
                    return Ok(ringkasan);
                }
            }
        };

        for perintah in batch {
            if self.sedang_berhenti() {
                return Ok(RingkasanSinkron {
                    status: StatusHasilSinkron::DilewatiOffline,
                    terkirim: kemajuan.terkirim,
                    sent_seq: kemajuan.sent_seq,
                    durable_seq: kemajuan.durable_seq,
                    dibuang: kemajuan.dibuang,
                    held_status: None,
                    last_error_code: None,
                    next_retry_at_ms: None,
                });
            }
            // Panggilan jaringan 2: TANPA memegang kunci self.dalam.
            let hasil_balasan = pengirim.kirim_perintah(&perintah);
            if self.sedang_berhenti() {
                return Ok(RingkasanSinkron {
                    status: StatusHasilSinkron::DilewatiOffline,
                    terkirim: kemajuan.terkirim,
                    sent_seq: kemajuan.sent_seq,
                    durable_seq: kemajuan.durable_seq,
                    dibuang: kemajuan.dibuang,
                    held_status: None,
                    last_error_code: None,
                    next_retry_at_ms: None,
                });
            }

            // Langkah 3: kunci DB singkat untuk menerapkan balasan satu perintah.
            let langkah = {
                let mut dalam = self
                    .dalam
                    .lock()
                    .map_err(|_| UiError::kode(UiErrorCode::InternalLock))?;
                let hasil = terapkan_balasan_perintah(
                    dalam.db.conn(),
                    perintah.device_seq,
                    kemajuan.clone(),
                    hasil_balasan,
                    sekarang_ms,
                    jitter_seed,
                )
                .map_err(|e| UiError::dengan_detail(UiErrorCode::DbError, e.to_string()))?;
                dalam.state_seq = dalam.state_seq.saturating_add(1);
                match hasil {
                    HasilTerapkanPerintah::Lanjut(baru) => {
                        kemajuan = baru;
                        None
                    }
                    HasilTerapkanPerintah::Berhenti(ringkasan) => {
                        let seq = dalam.state_seq;
                        let state = susun_view_state(&dalam, &*self.jam);
                        Some((ringkasan, seq, state))
                    }
                }
            };
            if let Some((ringkasan, seq, state)) = langkah {
                if !self.sedang_berhenti()
                    && let Ok(s) = state
                {
                    self.kirim_ke_pengamat(seq, &s);
                }
                return Ok(ringkasan);
            }
        }

        if self.sedang_berhenti() {
            return Ok(RingkasanSinkron {
                status: StatusHasilSinkron::DilewatiOffline,
                terkirim: kemajuan.terkirim,
                sent_seq: kemajuan.sent_seq,
                durable_seq: kemajuan.durable_seq,
                dibuang: kemajuan.dibuang,
                held_status: None,
                last_error_code: None,
                next_retry_at_ms: None,
            });
        }
        if let Ok((seq, state)) = self.naikkan_seq_dan_snapshot()
            && !self.sedang_berhenti()
        {
            self.kirim_ke_pengamat(seq, &state);
        }
        Ok(RingkasanSinkron {
            status: StatusHasilSinkron::Selesai,
            terkirim: kemajuan.terkirim,
            sent_seq: kemajuan.sent_seq,
            durable_seq: kemajuan.durable_seq,
            dibuang: kemajuan.dibuang,
            held_status: None,
            last_error_code: None,
            next_retry_at_ms: None,
        })
    }

    pub(super) fn catat_panic_pengirim(&self) {
        let Ok(sekarang_ms) = self.jam.sekarang_ms() else {
            return;
        };
        let jitter_seed = u64::from_ne_bytes(sekarang_ms.to_ne_bytes());
        let snap = {
            let Ok(mut dalam) = self.dalam.lock() else {
                return;
            };
            let _ = catat_error_sinkron_sementara(
                dalam.db.conn(),
                "SENDER_PANIC",
                sekarang_ms,
                jitter_seed,
            );
            dalam.state_seq = dalam.state_seq.saturating_add(1);
            let seq = dalam.state_seq;
            susun_view_state(&dalam, &*self.jam).map(|s| (seq, s))
        };
        if let Ok((seq, state)) = snap {
            self.kirim_ke_pengamat(seq, &state);
        }
    }

    pub(super) fn minta_sinkron_latar(&self, pemicu: PemicuSinkron) {
        if let Ok(mut k) = self.koord.lock() {
            if k.berhenti {
                return;
            }
            k.perlu_jalan = true;
            k.pemicu_tertunda = Some(gabung_pemicu(k.pemicu_tertunda, pemicu));
            self.cv.notify_all();
        }
    }
}

pub(super) fn jalankan_pekerja_sinkron(inti: Arc<IntiMesin>) {
    loop {
        let pemicu = {
            let Ok(mut koord) = inti.koord.lock() else {
                return;
            };
            while !koord.berhenti && (!koord.perlu_jalan || koord.berjalan) {
                koord = match inti.cv.wait(koord) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if koord.berhenti {
                return;
            }
            let pemicu = koord
                .pemicu_tertunda
                .take()
                .unwrap_or(PemicuSinkron::Berkala);
            koord.perlu_jalan = false;
            koord.berjalan = true;
            pemicu
        };

        // Guard baru dilepas SETELAH SENDER_PANIC selesai dicatat (ADR-0023 syarat #4).
        let _penjaga = PenjagaKoord {
            koord: &inti.koord,
            cv: &inti.cv,
        };

        let pengirim = inti
            .pengirim_sinkron
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(Arc::clone));
        let Some(pengirim) = pengirim else {
            continue;
        };

        let hasil = catch_unwind(AssertUnwindSafe(|| {
            inti.jalankan_siklus_langkah_pendek(pengirim.as_ref(), pemicu)
        }));
        if hasil.is_err() && !inti.sedang_berhenti() {
            inti.catat_panic_pengirim();
        }
    }
}
