//! Tes integrasi PostgreSQL 19 untuk impor CSV produk dan stok awal (tugas 3.4).
//!
//! Dijalankan oleh job CI `skema-pg19` dengan:
//!   `cargo test -p ata-server --test impor_csv_pg --features pg-tests`

use ata_server::store::{ErrorImporCsv, StorePg};
use deadpool_postgres::{Config, Runtime};
use std::env;
use std::sync::Arc;
use tokio_postgres::NoTls;
use uuid::Uuid;

struct LingkunganUji {
    admin: tokio_postgres::Client,
    pool_app: deadpool_postgres::Pool,
    store: Arc<StorePg>,
}

struct FixtureToko {
    tenant_id: Uuid,
    store_id: Uuid,
    owner_id: Uuid,
    cashier_id: Uuid,
}

async fn siapkan_lingkungan() -> LingkunganUji {
    let admin_url = env::var("ATA_TEST_ADMIN_URL")
        .expect("ATA_TEST_ADMIN_URL wajib diset untuk tes integrasi PG 19");
    let app_url = env::var("ATA_TEST_APP_URL")
        .expect("ATA_TEST_APP_URL wajib diset untuk tes integrasi PG 19");

    let (admin, admin_conn) = tokio_postgres::connect(&admin_url, NoTls)
        .await
        .expect("gagal konek admin ke PostgreSQL 19");
    tokio::spawn(async move {
        if let Err(err) = admin_conn.await {
            eprintln!("koneksi admin terputus: {err}");
        }
    });

    let mut cfg = Config::new();
    cfg.url = Some(app_url);
    let pool_app = cfg
        .create_pool(Some(Runtime::Tokio1), NoTls)
        .expect("gagal membuat pool ata_app");

    // Pastikan pool benar-benar memakai peran ata_app (non-superuser, tanpa BYPASSRLS).
    let client = pool_app.get().await.expect("gagal ambil koneksi ata_app");
    let row = client
        .query_one(
            "SELECT r.rolsuper, r.rolbypassrls, current_user \
             FROM pg_roles r WHERE r.rolname = current_user",
            &[],
        )
        .await
        .expect("gagal mengecek peran ata_app");
    let rolsuper: bool = row.get(0);
    let rolbypassrls: bool = row.get(1);
    let current_user: String = row.get(2);
    assert!(!rolsuper, "peran aplikasi tidak boleh superuser");
    assert!(!rolbypassrls, "peran aplikasi tidak boleh BYPASSRLS");
    assert_eq!(current_user, "ata_app");

    let store = Arc::new(StorePg::baru(pool_app.clone()));
    LingkunganUji {
        admin,
        pool_app,
        store,
    }
}

async fn buat_fixture_toko(admin: &tokio_postgres::Client, suffix: &str) -> FixtureToko {
    let tenant_id = Uuid::now_v7();
    let store_id = Uuid::now_v7();
    let owner_id = Uuid::now_v7();
    let cashier_id = Uuid::now_v7();

    admin
        .execute(
            "INSERT INTO tenant (tenant_id, shard_id, name) VALUES ($1, 1, $2)",
            &[&tenant_id, &format!("Tenant CSV {suffix}")],
        )
        .await
        .expect("gagal buat tenant");
    admin
        .execute(
            "INSERT INTO store (tenant_id, store_id, store_code, timezone) \
             VALUES ($1, $2, $3, 'Asia/Jakarta')",
            &[&tenant_id, &store_id, &format!("TKO-{suffix}")],
        )
        .await
        .expect("gagal buat store");
    admin
        .execute(
            "INSERT INTO app_user (tenant_id, user_id, name, active) \
             VALUES ($1, $2, 'Pemilik', true), ($1, $3, 'Kasir', true)",
            &[&tenant_id, &owner_id, &cashier_id],
        )
        .await
        .expect("gagal buat app_user");
    admin
        .execute(
            "INSERT INTO role_assignment (tenant_id, user_id, role, store_id) \
             VALUES ($1, $2, 'owner', NULL), ($1, $3, 'cashier', $4)",
            &[&tenant_id, &owner_id, &cashier_id, &store_id],
        )
        .await
        .expect("gagal buat role_assignment");

    FixtureToko {
        tenant_id,
        store_id,
        owner_id,
        cashier_id,
    }
}

async fn pastikan_partisi(admin: &tokio_postgres::Client, tanggal: &str) {
    // Hindari balapan `tuple concurrently updated` saat 4 tes paralel memanggil REVOKE partisi.
    admin
        .execute("SELECT pg_advisory_lock(340001)", &[])
        .await
        .expect("gagal mengambil advisory lock partisi");
    let hasil = admin
        .execute("SELECT ata_ensure_partitions($1::text::date)", &[&tanggal])
        .await;
    admin
        .execute("SELECT pg_advisory_unlock(340001)", &[])
        .await
        .expect("gagal melepas advisory lock partisi");
    hasil.expect("gagal memastikan partisi");
}

#[tokio::test]
async fn impor_csv_idempoten_harga_beli_terpisah_dan_ubah_harga() {
    let env = siapkan_lingkungan().await;
    let toko = buat_fixture_toko(&env.admin, "IDEMP").await;
    let tgl = "2026-12-26";
    pastikan_partisi(&env.admin, tgl).await;

    let csv_awal = concat!(
        "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\n",
        "SKU-A,\"Gula Pasir, 1kg\",899000100001,15000,10.500,12345.6789\n",
        "SKU-B,Kopi Bubuk,899000100002,8000,3,\n",
        "SKU-C,Jasa Bungkus,,2000,0,\n",
    );

    let h1 = env
        .store
        .impor_produk_csv(
            toko.tenant_id,
            toko.store_id,
            toko.owner_id,
            tgl,
            csv_awal.as_bytes(),
        )
        .await
        .expect("impor pertama wajib berhasil");
    assert_eq!(h1.total_baris, 3);
    assert_eq!(h1.produk_baru, 3);
    assert_eq!(h1.barcode_ditambahkan, 2);
    assert_eq!(h1.harga_ditulis, 3);
    assert_eq!(h1.stok_awal_dicatat, 2);
    assert_eq!(h1.stok_awal_dilewati_idempoten, 0);

    // Impor ulang CSV yang sama persis: tidak boleh menggandakan apa pun.
    let h2 = env
        .store
        .impor_produk_csv(
            toko.tenant_id,
            toko.store_id,
            toko.owner_id,
            tgl,
            csv_awal.as_bytes(),
        )
        .await
        .expect("impor ulang idempoten wajib berhasil");
    assert_eq!(h2.produk_baru, 0);
    assert_eq!(h2.produk_tetap, 3);
    assert_eq!(h2.barcode_ditambahkan, 0);
    assert_eq!(h2.harga_ditulis, 0);
    assert_eq!(h2.stok_awal_dicatat, 0);
    assert_eq!(h2.stok_awal_dilewati_idempoten, 2);

    // Pastikan jumlah baris stok awal & outbox tetap 2 (tidak ganda).
    let jml_mv: i64 = env
        .admin
        .query_one(
            "SELECT count(*) FROM stock_movement WHERE tenant_id = $1 AND reason = 'receive'",
            &[&toko.tenant_id],
        )
        .await
        .expect("query stock_movement gagal")
        .get(0);
    assert_eq!(jml_mv, 2);

    let jml_ob: i64 = env
        .admin
        .query_one(
            "SELECT count(*) FROM outbox \
             WHERE tenant_id = $1 AND event_type = 'opening_stock_recorded'",
            &[&toko.tenant_id],
        )
        .await
        .expect("query outbox gagal")
        .get(0);
    assert_eq!(jml_ob, 2);

    // Pastikan SKU-B (opening_unit_cost kosong) tercatat NULL (modal belum diisi).
    let cost_b: Option<String> = env
        .admin
        .query_one(
            "SELECT sm.unit_cost::text \
             FROM stock_movement sm \
             JOIN product p ON p.tenant_id = sm.tenant_id AND p.product_id = sm.product_id \
             WHERE sm.tenant_id = $1 AND p.sku = 'SKU-B'",
            &[&toko.tenant_id],
        )
        .await
        .expect("query cost SKU-B gagal")
        .get(0);
    assert_eq!(cost_b, None);

    // Pastikan SKU-A tercatat presisi 4 angka desimal dan saldo sesuai.
    let (on_hand_a, avg_cost_a): (String, String) = {
        let r = env
            .admin
            .query_one(
                "SELECT sb.on_hand::text, sb.avg_cost::text \
                 FROM stock_balance sb \
                 JOIN product p ON p.tenant_id = sb.tenant_id AND p.product_id = sb.product_id \
                 WHERE sb.tenant_id = $1 AND p.sku = 'SKU-A'",
                &[&toko.tenant_id],
            )
            .await
            .expect("query stock_balance SKU-A gagal");
        (r.get(0), r.get(1))
    };
    assert_eq!(on_hand_a, "10.500");
    assert_eq!(avg_cost_a, "12345.6789");

    // Pastikan harga beli tidak bocor ke product.attributes atau katalog kasir.
    let attr_a: String = env
        .admin
        .query_one(
            "SELECT attributes::text FROM product WHERE tenant_id = $1 AND sku = 'SKU-A'",
            &[&toko.tenant_id],
        )
        .await
        .expect("query attributes gagal")
        .get(0);
    assert_eq!(attr_a, "{}");
    assert!(!attr_a.contains("12345"));

    let katalog = env
        .store
        .ambil_katalog_kasir(toko.tenant_id, toko.store_id)
        .await
        .expect("ambil katalog kasir wajib berhasil");
    assert_eq!(katalog.len(), 3);
    assert_eq!(katalog[0].sku, "SKU-A");
    assert_eq!(katalog[0].price_rp, Some(15_000));
    assert_eq!(katalog[0].barcodes, vec!["899000100001"]);
    let debug_katalog = format!("{katalog:?}");
    assert!(!debug_katalog.contains("12345"));

    // Impor ulang dengan perubahan harga SKU-A -> menutup harga lama, tidak tumpang tindih.
    let csv_harga_baru = concat!(
        "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\n",
        "SKU-A,\"Gula Pasir, 1kg\",899000100001,16500,10.500,12345.6789\n",
    );
    let h3 = env
        .store
        .impor_produk_csv(
            toko.tenant_id,
            toko.store_id,
            toko.owner_id,
            tgl,
            csv_harga_baru.as_bytes(),
        )
        .await
        .expect("impor perubahan harga wajib berhasil");
    assert_eq!(h3.harga_ditulis, 1);
    assert_eq!(h3.stok_awal_dicatat, 0);
    assert_eq!(h3.stok_awal_dilewati_idempoten, 1);

    let katalog_baru = env
        .store
        .ambil_katalog_kasir(toko.tenant_id, toko.store_id)
        .await
        .expect("ambil katalog baru wajib berhasil");
    assert_eq!(katalog_baru[0].price_rp, Some(16_500));
}

#[tokio::test]
async fn atomik_penuh_konflik_barcode_dan_otorisasi_kasir() {
    let env = siapkan_lingkungan().await;
    let toko = buat_fixture_toko(&env.admin, "ATOM").await;
    let tgl = "2026-12-26";
    pastikan_partisi(&env.admin, tgl).await;

    // Kasir tidak berwenang mengimpor CSV.
    let csv_ok = "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\nSKU-1,Barang 1,8999990001,5000,1,3000\n";
    let err_auth = env
        .store
        .impor_produk_csv(
            toko.tenant_id,
            toko.store_id,
            toko.cashier_id,
            tgl,
            csv_ok.as_bytes(),
        )
        .await
        .expect_err("kasir wajib ditolak");
    assert!(matches!(err_auth, ErrorImporCsv::TidakBerwenang(_)));

    // Owner mengimpor SKU-1 dengan barcode 8999990001.
    env.store
        .impor_produk_csv(
            toko.tenant_id,
            toko.store_id,
            toko.owner_id,
            tgl,
            csv_ok.as_bytes(),
        )
        .await
        .expect("impor awal oleh owner wajib berhasil");

    // Impor batch berisi SKU-2 (valid) dan SKU-3 (konflik barcode dengan SKU-1 di baris 3).
    // Atomik penuh: SKU-2 TIDAK boleh ikut tersimpan.
    let csv_konflik = concat!(
        "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\n",
        "SKU-2,Barang Baru Valid,8999990002,6000,2,4000\n",
        "SKU-3,Barang Konflik,8999990001,7000,2,4000\n",
    );
    let err_konflik = env
        .store
        .impor_produk_csv(
            toko.tenant_id,
            toko.store_id,
            toko.owner_id,
            tgl,
            csv_konflik.as_bytes(),
        )
        .await
        .expect_err("konflik barcode wajib ditolak");
    match err_konflik {
        ErrorImporCsv::KonflikBaris { line_no, .. } => assert_eq!(line_no, 3),
        other => panic!("diharapkan KonflikBaris baris 3, didapat: {other:?}"),
    }

    let jml_sku2: i64 = env
        .admin
        .query_one(
            "SELECT count(*) FROM product WHERE tenant_id = $1 AND sku = 'SKU-2'",
            &[&toko.tenant_id],
        )
        .await
        .expect("query SKU-2 gagal")
        .get(0);
    assert_eq!(jml_sku2, 0, "transaksi atomik harus me-rollback SKU-2");
}

#[tokio::test]
async fn isolasi_lintas_tenant_rls_dan_hak_minimum_ata_app() {
    let env = siapkan_lingkungan().await;
    let a = buat_fixture_toko(&env.admin, "TENA").await;
    let b = buat_fixture_toko(&env.admin, "TENB").await;
    let tgl = "2026-12-26";
    pastikan_partisi(&env.admin, tgl).await;

    let csv_sama = "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\nSKU-SAMA,Produk A,899111222333,10000,5,7000\n";
    env.store
        .impor_produk_csv(
            a.tenant_id,
            a.store_id,
            a.owner_id,
            tgl,
            csv_sama.as_bytes(),
        )
        .await
        .expect("impor tenant A wajib berhasil");

    // Tenant B memakai SKU dan barcode sama tidak boleh bentrok dengan tenant A.
    env.store
        .impor_produk_csv(
            b.tenant_id,
            b.store_id,
            b.owner_id,
            tgl,
            csv_sama.as_bytes(),
        )
        .await
        .expect("impor tenant B wajib berhasil");

    // Koneksi ata_app tanpa app.tenant_id wajib fail-closed.
    let client = env.pool_app.get().await.expect("gagal ambil koneksi");
    let err_rls = client
        .query("SELECT * FROM opening_stock_import", &[])
        .await
        .expect_err("query tanpa app.tenant_id wajib gagal");
    assert!(err_rls.to_string().contains("app.tenant_id") || err_rls.code().is_some());

    // Koneksi ata_app dengan tenant B hanya melihat 1 baris miliknya.
    let mut c2 = env.pool_app.get().await.expect("gagal ambil koneksi");
    let mut tx = c2.transaction().await.expect("gagal mulai tx");
    tx.execute(
        "SELECT set_config('app.tenant_id', $1, true)",
        &[&b.tenant_id.to_string()],
    )
    .await
    .expect("gagal set tenant_id");
    let jml_b: i64 = tx
        .query_one("SELECT count(*) FROM opening_stock_import", &[])
        .await
        .expect("query count opening_stock_import gagal")
        .get(0);
    assert_eq!(jml_b, 1);

    // ata_app tidak boleh UPDATE maupun DELETE opening_stock_import.
    let sp = tx.savepoint("cek_update").await.expect("savepoint gagal");
    let upd_err = sp
        .execute("UPDATE opening_stock_import SET qty = 999", &[])
        .await
        .expect_err("UPDATE opening_stock_import wajib ditolak");
    assert_eq!(
        upd_err.as_db_error().map(|e| e.code()),
        Some(&tokio_postgres::error::SqlState::INSUFFICIENT_PRIVILEGE),
        "error UPDATE tidak sesuai: {upd_err:?}"
    );
    sp.rollback().await.expect("rollback sp gagal");

    let sp2 = tx.savepoint("cek_delete").await.expect("savepoint gagal");
    let del_err = sp2
        .execute("DELETE FROM opening_stock_import", &[])
        .await
        .expect_err("DELETE opening_stock_import wajib ditolak");
    assert_eq!(
        del_err.as_db_error().map(|e| e.code()),
        Some(&tokio_postgres::error::SqlState::INSUFFICIENT_PRIVILEGE),
        "error DELETE tidak sesuai: {del_err:?}"
    );
    sp2.rollback().await.expect("rollback sp2 gagal");
    tx.commit().await.expect("commit gagal");
}

#[tokio::test]
async fn impor_paralel_urutan_terbalik_bebas_deadlock_dan_sekali_catat() {
    let env = siapkan_lingkungan().await;
    let toko = buat_fixture_toko(&env.admin, "RACE").await;
    let tgl = "2026-12-26";
    pastikan_partisi(&env.admin, tgl).await;

    let csv_1 = concat!(
        "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\n",
        "SKU-P1,Satu,8998880001,1000,4,500\n",
        "SKU-P2,Dua,8998880002,2000,5,1000\n",
    );
    let csv_2 = concat!(
        "sku,name,barcode,price_rp,opening_qty,opening_unit_cost\n",
        "SKU-P2,Dua,8998880002,2000,5,1000\n",
        "SKU-P1,Satu,8998880001,1000,4,500\n",
    );

    let s1 = Arc::clone(&env.store);
    let s2 = Arc::clone(&env.store);
    let (r1, r2) = tokio::join!(
        s1.impor_produk_csv(
            toko.tenant_id,
            toko.store_id,
            toko.owner_id,
            tgl,
            csv_1.as_bytes()
        ),
        s2.impor_produk_csv(
            toko.tenant_id,
            toko.store_id,
            toko.owner_id,
            tgl,
            csv_2.as_bytes()
        ),
    );
    r1.expect("impor paralel 1 wajib berhasil");
    r2.expect("impor paralel 2 wajib berhasil");

    let jml_mv: i64 = env
        .admin
        .query_one(
            "SELECT count(*) FROM stock_movement WHERE tenant_id = $1 AND reason = 'receive'",
            &[&toko.tenant_id],
        )
        .await
        .expect("query stock_movement gagal")
        .get(0);
    assert_eq!(
        jml_mv, 2,
        "stok awal paralel wajib tercatat tepat sekali per SKU"
    );
}
