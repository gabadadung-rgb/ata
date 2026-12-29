//! Tes integrasi PostgreSQL 19 tambahan untuk pengaman `accounting_period`
//! dan kondisi balap paralel `tutup_periode` vs `catat_jurnal_seimbang`.

use ata_server::akuntansi::{
    BarisJurnalInput, JurnalInput, buat_periode_terbuka, catat_jurnal_seimbang, seed_akun_mvp,
    tutup_periode,
};
use std::env;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Barrier, oneshot};
use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

async fn konek(var_env: &str) -> Result<Client, String> {
    let url = env::var(var_env).map_err(|e| format!("env {var_env} wajib diset: {e}"))?;
    let (client, conn) = tokio_postgres::connect(&url, NoTls)
        .await
        .map_err(|e| format!("gagal konek PostgreSQL uji: {e}"))?;
    tokio::spawn(async move {
        if let Err(err) = conn.await {
            eprintln!("koneksi PG terputus: {err}");
        }
    });
    Ok(client)
}

async fn buat_tenant_dan_toko(
    admin: &Client,
    nama: &str,
    kode_toko: &str,
) -> Result<(Uuid, Uuid), String> {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 0, $2)",
            &[&tenant_id, &nama],
        )
        .await
        .map_err(|e| format!("gagal membuat tenant uji: {e}"))?;
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &kode_toko],
        )
        .await
        .map_err(|e| format!("gagal membuat toko uji: {e}"))?;
    Ok((tenant_id, store_id))
}

async fn set_tenant_sesi(client: &Client, tenant_id: Uuid) -> Result<(), String> {
    client
        .execute(
            "SELECT set_config('app.tenant_id', $1, false)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| format!("gagal menyetel app.tenant_id: {e}"))?;
    Ok(())
}

fn contoh_jurnal(store_id: Uuid, posting_date: &str, nominal: i64) -> JurnalInput {
    JurnalInput {
        entry_id: Uuid::now_v7(),
        store_id,
        posting_date: posting_date.to_owned(),
        source_date: posting_date.to_owned(),
        source_type: "sale_complete".to_owned(),
        source_id: Uuid::now_v7(),
        rule_version: 1,
        reverses_id: None,
        baris: vec![
            BarisJurnalInput {
                account: "1110".to_owned(),
                debit: nominal,
                credit: 0,
            },
            BarisJurnalInput {
                account: "4110".to_owned(),
                debit: 0,
                credit: nominal,
            },
        ],
    }
}

#[tokio::test]
async fn pengaman_accounting_period_tolak_buka_ulang_ubah_tanggal_dan_ubah_tenant()
-> Result<(), String> {
    let admin = konek("ATA_TEST_ADMIN_URL").await?;
    let mut app = konek("ATA_TEST_APP_URL").await?;
    let (tenant_a, store_a) = buat_tenant_dan_toko(&admin, "Toko A", "TPA").await?;
    let (tenant_b, _) = buat_tenant_dan_toko(&admin, "Toko B", "TPB").await?;

    seed_akun_mvp(&mut app, tenant_a)
        .await
        .map_err(|e| e.to_string())?;
    buat_periode_terbuka(&mut app, tenant_a, "2026-12-01", "2026-12-31")
        .await
        .map_err(|e| e.to_string())?;

    // Pastikan jurnal normal (yang memakai SELECT ... FOR SHARE) tetap berjalan.
    catat_jurnal_seimbang(
        &mut app,
        tenant_a,
        &contoh_jurnal(store_a, "2026-12-10", 15_000),
    )
    .await
    .map_err(|e| e.to_string())?;

    // Pada periode terbuka pun, ata_app tidak boleh mengubah start_date, end_date, atau tenant_id.
    set_tenant_sesi(&app, tenant_a).await?;
    let err_start_terbuka = app
        .execute(
            "UPDATE accounting_period SET start_date = '2026-11-01'::text::date WHERE tenant_id = $1",
            &[&tenant_a],
        )
        .await;
    assert!(
        err_start_terbuka.is_err(),
        "ata_app tidak boleh mengubah start_date periode terbuka"
    );

    let err_end_terbuka = app
        .execute(
            "UPDATE accounting_period SET end_date = '2027-01-10'::text::date WHERE tenant_id = $1",
            &[&tenant_a],
        )
        .await;
    assert!(
        err_end_terbuka.is_err(),
        "ata_app tidak boleh mengubah end_date periode terbuka"
    );

    let err_tenant_terbuka = app
        .execute(
            "UPDATE accounting_period SET tenant_id = $2 WHERE tenant_id = $1",
            &[&tenant_a, &tenant_b],
        )
        .await;
    assert!(
        err_tenant_terbuka.is_err(),
        "ata_app tidak boleh mengubah tenant_id periode terbuka"
    );

    // Pastikan ata_app juga boleh menjalankan SELECT ... FOR SHARE secara langsung.
    let tx_share = app.transaction().await.map_err(|e| e.to_string())?;
    tx_share
        .execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_a.to_string()],
        )
        .await
        .map_err(|e| e.to_string())?;
    let ada: i64 = tx_share
        .query_one(
            "SELECT count(*) FROM (SELECT 1 FROM accounting_period WHERE tenant_id = $1 AND closed_at IS NULL FOR SHARE) s",
            &[&tenant_a],
        )
        .await
        .map_err(|e| format!("SELECT ... FOR SHARE oleh ata_app gagal: {e}"))?
        .get(0);
    assert_eq!(ada, 1);
    tx_share.commit().await.map_err(|e| e.to_string())?;

    // Tutup periode lewat fungsi resmi (hanya mengubah closed_at NULL -> timestamptz).
    tutup_periode(&mut app, tenant_a, "2026-12-01")
        .await
        .map_err(|e| e.to_string())?;

    // Setelah ditutup, ata_app tidak boleh membuka kembali atau mengubah tanggal / tenant_id.
    let err_buka_ulang = app
        .execute(
            "UPDATE accounting_period SET closed_at = NULL WHERE tenant_id = $1 AND start_date = '2026-12-01'::text::date",
            &[&tenant_a],
        )
        .await;
    assert!(
        err_buka_ulang.is_err(),
        "ata_app tidak boleh membuka kembali periode yang sudah ditutup"
    );

    let err_ubah_closed_at = app
        .execute(
            "UPDATE accounting_period SET closed_at = now() WHERE tenant_id = $1 AND start_date = '2026-12-01'::text::date",
            &[&tenant_a],
        )
        .await;
    assert!(
        err_ubah_closed_at.is_err(),
        "ata_app tidak boleh menimpa closed_at periode yang sudah ditutup"
    );

    let err_start_tutup = app
        .execute(
            "UPDATE accounting_period SET start_date = '2026-11-01'::text::date WHERE tenant_id = $1",
            &[&tenant_a],
        )
        .await;
    assert!(
        err_start_tutup.is_err(),
        "ata_app tidak boleh mengubah start_date periode tertutup"
    );

    let err_end_tutup = app
        .execute(
            "UPDATE accounting_period SET end_date = '2027-01-10'::text::date WHERE tenant_id = $1",
            &[&tenant_a],
        )
        .await;
    assert!(
        err_end_tutup.is_err(),
        "ata_app tidak boleh mengubah end_date periode tertutup"
    );

    let err_tenant_tutup = app
        .execute(
            "UPDATE accounting_period SET tenant_id = $2 WHERE tenant_id = $1",
            &[&tenant_a, &tenant_b],
        )
        .await;
    assert!(
        err_tenant_tutup.is_err(),
        "ata_app tidak boleh mengubah tenant_id periode tertutup"
    );

    // Bahkan peran admin (pemilik tabel) pun tetap diblokir oleh trigger.
    let err_admin_buka_ulang = admin
        .execute(
            "UPDATE accounting_period SET closed_at = NULL WHERE tenant_id = $1 AND start_date = '2026-12-01'::text::date",
            &[&tenant_a],
        )
        .await;
    assert!(
        err_admin_buka_ulang.is_err(),
        "trigger wajib menolak buka ulang periode bahkan oleh admin"
    );

    let err_admin_ubah_end = admin
        .execute(
            "UPDATE accounting_period SET end_date = '2027-01-05'::text::date WHERE tenant_id = $1 AND start_date = '2026-12-01'::text::date",
            &[&tenant_a],
        )
        .await;
    assert!(
        err_admin_ubah_end.is_err(),
        "trigger wajib menolak ubah end_date periode bahkan oleh admin"
    );

    Ok(())
}

#[tokio::test]
async fn balapan_paralel_tutup_periode_dan_catat_jurnal() -> Result<(), String> {
    let admin = konek("ATA_TEST_ADMIN_URL").await?;

    // Bagian A: 20 putaran balapan serentak memakai Barrier.
    for putaran in 0..20 {
        let (tenant_id, store_id) = buat_tenant_dan_toko(
            &admin,
            &format!("Toko Balap {putaran}"),
            &format!("TB{putaran}"),
        )
        .await?;
        let mut setup = konek("ATA_TEST_APP_URL").await?;
        seed_akun_mvp(&mut setup, tenant_id)
            .await
            .map_err(|e| e.to_string())?;
        buat_periode_terbuka(&mut setup, tenant_id, "2026-12-01", "2026-12-31")
            .await
            .map_err(|e| e.to_string())?;

        let barrier = Arc::new(Barrier::new(2));
        let b_tutup = Arc::clone(&barrier);
        let b_jurnal = Arc::clone(&barrier);

        let jurnal = contoh_jurnal(store_id, "2026-12-15", 25_000);
        let h_tutup = tokio::spawn(async move {
            let mut c = konek("ATA_TEST_APP_URL").await?;
            b_tutup.wait().await;
            tutup_periode(&mut c, tenant_id, "2026-12-01")
                .await
                .map_err(|e| e.to_string())
        });

        let h_jurnal = tokio::spawn(async move {
            let mut c = konek("ATA_TEST_APP_URL").await?;
            b_jurnal.wait().await;
            catat_jurnal_seimbang(&mut c, tenant_id, &jurnal)
                .await
                .map_err(|e| e.to_string())
        });

        let hasil_tutup = h_tutup.await.map_err(|e| e.to_string())?;
        let hasil_jurnal = h_jurnal.await.map_err(|e| e.to_string())?;

        assert!(
            hasil_tutup.is_ok(),
            "tutup_periode wajib selalu berhasil di putaran {putaran}: {hasil_tutup:?}"
        );

        let jumlah_jurnal: i64 = admin
            .query_one(
                "SELECT count(*) FROM journal_entry WHERE tenant_id = $1",
                &[&tenant_id],
            )
            .await
            .map_err(|e| e.to_string())?
            .get(0);

        match hasil_jurnal {
            Ok(()) => assert_eq!(
                jumlah_jurnal, 1,
                "jurnal lolos maka tepat 1 baris harus tersimpan"
            ),
            Err(pesan) => {
                assert!(
                    pesan.contains("periode tertutup atau belum dibuat"),
                    "error jurnal tidak terduga pada putaran {putaran}: {pesan}"
                );
                assert_eq!(
                    jumlah_jurnal, 0,
                    "jurnal ditolak maka tidak boleh ada baris tersimpan"
                );
            }
        }
    }

    // Bagian B: Pastikan FOR SHARE benar-benar menahan tutup_periode sampai transaksi jurnal commit.
    let (tenant_id, store_id) = buat_tenant_dan_toko(&admin, "Toko Lock", "TLK").await?;
    let mut setup = konek("ATA_TEST_APP_URL").await?;
    seed_akun_mvp(&mut setup, tenant_id)
        .await
        .map_err(|e| e.to_string())?;
    buat_periode_terbuka(&mut setup, tenant_id, "2026-12-01", "2026-12-31")
        .await
        .map_err(|e| e.to_string())?;

    let (siap_tx, siap_rx) = oneshot::channel::<()>();
    let (lanjut_tx, lanjut_rx) = oneshot::channel::<()>();

    let entry_id = Uuid::now_v7();
    let h_jurnal_tahan = tokio::spawn(async move {
        let mut c = konek("ATA_TEST_APP_URL").await?;
        let tx = c.transaction().await.map_err(|e| e.to_string())?;
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO journal_entry (tenant_id, entry_id, store_id, posting_date, source_date, source_type, source_id, rule_version)
             VALUES ($1, $2, $3, '2026-12-15'::text::date, '2026-12-15'::text::date, 'sale_complete', $4, 1)",
            &[&tenant_id, &entry_id, &store_id, &Uuid::now_v7()],
        )
        .await
        .map_err(|e| e.to_string())?;
        // Beri tahu task tutup_periode bahwa FOR SHARE sudah dipegang.
        let _ = siap_tx.send(());
        let _ = lanjut_rx.await;
        tx.execute(
            "INSERT INTO journal_line (tenant_id, entry_id, line_no, account, debit, credit) VALUES ($1, $2, 1, '1110', 1000, 0)",
            &[&tenant_id, &entry_id],
        )
        .await
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO journal_line (tenant_id, entry_id, line_no, account, debit, credit) VALUES ($1, $2, 2, '4110', 0, 1000)",
            &[&tenant_id, &entry_id],
        )
        .await
        .map_err(|e| e.to_string())?;
        tx.commit().await.map_err(|e| e.to_string())?;
        Ok::<(), String>(())
    });

    siap_rx.await.map_err(|e| e.to_string())?;

    let mut c_tutup = konek("ATA_TEST_APP_URL").await?;
    let mut tutup_fut = Box::pin(tutup_periode(&mut c_tutup, tenant_id, "2026-12-01"));

    // Selama jurnal belum commit, tutup_periode harus tertahan oleh kunci FOR SHARE.
    let tertahan = tokio::time::timeout(Duration::from_millis(250), &mut tutup_fut).await;
    assert!(
        tertahan.is_err(),
        "tutup_periode tidak boleh mendahului transaksi jurnal yang sedang memegang FOR SHARE"
    );

    // Lepas transaksi jurnal agar commit, lalu tutup_periode wajib selesai sukses.
    let _ = lanjut_tx.send(());
    h_jurnal_tahan.await.map_err(|e| e.to_string())??;
    tutup_fut.await.map_err(|e| e.to_string())?;

    Ok(())
}
