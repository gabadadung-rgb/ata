//! CLI operator internal untuk mengelola perintah karantina (`quarantined_command`),
//! tindak lanjut uang (*append-only*), dan penyelesaian tanda periksa sesi
//! (`session_review_flag` / `BUG-0014`).
//!
//! Sub-perintah:
//! - `ata-karantina lihat --tenant-id <uuid> [--semua]`
//! - `ata-karantina lewati --tenant-id <uuid> --device-id <uuid> --seq <n> \
//!     --operator <nama/id> --approved-by <uuid> --approval-note <teks> \
//!     --skip-reason <teks> [--rantai-putus] [--izinkan-lewat-fk-produk] \
//!     [--izinkan-lewat-session-open] [--izinkan-lewat-byte-rusak] [--ya]`
//!   (tanpa `--ya`, hanya menampilkan pratinjau tanpa menulis ke database)
//! - `ata-karantina tindak-lanjut lihat --tenant-id <uuid> --device-id <uuid> --seq <n>`
//! - `ata-karantina tindak-lanjut tambah --tenant-id <uuid> --device-id <uuid> --seq <n> \
//!     --status <status> [--amount-rupiah <n>] --note <teks> \
//!     --operator <nama/id> --approved-by <uuid> --approval-note <teks>`
//! - `ata-karantina review-sesi lihat --tenant-id <uuid> [--semua]`
//! - `ata-karantina review-sesi selesaikan --tenant-id <uuid> --device-id <uuid> --seq <n> \
//!     --operator <nama/id> --approved-by <uuid> --approval-note <teks> \
//!     --resolution-note <teks>`

use ata_server::karantina::{
    ParameterLewati, ParameterSelesaikanReviewSesi, ParameterTindakLanjut, StatusTindakLanjut,
    daftar_karantina, daftar_review_sesi, daftar_tindak_lanjut, lewati_karantina, pratinjau_lewati,
    selesaikan_review_sesi, tambah_tindak_lanjut,
};
use ata_server::store::StorePg;
use deadpool_postgres::{Config, Runtime};
use std::env;
use std::process::ExitCode;
use tokio_postgres::NoTls;
use uuid::Uuid;

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(err) = jalankan().await {
        eprintln!("ata-karantina gagal: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn buat_store() -> Result<StorePg, String> {
    let db_url = env::var("ATA_DATABASE_URL")
        .map_err(|_| "variabel ATA_DATABASE_URL wajib diisi (peran ata_app)".to_owned())?;
    let mut cfg = Config::new();
    cfg.url = Some(db_url);
    let pool = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .map_err(|e| format!("gagal membuat pool PostgreSQL: {e}"))?;
    Ok(StorePg::baru(pool))
}

fn ambil_nilai(iter: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    iter.next()
        .ok_or_else(|| format!("argumen '{flag}' membutuhkan nilai"))
}

fn parse_uuid(flag: &str, nilai: &str) -> Result<Uuid, String> {
    Uuid::parse_str(nilai).map_err(|e| format!("{flag} tidak valid: {e}"))
}

fn parse_i64(flag: &str, nilai: &str) -> Result<i64, String> {
    nilai
        .parse::<i64>()
        .map_err(|e| format!("{flag} bukan bilangan bulat valid: {e}"))
}

async fn jalankan() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let Some(perintah) = args.next() else {
        return Err(
            "perintah wajib diisi: lihat | lewati | tindak-lanjut | review-sesi".to_owned(),
        );
    };
    let store = buat_store().await?;

    match perintah.as_str() {
        "lihat" => {
            let mut tenant_id = None;
            let mut semua = false;
            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--tenant-id" => {
                        tenant_id = Some(parse_uuid(
                            "--tenant-id",
                            &ambil_nilai(&mut args, "--tenant-id")?,
                        )?)
                    }
                    "--semua" => semua = true,
                    lain => return Err(format!("flag tidak dikenal: {lain}")),
                }
            }
            let tid = tenant_id.ok_or_else(|| "--tenant-id wajib diisi".to_owned())?;
            let daftar = daftar_karantina(&store, tid, semua)
                .await
                .map_err(|e| e.to_string())?;
            if daftar.is_empty() {
                println!("Tidak ada perintah karantina.");
                return Ok(());
            }
            for item in daftar {
                let status = if item.skipped_at.is_some() {
                    "DILEWATI"
                } else {
                    "TERTAHAN"
                };
                println!(
                    "[{status}] device={} seq={} jenis={} {} reason={}",
                    item.device_id,
                    item.device_seq,
                    item.ringkasan_uang.jenis_perintah,
                    item.ringkasan_uang.keterangan,
                    item.reason
                );
                if let Some(at) = item.skipped_at {
                    println!(
                        "  dilewati_pada={at} operator={} approved_by={} chain_broken={} approval_note={} skip_reason={}",
                        item.executed_by_operator.unwrap_or_default(),
                        item.skipped_by.map(|u| u.to_string()).unwrap_or_default(),
                        item.chain_broken,
                        item.approval_note.unwrap_or_default(),
                        item.skip_reason.unwrap_or_default(),
                    );
                }
            }
            Ok(())
        }
        "lewati" => {
            let mut tenant_id = None;
            let mut device_id = None;
            let mut seq = None;
            let mut operator = None;
            let mut approved_by = None;
            let mut approval_note = None;
            let mut skip_reason = None;
            let mut chain_broken = false;
            let mut izinkan_fk = false;
            let mut izinkan_open = false;
            let mut izinkan_byte_rusak = false;
            let mut konfirmasi_ya = false;

            while let Some(flag) = args.next() {
                match flag.as_str() {
                    "--tenant-id" => {
                        tenant_id = Some(parse_uuid(
                            "--tenant-id",
                            &ambil_nilai(&mut args, "--tenant-id")?,
                        )?)
                    }
                    "--device-id" => {
                        device_id = Some(parse_uuid(
                            "--device-id",
                            &ambil_nilai(&mut args, "--device-id")?,
                        )?)
                    }
                    "--seq" => seq = Some(parse_i64("--seq", &ambil_nilai(&mut args, "--seq")?)?),
                    "--operator" => operator = Some(ambil_nilai(&mut args, "--operator")?),
                    "--approved-by" => {
                        approved_by = Some(parse_uuid(
                            "--approved-by",
                            &ambil_nilai(&mut args, "--approved-by")?,
                        )?)
                    }
                    "--approval-note" => {
                        approval_note = Some(ambil_nilai(&mut args, "--approval-note")?)
                    }
                    "--skip-reason" => skip_reason = Some(ambil_nilai(&mut args, "--skip-reason")?),
                    "--rantai-putus" => chain_broken = true,
                    "--izinkan-lewat-fk-produk" => izinkan_fk = true,
                    "--izinkan-lewat-session-open" => izinkan_open = true,
                    "--izinkan-lewat-byte-rusak" => izinkan_byte_rusak = true,
                    "--ya" => konfirmasi_ya = true,
                    lain => return Err(format!("flag tidak dikenal: {lain}")),
                }
            }

            let param = ParameterLewati {
                tenant_id: tenant_id.ok_or_else(|| "--tenant-id wajib diisi".to_owned())?,
                device_id: device_id.ok_or_else(|| "--device-id wajib diisi".to_owned())?,
                device_seq: seq.ok_or_else(|| "--seq wajib diisi".to_owned())?,
                executed_by_operator: operator
                    .ok_or_else(|| "--operator wajib diisi".to_owned())?,
                approved_by: approved_by.ok_or_else(|| "--approved-by wajib diisi".to_owned())?,
                approval_note: approval_note
                    .ok_or_else(|| "--approval-note wajib diisi".to_owned())?,
                skip_reason: skip_reason.ok_or_else(|| "--skip-reason wajib diisi".to_owned())?,
                chain_broken,
                izinkan_lewat_fk_produk: izinkan_fk,
                izinkan_lewat_session_open: izinkan_open,
                izinkan_lewat_byte_rusak: izinkan_byte_rusak,
            };

            if !konfirmasi_ya {
                let pratinjau = pratinjau_lewati(&store, &param)
                    .await
                    .map_err(|e| e.to_string())?;
                println!("PRATINJAU (belum ada data yang ditulis ke database):");
                println!("  toko={}", pratinjau.tenant_id);
                println!("  perangkat={}", pratinjau.device_id);
                println!("  seq={}", pratinjau.device_seq);
                println!("  jenis={}", pratinjau.jenis_perintah);
                println!("  rupiah={}", pratinjau.keterangan_uang);
                println!("  alasan_karantina={}", pratinjau.reason);
                println!("  alasan_lewati={}", pratinjau.skip_reason);
                println!("  operator={}", pratinjau.executed_by_operator);
                println!("  approved_by={}", pratinjau.approved_by);
                println!("  approval_note={}", pratinjau.approval_note);
                println!("  chain_broken={}", pratinjau.chain_broken);
                if let Some(p) = pratinjau.peringatan {
                    eprintln!("{p}");
                }
                println!("Jalankan ulang perintah yang sama dengan flag --ya untuk menerapkan.");
                return Ok(());
            }

            let hasil = lewati_karantina(&store, param)
                .await
                .map_err(|e| e.to_string())?;

            println!(
                "Karantina dilewati: device={} seq={} last_seq_baru={} jenis={} {} chain_broken={}",
                hasil.device_id,
                hasil.device_seq,
                hasil.last_seq_baru,
                hasil.jenis_perintah,
                hasil.keterangan_uang,
                hasil.chain_broken
            );
            if let Some(p) = hasil.peringatan {
                eprintln!("{p}");
            }
            Ok(())
        }
        "tindak-lanjut" => {
            let Some(sub) = args.next() else {
                return Err("sub-perintah tindak-lanjut wajib: lihat | tambah".to_owned());
            };
            match sub.as_str() {
                "lihat" => {
                    let mut tenant_id = None;
                    let mut device_id = None;
                    let mut seq = None;
                    while let Some(flag) = args.next() {
                        match flag.as_str() {
                            "--tenant-id" => {
                                tenant_id = Some(parse_uuid(
                                    "--tenant-id",
                                    &ambil_nilai(&mut args, "--tenant-id")?,
                                )?)
                            }
                            "--device-id" => {
                                device_id = Some(parse_uuid(
                                    "--device-id",
                                    &ambil_nilai(&mut args, "--device-id")?,
                                )?)
                            }
                            "--seq" => {
                                seq = Some(parse_i64("--seq", &ambil_nilai(&mut args, "--seq")?)?)
                            }
                            lain => return Err(format!("flag tidak dikenal: {lain}")),
                        }
                    }
                    let daftar = daftar_tindak_lanjut(
                        &store,
                        tenant_id.ok_or_else(|| "--tenant-id wajib diisi".to_owned())?,
                        device_id.ok_or_else(|| "--device-id wajib diisi".to_owned())?,
                        seq.ok_or_else(|| "--seq wajib diisi".to_owned())?,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    for item in daftar {
                        println!(
                            "id={} status={} amount_rupiah={:?} operator={} approved_by={} approval_note={} note={} at={}",
                            item.followup_id,
                            item.status,
                            item.amount_rupiah,
                            item.recorded_by_operator,
                            item.approved_by,
                            item.approval_note,
                            item.note,
                            item.recorded_at
                        );
                    }
                    Ok(())
                }
                "tambah" => {
                    let mut tenant_id = None;
                    let mut device_id = None;
                    let mut seq = None;
                    let mut status = None;
                    let mut amount_rupiah = None;
                    let mut note = None;
                    let mut operator = None;
                    let mut approved_by = None;
                    let mut approval_note = None;
                    while let Some(flag) = args.next() {
                        match flag.as_str() {
                            "--tenant-id" => {
                                tenant_id = Some(parse_uuid(
                                    "--tenant-id",
                                    &ambil_nilai(&mut args, "--tenant-id")?,
                                )?)
                            }
                            "--device-id" => {
                                device_id = Some(parse_uuid(
                                    "--device-id",
                                    &ambil_nilai(&mut args, "--device-id")?,
                                )?)
                            }
                            "--seq" => {
                                seq = Some(parse_i64("--seq", &ambil_nilai(&mut args, "--seq")?)?)
                            }
                            "--status" => {
                                status = Some(
                                    StatusTindakLanjut::dari_str(&ambil_nilai(
                                        &mut args, "--status",
                                    )?)
                                    .map_err(|e| e.to_string())?,
                                )
                            }
                            "--amount-rupiah" => {
                                amount_rupiah = Some(parse_i64(
                                    "--amount-rupiah",
                                    &ambil_nilai(&mut args, "--amount-rupiah")?,
                                )?)
                            }
                            "--note" => note = Some(ambil_nilai(&mut args, "--note")?),
                            "--operator" => operator = Some(ambil_nilai(&mut args, "--operator")?),
                            "--approved-by" => {
                                approved_by = Some(parse_uuid(
                                    "--approved-by",
                                    &ambil_nilai(&mut args, "--approved-by")?,
                                )?)
                            }
                            "--approval-note" => {
                                approval_note = Some(ambil_nilai(&mut args, "--approval-note")?)
                            }
                            lain => return Err(format!("flag tidak dikenal: {lain}")),
                        }
                    }
                    let hasil = tambah_tindak_lanjut(
                        &store,
                        ParameterTindakLanjut {
                            tenant_id: tenant_id
                                .ok_or_else(|| "--tenant-id wajib diisi".to_owned())?,
                            device_id: device_id
                                .ok_or_else(|| "--device-id wajib diisi".to_owned())?,
                            device_seq: seq.ok_or_else(|| "--seq wajib diisi".to_owned())?,
                            status: status.ok_or_else(|| "--status wajib diisi".to_owned())?,
                            amount_rupiah,
                            note: note.ok_or_else(|| "--note wajib diisi".to_owned())?,
                            recorded_by_operator: operator
                                .ok_or_else(|| "--operator wajib diisi".to_owned())?,
                            approved_by: approved_by
                                .ok_or_else(|| "--approved-by wajib diisi".to_owned())?,
                            approval_note: approval_note
                                .ok_or_else(|| "--approval-note wajib diisi".to_owned())?,
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    println!(
                        "Tindak lanjut dicatat: followup_id={} status={} at={}",
                        hasil.followup_id, hasil.status, hasil.recorded_at
                    );
                    Ok(())
                }
                lain => Err(format!("sub-perintah tindak-lanjut tidak dikenal: {lain}")),
            }
        }
        "review-sesi" => {
            let Some(sub) = args.next() else {
                return Err("sub-perintah review-sesi wajib: lihat | selesaikan".to_owned());
            };
            match sub.as_str() {
                "lihat" => {
                    let mut tenant_id = None;
                    let mut semua = false;
                    while let Some(flag) = args.next() {
                        match flag.as_str() {
                            "--tenant-id" => {
                                tenant_id = Some(parse_uuid(
                                    "--tenant-id",
                                    &ambil_nilai(&mut args, "--tenant-id")?,
                                )?)
                            }
                            "--semua" => semua = true,
                            lain => return Err(format!("flag tidak dikenal: {lain}")),
                        }
                    }
                    let daftar = daftar_review_sesi(
                        &store,
                        tenant_id.ok_or_else(|| "--tenant-id wajib diisi".to_owned())?,
                        semua,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    if daftar.is_empty() {
                        println!("Tidak ada tanda periksa sesi.");
                        return Ok(());
                    }
                    for item in daftar {
                        let status = if item.resolved_at.is_some() {
                            "SELESAI"
                        } else {
                            "PERLU_CEK"
                        };
                        println!(
                            "[{status}] device={} seq={} session={} amount=Rp{} tgl={} reason={}",
                            item.device_id,
                            item.device_seq,
                            item.session_id,
                            item.amount,
                            item.business_date,
                            item.reason
                        );
                        if let Some(at) = item.resolved_at {
                            println!(
                                "  selesai_pada={at} operator={} approved_by={} approval_note={} note={}",
                                item.executed_by_operator.unwrap_or_default(),
                                item.approved_by.map(|u| u.to_string()).unwrap_or_default(),
                                item.approval_note.unwrap_or_default(),
                                item.resolution_note.unwrap_or_default(),
                            );
                        }
                    }
                    Ok(())
                }
                "selesaikan" => {
                    let mut tenant_id = None;
                    let mut device_id = None;
                    let mut seq = None;
                    let mut operator = None;
                    let mut approved_by = None;
                    let mut approval_note = None;
                    let mut resolution_note = None;
                    while let Some(flag) = args.next() {
                        match flag.as_str() {
                            "--tenant-id" => {
                                tenant_id = Some(parse_uuid(
                                    "--tenant-id",
                                    &ambil_nilai(&mut args, "--tenant-id")?,
                                )?)
                            }
                            "--device-id" => {
                                device_id = Some(parse_uuid(
                                    "--device-id",
                                    &ambil_nilai(&mut args, "--device-id")?,
                                )?)
                            }
                            "--seq" => {
                                seq = Some(parse_i64("--seq", &ambil_nilai(&mut args, "--seq")?)?)
                            }
                            "--operator" => operator = Some(ambil_nilai(&mut args, "--operator")?),
                            "--approved-by" => {
                                approved_by = Some(parse_uuid(
                                    "--approved-by",
                                    &ambil_nilai(&mut args, "--approved-by")?,
                                )?)
                            }
                            "--approval-note" => {
                                approval_note = Some(ambil_nilai(&mut args, "--approval-note")?)
                            }
                            "--resolution-note" => {
                                resolution_note = Some(ambil_nilai(&mut args, "--resolution-note")?)
                            }
                            lain => return Err(format!("flag tidak dikenal: {lain}")),
                        }
                    }
                    selesaikan_review_sesi(
                        &store,
                        ParameterSelesaikanReviewSesi {
                            tenant_id: tenant_id
                                .ok_or_else(|| "--tenant-id wajib diisi".to_owned())?,
                            device_id: device_id
                                .ok_or_else(|| "--device-id wajib diisi".to_owned())?,
                            device_seq: seq.ok_or_else(|| "--seq wajib diisi".to_owned())?,
                            executed_by_operator: operator
                                .ok_or_else(|| "--operator wajib diisi".to_owned())?,
                            approved_by: approved_by
                                .ok_or_else(|| "--approved-by wajib diisi".to_owned())?,
                            approval_note: approval_note
                                .ok_or_else(|| "--approval-note wajib diisi".to_owned())?,
                            resolution_note: resolution_note
                                .ok_or_else(|| "--resolution-note wajib diisi".to_owned())?,
                        },
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                    println!("Tanda periksa sesi berhasil diselesaikan.");
                    Ok(())
                }
                lain => Err(format!("sub-perintah review-sesi tidak dikenal: {lain}")),
            }
        }
        lain => Err(format!(
            "perintah tidak dikenal: '{lain}' (pilih: lihat | lewati | tindak-lanjut | review-sesi)"
        )),
    }
}
