use super::{ErrorImporCsv, StorePg};
use crate::csv_import::ItemKatalogKasir;
use crate::downlink::{
    ErrorDownlink, HalamanKatalogKasir, OperasiSync, PerubahanAmanKasir, bangun_downlink_change,
};
use ata_core::sinkron_turun::proto::{DownlinkEnvelope, DownlinkPacket};
use ata_core::sinkron_turun::{
    BATAS_MAKS_BYTE_PAKET, BATAS_MAKS_PERUBAHAN_PAKET, bungkus_paket_online,
};
use deadpool_postgres::Transaction;
use prost::Message;
use uuid::Uuid;

impl StorePg {
    /// Membaca katalog produk yang aman dikirim ke perangkat kasir.
    /// Query tidak pernah menyentuh `stock_movement`, `stock_balance`, atau `opening_stock_import`
    /// sehingga harga beli tidak mungkin bocor ke kasir.
    pub async fn ambil_katalog_kasir(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
    ) -> Result<Vec<ItemKatalogKasir>, ErrorImporCsv> {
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

        let rows = tx
            .query(
                "SELECT p.product_id, p.sku, p.name, \
                        pr.amount AS price_rp, \
                        COALESCE( \
                          ARRAY_AGG(b.code ORDER BY b.code) FILTER (WHERE b.code IS NOT NULL), \
                          ARRAY[]::text[] \
                        ) AS barcodes \
                 FROM product p \
                 LEFT JOIN product_barcode b \
                   ON b.tenant_id = p.tenant_id AND b.product_id = p.product_id \
                 LEFT JOIN price pr \
                   ON pr.tenant_id = p.tenant_id AND pr.store_id = $2 \
                  AND pr.product_id = p.product_id \
                  AND upper_inf(pr.valid_at) AND upper_inf(pr.recorded_at) \
                 WHERE p.tenant_id = $1 \
                 GROUP BY p.product_id, p.sku, p.name, pr.amount \
                 ORDER BY p.sku",
                &[&tenant_id, &store_id],
            )
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal membaca katalog kasir: {e}")))?;

        let mut hasil = Vec::with_capacity(rows.len());
        for r in rows {
            let product_id: Uuid = r.try_get("product_id").map_err(|e| {
                ErrorImporCsv::Database(format!("kolom product_id tidak terbaca: {e}"))
            })?;
            let sku: String = r
                .try_get("sku")
                .map_err(|e| ErrorImporCsv::Database(format!("kolom sku tidak terbaca: {e}")))?;
            let name: String = r
                .try_get("name")
                .map_err(|e| ErrorImporCsv::Database(format!("kolom name tidak terbaca: {e}")))?;
            let price_rp: Option<i64> = r.try_get("price_rp").map_err(|e| {
                ErrorImporCsv::Database(format!("kolom price_rp tidak terbaca: {e}"))
            })?;
            let barcodes: Vec<String> = r.try_get("barcodes").map_err(|e| {
                ErrorImporCsv::Database(format!("kolom barcodes tidak terbaca: {e}"))
            })?;
            hasil.push(ItemKatalogKasir {
                product_id,
                sku,
                name,
                barcodes,
                price_rp,
            });
        }

        tx.commit()
            .await
            .map_err(|e| ErrorImporCsv::Database(format!("gagal commit baca katalog: {e}")))?;

        Ok(hasil)
    }

    /// Membaca katalog produk kasir secara berpaginasi berdasarkan `sku` (`BUG-0010`).
    /// Query tidak pernah menyentuh `stock_movement`, `stock_balance`, atau `opening_stock_import`.
    pub async fn ambil_katalog_kasir_halaman(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
        after_sku: Option<&str>,
        limit: usize,
    ) -> Result<HalamanKatalogKasir, ErrorDownlink> {
        if limit == 0 || limit > BATAS_MAKS_PERUBAHAN_PAKET {
            return Err(ErrorDownlink::MasukanTidakValid(format!(
                "limit katalog wajib antara 1 dan {BATAS_MAKS_PERUBAHAN_PAKET}"
            )));
        }
        let batas_ambil = i64::try_from(limit.saturating_add(1)).map_err(|_| {
            ErrorDownlink::MasukanTidakValid("limit katalog terlalu besar".to_owned())
        })?;

        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorDownlink::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membuka transaksi: {e}")))?;

        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDownlink::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let rows = match after_sku {
            Some(sku_awal) => {
                tx.query(
                    "SELECT p.product_id, p.sku, p.name, \
                            pr.amount AS price_rp, \
                            COALESCE( \
                              ARRAY_AGG(b.code ORDER BY b.code) FILTER (WHERE b.code IS NOT NULL), \
                              ARRAY[]::text[] \
                            ) AS barcodes \
                     FROM product p \
                     LEFT JOIN product_barcode b \
                       ON b.tenant_id = p.tenant_id AND b.product_id = p.product_id \
                     LEFT JOIN price pr \
                       ON pr.tenant_id = p.tenant_id AND pr.store_id = $2 \
                      AND pr.product_id = p.product_id \
                      AND upper_inf(pr.valid_at) AND upper_inf(pr.recorded_at) \
                     WHERE p.tenant_id = $1 AND p.sku > $3 \
                     GROUP BY p.product_id, p.sku, p.name, pr.amount \
                     ORDER BY p.sku ASC \
                     LIMIT $4",
                    &[&tenant_id, &store_id, &sku_awal, &batas_ambil],
                )
                .await
            }
            None => {
                tx.query(
                    "SELECT p.product_id, p.sku, p.name, \
                            pr.amount AS price_rp, \
                            COALESCE( \
                              ARRAY_AGG(b.code ORDER BY b.code) FILTER (WHERE b.code IS NOT NULL), \
                              ARRAY[]::text[] \
                            ) AS barcodes \
                     FROM product p \
                     LEFT JOIN product_barcode b \
                       ON b.tenant_id = p.tenant_id AND b.product_id = p.product_id \
                     LEFT JOIN price pr \
                       ON pr.tenant_id = p.tenant_id AND pr.store_id = $2 \
                      AND pr.product_id = p.product_id \
                      AND upper_inf(pr.valid_at) AND upper_inf(pr.recorded_at) \
                     WHERE p.tenant_id = $1 \
                     GROUP BY p.product_id, p.sku, p.name, pr.amount \
                     ORDER BY p.sku ASC \
                     LIMIT $3",
                    &[&tenant_id, &store_id, &batas_ambil],
                )
                .await
            }
        }
        .map_err(|e| {
            ErrorDownlink::Database(format!("gagal membaca halaman katalog kasir: {e}"))
        })?;

        let has_more = rows.len() > limit;
        let ambil = if has_more { limit } else { rows.len() };
        let mut items = Vec::with_capacity(ambil);
        for r in rows.into_iter().take(ambil) {
            let product_id: Uuid = r.try_get("product_id").map_err(|e| {
                ErrorDownlink::Database(format!("kolom product_id tidak terbaca: {e}"))
            })?;
            let sku: String = r
                .try_get("sku")
                .map_err(|e| ErrorDownlink::Database(format!("kolom sku tidak terbaca: {e}")))?;
            let name: String = r
                .try_get("name")
                .map_err(|e| ErrorDownlink::Database(format!("kolom name tidak terbaca: {e}")))?;
            let price_rp: Option<i64> = r.try_get("price_rp").map_err(|e| {
                ErrorDownlink::Database(format!("kolom price_rp tidak terbaca: {e}"))
            })?;
            let barcodes: Vec<String> = r.try_get("barcodes").map_err(|e| {
                ErrorDownlink::Database(format!("kolom barcodes tidak terbaca: {e}"))
            })?;
            items.push(ItemKatalogKasir {
                product_id,
                sku,
                name,
                barcodes,
                price_rp,
            });
        }

        tx.commit().await.map_err(|e| {
            ErrorDownlink::Database(format!("gagal commit baca halaman katalog: {e}"))
        })?;

        let next_after_sku = items.last().map(|it| it.sku.clone());
        Ok(HalamanKatalogKasir {
            items,
            next_after_sku,
            has_more,
        })
    }

    /// Mencatat satu perubahan data induk aman kasir ke `sync_change_log` di dalam transaksi aktif.
    ///
    /// Mengunci baris `sync_tenant_cursor` milik `tenant_id` (`UPDATE ... RETURNING`) sehingga
    /// nomor urut `change_seq` selalu urut, stabil, dan tidak pernah melewatkan baris akibat
    /// transaksi yang commit terlambat (*out-of-order*, `Pilihan 1A` / `ADR-0020`).
    pub async fn catat_perubahan_sync_tx(
        tx: &Transaction<'_>,
        tenant_id: Uuid,
        operasi: OperasiSync,
        perubahan: &PerubahanAmanKasir,
    ) -> Result<i64, ErrorDownlink> {
        let (store_id, entity_type, entity_key, payload) = perubahan.ke_baris_log()?;

        tx.execute(
            "INSERT INTO sync_tenant_cursor (tenant_id, last_seq) \
             VALUES ($1, 0) \
             ON CONFLICT (tenant_id) DO NOTHING",
            &[&tenant_id],
        )
        .await
        .map_err(|e| {
            ErrorDownlink::Database(format!("gagal menyiapkan sync_tenant_cursor: {e}"))
        })?;

        let row_seq = tx
            .query_one(
                "UPDATE sync_tenant_cursor \
                 SET last_seq = last_seq + 1 \
                 WHERE tenant_id = $1 \
                 RETURNING last_seq",
                &[&tenant_id],
            )
            .await
            .map_err(|e| {
                ErrorDownlink::Database(format!("gagal menaikkan sync_tenant_cursor: {e}"))
            })?;
        let change_seq: i64 = row_seq
            .try_get("last_seq")
            .map_err(|e| ErrorDownlink::Database(format!("kolom last_seq tidak terbaca: {e}")))?;

        tx.execute(
            "INSERT INTO sync_change_log \
               (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            &[
                &tenant_id,
                &change_seq,
                &store_id,
                &entity_type,
                &operasi.ke_sql(),
                &entity_key,
                &payload,
            ],
        )
        .await
        .map_err(|e| ErrorDownlink::Database(format!("gagal menulis sync_change_log: {e}")))?;

        Ok(change_seq)
    }

    /// Membuka transaksi ber-tenant (`ata_app` + `set_config`) dan mencatat satu perubahan sync.
    pub async fn catat_perubahan_sync(
        &self,
        tenant_id: Uuid,
        operasi: OperasiSync,
        perubahan: &PerubahanAmanKasir,
    ) -> Result<i64, ErrorDownlink> {
        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorDownlink::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membuka transaksi: {e}")))?;
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDownlink::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let seq = Self::catat_perubahan_sync_tx(&tx, tenant_id, operasi, perubahan).await?;
        tx.commit()
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal commit log sync: {e}")))?;
        Ok(seq)
    }

    /// Mengambil satu halaman paket unduh arah turun berformat Protobuf `DownlinkEnvelope`.
    ///
    /// - Wajib berjalan di bawah peran `ata_app` dan `set_config('app.tenant_id', $1, true)`.
    /// - Memeriksa `sync_restore_epoch`, `sync_tenant_cursor.last_seq`, dan `change_token`
    ///   sesuai `RFC-0017`, `ADR-0034`, dan `tla/UnduhRestore.tla`.
    /// - Hanya membaca `sync_change_log` (tanpa menyentuh tabel harga beli).
    /// - Menegakkan batas jumlah perubahan (`1..=1000`) dan batas ukuran paket (`<= 1 MiB`).
    pub async fn ambil_paket_unduh(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
        cursor: i64,
        limit: usize,
        epoch: Option<Uuid>,
        cursor_token: Option<Uuid>,
    ) -> Result<DownlinkEnvelope, ErrorDownlink> {
        let req = crate::downlink::DownlinkRequestValid {
            tenant_id,
            store_id,
            cursor,
            limit,
            epoch,
            cursor_token,
            max_entity_tag: None,
        };
        self.ambil_paket_unduh_req(&req).await
    }

    /// Sama seperti [`Self::ambil_paket_unduh`], namun menerima [`DownlinkRequestValid`]
    /// lengkap termasuk `max_entity_tag` untuk guard `409 UPDATE_REQUIRED` (`ADR-0044`).
    pub async fn ambil_paket_unduh_req(
        &self,
        req: &crate::downlink::DownlinkRequestValid,
    ) -> Result<DownlinkEnvelope, ErrorDownlink> {
        let tenant_id = req.tenant_id;
        let store_id = req.store_id;
        let cursor = req.cursor;
        let limit = req.limit;
        let epoch = req.epoch;
        let cursor_token = req.cursor_token;
        let max_entity_tag = req.max_entity_tag;
        if cursor < 0 {
            return Err(ErrorDownlink::MasukanTidakValid(
                "cursor tidak boleh negatif".to_owned(),
            ));
        }
        if limit == 0 || limit > BATAS_MAKS_PERUBAHAN_PAKET {
            return Err(ErrorDownlink::MasukanTidakValid(format!(
                "limit wajib antara 1 dan {BATAS_MAKS_PERUBAHAN_PAKET}"
            )));
        }
        if cursor > 0 {
            if epoch.is_none() {
                return Err(ErrorDownlink::UpdateWajib(
                    "parameter epoch wajib dikirim saat cursor > 0",
                ));
            }
            if cursor_token.is_none() {
                return Err(ErrorDownlink::UpdateWajib(
                    "parameter cursor_token wajib dikirim saat cursor > 0",
                ));
            }
        }
        let batas_ambil = i64::try_from(limit.saturating_add(1))
            .map_err(|_| ErrorDownlink::MasukanTidakValid("limit terlalu besar".to_owned()))?;

        let mut client =
            self.pool.get().await.map_err(|e| {
                ErrorDownlink::Database(format!("gagal mengambil koneksi pool: {e}"))
            })?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membuka transaksi: {e}")))?;

        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDownlink::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        // 0) Guard kompatibilitas HP lama (RFC-0021 2.1, ADR-0044, 4C.1 PR-2 Pilihan A, PR-4a):
        //    Balas 409 UPDATE_REQUIRED HANYA jika HP belum mendukung entity_type atau
        //    kolom baru yang sudah ada di sync_change_log tenant ini:
        //      - server_enc_key butuh max_entity_tag >= 16
        //      - product_unit   butuh max_entity_tag >= 17
        //      - store_setting  butuh max_entity_tag >= 18
        //      - product dengan salah satu kolom 5-11 butuh max_entity_tag >= 18
        //      - product_unit dengan allow_fraction   butuh max_entity_tag >= 19
        //    HP baru tidak pernah ditolak; HP lama di tenant yang belum punya data baru tetap 200 OK.
        let tag_hp = max_entity_tag.unwrap_or(0);
        if tag_hp < crate::downlink::TAG_ALLOW_FRACTION_MIN {
            let mut perlu_cek: Vec<&'static str> = Vec::new();
            if tag_hp < crate::downlink::TAG_SERVER_ENC_KEY {
                perlu_cek.push("server_enc_key");
            }
            if tag_hp < crate::downlink::TAG_PRODUCT_UNIT {
                perlu_cek.push("product_unit");
            }
            if tag_hp < crate::downlink::TAG_STORE_SETTING {
                perlu_cek.push("store_setting");
            }
            let cek_kolom_produk = tag_hp < crate::downlink::TAG_STORE_SETTING;
            let ada_row = tx
                .query_one(
                    "SELECT EXISTS ( \
                       SELECT 1 FROM sync_change_log \
                       WHERE tenant_id = $1 \
                         AND ( \
                           entity_type = ANY($2) \
                           OR ( \
                             $3 AND entity_type = 'product' \
                             AND payload ?| ARRAY[ \
                               'ownership_kind', \
                               'primary_location', \
                               'backup_location', \
                               'track_expiry', \
                               'expiry_alert_days', \
                               'max_shrink_bps', \
                               'min_stock_milli' \
                             ] \
                           ) \
                           OR ( \
                             entity_type = 'product_unit' \
                             AND payload ? 'allow_fraction' \
                           ) \
                         ) \
                     ) AS ada",
                    &[&tenant_id, &perlu_cek, &cek_kolom_produk],
                )
                .await
                .map_err(|e| {
                    ErrorDownlink::Database(format!(
                        "gagal memeriksa kompatibilitas entity_type/product: {e}"
                    ))
                })?;
            let ada_entitas_baru: bool = ada_row
                .try_get("ada")
                .map_err(|e| ErrorDownlink::Database(format!("kolom ada tidak terbaca: {e}")))?;
            if ada_entitas_baru {
                return Err(ErrorDownlink::UpdateWajib(
                    "aplikasi perlu diperbarui untuk mendukung entity_type/kolom baru (max_entity_tag >= 19)",
                ));
            }
        }

        // 1) Baca penanda generasi server aktif (tabel global satu baris, tanpa data tenant).
        let epoch_row = tx
            .query_opt(
                "SELECT restore_epoch FROM sync_restore_epoch WHERE one = 1",
                &[],
            )
            .await
            .map_err(|e| {
                ErrorDownlink::Database(format!("gagal membaca sync_restore_epoch: {e}"))
            })?;
        let server_epoch: Uuid = epoch_row
            .ok_or_else(|| {
                ErrorDownlink::Database("tabel sync_restore_epoch belum terisi".to_owned())
            })?
            .try_get("restore_epoch")
            .map_err(|e| {
                ErrorDownlink::Database(format!("kolom restore_epoch tidak terbaca: {e}"))
            })?;

        // 2) Baca nomor urut tertinggi tenant saat ini (belum ada baris -> 0).
        let cursor_row = tx
            .query_opt(
                "SELECT last_seq FROM sync_tenant_cursor WHERE tenant_id = $1",
                &[&tenant_id],
            )
            .await
            .map_err(|e| {
                ErrorDownlink::Database(format!("gagal membaca sync_tenant_cursor: {e}"))
            })?;
        let last_seq: i64 = match cursor_row {
            Some(row) => row.try_get("last_seq").map_err(|e| {
                ErrorDownlink::Database(format!("kolom last_seq tidak terbaca: {e}"))
            })?,
            None => 0,
        };

        // 3) Pengecekan NeedResync (cocok 1-ke-1 dengan tla/UnduhRestore.tla):
        //    - cursor == 0 dan epoch kosong: diizinkan (HP baru belajar server_epoch).
        //    - cursor == 0 dan epoch terisi tetapi beda: 409 RESYNC_REQUIRED.
        //    - cursor > 0 dan epoch beda: 409 RESYNC_REQUIRED.
        //    - cursor > last_seq: 409 RESYNC_REQUIRED.
        //    - cursor > 0 dan change_token baris cursor hilang/tidak cocok: 409 RESYNC_REQUIRED.
        if cursor == 0 && epoch.is_some_and(|e| e != server_epoch) {
            return Err(ErrorDownlink::WajibUnduhUlang {
                alasan: "EPOCH_MISMATCH",
                server_epoch,
            });
        }
        if cursor > 0 && epoch != Some(server_epoch) {
            return Err(ErrorDownlink::WajibUnduhUlang {
                alasan: "EPOCH_MISMATCH",
                server_epoch,
            });
        }
        if cursor > last_seq {
            return Err(ErrorDownlink::WajibUnduhUlang {
                alasan: "CURSOR_AHEAD",
                server_epoch,
            });
        }

        let mut last_change_token: Option<Uuid> = None;
        if cursor > 0 {
            let token_row = tx
                .query_opt(
                    "SELECT change_token \
                     FROM sync_change_log \
                     WHERE tenant_id = $1 AND change_seq = $2",
                    &[&tenant_id, &cursor],
                )
                .await
                .map_err(|e| {
                    ErrorDownlink::Database(format!(
                        "gagal memeriksa change_token pada cursor {cursor}: {e}"
                    ))
                })?;
            let Some(row) = token_row else {
                return Err(ErrorDownlink::WajibUnduhUlang {
                    alasan: "CURSOR_TOKEN_MISMATCH",
                    server_epoch,
                });
            };
            let token_server: Uuid = row.try_get("change_token").map_err(|e| {
                ErrorDownlink::Database(format!("kolom change_token tidak terbaca: {e}"))
            })?;
            if Some(token_server) != cursor_token {
                return Err(ErrorDownlink::WajibUnduhUlang {
                    alasan: "CURSOR_TOKEN_MISMATCH",
                    server_epoch,
                });
            }
            last_change_token = Some(token_server);
        }

        let now_row = tx
            .query_one(
                "SELECT (floor(extract(epoch from now()) * 1000))::bigint AS now_ms",
                &[],
            )
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membaca waktu server: {e}")))?;
        let generated_at_ms: i64 = now_row
            .try_get("now_ms")
            .map_err(|e| ErrorDownlink::Database(format!("kolom now_ms tidak terbaca: {e}")))?;

        let rows = tx
            .query(
                "SELECT change_seq, change_token, entity_type, operation, payload \
                 FROM sync_change_log \
                 WHERE tenant_id = $1 \
                   AND change_seq > $3 \
                   AND (store_id IS NULL OR store_id = $2) \
                 ORDER BY change_seq ASC \
                 LIMIT $4",
                &[&tenant_id, &store_id, &cursor, &batas_ambil],
            )
            .await
            .map_err(|e| ErrorDownlink::Database(format!("gagal membaca sync_change_log: {e}")))?;

        tx.commit().await.map_err(|e| {
            ErrorDownlink::Database(format!("gagal commit baca sync_change_log: {e}"))
        })?;

        let lebih_dari_limit = rows.len() > limit;
        let mut has_more = lebih_dari_limit;
        let mut next_cursor = cursor;
        let mut changes = Vec::new();
        let mut perkiraan_byte: usize = 96;

        for r in rows.into_iter().take(limit) {
            let change_seq: i64 = r.try_get("change_seq").map_err(|e| {
                ErrorDownlink::Database(format!("kolom change_seq tidak terbaca: {e}"))
            })?;
            let change_token: Uuid = r.try_get("change_token").map_err(|e| {
                ErrorDownlink::Database(format!("kolom change_token tidak terbaca: {e}"))
            })?;
            let entity_type: String = r.try_get("entity_type").map_err(|e| {
                ErrorDownlink::Database(format!("kolom entity_type tidak terbaca: {e}"))
            })?;
            let operation: String = r.try_get("operation").map_err(|e| {
                ErrorDownlink::Database(format!("kolom operation tidak terbaca: {e}"))
            })?;
            let payload: serde_json::Value = r.try_get("payload").map_err(|e| {
                ErrorDownlink::Database(format!("kolom payload tidak terbaca: {e}"))
            })?;

            let change = bangun_downlink_change(change_seq, &entity_type, &operation, &payload)?;
            let ukuran_item = change.encoded_len().saturating_add(4);
            if perkiraan_byte.saturating_add(ukuran_item) > BATAS_MAKS_BYTE_PAKET {
                if changes.is_empty() {
                    return Err(ErrorDownlink::FormatPaket(
                        "satu perubahan tunggal melebihi batas ukuran paket 1 MiB".to_owned(),
                    ));
                }
                has_more = true;
                break;
            }
            perkiraan_byte = perkiraan_byte.saturating_add(ukuran_item);
            next_cursor = change_seq;
            last_change_token = Some(change_token);
            changes.push(change);
        }

        let paket = DownlinkPacket {
            tenant_id: tenant_id.as_bytes().to_vec(),
            store_id: store_id.as_bytes().to_vec(),
            from_cursor: cursor,
            next_cursor,
            has_more,
            generated_at_ms,
            changes,
            restore_epoch: server_epoch.as_bytes().to_vec(),
            last_change_token: last_change_token.map_or_else(Vec::new, |t| t.as_bytes().to_vec()),
        };

        bungkus_paket_online(&paket)
            .map_err(|e| ErrorDownlink::FormatPaket(format!("gagal membungkus paket: {e}")))
    }
}
