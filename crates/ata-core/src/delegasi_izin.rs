//! PR 4: Delegasi izin per karyawan (tambah barang, isi harga beli, ubah harga),
//! awalnya mati, PIN sendiri (Argon2id), bisa dicabut, *append-only* berantai hash
//! (`blake3`), serta daftar "menunggu diperiksa" untuk owner.

use rusqlite::{OptionalExtension, params};

use crate::barang_katalog::ErrorBarangKatalog;
use crate::buat_barang::cek_teks_aman;
use crate::db::Database;
use crate::id_uuid::buat_uuid_v7_baru;
use crate::otorisasi::{TambahBarang, TiketAksi};
use crate::perintah::PANJANG_ID;
use crate::sesi::buat_hash_pin;

const HASH_GENESIS: [u8; 32] = [0u8; 32];

/// Tiga izin delegasi resmi (awalnya semua mati).
pub const IZIN_DELEGASI_RESMI: &[&str] = &["tambah_barang", "isi_harga_beli", "ubah_harga"];

/// Masukan pembuatan akun karyawan baru oleh owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputTambahKaryawan<'a> {
    pub nama: &'a str,
    pub peran: &'a str,
    pub pin_karyawan: &'a str,
    pub sekarang_ms: i64,
}

/// Masukan pemberian/pencabutan satu izin delegasi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputAturIzin<'a> {
    pub owner_user_id: [u8; PANJANG_ID],
    pub target_user_id: [u8; PANJANG_ID],
    pub izin_key: &'a str,
    pub aktif: bool,
    pub note: &'a str,
    pub sekarang_ms: i64,
}

/// Satu item pada daftar "menunggu diperiksa" untuk owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemMenungguDiperiksa {
    pub id: i64,
    pub actor_user_id: [u8; PANJANG_ID],
    pub action_kind: String,
    pub summary: String,
    pub status: String,
    pub created_at_ms: i64,
}

fn hitung_hash_izin(
    prev_hash: &[u8; 32],
    user_id: &[u8; PANJANG_ID],
    izin_key: &str,
    event_kind: &str,
    note: &str,
    owner_id: &[u8; PANJANG_ID],
    created_at_ms: i64,
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ata-emp-perm-log-v1");
    h.update(prev_hash);
    h.update(user_id);
    h.update(&(izin_key.len() as u32).to_le_bytes());
    h.update(izin_key.as_bytes());
    h.update(&(event_kind.len() as u32).to_le_bytes());
    h.update(event_kind.as_bytes());
    h.update(&(note.len() as u32).to_le_bytes());
    h.update(note.as_bytes());
    h.update(owner_id);
    h.update(&created_at_ms.to_le_bytes());
    *h.finalize().as_bytes()
}

fn ke_id16(bytes: Vec<u8>, label: &str) -> Result<[u8; PANJANG_ID], ErrorBarangKatalog> {
    bytes
        .try_into()
        .map_err(|_| ErrorBarangKatalog::Database(format!("panjang {label} tidak valid")))
}

/// Menambah karyawan baru (kasir/supervisor) oleh owner dengan PIN sendiri.
/// Seluruh izin delegasi otomatis **mati** (`false`) saat dibuat.
pub fn tambah_karyawan_oleh_owner(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    input: &InputTambahKaryawan<'_>,
) -> Result<[u8; PANJANG_ID], ErrorBarangKatalog> {
    let _ = tiket;
    let nama = input.nama.trim();
    cek_teks_aman(nama, "nama karyawan", 120, true)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    let peran = input.peran.trim();
    if peran != "cashier" && peran != "supervisor" {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Peran karyawan hanya boleh 'cashier' atau 'supervisor'.".to_owned(),
        ));
    }
    let pin_hash = buat_hash_pin(input.pin_karyawan).map_err(|e| {
        ErrorBarangKatalog::MasukanTidakValid(format!("PIN karyawan tidak valid: {e}"))
    })?;

    let store_id: Vec<u8> = db
        .conn()
        .query_row("SELECT store_id FROM device_state WHERE one = 1", [], |r| {
            r.get(0)
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca store_id: {e}")))?;
    let user_id = buat_uuid_v7_baru(input.sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat user_id: {e}")))?;

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal transaksi karyawan: {e}")))?;
    tx.execute(
        "INSERT INTO app_user (user_id, name, role, pin_hash, active)
         VALUES (?1, ?2, ?3, ?4, 1)",
        params![user_id.as_slice(), nama, peran, pin_hash],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal tambah karyawan: {e}")))?;
    tx.execute(
        "INSERT INTO role_assignment (user_id, role, store_id)
         VALUES (?1, ?2, ?3)",
        params![user_id.as_slice(), peran, store_id.as_slice()],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal catat role_assignment: {e}")))?;
    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal commit karyawan: {e}")))?;
    Ok(user_id)
}

/// Mengaktifkan atau mencabut satu izin delegasi karyawan (append-only + rantai hash `blake3`).
pub fn atur_izin_karyawan(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    input: &InputAturIzin<'_>,
) -> Result<(), ErrorBarangKatalog> {
    let _ = tiket;
    let key = input.izin_key.trim();
    if !IZIN_DELEGASI_RESMI.contains(&key) {
        return Err(ErrorBarangKatalog::MasukanTidakValid(format!(
            "Jenis izin tidak dikenal: {key}"
        )));
    }
    let note = input.note.trim();
    cek_teks_aman(note, "catatan izin", 200, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal transaksi izin: {e}")))?;

    let ada: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM app_user WHERE user_id = ?1 AND active = 1)",
            params![input.target_user_id.as_slice()],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek karyawan: {e}")))?;
    if !ada {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Karyawan aktif tidak ditemukan.".to_owned(),
        ));
    }

    let opt: Option<Vec<u8>> = tx
        .query_row(
            "SELECT row_hash FROM employee_permission_log ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca prev_hash izin: {e}")))?;
    let prev: [u8; 32] = match opt {
        None => HASH_GENESIS,
        Some(v) => v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang prev_hash izin rusak".to_owned()))?,
    };
    let event_kind = if input.aktif { "grant" } else { "revoke" };
    let row_hash = hitung_hash_izin(
        &prev,
        &input.target_user_id,
        key,
        event_kind,
        note,
        &input.owner_user_id,
        input.sekarang_ms,
    );

    tx.execute(
        "INSERT INTO employee_permission_log (
            user_id, permission_key, event_kind, note, granted_by_owner_id,
            created_at_ms, prev_hash, row_hash
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            input.target_user_id.as_slice(),
            key,
            event_kind,
            note,
            input.owner_user_id.as_slice(),
            input.sekarang_ms,
            prev.as_slice(),
            row_hash.as_slice(),
        ],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal catat log izin: {e}")))?;

    tx.execute(
        "INSERT INTO employee_permission_state (
            user_id, permission_key, enabled, updated_at_ms, updated_by_owner_id
         ) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(user_id, permission_key) DO UPDATE SET
           enabled = excluded.enabled,
           updated_at_ms = excluded.updated_at_ms,
           updated_by_owner_id = excluded.updated_by_owner_id",
        params![
            input.target_user_id.as_slice(),
            key,
            i64::from(input.aktif),
            input.sekarang_ms,
            input.owner_user_id.as_slice(),
        ],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal simpan status izin: {e}")))?;

    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal commit izin: {e}")))?;
    Ok(())
}

/// Memeriksa apakah karyawan memiliki izin delegasi aktif (default: `false`).
pub fn punya_izin_karyawan(
    db: &Database,
    user_id: [u8; PANJANG_ID],
    izin_key: &str,
) -> Result<bool, ErrorBarangKatalog> {
    let val: Option<i64> = db
        .conn()
        .query_row(
            "SELECT enabled FROM employee_permission_state
             WHERE user_id = ?1 AND permission_key = ?2",
            params![user_id.as_slice(), izin_key.trim()],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek izin karyawan: {e}")))?;
    Ok(val == Some(1))
}

/// Menambahkan satu entri ke daftar "menunggu diperiksa" milik owner.
pub fn tambah_menunggu_diperiksa(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    actor_user_id: [u8; PANJANG_ID],
    action_kind: &str,
    summary: &str,
    sekarang_ms: i64,
) -> Result<i64, ErrorBarangKatalog> {
    let _ = tiket;
    let kind = action_kind.trim();
    if !IZIN_DELEGASI_RESMI.contains(&kind) {
        return Err(ErrorBarangKatalog::MasukanTidakValid(format!(
            "Jenis aksi review tidak dikenal: {kind}"
        )));
    }
    let ringkas = summary.trim();
    cek_teks_aman(ringkas, "ringkasan review", 240, true)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    db.conn()
        .execute(
            "INSERT INTO owner_review_queue (actor_user_id, action_kind, summary, status, created_at_ms)
             VALUES (?1, ?2, ?3, 'pending', ?4)",
            params![actor_user_id.as_slice(), kind, ringkas, sekarang_ms],
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal tambah antrean review: {e}")))?;
    Ok(db.conn().last_insert_rowid())
}

/// Mengambil seluruh item "menunggu diperiksa" (urut terbaru dulu).
pub fn daftar_menunggu_diperiksa(
    db: &Database,
) -> Result<Vec<ItemMenungguDiperiksa>, ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT id, actor_user_id, action_kind, summary, status, created_at_ms
             FROM owner_review_queue
             WHERE status = 'pending'
             ORDER BY id DESC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca review queue: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query review queue: {e}")))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, actor, kind, summary, status, ts) =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris review rusak: {e}")))?;
        out.push(ItemMenungguDiperiksa {
            id,
            actor_user_id: ke_id16(actor, "actor_user_id")?,
            action_kind: kind,
            summary,
            status,
            created_at_ms: ts,
        });
    }
    Ok(out)
}

/// Owner menyetujui atau menolak satu item pada daftar "menunggu diperiksa".
pub fn selesaikan_review_owner(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    owner_user_id: [u8; PANJANG_ID],
    item_id: i64,
    setujui: bool,
    sekarang_ms: i64,
) -> Result<(), ErrorBarangKatalog> {
    let _ = tiket;
    let status = if setujui { "approved" } else { "rejected" };
    let diubah = db
        .conn()
        .execute(
            "UPDATE owner_review_queue
             SET status = ?1, reviewed_at_ms = ?2, reviewed_by_owner_id = ?3
             WHERE id = ?4 AND status = 'pending'",
            params![status, sekarang_ms, owner_user_id.as_slice(), item_id],
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal update review: {e}")))?;
    if diubah == 0 {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Item review tidak ditemukan atau sudah diproses.".to_owned(),
        ));
    }
    Ok(())
}

/// Memverifikasi keutuhan rantai hash `employee_permission_log`.
pub fn verifikasi_rantai_izin_karyawan(db: &Database) -> Result<(), ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT user_id, permission_key, event_kind, note, granted_by_owner_id,
                    created_at_ms, prev_hash, row_hash
             FROM employee_permission_log
             ORDER BY id ASC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal verifikasi log izin: {e}")))?;
    type BarisIzin = (
        Vec<u8>,
        String,
        String,
        String,
        Vec<u8>,
        i64,
        Vec<u8>,
        Vec<u8>,
    );
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Vec<u8>>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Vec<u8>>(6)?,
                r.get::<_, Vec<u8>>(7)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query log izin: {e}")))?;
    let mut diharapkan = HASH_GENESIS;
    for row in rows {
        let (uid, key, kind, note, owner, ts, prev_v, hash_v): BarisIzin =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris log izin rusak: {e}")))?;
        let uid16 = ke_id16(uid, "user_id")?;
        let owner16 = ke_id16(owner, "owner_id")?;
        let prev: [u8; 32] = prev_v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang prev_hash izin rusak".to_owned()))?;
        let row_hash: [u8; 32] = hash_v
            .try_into()
            .map_err(|_| ErrorBarangKatalog::Database("panjang row_hash izin rusak".to_owned()))?;
        if prev != diharapkan {
            return Err(ErrorBarangKatalog::Database(
                "Rantai hash employee_permission_log putus.".to_owned(),
            ));
        }
        let hitung = hitung_hash_izin(&prev, &uid16, &key, &kind, &note, &owner16, ts);
        if hitung != row_hash {
            return Err(ErrorBarangKatalog::Database(
                "Rantai hash employee_permission_log tidak cocok.".to_owned(),
            ));
        }
        diharapkan = row_hash;
    }
    Ok(())
}

/// Ringkasan karyawan beserta status ketiga izin delegasinya untuk layar owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KaryawanDenganIzin {
    pub user_id: [u8; PANJANG_ID],
    pub name: String,
    pub role: String,
    pub tambah_barang: bool,
    pub isi_harga_beli: bool,
    pub ubah_harga: bool,
}

/// Hak menu yang dihitung sepenuhnya oleh `ata-core` untuk pengguna aktif.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HakMenuPengguna {
    pub apakah_owner: bool,
    pub boleh_kelola_barang: bool,
    pub boleh_tambah_barang: bool,
    pub boleh_isi_harga_beli: bool,
    pub boleh_ubah_harga: bool,
    pub boleh_kelola_karyawan: bool,
    pub boleh_lihat_margin: bool,
    pub kunci_margin_aktif: bool,
}

/// Mendaftar karyawan non-owner beserta status izin delegasi terkininya.
pub fn daftar_karyawan_dengan_izin(
    db: &Database,
) -> Result<Vec<KaryawanDenganIzin>, ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT user_id, name, role
             FROM app_user
             WHERE active = 1 AND role != 'owner'
             ORDER BY name ASC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query karyawan: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca karyawan: {e}")))?;

    let mut out = Vec::new();
    for row in rows {
        let (uid_v, name, role) =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris karyawan rusak: {e}")))?;
        let uid = ke_id16(uid_v, "user_id")?;
        out.push(KaryawanDenganIzin {
            user_id: uid,
            name,
            role,
            tambah_barang: punya_izin_karyawan(db, uid, "tambah_barang")?,
            isi_harga_beli: punya_izin_karyawan(db, uid, "isi_harga_beli")?,
            ubah_harga: punya_izin_karyawan(db, uid, "ubah_harga")?,
        });
    }
    Ok(out)
}

/// Menghitung hak menu dan kemampuan aksi pengguna aktif dari database (sumber kebenaran tunggal).
pub fn hak_menu_pengguna(
    db: &Database,
    user_id: [u8; PANJANG_ID],
    is_owner: bool,
) -> Result<HakMenuPengguna, ErrorBarangKatalog> {
    let kunci_margin_aktif: bool = db
        .conn()
        .query_row(
            "SELECT one FROM owner_margin_key_state WHERE one = 1",
            [],
            |_| Ok(true),
        )
        .optional()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek kunci margin: {e}")))?
        .unwrap_or(false);

    if is_owner {
        return Ok(HakMenuPengguna {
            apakah_owner: true,
            boleh_kelola_barang: true,
            boleh_tambah_barang: true,
            boleh_isi_harga_beli: true,
            boleh_ubah_harga: true,
            boleh_kelola_karyawan: true,
            boleh_lihat_margin: true,
            kunci_margin_aktif,
        });
    }

    let boleh_tambah = punya_izin_karyawan(db, user_id, "tambah_barang")?;
    let boleh_beli = punya_izin_karyawan(db, user_id, "isi_harga_beli")?;
    let boleh_ubah = punya_izin_karyawan(db, user_id, "ubah_harga")?;
    Ok(HakMenuPengguna {
        apakah_owner: false,
        boleh_kelola_barang: boleh_tambah || boleh_beli || boleh_ubah,
        boleh_tambah_barang: boleh_tambah,
        boleh_isi_harga_beli: boleh_beli,
        boleh_ubah_harga: boleh_ubah,
        boleh_kelola_karyawan: false,
        boleh_lihat_margin: false,
        kunci_margin_aktif,
    })
}
