use super::cek_partisi::partisi_bulanan_lengkap;
use super::{ErrorImporCsv, StorePg};
use crate::csv_import::{HasilImporCsv, format_cost_e4, id_sumber_stok_awal, parse_csv_produk};
use crate::downlink::{OperasiSync, PerubahanAmanKasir};
use crate::proto_api::format_qty_milli;
use serde_json::json;
use uuid::Uuid;

fn validasi_tanggal_iso(tgl: &str) -> Result<(), ErrorImporCsv> {
    let b = tgl.as_bytes();
    let format_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, ch)| i == 4 || i == 7 || ch.is_ascii_digit());
    if !format_ok {
        return Err(ErrorImporCsv::MasukanTidakValid(format!(
            "business_date '{tgl}' wajib berformat YYYY-MM-DD"
        )));
    }
    Ok(())
}

impl StorePg {
    /// Mengimpor CSV produk dan stok awal secara atomik penuh dan idempoten.
    ///
    /// - Memakai peran `ata_app` dan `set_config('app.tenant_id', $1, true)` (*fail-closed*).
    /// - `opening_unit_cost` hanya disimpan ke tabel stok/akuntansi internal, TIDAK ke katalog kasir.
    /// - Urutan penulisan diurutkan menurut `sku` untuk mencegah deadlock saat impor serentak.
    pub async fn impor_produk_csv(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
        imported_by: Uuid,
        business_date: &str,
        csv_bytes: &[u8],
    ) -> Result<HasilImporCsv, ErrorImporCsv> {
        validasi_tanggal_iso(business_date)?;
        let mut baris = parse_csv_produk(csv_bytes).map_err(ErrorImporCsv::Csv)?;
        // Urutkan menurut SKU agar dua impor paralel tidak saling mengunci (deadlock).
        baris.sort_by(|a, b| a.sku.cmp(&b.sku));

        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorImporCsv::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal membuka transaksi: {e}")))?;

        // Pilihan A (fail-closed): set tenant_id di awal transaksi sebelum query pertama.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorImporCsv::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let berwenang = tx
            .query_opt(
                "SELECT 1 \
                 FROM app_user u \
                 JOIN role_assignment r \
                   ON r.tenant_id = u.tenant_id AND r.user_id = u.user_id \
                 WHERE u.tenant_id = $1 \
                   AND u.user_id = $2 \
                   AND u.active = true \
                   AND r.role IN ('owner', 'manager') \
                   AND (r.store_id IS NULL OR r.store_id = $3) \
                 LIMIT 1",
                &[&tenant_id, &imported_by, &store_id],
            )
            .await
            .map_err(|e| {
                ErrorImporCsv::Database(format!("gagal memeriksa peran pengimpor: {e}"))
            })?;

        if berwenang.is_none() {
            return Err(ErrorImporCsv::TidakBerwenang(
                "pengguna bukan owner atau manager aktif untuk toko ini".to_owned(),
            ));
        }

        let toko_ada = tx
            .query_opt(
                "SELECT 1 FROM store WHERE tenant_id = $1 AND store_id = $2 LIMIT 1",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal memeriksa toko: {e}")))?;
        if toko_ada.is_none() {
            return Err(ErrorImporCsv::MasukanTidakValid(
                "store_id tidak ditemukan untuk tenant ini".to_owned(),
            ));
        }

        // Cek partisi bulan business_date di sini; jika belum ada, tutup transaksi cek
        // dan buat partisi dalam transaksi pendek terpisah (menghindari kunci panjang).
        let lengkap = partisi_bulanan_lengkap(&tx, business_date)
            .await
            .map_err(ErrorImporCsv::Database)?;
        tx.commit()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal commit pra-cek impor: {e}")))?;
        drop(client);

        if !lengkap {
            self.pastikan_partisi_bulan_terpisah(tenant_id, business_date)
                .await
                .map_err(|e| ErrorImporCsv::Database(e.to_string()))?;
        }

        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorImporCsv::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal membuka transaksi: {e}")))?;
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorImporCsv::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let mut hasil = HasilImporCsv {
            total_baris: baris.len(),
            produk_baru: 0,
            produk_tetap: 0,
            barcode_ditambahkan: 0,
            harga_ditulis: 0,
            stok_awal_dicatat: 0,
            stok_awal_dilewati_idempoten: 0,
        };

        for row in &baris {
            let (product_id, apakah_baru) = match tx
                .query_opt(
                    "SELECT product_id FROM product WHERE tenant_id = $1 AND sku = $2",
                    &[&tenant_id, &row.sku],
                )
                .await
                .map_err(|e| {
                    ErrorImporCsv::Database(format!(
                        "gagal membaca product baris {}: {e}",
                        row.line_no
                    ))
                })? {
                Some(r) => {
                    let pid: Uuid = r.try_get("product_id").map_err(|e| {
                        ErrorImporCsv::Database(format!("kolom product_id tidak terbaca: {e}"))
                    })?;
                    (pid, false)
                }
                None => {
                    let pid = Uuid::now_v7();
                    let inserted = tx
                        .query_one(
                            "INSERT INTO product (tenant_id, product_id, sku, name, attributes) \
                             VALUES ($1, $2, $3, $4, '{}'::jsonb) \
                             ON CONFLICT (tenant_id, sku) DO UPDATE SET sku = EXCLUDED.sku \
                             RETURNING product_id, (xmax = 0) AS baru",
                            &[&tenant_id, &pid, &row.sku, &row.name],
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!(
                                "gagal menyimpan product baris {}: {e}",
                                row.line_no
                            ))
                        })?;
                    let actual_pid: Uuid = inserted.try_get("product_id").map_err(|e| {
                        ErrorImporCsv::Database(format!("kolom product_id tidak terbaca: {e}"))
                    })?;
                    let baru: bool = inserted.try_get("baru").map_err(|e| {
                        ErrorImporCsv::Database(format!("status insert product tidak terbaca: {e}"))
                    })?;
                    (actual_pid, baru)
                }
            };

            if apakah_baru {
                hasil.produk_baru = hasil.produk_baru.saturating_add(1);
                Self::catat_perubahan_sync_tx(
                    &tx,
                    tenant_id,
                    OperasiSync::Upsert,
                    &PerubahanAmanKasir::Produk {
                        product_id,
                        sku: row.sku.clone(),
                        name: row.name.clone(),
                        active: true,
                    },
                )
                .await
                .map_err(|e| {
                    ErrorImporCsv::Database(format!("gagal mencatat log sync produk: {e}"))
                })?;
            } else {
                hasil.produk_tetap = hasil.produk_tetap.saturating_add(1);
            }

            if let Some(ref barcode) = row.barcode {
                let existing_bc = tx
                    .query_opt(
                        "SELECT product_id FROM product_barcode WHERE tenant_id = $1 AND code = $2",
                        &[&tenant_id, barcode],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal membaca product_barcode baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                match existing_bc {
                    Some(r) => {
                        let pemilik_pid: Uuid = r.try_get("product_id").map_err(|e| {
                            ErrorImporCsv::Database(format!("kolom product_id tidak terbaca: {e}"))
                        })?;
                        if pemilik_pid != product_id {
                            return Err(ErrorImporCsv::KonflikBaris {
                                line_no: row.line_no,
                                pesan: format!("barcode '{barcode}' sudah dipakai produk lain"),
                            });
                        }
                    }
                    None => {
                        tx.execute(
                            "INSERT INTO product_barcode (tenant_id, code, product_id) \
                             VALUES ($1, $2, $3)",
                            &[&tenant_id, barcode, &product_id],
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!(
                                "gagal menyimpan product_barcode baris {}: {e}",
                                row.line_no
                            ))
                        })?;
                        Self::catat_perubahan_sync_tx(
                            &tx,
                            tenant_id,
                            OperasiSync::Upsert,
                            &PerubahanAmanKasir::Barcode {
                                code: barcode.clone(),
                                product_id,
                            },
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!("gagal mencatat log sync barcode: {e}"))
                        })?;
                        hasil.barcode_ditambahkan = hasil.barcode_ditambahkan.saturating_add(1);
                    }
                }
            }

            // Harga jual: no-op jika harga aktif sudah sama; jika berubah tutup recorded_at lama.
            let harga_aktif = tx
                .query_opt(
                    "SELECT amount FROM price \
                     WHERE tenant_id = $1 AND store_id = $2 AND product_id = $3 \
                       AND upper_inf(valid_at) AND upper_inf(recorded_at) \
                     LIMIT 1",
                    &[&tenant_id, &store_id, &product_id],
                )
                .await
                .map_err(|e| {
                    ErrorImporCsv::Database(format!(
                        "gagal membaca price baris {}: {e}",
                        row.line_no
                    ))
                })?;

            match harga_aktif {
                Some(r) => {
                    let lama: i64 = r.try_get("amount").map_err(|e| {
                        ErrorImporCsv::Database(format!("kolom amount tidak terbaca: {e}"))
                    })?;
                    if lama != row.price_rp {
                        let ditutup = tx
                            .query_one(
                                "WITH batas AS ( \
                                   SELECT GREATEST( \
                                     clock_timestamp(), \
                                     (SELECT max(lower(recorded_at)) + interval '1 microsecond' \
                                      FROM price \
                                      WHERE tenant_id = $1 AND store_id = $2 \
                                        AND product_id = $3 AND upper_inf(recorded_at)) \
                                   ) AS t \
                                 ) \
                                 UPDATE price \
                                 SET recorded_at = tstzrange(lower(recorded_at), (SELECT t FROM batas)) \
                                 WHERE tenant_id = $1 AND store_id = $2 \
                                   AND product_id = $3 AND upper_inf(recorded_at) \
                                 RETURNING (SELECT t::text FROM batas) AS batas_t",
                                &[&tenant_id, &store_id, &product_id],
                            )
                            .await
                            .map_err(|e| {
                                ErrorImporCsv::Database(format!(
                                    "gagal menutup harga lama baris {}: {e}",
                                    row.line_no
                                ))
                            })?;
                        let batas_t: String = ditutup.try_get("batas_t").map_err(|e| {
                            ErrorImporCsv::Database(format!("kolom batas_t tidak terbaca: {e}"))
                        })?;

                        let row_harga = tx
                            .query_one(
                                "INSERT INTO price (tenant_id, store_id, product_id, valid_at, recorded_at, amount) \
                                 VALUES ($1, $2, $3, tstzrange($4::text::timestamptz, NULL), \
                                         tstzrange($4::text::timestamptz, NULL), $5) \
                                 RETURNING (floor(extract(epoch from lower(valid_at)) * 1000))::bigint AS valid_from_ms",
                                &[&tenant_id, &store_id, &product_id, &batas_t, &row.price_rp],
                            )
                            .await
                            .map_err(|e| {
                                ErrorImporCsv::Database(format!(
                                    "gagal menulis harga baru baris {}: {e}",
                                    row.line_no
                                ))
                            })?;
                        let valid_from_ms: i64 =
                            row_harga.try_get("valid_from_ms").map_err(|e| {
                                ErrorImporCsv::Database(format!(
                                    "kolom valid_from_ms tidak terbaca: {e}"
                                ))
                            })?;
                        Self::catat_perubahan_sync_tx(
                            &tx,
                            tenant_id,
                            OperasiSync::Upsert,
                            &PerubahanAmanKasir::Harga {
                                store_id,
                                product_id,
                                valid_from_ms,
                                valid_to_ms: None,
                                amount_rp: row.price_rp,
                            },
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!("gagal mencatat log sync harga: {e}"))
                        })?;
                        hasil.harga_ditulis = hasil.harga_ditulis.saturating_add(1);
                    }
                }
                None => {
                    let row_harga = tx
                        .query_one(
                            "INSERT INTO price (tenant_id, store_id, product_id, valid_at, recorded_at, amount) \
                             VALUES ($1, $2, $3, tstzrange(clock_timestamp(), NULL), \
                                     tstzrange(clock_timestamp(), NULL), $4) \
                             RETURNING (floor(extract(epoch from lower(valid_at)) * 1000))::bigint AS valid_from_ms",
                            &[&tenant_id, &store_id, &product_id, &row.price_rp],
                        )
                        .await
                        .map_err(|e| {
                            ErrorImporCsv::Database(format!(
                                "gagal menulis harga awal baris {}: {e}",
                                row.line_no
                            ))
                        })?;
                    let valid_from_ms: i64 = row_harga.try_get("valid_from_ms").map_err(|e| {
                        ErrorImporCsv::Database(format!("kolom valid_from_ms tidak terbaca: {e}"))
                    })?;
                    Self::catat_perubahan_sync_tx(
                        &tx,
                        tenant_id,
                        OperasiSync::Upsert,
                        &PerubahanAmanKasir::Harga {
                            store_id,
                            product_id,
                            valid_from_ms,
                            valid_to_ms: None,
                            amount_rp: row.price_rp,
                        },
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!("gagal mencatat log sync harga awal: {e}"))
                    })?;
                    hasil.harga_ditulis = hasil.harga_ditulis.saturating_add(1);
                }
            }

            // Stok awal: hanya dicatat satu kali per (tenant, store, product).
            if row.opening_qty_milli > 0 {
                let qty_text = format_qty_milli(row.opening_qty_milli);
                let cost_text = row.opening_unit_cost_e4.map(format_cost_e4);
                let movement_id = Uuid::now_v7();
                let source_id = id_sumber_stok_awal(tenant_id, store_id, product_id);

                let inserted = tx
                    .query_opt(
                        "INSERT INTO opening_stock_import \
                         (tenant_id, store_id, product_id, business_date, movement_id, \
                          source_id, qty, unit_cost, imported_by) \
                         VALUES ($1, $2, $3, $4::text::date, $5, $6, \
                                 $7::text::numeric(18,3), $8::text::numeric(18,4), $9) \
                         ON CONFLICT (tenant_id, store_id, product_id) DO NOTHING \
                         RETURNING movement_id",
                        &[
                            &tenant_id,
                            &store_id,
                            &product_id,
                            &business_date,
                            &movement_id,
                            &source_id,
                            &qty_text,
                            &cost_text,
                            &imported_by,
                        ],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal mencatat opening_stock_import baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                if inserted.is_some() {
                    tx.execute(
                        "INSERT INTO stock_movement \
                         (tenant_id, business_date, movement_id, store_id, product_id, \
                          qty_delta, unit_cost, reason, source_id) \
                         VALUES ($1, $2::text::date, $3, $4, $5, \
                                 $6::text::numeric(18,3), $7::text::numeric(18,4), 'receive', $8)",
                        &[
                            &tenant_id,
                            &business_date,
                            &movement_id,
                            &store_id,
                            &product_id,
                            &qty_text,
                            &cost_text,
                            &source_id,
                        ],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal mencatat stock_movement baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                    tx.execute(
                        "INSERT INTO stock_balance \
                         (tenant_id, store_id, product_id, on_hand, avg_cost, version) \
                         VALUES ($1, $2, $3, $4::text::numeric(18,3), \
                                 COALESCE($5::text::numeric(18,4), 0), 1) \
                         ON CONFLICT (tenant_id, store_id, product_id) \
                         DO UPDATE SET \
                           on_hand = stock_balance.on_hand + EXCLUDED.on_hand, \
                           avg_cost = CASE \
                             WHEN $5::text IS NOT NULL AND stock_balance.on_hand <= 0 \
                               THEN $5::text::numeric(18,4) \
                             ELSE stock_balance.avg_cost \
                           END, \
                           version = stock_balance.version + 1",
                        &[&tenant_id, &store_id, &product_id, &qty_text, &cost_text],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal memperbarui stock_balance baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                    let event_id = Uuid::now_v7();
                    let payload = json!({
                        "store_id": store_id.to_string(),
                        "product_id": product_id.to_string(),
                        "business_date": business_date,
                        "movement_id": movement_id.to_string(),
                        "source_id": source_id.to_string(),
                        "qty": qty_text,
                        "unit_cost": cost_text,
                    });
                    tx.execute(
                        "INSERT INTO outbox (tenant_id, event_id, event_type, payload) \
                         VALUES ($1, $2, 'opening_stock_recorded', $3)",
                        &[&tenant_id, &event_id, &payload],
                    )
                    .await
                    .map_err(|e| {
                        ErrorImporCsv::Database(format!(
                            "gagal menulis outbox stok awal baris {}: {e}",
                            row.line_no
                        ))
                    })?;

                    hasil.stok_awal_dicatat = hasil.stok_awal_dicatat.saturating_add(1);
                } else {
                    hasil.stok_awal_dilewati_idempoten =
                        hasil.stok_awal_dilewati_idempoten.saturating_add(1);
                }
            }
        }

        tx.commit()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal commit impor CSV: {e}")))?;

        Ok(hasil)
    }
}
