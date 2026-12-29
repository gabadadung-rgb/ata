use super::{ErrorDaftar, ErrorStore, StorePg};
use crate::enroll::{
    BalasanDaftarPerangkat, DaftarPerangkatMasuk, KodeDaftarBaru, StatusPerangkat,
    buat_kode_daftar_acak, validasi_masa_berlaku_detik, verifikasi_bukti_kunci,
};
use uuid::Uuid;

impl StorePg {
    /// Membaca status perangkat (`status`, `last_seq`, `durable_seq`) secara baca-saja
    /// di bawah peran `ata_app` dan `set_config('app.tenant_id', $1, true)` (*fail-closed*).
    pub async fn status_perangkat(
        &self,
        tenant_id: Uuid,
        device_id: Uuid,
    ) -> Result<Option<crate::proto_api::BalasanStatusPerangkat>, ErrorStore> {
        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal mengambil koneksi pool: {e}")))?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal memulai transaksi: {e}")))?;

        let tenant_str = tenant_id.to_string();
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_str],
        )
        .await
        .map_err(|e| ErrorStore::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let row = tx
            .query_opt(
                "SELECT status, last_seq
                 FROM device
                 WHERE tenant_id = $1 AND device_id = $2",
                &[&tenant_id, &device_id],
            )
            .await
            .map_err(|e| ErrorStore::Database(format!("gagal membaca status perangkat: {e}")))?;

        tx.commit().await.map_err(|e| {
            ErrorStore::Database(format!("gagal commit transaksi baca status: {e}"))
        })?;

        let Some(r) = row else {
            return Ok(None);
        };
        let status: String = r.get(0);
        let last_seq_i64: i64 = r.get(1);
        let last_seq = u64::try_from(last_seq_i64)
            .map_err(|_| ErrorStore::Database("last_seq perangkat negatif".to_owned()))?;

        Ok(Some(crate::proto_api::BalasanStatusPerangkat {
            device_id: device_id.to_string(),
            status,
            last_seq,
            durable_seq: crate::proto_api::DURABLE_SEQ_AWAL,
        }))
    }

    /// Membuat kode daftar sekali pakai (fungsi internal; belum dibuka sebagai endpoint HTTP).
    /// Hanya menyimpan `code_hash` BLAKE3 32 byte, bukan teks kode asli.
    pub async fn buat_kode_daftar(
        &self,
        tenant_id: Uuid,
        store_id: Uuid,
        device_code: &str,
        created_by: Uuid,
        masa_berlaku_detik: i64,
    ) -> Result<KodeDaftarBaru, ErrorDaftar> {
        let kode_perangkat = crate::enroll::validasi_device_code(device_code)
            .map_err(ErrorDaftar::MasukanTidakValid)?;
        let masa_berlaku = validasi_masa_berlaku_detik(masa_berlaku_detik)
            .map_err(ErrorDaftar::MasukanTidakValid)?;

        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal mengambil koneksi pool: {e}")))?;

        crate::bootstrap::pastikan_peran_bukan_admin(&client)
            .await
            .map_err(|e| ErrorDaftar::Database(e.to_string()))?;

        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal membuka transaksi: {e}")))?;

        // Pilihan A (fail-closed): set tenant_id di awal transaksi sebelum query pertama.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDaftar::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        // Pastikan pembuat kode aktif dan memiliki peran owner atau manager untuk toko ini.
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
                &[&tenant_id, &created_by, &store_id],
            )
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal memeriksa peran pembuat: {e}")))?;

        if berwenang.is_none() {
            return Err(ErrorDaftar::TidakBerwenang(
                "pengguna bukan owner atau manager aktif untuk toko ini".to_owned(),
            ));
        }

        // Pastikan device_code belum terpakai di tabel device (kode perangkat tidak dipakai ulang).
        let sudah_ada = tx
            .query_opt(
                "SELECT 1 FROM device \
                 WHERE tenant_id = $1 AND store_id = $2 AND device_code = $3 \
                 LIMIT 1",
                &[&tenant_id, &store_id, &kode_perangkat],
            )
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal memeriksa device_code: {e}")))?;

        if sudah_ada.is_some() {
            return Err(ErrorDaftar::KonflikPerangkat(
                "device_code sudah dipakai perangkat lain di toko ini".to_owned(),
            ));
        }

        let (enrollment_code, code_hash) =
            buat_kode_daftar_acak().map_err(ErrorDaftar::Database)?;
        let code_id = Uuid::now_v7();
        let hash_bytes = code_hash.as_slice();

        let hasil_insert = tx
            .execute(
                "INSERT INTO device_enrollment_code \
                   (tenant_id, code_id, store_id, device_code, code_hash, expires_at, created_by) \
                 VALUES ($1, $2, $3, $4, $5, now() + ($6::bigint * interval '1 second'), $7)",
                &[
                    &tenant_id,
                    &code_id,
                    &store_id,
                    &kode_perangkat,
                    &hash_bytes,
                    &masa_berlaku,
                    &created_by,
                ],
            )
            .await;

        if let Err(e) = hasil_insert {
            if let Some(db_err) = e.as_db_error()
                && db_err.code().code() == "23505"
            {
                return Err(ErrorDaftar::KonflikPerangkat(
                    "kode daftar aktif untuk device_code ini sudah ada".to_owned(),
                ));
            }
            return Err(ErrorDaftar::Database(format!(
                "gagal menyimpan kode daftar: {e}"
            )));
        }

        tx.commit()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal commit kode daftar: {e}")))?;

        Ok(KodeDaftarBaru {
            code_id,
            enrollment_code,
            code_hash,
        })
    }

    /// Menukar kode daftar sekali pakai dengan baris `device` baru secara atomik.
    /// Memakai `FOR UPDATE` pada baris kode daftar sehingga dua request paralel
    /// tidak pernah bisa memakai kode yang sama.
    pub async fn tukar_kode_daftar(
        &self,
        masuk: &DaftarPerangkatMasuk,
    ) -> Result<BalasanDaftarPerangkat, ErrorDaftar> {
        // Verifikasi bukti kepemilikan kunci Ed25519 sebelum menyentuh database.
        verifikasi_bukti_kunci(masuk).map_err(ErrorDaftar::BuktiKunciTidakValid)?;

        let mut client = self
            .pool
            .get()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal mengambil koneksi pool: {e}")))?;
        let tx = client
            .transaction()
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal membuka transaksi: {e}")))?;

        // Pilihan A (fail-closed): set tenant_id di awal transaksi sebelum query pertama.
        tx.execute(
            "SELECT set_config('app.tenant_id', $1, true)",
            &[&masuk.tenant_id.to_string()],
        )
        .await
        .map_err(|e| ErrorDaftar::Database(format!("gagal mengatur app.tenant_id: {e}")))?;

        let hash_bytes = masuk.code_hash.as_slice();
        let baris = tx
            .query_opt(
                "SELECT code_id, store_id, device_code, \
                        (used_at IS NOT NULL), \
                        (revoked_at IS NOT NULL), \
                        (expires_at <= now()) \
                 FROM device_enrollment_code \
                 WHERE tenant_id = $1 AND code_hash = $2 \
                 FOR UPDATE",
                &[&masuk.tenant_id, &hash_bytes],
            )
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal mengunci kode daftar: {e}")))?;

        let Some(row) = baris else {
            return Err(ErrorDaftar::KodeTidakDitemukan);
        };

        let code_id: Uuid = row.get(0);
        let store_id: Uuid = row.get(1);
        let device_code: String = row.get(2);
        let sudah_dipakai: bool = row.get(3);
        let sudah_dicabut: bool = row.get(4);
        let kedaluwarsa: bool = row.get(5);

        if sudah_dipakai {
            return Err(ErrorDaftar::KodeSudahDipakai);
        }
        if sudah_dicabut {
            return Err(ErrorDaftar::KodeDicabut);
        }
        if kedaluwarsa {
            return Err(ErrorDaftar::KodeKedaluwarsa);
        }

        let device_id = Uuid::now_v7();
        let pub_bytes = masuk.public_key.as_slice();

        let insert_device = tx
            .execute(
                "INSERT INTO device \
                   (tenant_id, device_id, store_id, device_code, public_key, status, last_seq, last_hash) \
                 VALUES ($1, $2, $3, $4, $5, $6, 0, NULL)",
                &[
                    &masuk.tenant_id,
                    &device_id,
                    &store_id,
                    &device_code,
                    &pub_bytes,
                    &StatusPerangkat::Active.sebagai_teks(),
                ],
            )
            .await;

        if let Err(e) = insert_device {
            if let Some(db_err) = e.as_db_error()
                && db_err.code().code() == "23505"
            {
                return Err(ErrorDaftar::KonflikPerangkat(
                    "device_code atau public_key sudah dipakai perangkat lain".to_owned(),
                ));
            }
            return Err(ErrorDaftar::Database(format!(
                "gagal menyimpan perangkat baru: {e}"
            )));
        }

        let updated = tx
            .execute(
                "UPDATE device_enrollment_code \
                 SET used_at = now(), used_by_device_id = $3 \
                 WHERE tenant_id = $1 AND code_id = $2 AND used_at IS NULL",
                &[&masuk.tenant_id, &code_id, &device_id],
            )
            .await
            .map_err(|e| {
                ErrorDaftar::Database(format!("gagal menandai kode daftar terpakai: {e}"))
            })?;

        if updated != 1 {
            return Err(ErrorDaftar::KodeSudahDipakai);
        }

        let row_store = tx
            .query_one(
                "SELECT store_code FROM store WHERE tenant_id = $1 AND store_id = $2",
                &[&masuk.tenant_id, &store_id],
            )
            .await
            .map_err(|e| ErrorDaftar::Database(format!("gagal membaca store_code: {e}")))?;
        let store_code: String = row_store
            .try_get(0)
            .map_err(|e| ErrorDaftar::Database(format!("kolom store_code tidak terbaca: {e}")))?;

        tx.commit().await.map_err(|e| {
            ErrorDaftar::Database(format!("gagal commit pendaftaran perangkat: {e}"))
        })?;

        Ok(BalasanDaftarPerangkat {
            device_id: device_id.to_string(),
            store_id: store_id.to_string(),
            store_code,
            device_code,
            status: StatusPerangkat::Active,
            verify_key_ed25519_hex: self
                .trust_anchor_ed25519()
                .map(|vk| crate::downlink::ke_hex(&vk)),
        })
    }
}
