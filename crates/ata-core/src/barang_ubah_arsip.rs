//! PR 1c: Ubah barang, ubah harga cepat + riwayat *append-only* berantai hash
//! (`blake3`), arsipkan/pulihkan tanpa hapus, serta sumber tunggal panjang PIN
//! dan daftar barang dengan filter arsip.
//!
//! Seluruh pemeriksaan izin (`TiketAksi<TambahBarang>`), validasi teks/angka,
//! keunikan SKU/barcode (kecuali milik barang itu sendiri), dan rantai hash
//! berada di `ata-core`. UI Android hanya merender.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::barang_katalog::ErrorBarangKatalog;
use crate::buat_barang::{cek_teks_aman, urai_harga_jual_teks};
use crate::db::Database;
use crate::otorisasi::{TambahBarang, TiketAksi};
use crate::perintah::PANJANG_ID;
use crate::uang::parse_rupiah_non_negatif;

/// Panjang PIN resmi aplikasi Ata (sumber tunggal untuk UI Android).
pub const PANJANG_PIN_RESMI: u32 = 6;

/// Hash awal (genesis) 32 byte nol untuk baris pertama rantai hash.
const HASH_GENESIS: [u8; 32] = [0u8; 32];

/// Mengembalikan panjang PIN resmi (dipakai UI agar tidak meng-hardcode angka `6`).
#[must_use]
pub fn panjang_pin_resmi() -> u32 {
    PANJANG_PIN_RESMI
}

/// Masukan mentah untuk mengubah identitas dan harga dasar barang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputUbahBarang {
    pub product_id: [u8; PANJANG_ID],
    pub nama: String,
    pub sku: String,
    pub category: String,
    pub avatar_symbol: String,
    pub barcode_dasar: String,
    pub harga_jual_teks: String,
    pub harga_grosir_teks: String,
    pub alasan: String,
}

/// Masukan mentah untuk ubah harga cepat satu satuan barang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputUbahHargaCepat {
    pub product_id: [u8; PANJANG_ID],
    pub unit_id: Option<[u8; PANJANG_ID]>,
    pub harga_jual_baru_teks: String,
    pub harga_grosir_baru_teks: String,
    pub alasan: String,
}

/// Satu entri riwayat perubahan harga (urut terbaru dulu saat ditampilkan).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarisRiwayatHarga {
    pub id: i64,
    pub product_id: [u8; PANJANG_ID],
    pub unit_name: String,
    pub old_price_rp: i64,
    pub new_price_rp: i64,
    pub old_wholesale_rp: Option<i64>,
    pub new_wholesale_rp: Option<i64>,
    pub reason: String,
    pub actor_user_id: [u8; PANJANG_ID],
    pub created_at_ms: i64,
}

/// Satu entri log perubahan/arsip barang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarisLogPerubahanBarang {
    pub id: i64,
    pub product_id: [u8; PANJANG_ID],
    pub event_kind: String,
    pub summary: String,
    pub actor_user_id: [u8; PANJANG_ID],
    pub created_at_ms: i64,
}

struct EntriRiwayatHarga<'a> {
    product_id: &'a [u8; PANJANG_ID],
    unit_id: Option<&'a [u8; PANJANG_ID]>,
    unit_name: &'a str,
    old_price_rp: i64,
    new_price_rp: i64,
    old_wholesale_rp: Option<i64>,
    new_wholesale_rp: Option<i64>,
    reason: &'a str,
    actor_user_id: &'a [u8; PANJANG_ID],
    created_at_ms: i64,
}

fn hitung_hash_riwayat_harga(prev_hash: &[u8; 32], e: &EntriRiwayatHarga<'_>) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ata-price-history-v1");
    h.update(prev_hash);
    h.update(e.product_id);
    h.update(&(e.unit_name.len() as u32).to_le_bytes());
    h.update(e.unit_name.as_bytes());
    h.update(&e.old_price_rp.to_le_bytes());
    h.update(&e.new_price_rp.to_le_bytes());
    h.update(&e.old_wholesale_rp.unwrap_or(-1).to_le_bytes());
    h.update(&e.new_wholesale_rp.unwrap_or(-1).to_le_bytes());
    h.update(&(e.reason.len() as u32).to_le_bytes());
    h.update(e.reason.as_bytes());
    h.update(e.actor_user_id);
    h.update(&e.created_at_ms.to_le_bytes());
    *h.finalize().as_bytes()
}

fn hitung_hash_log_perubahan(
    prev_hash: &[u8; 32],
    product_id: &[u8; PANJANG_ID],
    event_kind: &str,
    summary: &str,
    actor_user_id: &[u8; PANJANG_ID],
    created_at_ms: i64,
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ata-product-change-log-v1");
    h.update(prev_hash);
    h.update(product_id);
    h.update(&(event_kind.len() as u32).to_le_bytes());
    h.update(event_kind.as_bytes());
    h.update(&(summary.len() as u32).to_le_bytes());
    h.update(summary.as_bytes());
    h.update(actor_user_id);
    h.update(&created_at_ms.to_le_bytes());
    *h.finalize().as_bytes()
}

fn ambil_prev_hash(tx: &Transaction<'_>, tabel: &str) -> Result<[u8; 32], ErrorBarangKatalog> {
    let sql = format!("SELECT row_hash FROM {tabel} ORDER BY id DESC LIMIT 1");
    let opt: Option<Vec<u8>> = tx
        .query_row(&sql, [], |r| r.get(0))
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca prev_hash {tabel}: {e}")))?;
    match opt {
        None => Ok(HASH_GENESIS),
        Some(bytes) => bytes.try_into().map_err(|_| {
            ErrorBarangKatalog::Database(format!("panjang prev_hash pada {tabel} tidak valid"))
        }),
    }
}

fn catat_riwayat_harga_tx(
    tx: &Transaction<'_>,
    e: &EntriRiwayatHarga<'_>,
) -> Result<(), ErrorBarangKatalog> {
    let prev = ambil_prev_hash(tx, "product_price_history")?;
    let row_hash = hitung_hash_riwayat_harga(&prev, e);
    tx.execute(
        "INSERT INTO product_price_history (
            product_id, unit_id, unit_name, old_price_rp, new_price_rp,
            old_wholesale_rp, new_wholesale_rp, reason, actor_user_id,
            created_at_ms, prev_hash, row_hash
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            e.product_id.as_slice(),
            e.unit_id.map(<[u8; PANJANG_ID]>::as_slice),
            e.unit_name,
            e.old_price_rp,
            e.new_price_rp,
            e.old_wholesale_rp,
            e.new_wholesale_rp,
            e.reason,
            e.actor_user_id.as_slice(),
            e.created_at_ms,
            prev.as_slice(),
            row_hash.as_slice(),
        ],
    )
    .map_err(|err| ErrorBarangKatalog::Database(format!("gagal simpan riwayat harga: {err}")))?;
    Ok(())
}

fn catat_log_perubahan_tx(
    tx: &Transaction<'_>,
    product_id: &[u8; PANJANG_ID],
    event_kind: &str,
    summary: &str,
    actor_user_id: &[u8; PANJANG_ID],
    created_at_ms: i64,
) -> Result<(), ErrorBarangKatalog> {
    let prev = ambil_prev_hash(tx, "product_change_log")?;
    let row_hash = hitung_hash_log_perubahan(
        &prev,
        product_id,
        event_kind,
        summary,
        actor_user_id,
        created_at_ms,
    );
    tx.execute(
        "INSERT INTO product_change_log (
            product_id, event_kind, summary, actor_user_id, created_at_ms, prev_hash, row_hash
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            product_id.as_slice(),
            event_kind,
            summary,
            actor_user_id.as_slice(),
            created_at_ms,
            prev.as_slice(),
            row_hash.as_slice(),
        ],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal simpan log perubahan barang: {e}")))?;
    Ok(())
}

fn urai_grosir_opsional(teks: &str) -> Result<Option<i64>, ErrorBarangKatalog> {
    let bersih = teks.trim();
    if bersih.is_empty() {
        return Ok(None);
    }
    let nilai = parse_rupiah_non_negatif(bersih, "harga grosir")
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    Ok(Some(nilai))
}

fn cek_duplikat_sku_kecuali(
    tx: &Transaction<'_>,
    sku: &str,
    product_id: &[u8; PANJANG_ID],
) -> Result<(), ErrorBarangKatalog> {
    let ada: bool = tx
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM product
                WHERE lower(trim(sku)) = lower(trim(?1)) AND product_id <> ?2
            )",
            params![sku, product_id.as_slice()],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek duplikat SKU: {e}")))?;
    if ada {
        return Err(ErrorBarangKatalog::Duplikat(format!(
            "SKU \"{sku}\" sudah dipakai barang lain."
        )));
    }
    Ok(())
}

fn cek_duplikat_barcode_kecuali(
    tx: &Transaction<'_>,
    barcode: &str,
    unit_id: &[u8; PANJANG_ID],
) -> Result<(), ErrorBarangKatalog> {
    let ada: bool = tx
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM product_unit
                WHERE barcode IS NOT NULL
                  AND lower(trim(barcode)) = lower(trim(?1))
                  AND unit_id <> ?2
            )",
            params![barcode, unit_id.as_slice()],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek duplikat barcode: {e}")))?;
    if ada {
        return Err(ErrorBarangKatalog::Duplikat(format!(
            "Barcode \"{barcode}\" sudah dipakai barang lain."
        )));
    }
    Ok(())
}

fn ke_id16(bytes: Vec<u8>, label: &str) -> Result<[u8; PANJANG_ID], ErrorBarangKatalog> {
    bytes
        .try_into()
        .map_err(|_| ErrorBarangKatalog::Database(format!("panjang {label} tidak valid")))
}

/// Mengubah detail barang + harga satuan dasar secara atomik (wajib `TiketAksi<TambahBarang>`).
pub fn ubah_barang(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    actor_user_id: [u8; PANJANG_ID],
    sekarang_ms: i64,
    input: &InputUbahBarang,
) -> Result<String, ErrorBarangKatalog> {
    let _ = tiket;
    let nama = input.nama.trim();
    cek_teks_aman(nama, "nama barang", 200, true)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    let sku = input.sku.trim();
    cek_teks_aman(sku, "SKU", 64, true)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    let category = input.category.trim();
    cek_teks_aman(category, "kategori", 64, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    let avatar = input.avatar_symbol.trim();
    cek_teks_aman(avatar, "avatar", 16, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    let barcode_opt = {
        let bc = input.barcode_dasar.trim();
        if bc.is_empty() {
            None
        } else {
            cek_teks_aman(bc, "barcode", 64, true)
                .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
            Some(bc)
        }
    };
    let harga_baru = urai_harga_jual_teks(&input.harga_jual_teks, "harga jual")
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    let grosir_baru = urai_grosir_opsional(&input.harga_grosir_teks)?;
    let alasan = input.alasan.trim();
    cek_teks_aman(alasan, "alasan", 200, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal mulai transaksi ubah: {e}")))?;

    let nama_lama_opt: Option<String> = tx
        .query_row(
            "SELECT name FROM product WHERE product_id = ?1",
            params![input.product_id.as_slice()],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cari barang: {e}")))?;
    if nama_lama_opt.is_none() {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Barang tidak ditemukan.".to_owned(),
        ));
    }
    cek_duplikat_sku_kecuali(&tx, sku, &input.product_id)?;

    let unit_opt: Option<(Vec<u8>, String, i64, Option<i64>)> = tx
        .query_row(
            "SELECT unit_id, unit_name, COALESCE(sell_price_rp, 0), wholesale_price_rp
             FROM product_unit
             WHERE product_id = ?1 AND is_base = 1
             LIMIT 1",
            params![input.product_id.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca satuan dasar: {e}")))?;

    let (unit_id_vec, unit_name, harga_lama, grosir_lama) = unit_opt.ok_or_else(|| {
        ErrorBarangKatalog::Database("Satuan dasar barang tidak ditemukan.".to_owned())
    })?;
    let unit_id = ke_id16(unit_id_vec, "unit_id")?;

    if let Some(bc) = barcode_opt {
        cek_duplikat_barcode_kecuali(&tx, bc, &unit_id)?;
    }

    tx.execute(
        "UPDATE product
         SET name = ?1, sku = ?2, category = ?3, avatar_symbol = ?4, local_pending_sync = 1
         WHERE product_id = ?5",
        params![nama, sku, category, avatar, input.product_id.as_slice()],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal ubah barang: {e}")))?;

    tx.execute(
        "UPDATE product_unit
         SET barcode = ?1, sell_price_rp = ?2, wholesale_price_rp = ?3, local_pending_sync = 1
         WHERE unit_id = ?4",
        params![barcode_opt, harga_baru, grosir_baru, unit_id.as_slice()],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal ubah satuan dasar: {e}")))?;

    if harga_lama != harga_baru || grosir_lama != grosir_baru {
        catat_riwayat_harga_tx(
            &tx,
            &EntriRiwayatHarga {
                product_id: &input.product_id,
                unit_id: Some(&unit_id),
                unit_name: &unit_name,
                old_price_rp: harga_lama,
                new_price_rp: harga_baru,
                old_wholesale_rp: grosir_lama,
                new_wholesale_rp: grosir_baru,
                reason: alasan,
                actor_user_id: &actor_user_id,
                created_at_ms: sekarang_ms,
            },
        )?;
    }

    let ringkas = if alasan.is_empty() {
        format!("Ubah barang \"{nama}\" (SKU {sku})")
    } else {
        format!("Ubah barang \"{nama}\" (SKU {sku}): {alasan}")
    };
    catat_log_perubahan_tx(
        &tx,
        &input.product_id,
        "edit",
        &ringkas,
        &actor_user_id,
        sekarang_ms,
    )?;

    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal commit ubah barang: {e}")))?;
    Ok(format!("Barang \"{nama}\" berhasil diperbarui."))
}

/// Mengubah harga satu satuan barang secara cepat dan mencatat riwayat *append-only* berantai hash.
pub fn ubah_harga_cepat(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    actor_user_id: [u8; PANJANG_ID],
    sekarang_ms: i64,
    input: &InputUbahHargaCepat,
) -> Result<String, ErrorBarangKatalog> {
    let _ = tiket;
    let harga_baru = urai_harga_jual_teks(&input.harga_jual_baru_teks, "harga jual baru")
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    let grosir_baru = urai_grosir_opsional(&input.harga_grosir_baru_teks)?;
    let alasan = input.alasan.trim();
    cek_teks_aman(alasan, "alasan ubah harga", 200, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let tx = db.conn_mut().transaction().map_err(|e| {
        ErrorBarangKatalog::Database(format!("gagal mulai transaksi ubah harga: {e}"))
    })?;

    let unit_row: Option<(Vec<u8>, String, i64, Option<i64>)> = match input.unit_id {
        Some(uid) => tx
            .query_row(
                "SELECT unit_id, unit_name, COALESCE(sell_price_rp, 0), wholesale_price_rp
                 FROM product_unit
                 WHERE unit_id = ?1 AND product_id = ?2",
                params![uid.as_slice(), input.product_id.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional(),
        None => tx
            .query_row(
                "SELECT unit_id, unit_name, COALESCE(sell_price_rp, 0), wholesale_price_rp
                 FROM product_unit
                 WHERE product_id = ?1 AND is_base = 1
                 LIMIT 1",
                params![input.product_id.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional(),
    }
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cari satuan: {e}")))?;

    let (unit_id_vec, unit_name, harga_lama, grosir_lama) = unit_row.ok_or_else(|| {
        ErrorBarangKatalog::MasukanTidakValid("Satuan barang tidak ditemukan.".to_owned())
    })?;
    let unit_id = ke_id16(unit_id_vec, "unit_id")?;

    tx.execute(
        "UPDATE product_unit
         SET sell_price_rp = ?1, wholesale_price_rp = ?2, local_pending_sync = 1
         WHERE unit_id = ?3",
        params![harga_baru, grosir_baru, unit_id.as_slice()],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal perbarui harga satuan: {e}")))?;
    tx.execute(
        "UPDATE product SET local_pending_sync = 1 WHERE product_id = ?1",
        params![input.product_id.as_slice()],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal tandai barang lokal: {e}")))?;

    catat_riwayat_harga_tx(
        &tx,
        &EntriRiwayatHarga {
            product_id: &input.product_id,
            unit_id: Some(&unit_id),
            unit_name: &unit_name,
            old_price_rp: harga_lama,
            new_price_rp: harga_baru,
            old_wholesale_rp: grosir_lama,
            new_wholesale_rp: grosir_baru,
            reason: alasan,
            actor_user_id: &actor_user_id,
            created_at_ms: sekarang_ms,
        },
    )?;

    let ringkas = format!("Ubah harga {unit_name}: Rp {harga_lama} -> Rp {harga_baru}");
    catat_log_perubahan_tx(
        &tx,
        &input.product_id,
        "price_change",
        &ringkas,
        &actor_user_id,
        sekarang_ms,
    )?;

    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal commit ubah harga: {e}")))?;
    Ok(format!(
        "Harga satuan {unit_name} diperbarui ke Rp {harga_baru}."
    ))
}

/// Mengarsipkan (`active = 0`) atau mengaktifkan kembali (`active = 1`) barang **tanpa menghapus**.
pub fn atur_arsip_barang(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    actor_user_id: [u8; PANJANG_ID],
    sekarang_ms: i64,
    product_id: [u8; PANJANG_ID],
    arsipkan: bool,
    alasan: &str,
) -> Result<String, ErrorBarangKatalog> {
    let _ = tiket;
    let alasan_bersih = alasan.trim();
    cek_teks_aman(alasan_bersih, "alasan arsip", 200, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal mulai transaksi arsip: {e}")))?;

    let nama_opt: Option<String> = tx
        .query_row(
            "SELECT name FROM product WHERE product_id = ?1",
            params![product_id.as_slice()],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cari barang: {e}")))?;
    let nama = nama_opt.ok_or_else(|| {
        ErrorBarangKatalog::MasukanTidakValid("Barang tidak ditemukan.".to_owned())
    })?;

    let active_baru: i64 = if arsipkan { 0 } else { 1 };
    let event_kind = if arsipkan { "archive" } else { "restore" };
    tx.execute(
        "UPDATE product SET active = ?1, local_pending_sync = 1 WHERE product_id = ?2",
        params![active_baru, product_id.as_slice()],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal ubah status arsip: {e}")))?;

    let ringkas = if arsipkan {
        format!("Arsipkan barang \"{nama}\": {alasan_bersih}")
    } else {
        format!("Aktifkan kembali barang \"{nama}\": {alasan_bersih}")
    };
    catat_log_perubahan_tx(
        &tx,
        &product_id,
        event_kind,
        &ringkas,
        &actor_user_id,
        sekarang_ms,
    )?;

    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal commit arsip: {e}")))?;
    if arsipkan {
        Ok(format!(
            "Barang \"{nama}\" diarsipkan (data dan riwayat tetap utuh)."
        ))
    } else {
        Ok(format!("Barang \"{nama}\" diaktifkan kembali."))
    }
}

/// Mengambil riwayat perubahan harga satu barang (urut terbaru dulu).
pub fn daftar_riwayat_harga(
    db: &Database,
    product_id: [u8; PANJANG_ID],
) -> Result<Vec<BarisRiwayatHarga>, ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT id, product_id, unit_name, old_price_rp, new_price_rp,
                    old_wholesale_rp, new_wholesale_rp, reason, actor_user_id, created_at_ms
             FROM product_price_history
             WHERE product_id = ?1
             ORDER BY id DESC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca riwayat harga: {e}")))?;
    let rows = stmt
        .query_map(params![product_id.as_slice()], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, Vec<u8>>(8)?,
                r.get::<_, i64>(9)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query riwayat harga: {e}")))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, pid, unit_name, old_p, new_p, old_w, new_w, reason, actor, ts) =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("gagal ambil baris: {e}")))?;
        out.push(BarisRiwayatHarga {
            id,
            product_id: ke_id16(pid, "product_id")?,
            unit_name,
            old_price_rp: old_p,
            new_price_rp: new_p,
            old_wholesale_rp: old_w,
            new_wholesale_rp: new_w,
            reason,
            actor_user_id: ke_id16(actor, "actor_user_id")?,
            created_at_ms: ts,
        });
    }
    Ok(out)
}

/// Memverifikasi keutuhan seluruh rantai hash `product_price_history`.
pub fn verifikasi_rantai_riwayat_harga(db: &Database) -> Result<(), ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT product_id, unit_name, old_price_rp, new_price_rp,
                    old_wholesale_rp, new_wholesale_rp, reason, actor_user_id,
                    created_at_ms, prev_hash, row_hash
             FROM product_price_history
             ORDER BY id ASC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal verifikasi riwayat: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Vec<u8>>(7)?,
                r.get::<_, i64>(8)?,
                r.get::<_, Vec<u8>>(9)?,
                r.get::<_, Vec<u8>>(10)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query verifikasi: {e}")))?;
    let mut diharapkan = HASH_GENESIS;
    for row in rows {
        let (pid, unit_name, old_p, new_p, old_w, new_w, reason, actor, ts, prev_v, hash_v) =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris rusak: {e}")))?;
        let pid16 = ke_id16(pid, "product_id")?;
        let actor16 = ke_id16(actor, "actor_user_id")?;
        let prev: [u8; 32] = prev_v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang prev_hash rusak".to_owned()))?;
        let row_hash: [u8; 32] = hash_v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang row_hash rusak".to_owned()))?;
        if prev != diharapkan {
            return Err(ErrorBarangKatalog::Database(
                "Rantai hash product_price_history putus (prev_hash tidak cocok).".to_owned(),
            ));
        }
        let hitung = hitung_hash_riwayat_harga(
            &prev,
            &EntriRiwayatHarga {
                product_id: &pid16,
                unit_id: None,
                unit_name: &unit_name,
                old_price_rp: old_p,
                new_price_rp: new_p,
                old_wholesale_rp: old_w,
                new_wholesale_rp: new_w,
                reason: &reason,
                actor_user_id: &actor16,
                created_at_ms: ts,
            },
        );
        if hitung != row_hash {
            return Err(ErrorBarangKatalog::Database(
                "Rantai hash product_price_history tidak cocok (data diubah).".to_owned(),
            ));
        }
        diharapkan = row_hash;
    }
    Ok(())
}

/// Memverifikasi keutuhan seluruh rantai hash `product_change_log`.
pub fn verifikasi_rantai_log_perubahan(db: &Database) -> Result<(), ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT product_id, event_kind, summary, actor_user_id, created_at_ms, prev_hash, row_hash
             FROM product_change_log
             ORDER BY id ASC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal verifikasi log: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Vec<u8>>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, Vec<u8>>(5)?,
                r.get::<_, Vec<u8>>(6)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query log: {e}")))?;
    let mut diharapkan = HASH_GENESIS;
    for row in rows {
        let (pid, kind, summary, actor, ts, prev_v, hash_v) =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris log rusak: {e}")))?;
        let pid16 = ke_id16(pid, "product_id")?;
        let actor16 = ke_id16(actor, "actor_user_id")?;
        let prev: [u8; 32] = prev_v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang prev_hash rusak".to_owned()))?;
        let row_hash: [u8; 32] = hash_v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang row_hash rusak".to_owned()))?;
        if prev != diharapkan {
            return Err(ErrorBarangKatalog::Database(
                "Rantai hash product_change_log putus (prev_hash tidak cocok).".to_owned(),
            ));
        }
        let hitung = hitung_hash_log_perubahan(&prev, &pid16, &kind, &summary, &actor16, ts);
        if hitung != row_hash {
            return Err(ErrorBarangKatalog::Database(
                "Rantai hash product_change_log tidak cocok (data diubah).".to_owned(),
            ));
        }
        diharapkan = row_hash;
    }
    Ok(())
}
