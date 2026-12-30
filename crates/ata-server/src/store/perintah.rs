use super::barang::terapkan_product_create;
use super::cek_partisi::{
    BATAS_BAWAH_BUSINESS_DATE, dalam_batas_business_date, partisi_bulanan_lengkap,
    tanggal_kalender_valid,
};
use super::error_pg::{klasifikasi_error_pg, map_err_store};
use super::penjualan::{KonteksSale, proses_sale_complete};
use super::sesi::{
    KonteksCashMove, proses_cash_move, proses_checkpoint, proses_session_close, proses_session_open,
};
use super::{ErrorDomain, ErrorStore, KonteksTerapkan, StorePg};
use crate::proto_api::{BalasanPerintah, PerintahMasuk, cek_id_16, format_tanggal_bisnis};
use ata_core::perintah::{
    CommandHeader, CommandType, ErrorPerintah, PANJANG_HASH, PerintahTersandi, VERSI_FORMAT_V1,
    VERSI_FORMAT_V2, hash_awal, verifikasi_perintah,
};
use deadpool_postgres::Transaction;
use prost::Message;
use uuid::Uuid;

impl StorePg {
    /// Memproses satu perintah sesuai alur `revisi 10.2`, `teknis 2.4`, dan `BUG-0013`.
    pub async fn terima_perintah(
        &self,
        perintah: &PerintahMasuk,
    ) -> Result<BalasanPerintah, ErrorStore> {
        let header = CommandHeader::decode(perintah.header.as_slice())
            .map_err(|e| ErrorStore::MasukanTidakValid(format!("decode header gagal: {e}")))?;

        let (tenant_id, tenant_bytes) =
            cek_id_16(&header.tenant_id, "tenant_id").map_err(ErrorStore::MasukanTidakValid)?;
        let (store_id, _) =
            cek_id_16(&header.store_id, "store_id").map_err(ErrorStore::MasukanTidakValid)?;
        let (device_id, device_bytes) =
            cek_id_16(&header.device_id, "device_id").map_err(ErrorStore::MasukanTidakValid)?;

        // Format tanggal mentah (YYYY-MM-DD) bila memenuhi rentang dasar; None bila di luar format.
        let tgl_bisnis_awal = format_tanggal_bisnis(header.business_date).ok();
        let kalender_valid = tanggal_kalender_valid(header.business_date);

        // Pra-cek ringan (tanpa kunci berat pada tabel induk):
        // - Perangkat wajib terdaftar, cocok store_id, dan berstatus 'active' sebelum
        //   boleh memicu pembuatan partisi bulan lama.
        // - Mengambil last_seq asli perangkat agar balasan UNSUPPORTED_VERSION juga akurat.
        // - Mengambil batas atas business_date dari jam UTC PostgreSQL.
        let (perlu_buat_partisi, batas_atas_utc) = {
            let mut cek_client =
                self.pool.get().await.map_err(|e| {
                    ErrorStore::Sementara(format!("gagal mengambil koneksi pool: {e}"))
                })?;
            let cek_tx = cek_client.transaction().await.map_err(|e| {
                ErrorStore::Database(format!("gagal membuka transaksi pra-cek: {e}"))
            })?;
            cek_tx
                .execute(
                    "SELECT set_config('app.tenant_id', $1, true)",
                    &[&tenant_id.to_string()],
                )
                .await
                .map_err(|e| ErrorStore::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

            let cek_dev = cek_tx
                .query_opt(
                    "SELECT store_id, status, last_seq \
                     FROM device \
                     WHERE tenant_id = $1 AND device_id = $2",
                    &[&tenant_id, &device_id],
                )
                .await
                .map_err(|e| map_err_store("gagal memeriksa device", &e))?;

            let Some(drow) = cek_dev else {
                return Ok(BalasanPerintah::device_rejected(
                    0,
                    "perangkat tidak terdaftar untuk tenant ini",
                ));
            };
            let db_store_id: Uuid = drow.get(0);
            let status: String = drow.get(1);
            let db_last_seq: i64 = drow.get(2);
            let last_seq_awal = u64::try_from(db_last_seq).map_err(|_| {
                ErrorStore::Database(format!("last_seq negatif di DB: {db_last_seq}"))
            })?;

            if db_store_id != store_id {
                return Ok(BalasanPerintah::device_rejected(
                    last_seq_awal,
                    "store_id perintah tidak cocok dengan perangkat",
                ));
            }
            if status != "active" {
                return Ok(BalasanPerintah::device_rejected(
                    last_seq_awal,
                    format!("status perangkat adalah '{status}'"),
                ));
            }

            // Koreksi #2: UNSUPPORTED_VERSION wajib membawa last_seq perangkat yang asli.
            if !matches!(header.format_version, VERSI_FORMAT_V1 | VERSI_FORMAT_V2) {
                return Ok(BalasanPerintah::unsupported_version(
                    last_seq_awal,
                    header.format_version,
                ));
            }

            let batas_row = cek_tx
                .query_one(
                    "SELECT to_char((now() AT TIME ZONE 'UTC')::date + 31, 'YYYY-MM-DD')",
                    &[],
                )
                .await
                .map_err(|e| map_err_store("gagal membaca batas business_date UTC", &e))?;
            let batas_atas: String = batas_row.get(0);

            let perlu = if header.device_seq > last_seq_awal
                && header.device_seq == last_seq_awal.saturating_add(1)
                && kalender_valid
                && let Some(ref tgl_iso) = tgl_bisnis_awal
                && dalam_batas_business_date(tgl_iso, &batas_atas)
            {
                let lengkap = partisi_bulanan_lengkap(&cek_tx, tgl_iso)
                    .await
                    .map_err(ErrorStore::Database)?;
                !lengkap
            } else {
                false
            };

            cek_tx.commit().await.map_err(|e| {
                ErrorStore::Database(format!("gagal commit transaksi pra-cek: {e}"))
            })?;
            (perlu, batas_atas)
        };

        if header.device_seq == 0 {
            return Err(ErrorStore::MasukanTidakValid(
                "device_seq wajib mulai dari 1".to_owned(),
            ));
        }

        if perlu_buat_partisi && let Some(ref tgl_iso) = tgl_bisnis_awal {
            self.pastikan_partisi_bulan_terpisah(tenant_id, tgl_iso)
                .await?;
        }

        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorStore::Sementara(format!("gagal mengambil koneksi pool: {e}")))?;

        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal membuka transaksi: {e}")))?;

        // Pilihan A (fail-closed): set tenant_id di awal transaksi sebelum SAVEPOINT pertama.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorStore::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        // 1) Kunci baris perangkat (FOR UPDATE) agar urutan per perangkat selalu terjaga.
        let baris_perangkat = tx
            .query_opt(
                "SELECT store_id, status, last_seq, last_hash \
                 FROM device \
                 WHERE tenant_id = $1 AND device_id = $2 \
                 FOR UPDATE",
                &[&tenant_id, &device_id],
            )
            .await
            .map_err(|e| map_err_store("gagal mengunci baris device", &e))?;

        let Some(row) = baris_perangkat else {
            return Ok(BalasanPerintah::device_rejected(
                0,
                "perangkat tidak terdaftar untuk tenant ini",
            ));
        };

        let db_store_id: Uuid = row.get(0);
        let status: String = row.get(1);
        let db_last_seq: i64 = row.get(2);
        let db_last_hash: Option<Vec<u8>> = row.get(3);

        let last_seq = u64::try_from(db_last_seq)
            .map_err(|_| ErrorStore::Database(format!("last_seq negatif di DB: {db_last_seq}")))?;

        if db_store_id != store_id {
            return Ok(BalasanPerintah::device_rejected(
                last_seq,
                "store_id perintah tidak cocok dengan perangkat",
            ));
        }

        if status != "active" {
            return Ok(BalasanPerintah::device_rejected(
                last_seq,
                format!("status perangkat adalah '{status}'"),
            ));
        }

        if !matches!(header.format_version, VERSI_FORMAT_V1 | VERSI_FORMAT_V2) {
            return Ok(BalasanPerintah::unsupported_version(
                last_seq,
                header.format_version,
            ));
        }

        // 2) Kiriman ulang: device_seq <= last_seq.
        if header.device_seq <= last_seq {
            let seq_i64 = i64::try_from(header.device_seq)
                .map_err(|_| ErrorStore::MasukanTidakValid("device_seq melebihi i64".to_owned()))?;

            let log_row = tx
                .query_opt(
                    "SELECT payload_hash \
                     FROM command_log \
                     WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3 \
                     ORDER BY received_at DESC \
                     LIMIT 1",
                    &[&tenant_id, &device_id, &seq_i64],
                )
                .await
                .map_err(|e| map_err_store("gagal membaca command_log", &e))?;

            if let Some(log) = log_row {
                let hash_lama: Vec<u8> = log.get(0);
                if hash_lama.as_slice() == perintah.hash.as_slice() {
                    return Ok(BalasanPerintah::duplicate(last_seq));
                }
                simpan_karantina(
                    &tx,
                    tenant_id,
                    device_id,
                    seq_i64,
                    perintah,
                    "hash berbeda pada nomor urut yang sudah tercatat",
                )
                .await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina duplikat: {e}"))
                })?;
                return Ok(BalasanPerintah::hash_mismatch(
                    last_seq,
                    "hash berbeda pada nomor urut yang sudah tercatat",
                ));
            }

            // Cek apakah nomor urut lama ini sudah dikarantina / dilewati lewat tombstone.
            let q_row = tx
                .query_opt(
                    "SELECT declared_hash, reason, (skipped_at IS NOT NULL) \
                     FROM quarantined_command \
                     WHERE tenant_id = $1 AND device_id = $2 AND device_seq = $3",
                    &[&tenant_id, &device_id, &seq_i64],
                )
                .await
                .map_err(|e| map_err_store("gagal membaca quarantined_command", &e))?;

            if let Some(q) = q_row {
                let q_hash: Option<Vec<u8>> = q.get(0);
                let q_reason: String = q.get(1);
                let sudah_dilewati: bool = q.get(2);
                if sudah_dilewati {
                    if q_hash.as_deref() == Some(perintah.hash.as_slice()) {
                        return Ok(BalasanPerintah::duplicate(last_seq));
                    }
                    return Ok(BalasanPerintah::hash_mismatch(
                        last_seq,
                        "hash berbeda pada nomor urut yang sudah dilewati",
                    ));
                }
                return Ok(BalasanPerintah::quarantined(last_seq, q_reason));
            }

            simpan_karantina(
                &tx,
                tenant_id,
                device_id,
                seq_i64,
                perintah,
                "nomor urut lama tidak ditemukan di command_log",
            )
            .await?;
            tx.commit().await.map_err(|e| {
                ErrorStore::Database(format!("gagal commit karantina nomor lama: {e}"))
            })?;
            return Ok(BalasanPerintah::hash_mismatch(
                last_seq,
                "nomor urut lama tidak ditemukan di command_log",
            ));
        }

        // 3) Nomor melompat: device_seq > last_seq + 1.
        let diharapkan = last_seq.saturating_add(1);
        if header.device_seq > diharapkan {
            return Ok(BalasanPerintah::gap(last_seq));
        }

        let seq_i64 = i64::try_from(header.device_seq)
            .map_err(|_| ErrorStore::MasukanTidakValid("device_seq melebihi i64".to_owned()))?;

        // 4) Periksa sambungan prev_hash dan hash perintah memakai ata-core.
        let prev_diharapkan: [u8; PANJANG_HASH] = if last_seq == 0 {
            hash_awal(&tenant_bytes, &device_bytes)
        } else {
            let Some(ref h) = db_last_hash else {
                simpan_karantina(
                    &tx,
                    tenant_id,
                    device_id,
                    seq_i64,
                    perintah,
                    "last_hash perangkat kosong padahal last_seq > 0",
                )
                .await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina last_hash: {e}"))
                })?;
                return Ok(BalasanPerintah::hash_mismatch(
                    last_seq,
                    "last_hash perangkat tidak konsisten",
                ));
            };
            match h.as_slice().try_into() {
                Ok(arr) => arr,
                Err(_) => {
                    simpan_karantina(
                        &tx,
                        tenant_id,
                        device_id,
                        seq_i64,
                        perintah,
                        "panjang last_hash perangkat bukan 32 byte",
                    )
                    .await?;
                    tx.commit().await.map_err(|e| {
                        ErrorStore::Database(format!("gagal commit karantina last_hash: {e}"))
                    })?;
                    return Ok(BalasanPerintah::hash_mismatch(
                        last_seq,
                        "panjang last_hash perangkat tidak valid",
                    ));
                }
            }
        };

        if perintah.prev_hash != prev_diharapkan {
            simpan_karantina(
                &tx,
                tenant_id,
                device_id,
                seq_i64,
                perintah,
                "prev_hash tidak tersambung dengan ujung rantai",
            )
            .await?;
            tx.commit().await.map_err(|e| {
                ErrorStore::Database(format!("gagal commit karantina prev_hash: {e}"))
            })?;
            return Ok(BalasanPerintah::hash_mismatch(
                last_seq,
                "prev_hash tidak tersambung dengan ujung rantai",
            ));
        }

        let perintah_tersandi = PerintahTersandi {
            header: perintah.header.clone(),
            body: perintah.body.clone(),
            prev_hash: perintah.prev_hash,
            hash: perintah.hash,
        };

        // Koreksi #1: Pisahkan jenis kegagalan verifikasi_perintah:
        // - Hash/rantai rusak -> HASH_MISMATCH (karantina)
        // - Jenis 6-11 (hanya bila hash sah) -> UNSUPPORTED_VERSION (tanpa karantina)
        // - Jenis tak dikenal / body rusak / tanggal format salah -> QUARANTINED (karantina)
        if let Err(err) = verifikasi_perintah(&perintah_tersandi) {
            return match err {
                ErrorPerintah::HashTidakCocok
                | ErrorPerintah::RantaiPutus { .. }
                | ErrorPerintah::UrutanTidakSesuai { .. } => {
                    let alasan = format!("verifikasi perintah gagal: {err}");
                    simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                    tx.commit().await.map_err(|e| {
                        ErrorStore::Database(format!("gagal commit karantina verifikasi: {e}"))
                    })?;
                    Ok(BalasanPerintah::hash_mismatch(last_seq, alasan))
                }
                ErrorPerintah::JenisPerintahBelumDidukung(kode) => {
                    Ok(BalasanPerintah::unsupported_command_type(last_seq, kode))
                }
                ErrorPerintah::VersiTidakDidukung(versi) => {
                    Ok(BalasanPerintah::unsupported_version(last_seq, versi))
                }
                lainnya => {
                    let alasan = format!("PERMANENT_INVALID_COMMAND: {lainnya}");
                    simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                    tx.commit().await.map_err(|e| {
                        ErrorStore::Database(format!("gagal commit karantina body/jenis: {e}"))
                    })?;
                    Ok(BalasanPerintah::quarantined(last_seq, alasan))
                }
            };
        }

        // Cek batas business_date setelah rantai hash terbukti sah.
        let tgl_bisnis = match tgl_bisnis_awal {
            Some(ref tgl) if kalender_valid && dalam_batas_business_date(tgl, &batas_atas_utc) => {
                tgl.as_str()
            }
            Some(ref tgl) => {
                let alasan = format!(
                    "INVALID_BUSINESS_DATE: business_date {tgl} di luar batas valid ({BATAS_BAWAH_BUSINESS_DATE} s.d. {batas_atas_utc})"
                );
                simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina business_date: {e}"))
                })?;
                return Ok(BalasanPerintah::quarantined(last_seq, alasan));
            }
            None => {
                let alasan = format!(
                    "INVALID_BUSINESS_DATE: business_date {} tidak valid",
                    header.business_date
                );
                simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina business_date: {e}"))
                })?;
                return Ok(BalasanPerintah::quarantined(last_seq, alasan));
            }
        };

        // 5) Buat SAVEPOINT sebelum menulis command_log dan tabel domain.
        //    Bila gagal error permanen, ROLLBACK TO SAVEPOINT membersihkan seluruh data
        //    setengah jadi sambil mempertahankan app.tenant_id dan kunci FOR UPDATE device.
        tx.batch_execute("SAVEPOINT sebelum_terapkan;")
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal membuat SAVEPOINT: {e}")))?;

        let konteks = KonteksTerapkan {
            tenant_id,
            store_id,
            device_id,
            device_seq: seq_i64,
            actor_user_id: cek_id_16(&header.actor_user_id, "actor_user_id")
                .map_err(ErrorStore::MasukanTidakValid)?
                .0,
            command_id: cek_id_16(&header.command_id, "command_id")
                .map_err(ErrorStore::MasukanTidakValid)?
                .0,
            command_type: header.command_type,
            occurred_at_ms: header.occurred_at_ms,
            tgl_bisnis,
            format_version: header.format_version,
        };

        match terapkan_perintah_domain(&tx, &konteks, perintah).await {
            Ok(()) => {
                tx.batch_execute("RELEASE SAVEPOINT sebelum_terapkan;")
                    .await
                    .map_err(|e| ErrorStore::Database(format!("gagal melepas SAVEPOINT: {e}")))?;
                tx.commit()
                    .await
                    .map_err(|e| ErrorStore::Database(format!("gagal commit transaksi: {e}")))?;
                Ok(BalasanPerintah::accepted(header.device_seq))
            }
            Err(ErrorDomain::Permanen(alasan)) => {
                tx.batch_execute("ROLLBACK TO SAVEPOINT sebelum_terapkan;")
                    .await
                    .map_err(|e| {
                        ErrorStore::Database(format!("gagal rollback ke SAVEPOINT: {e}"))
                    })?;
                simpan_karantina(&tx, tenant_id, device_id, seq_i64, perintah, &alasan).await?;
                tx.commit().await.map_err(|e| {
                    ErrorStore::Database(format!("gagal commit karantina error permanen: {e}"))
                })?;
                Ok(BalasanPerintah::quarantined(last_seq, alasan))
            }
            Err(ErrorDomain::Sementara(pesan)) => Err(ErrorStore::Sementara(pesan)),
            Err(ErrorDomain::TidakDikenal(pesan)) => Err(ErrorStore::Database(pesan)),
        }
    }
}

pub(super) async fn simpan_karantina(
    tx: &Transaction<'_>,
    tenant_id: Uuid,
    device_id: Uuid,
    device_seq: i64,
    perintah: &PerintahMasuk,
    alasan: &str,
) -> Result<(), ErrorStore> {
    let mut payload = Vec::with_capacity(
        perintah
            .prev_hash
            .len()
            .saturating_add(perintah.hash.len())
            .saturating_add(perintah.header.len())
            .saturating_add(perintah.body.len())
            .saturating_add(8),
    );
    payload.extend_from_slice(&perintah.prev_hash);
    payload.extend_from_slice(&perintah.hash);
    let len_header = u32::try_from(perintah.header.len())
        .map_err(|_| ErrorStore::MasukanTidakValid("header terlalu besar".to_owned()))?;
    let len_body = u32::try_from(perintah.body.len())
        .map_err(|_| ErrorStore::MasukanTidakValid("body terlalu besar".to_owned()))?;
    payload.extend_from_slice(&len_header.to_le_bytes());
    payload.extend_from_slice(&perintah.header);
    payload.extend_from_slice(&len_body.to_le_bytes());
    payload.extend_from_slice(&perintah.body);

    let declared_hash = perintah.hash.as_slice();
    tx.execute(
        "INSERT INTO quarantined_command \
         (tenant_id, device_id, device_seq, payload, declared_hash, reason) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (tenant_id, device_id, device_seq) DO NOTHING",
        &[
            &tenant_id,
            &device_id,
            &device_seq,
            &payload,
            &declared_hash,
            &alasan,
        ],
    )
    .await
    .map_err(|e| ErrorStore::Database(format!("gagal menyimpan quarantined_command: {e}")))?;

    Ok(())
}

pub(super) async fn terapkan_perintah_domain(
    tx: &Transaction<'_>,
    k: &KonteksTerapkan<'_>,
    perintah: &PerintahMasuk,
) -> Result<(), ErrorDomain> {
    let hash_bytes = perintah.hash.as_slice();
    tx.execute(
        "INSERT INTO command_log (tenant_id, device_id, device_seq, command_id, payload_hash) \
         VALUES ($1, $2, $3, $4, $5)",
        &[
            &k.tenant_id,
            &k.device_id,
            &k.device_seq,
            &k.command_id,
            &hash_bytes,
        ],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis command_log", &e))?;

    let jenis = CommandType::try_from(k.command_type).map_err(|_| {
        ErrorDomain::Permanen(format!("command_type tidak dikenal: {}", k.command_type))
    })?;

    let (event_type, event_payload) = match jenis {
        CommandType::SessionOpen => {
            proses_session_open(
                tx,
                k.tenant_id,
                k.device_id,
                k.tgl_bisnis,
                k.occurred_at_ms,
                &perintah.body,
            )
            .await?
        }
        CommandType::SaleComplete => {
            let ks = KonteksSale {
                tenant_id: k.tenant_id,
                store_id: k.store_id,
                device_id: k.device_id,
                device_seq: k.device_seq,
                cashier_id: k.actor_user_id,
                tgl_bisnis: k.tgl_bisnis,
                occurred_at_ms: k.occurred_at_ms,
                format_version: k.format_version,
            };
            proses_sale_complete(tx, &ks, perintah).await?
        }
        CommandType::CashMove => {
            let km = KonteksCashMove {
                tenant_id: k.tenant_id,
                device_id: k.device_id,
                device_seq: k.device_seq,
                tgl_bisnis: k.tgl_bisnis,
            };
            proses_cash_move(tx, &km, &perintah.body).await?
        }
        CommandType::SessionClose => {
            proses_session_close(
                tx,
                k.tenant_id,
                k.device_id,
                k.tgl_bisnis,
                k.occurred_at_ms,
                &perintah.body,
            )
            .await?
        }
        CommandType::Checkpoint => {
            proses_checkpoint(tx, k.tenant_id, k.device_id, k.tgl_bisnis, &perintah.body).await?
        }
        CommandType::ProductCreate => {
            terapkan_product_create(tx, k.tenant_id, &perintah.body).await?
        }
        _ => {
            return Err(ErrorDomain::Permanen(format!(
                "command_type tidak dikenal atau tidak dapat diterapkan: {}",
                k.command_type
            )));
        }
    };

    tx.execute(
        "INSERT INTO outbox (tenant_id, event_type, payload) VALUES ($1, $2, $3)",
        &[&k.tenant_id, &event_type, &event_payload],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal menulis outbox", &e))?;

    tx.execute(
        "UPDATE device SET last_seq = $3, last_hash = $4 \
         WHERE tenant_id = $1 AND device_id = $2",
        &[&k.tenant_id, &k.device_id, &k.device_seq, &hash_bytes],
    )
    .await
    .map_err(|e| klasifikasi_error_pg("gagal memperbarui last_seq device", &e))?;

    Ok(())
}
