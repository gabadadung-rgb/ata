//! Tes integrasi PostgreSQL 19 untuk tugas `4B.1` Buku Besar.
//!
//! Menguji:
//! - Penanaman 13 bagan akun awal secara idempoten.
//! - Penolakan jurnal tidak seimbang dan jurnal tanpa baris.
//! - Penolakan duplikasi `(tenant_id, source_type, source_id)` dan `reverses_id`.
//! - Penolakan jurnal di luar periode terbuka / periode yang sudah ditutup / periode tumpang tindih.
//! - Penolakan penambahan baris ke jurnal lama di transaksi berbeda.
//! - Penolakan `UPDATE` / `DELETE` pada `journal_entry` dan `journal_line`.
//! - Penolakan `TRUNCATE` untuk peran `ata_app`.
//! - RLS *fail-closed* lintas tenant dan *foreign key* `tenant_id` / `(tenant_id, store_id)`.

use ata_server::akuntansi::{
    AKUN_MVP, BarisJurnalInput, ErrorAkuntansi, JurnalInput, buat_periode_terbuka,
    catat_jurnal_seimbang, seed_akun_mvp, tutup_periode,
};
use std::env;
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

#[tokio::test]
async fn seed_13_akun_mvp_idempoten_dan_tidak_memasukkan_akun_sembako() -> Result<(), String> {
    let admin = konek("ATA_TEST_ADMIN_URL").await?;
    let mut app = konek("ATA_TEST_APP_URL").await?;
    let (tenant_id, _) = buat_tenant_dan_toko(&admin, "Toko CoA", "T-COA").await?;

    assert_eq!(AKUN_MVP.len(), 13);

    let masuk_pertama = seed_akun_mvp(&mut app, tenant_id)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(masuk_pertama, 13);

    let masuk_kedua = seed_akun_mvp(&mut app, tenant_id)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(masuk_kedua, 0);

    set_tenant_sesi(&app, tenant_id).await?;
    let jumlah: i64 = app
        .query_one("SELECT count(*) FROM account", &[])
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert_eq!(jumlah, 13);

    let punya_1210: bool = app
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM account WHERE code = '1210')",
            &[],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert!(punya_1210, "akun 1210 wajib ditanam di 4B.1");

    let punya_sembako: bool = app
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM account WHERE code IN ('1130','1220','1230','2110','2120','4210','4220','4910','5230','5240','5910'))",
            &[],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    assert!(!punya_sembako, "akun sembako belum boleh ditanam di 4B.1");
    Ok(())
}

#[tokio::test]
async fn jurnal_seimbang_lolos_dan_pengaman_jurnal_aktif() {
    let admin = konek("ATA_TEST_ADMIN_URL").await.unwrap();
    let mut app = konek("ATA_TEST_APP_URL").await.unwrap();
    let (tenant_id, store_id) = buat_tenant_dan_toko(&admin, "Toko Jurnal", "T-JRN")
        .await
        .unwrap();

    seed_akun_mvp(&mut app, tenant_id)
        .await
        .expect("seed akun gagal");
    buat_periode_terbuka(&mut app, tenant_id, "2026-12-01", "2026-12-31")
        .await
        .expect("buat periode gagal");

    // 1. Jurnal seimbang lolos.
    let source_id = Uuid::now_v7();
    let entry_id = Uuid::now_v7();
    let jurnal_ok = JurnalInput {
        entry_id,
        store_id,
        posting_date: "2026-12-10".to_owned(),
        source_date: "2026-12-10".to_owned(),
        source_type: "sale_complete".to_owned(),
        source_id,
        rule_version: 1,
        reverses_id: None,
        baris: vec![
            BarisJurnalInput {
                account: "1110".to_owned(),
                debit: 50_000,
                credit: 0,
            },
            BarisJurnalInput {
                account: "4110".to_owned(),
                debit: 0,
                credit: 50_000,
            },
        ],
    };
    catat_jurnal_seimbang(&mut app, tenant_id, &jurnal_ok)
        .await
        .expect("jurnal seimbang harus lolos");

    // 2. Duplikasi (tenant_id, source_type, source_id) ditolak.
    let dup_err = catat_jurnal_seimbang(
        &mut app,
        tenant_id,
        &JurnalInput {
            entry_id: Uuid::now_v7(),
            ..jurnal_ok.clone()
        },
    )
    .await
    .expect_err("duplikasi source_type+source_id wajib ditolak");
    assert!(
        matches!(dup_err, ErrorAkuntansi::Database(_)),
        "expected database error, got: {dup_err}"
    );

    // 3. Jurnal pembalik pertama lolos, pembalik kedua untuk entry yang sama ditolak.
    let rev_ok = JurnalInput {
        entry_id: Uuid::now_v7(),
        store_id,
        posting_date: "2026-12-10".to_owned(),
        source_date: "2026-12-10".to_owned(),
        source_type: "sale_void".to_owned(),
        source_id: Uuid::now_v7(),
        rule_version: 1,
        reverses_id: Some(entry_id),
        baris: vec![
            BarisJurnalInput {
                account: "4110".to_owned(),
                debit: 50_000,
                credit: 0,
            },
            BarisJurnalInput {
                account: "1110".to_owned(),
                debit: 0,
                credit: 50_000,
            },
        ],
    };
    catat_jurnal_seimbang(&mut app, tenant_id, &rev_ok)
        .await
        .expect("pembalik pertama harus lolos");

    let rev_dup_err = catat_jurnal_seimbang(
        &mut app,
        tenant_id,
        &JurnalInput {
            entry_id: Uuid::now_v7(),
            source_id: Uuid::now_v7(),
            ..rev_ok
        },
    )
    .await
    .expect_err("duplikasi reverses_id wajib ditolak");
    assert!(matches!(rev_dup_err, ErrorAkuntansi::Database(_)));

    // 4. Jurnal tidak seimbang ditolak oleh trigger check_balanced saat commit.
    set_tenant_sesi(&app, tenant_id).await.unwrap();
    let tx = app.transaction().await.expect("gagal mulai tx");
    let bad_entry = Uuid::now_v7();
    tx.execute(
        "INSERT INTO journal_entry (tenant_id, entry_id, store_id, posting_date, source_date, source_type, source_id, rule_version)
         VALUES ($1, $2, $3, '2026-12-10'::date, '2026-12-10'::date, 'uji_tidak_seimbang', $4, 1)",
        &[&tenant_id, &bad_entry, &store_id, &Uuid::now_v7()],
    )
    .await
    .expect("insert header harus diterima sebelum commit");
    tx.execute(
        "INSERT INTO journal_line (tenant_id, entry_id, line_no, account, debit, credit) VALUES ($1, $2, 1, '1110', 1000, 0)",
        &[&tenant_id, &bad_entry],
    )
    .await
    .expect("insert line 1");
    tx.execute(
        "INSERT INTO journal_line (tenant_id, entry_id, line_no, account, debit, credit) VALUES ($1, $2, 2, '4110', 0, 900)",
        &[&tenant_id, &bad_entry],
    )
    .await
    .expect("insert line 2");
    tx.commit()
        .await
        .expect_err("commit jurnal tidak seimbang wajib gagal");

    // 5. Jurnal tanpa baris ditolak saat commit.
    let tx_kosong = app.transaction().await.expect("gagal mulai tx kosong");
    tx_kosong
        .execute(
            "INSERT INTO journal_entry (tenant_id, entry_id, store_id, posting_date, source_date, source_type, source_id, rule_version)
             VALUES ($1, $2, $3, '2026-12-10'::date, '2026-12-10'::date, 'uji_kosong', $4, 1)",
            &[&tenant_id, &Uuid::now_v7(), &store_id, &Uuid::now_v7()],
        )
        .await
        .expect("insert header kosong");
    tx_kosong
        .commit()
        .await
        .expect_err("commit jurnal tanpa baris wajib gagal");

    // 6. Tambah baris ke jurnal lama di transaksi berbeda ditolak (check_same_tx).
    app.execute(
        "INSERT INTO journal_line (tenant_id, entry_id, line_no, account, debit, credit) VALUES ($1, $2, 99, '1110', 100, 0)",
        &[&tenant_id, &entry_id],
    )
    .await
    .expect_err("tambah baris di tx berbeda wajib ditolak");

    // 7. Baris invalid (debit & credit keduanya 0, keduanya > 0, atau negatif) ditolak.
    let tx_inv = app.transaction().await.expect("gagal mulai tx inv");
    let inv_entry = Uuid::now_v7();
    tx_inv
        .execute(
            "INSERT INTO journal_entry (tenant_id, entry_id, store_id, posting_date, source_date, source_type, source_id, rule_version)
             VALUES ($1, $2, $3, '2026-12-10'::date, '2026-12-10'::date, 'uji_inv', $4, 1)",
            &[&tenant_id, &inv_entry, &store_id, &Uuid::now_v7()],
        )
        .await
        .expect("insert header inv");
    tx_inv
        .execute(
            "INSERT INTO journal_line (tenant_id, entry_id, line_no, account, debit, credit) VALUES ($1, $2, 1, '1110', 100, 100)",
            &[&tenant_id, &inv_entry],
        )
        .await
        .expect_err("debit dan credit keduanya > 0 wajib ditolak");
    tx_inv.rollback().await.expect("rollback tx inv");

    // 8. UPDATE dan DELETE pada journal_entry dan journal_line ditolak (entry_frozen / line_frozen).
    app.execute(
        "UPDATE journal_entry SET rule_version = 2 WHERE entry_id = $1",
        &[&entry_id],
    )
    .await
    .expect_err("UPDATE journal_entry wajib ditolak");
    app.execute(
        "DELETE FROM journal_entry WHERE entry_id = $1",
        &[&entry_id],
    )
    .await
    .expect_err("DELETE journal_entry wajib ditolak");
    app.execute(
        "UPDATE journal_line SET debit = 999 WHERE entry_id = $1",
        &[&entry_id],
    )
    .await
    .expect_err("UPDATE journal_line wajib ditolak");
    app.execute("DELETE FROM journal_line WHERE entry_id = $1", &[&entry_id])
        .await
        .expect_err("DELETE journal_line wajib ditolak");

    // 9. TRUNCATE ditolak untuk ata_app.
    app.execute("TRUNCATE TABLE journal_line", &[])
        .await
        .expect_err("TRUNCATE journal_line wajib ditolak untuk ata_app");
    app.execute("TRUNCATE TABLE journal_entry", &[])
        .await
        .expect_err("TRUNCATE journal_entry wajib ditolak untuk ata_app");
}

#[tokio::test]
async fn periode_tumpang_tindih_dan_tertutup_ditolak() {
    let admin = konek("ATA_TEST_ADMIN_URL").await.unwrap();
    let mut app = konek("ATA_TEST_APP_URL").await.unwrap();
    let (tenant_id, store_id) = buat_tenant_dan_toko(&admin, "Toko Periode", "T-PRD")
        .await
        .unwrap();

    seed_akun_mvp(&mut app, tenant_id).await.expect("seed akun");
    buat_periode_terbuka(&mut app, tenant_id, "2026-12-01", "2026-12-31")
        .await
        .expect("buat periode desember");

    // Tumpang tindih wajib ditolak oleh EXCLUDE USING gist.
    buat_periode_terbuka(&mut app, tenant_id, "2026-12-15", "2027-01-15")
        .await
        .expect_err("periode tumpang tindih wajib ditolak");

    // Jurnal di luar periode yang dibuat wajib ditolak.
    let err_belum_ada = catat_jurnal_seimbang(
        &mut app,
        tenant_id,
        &JurnalInput {
            entry_id: Uuid::now_v7(),
            store_id,
            posting_date: "2027-01-05".to_owned(),
            source_date: "2027-01-05".to_owned(),
            source_type: "sale_complete".to_owned(),
            source_id: Uuid::now_v7(),
            rule_version: 1,
            reverses_id: None,
            baris: vec![
                BarisJurnalInput {
                    account: "1110".to_owned(),
                    debit: 1000,
                    credit: 0,
                },
                BarisJurnalInput {
                    account: "4110".to_owned(),
                    debit: 0,
                    credit: 1000,
                },
            ],
        },
    )
    .await
    .expect_err("jurnal di luar periode wajib ditolak");
    assert!(matches!(err_belum_ada, ErrorAkuntansi::Database(_)));

    // Tutup periode desember, lalu jurnal ke tanggal desember wajib ditolak.
    tutup_periode(&mut app, tenant_id, "2026-12-01")
        .await
        .expect("tutup periode desember harus lolos");

    let err_tutup = catat_jurnal_seimbang(
        &mut app,
        tenant_id,
        &JurnalInput {
            entry_id: Uuid::now_v7(),
            store_id,
            posting_date: "2026-12-20".to_owned(),
            source_date: "2026-12-20".to_owned(),
            source_type: "sale_complete".to_owned(),
            source_id: Uuid::now_v7(),
            rule_version: 1,
            reverses_id: None,
            baris: vec![
                BarisJurnalInput {
                    account: "1110".to_owned(),
                    debit: 1000,
                    credit: 0,
                },
                BarisJurnalInput {
                    account: "4110".to_owned(),
                    debit: 0,
                    credit: 1000,
                },
            ],
        },
    )
    .await
    .expect_err("jurnal ke periode tertutup wajib ditolak");
    assert!(matches!(err_tutup, ErrorAkuntansi::Database(_)));
}

#[tokio::test]
async fn rls_fail_closed_dan_fk_tenant_toko() {
    let admin = konek("ATA_TEST_ADMIN_URL").await.unwrap();
    let app_tanpa_tenant = konek("ATA_TEST_APP_URL").await.unwrap();
    let mut app_a = konek("ATA_TEST_APP_URL").await.unwrap();
    let mut app_b = konek("ATA_TEST_APP_URL").await.unwrap();

    let (tenant_a, store_a) = buat_tenant_dan_toko(&admin, "Tenant A", "TA")
        .await
        .unwrap();
    let (tenant_b, store_b) = buat_tenant_dan_toko(&admin, "Tenant B", "TB")
        .await
        .unwrap();

    // 1. Tanpa app.tenant_id, query wajib gagal (fail-closed).
    app_tanpa_tenant
        .query("SELECT * FROM account", &[])
        .await
        .expect_err("akses tanpa app.tenant_id wajib gagal");
    app_tanpa_tenant
        .query("SELECT * FROM journal_entry", &[])
        .await
        .expect_err("akses journal_entry tanpa app.tenant_id wajib gagal");

    // 2. Siapkan data Tenant A & Tenant B.
    seed_akun_mvp(&mut app_a, tenant_a).await.expect("seed A");
    seed_akun_mvp(&mut app_b, tenant_b).await.expect("seed B");
    buat_periode_terbuka(&mut app_a, tenant_a, "2026-12-01", "2026-12-31")
        .await
        .expect("periode A");

    catat_jurnal_seimbang(
        &mut app_a,
        tenant_a,
        &JurnalInput {
            entry_id: Uuid::now_v7(),
            store_id: store_a,
            posting_date: "2026-12-10".to_owned(),
            source_date: "2026-12-10".to_owned(),
            source_type: "sale_complete".to_owned(),
            source_id: Uuid::now_v7(),
            rule_version: 1,
            reverses_id: None,
            baris: vec![
                BarisJurnalInput {
                    account: "1110".to_owned(),
                    debit: 20_000,
                    credit: 0,
                },
                BarisJurnalInput {
                    account: "4110".to_owned(),
                    debit: 0,
                    credit: 20_000,
                },
            ],
        },
    )
    .await
    .expect("jurnal A");

    // 3. Tenant B tidak boleh melihat jurnal Tenant A.
    set_tenant_sesi(&app_b, tenant_b).await.unwrap();
    let jumlah_jurnal_di_b: i64 = app_b
        .query_one("SELECT count(*) FROM journal_entry", &[])
        .await
        .expect("hitung jurnal B")
        .get(0);
    assert_eq!(jumlah_jurnal_di_b, 0);

    // 4. FK (tenant_id, store_id) menolak toko milik Tenant B di jurnal Tenant A.
    let err_fk_toko = catat_jurnal_seimbang(
        &mut app_a,
        tenant_a,
        &JurnalInput {
            entry_id: Uuid::now_v7(),
            store_id: store_b,
            posting_date: "2026-12-10".to_owned(),
            source_date: "2026-12-10".to_owned(),
            source_type: "sale_complete".to_owned(),
            source_id: Uuid::now_v7(),
            rule_version: 1,
            reverses_id: None,
            baris: vec![
                BarisJurnalInput {
                    account: "1110".to_owned(),
                    debit: 5_000,
                    credit: 0,
                },
                BarisJurnalInput {
                    account: "4110".to_owned(),
                    debit: 0,
                    credit: 5_000,
                },
            ],
        },
    )
    .await
    .expect_err("store_id tenant lain wajib ditolak FK");
    assert!(matches!(err_fk_toko, ErrorAkuntansi::Database(_)));

    // 5. FK tenant_id menolak tenant fiktif pada account (dicek lewat admin).
    let tenant_palsu = Uuid::now_v7();
    admin
        .execute(
            "INSERT INTO account (tenant_id, code, name, kind) VALUES ($1, '1110', 'Palsu', 'asset')",
            &[&tenant_palsu],
        )
        .await
        .expect_err("tenant_id fiktif wajib ditolak FK");
}
