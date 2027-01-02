//! PR 3: Ekspor CSV (tanpa `harga_beli` / `harga_setor`, aman dari injeksi rumus)
//! dan impor CSV semua-atau-tidak-sama-sekali (boleh memuat `harga_beli` opsional
//! yang langsung dienkripsi *write-only*).

use rusqlite::params;

use crate::barang_katalog::{ErrorBarangKatalog, buat_sku_pendek_acak};
use crate::buat_barang::{cek_teks_aman, urai_harga_jual_teks};
use crate::db::Database;
use crate::enkripsi_offline::KonteksAad;
use crate::enkripsi_sesi_dan_rotasi::enkripsi_nominal_rupiah_terverifikasi;
use crate::id_uuid::buat_uuid_v7_baru;
use crate::kunci_server_lokal::{muat_kunci_publik_aktif_terverifikasi, muat_trust_anchor};
use crate::otorisasi::{TambahBarang, TiketAksi};
use crate::uang::{SKALA_MILLI, parse_rupiah_non_negatif};

/// Pengingat resmi dari Rust agar pemilik segera menghapus file impor CSV.
pub const PERINGATAN_HAPUS_FILE_IMPOR: &str = "Peringatan keamanan: segera hapus file CSV impor dari HP setelah selesai agar data harga beli tidak tertinggal di penyimpanan.";

/// Hasil impor CSV katalog barang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilImporCsv {
    pub jumlah_diimpor: usize,
    pub ada_harga_beli: bool,
    pub pesan_peringatan_hapus: String,
}

fn aman_sel_csv(teks: &str) -> String {
    let perlu_prefix = teks.starts_with('=')
        || teks.starts_with('+')
        || teks.starts_with('-')
        || teks.starts_with('@')
        || teks.starts_with('\t')
        || teks.starts_with('\r');
    let dinetralkan = if perlu_prefix {
        format!("'{teks}")
    } else {
        teks.to_owned()
    };
    if dinetralkan.contains(',') || dinetralkan.contains('"') || dinetralkan.contains('\n') {
        format!("\"{}\"", dinetralkan.replace('"', "\"\""))
    } else {
        dinetralkan
    }
}

/// Mengekspor katalog barang ke CSV **tanpa kolom `harga_beli` atau `harga_setor`**.
pub fn ekspor_csv_tanpa_harga_beli(db: &Database) -> Result<String, ErrorBarangKatalog> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT p.sku, p.name, p.category, p.avatar_symbol,
                    COALESCE(u.unit_name, ''), COALESCE(u.sell_price_rp, 0),
                    u.wholesale_price_rp, COALESCE(u.barcode, ''), p.active
             FROM product p
             LEFT JOIN product_unit u ON u.product_id = p.product_id AND u.is_base = 1
             ORDER BY p.name ASC, p.sku ASC",
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal siapkan ekspor CSV: {e}")))?;

    type BarisEkspor = (
        String,
        String,
        String,
        String,
        String,
        i64,
        Option<i64>,
        String,
        i64,
    );
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
            ))
        })
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal query ekspor CSV: {e}")))?;

    let mut out =
        String::from("sku,nama,kategori,avatar,satuan,harga_eceran,harga_grosir,barcode,aktif\n");
    for row in rows {
        let (sku, nama, kat, av, sat, h_ecer, h_grosir, bc, aktif): BarisEkspor =
            row.map_err(|e| ErrorBarangKatalog::Database(format!("baris ekspor rusak: {e}")))?;
        let grosir_teks = h_grosir.map_or_else(String::new, |v| v.to_string());
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            aman_sel_csv(&sku),
            aman_sel_csv(&nama),
            aman_sel_csv(&kat),
            aman_sel_csv(&av),
            aman_sel_csv(&sat),
            h_ecer,
            grosir_teks,
            aman_sel_csv(&bc),
            aktif,
        ));
    }
    Ok(out)
}

fn pecah_baris_csv(baris: &str) -> Result<Vec<String>, ErrorBarangKatalog> {
    let mut hasil = Vec::new();
    let mut sedang = String::new();
    let mut dalam_kutip = false;
    let mut chars = baris.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if dalam_kutip => {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    sedang.push('"');
                } else {
                    dalam_kutip = false;
                }
            }
            '"' if !dalam_kutip && sedang.is_empty() => {
                dalam_kutip = true;
            }
            ',' if !dalam_kutip => {
                hasil.push(std::mem::take(&mut sedang));
            }
            other => sedang.push(other),
        }
    }
    if dalam_kutip {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Tanda kutip CSV tidak tertutup.".to_owned(),
        ));
    }
    hasil.push(sedang);
    Ok(hasil)
}

struct BarisSiapImpor {
    sku: String,
    nama: String,
    kategori: String,
    avatar: String,
    satuan: String,
    harga_ecer: i64,
    harga_grosir: Option<i64>,
    barcode: Option<String>,
    harga_beli: Option<i64>,
}

/// Mengimpor CSV barang (semua-atau-tidak-sama-sekali dalam satu transaksi DB).
///
/// Header minimal: `nama,satuan,harga_eceran`.
/// Kolom opsional: `sku,kategori,avatar,harga_grosir,barcode,harga_beli`.
/// Bila `harga_beli` diisi, nilainya langsung dienkripsi *write-only* (tanpa kolom polos).
pub fn impor_csv_katalog(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    sekarang_ms: i64,
    teks_csv: &str,
) -> Result<HasilImporCsv, ErrorBarangKatalog> {
    let _ = tiket;
    let mut baris_iter = teks_csv.lines().map(str::trim).filter(|b| !b.is_empty());
    let header_baris = baris_iter
        .next()
        .ok_or_else(|| ErrorBarangKatalog::MasukanTidakValid("File CSV kosong.".to_owned()))?;
    let header: Vec<String> = pecah_baris_csv(header_baris)?
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let cari_kolom = |nama: &str| header.iter().position(|h| h == nama);
    let idx_nama = cari_kolom("nama").ok_or_else(|| {
        ErrorBarangKatalog::MasukanTidakValid("Header CSV wajib memuat kolom 'nama'.".to_owned())
    })?;
    let idx_satuan = cari_kolom("satuan").ok_or_else(|| {
        ErrorBarangKatalog::MasukanTidakValid("Header CSV wajib memuat kolom 'satuan'.".to_owned())
    })?;
    let idx_ecer = cari_kolom("harga_eceran").ok_or_else(|| {
        ErrorBarangKatalog::MasukanTidakValid(
            "Header CSV wajib memuat kolom 'harga_eceran'.".to_owned(),
        )
    })?;
    let idx_sku = cari_kolom("sku");
    let idx_kat = cari_kolom("kategori");
    let idx_av = cari_kolom("avatar");
    let idx_grosir = cari_kolom("harga_grosir");
    let idx_barcode = cari_kolom("barcode");
    let idx_beli = cari_kolom("harga_beli");

    let mut daftar: Vec<BarisSiapImpor> = Vec::new();
    let mut ada_harga_beli = false;
    for (no, baris) in baris_iter.enumerate() {
        let no_baris = no + 2;
        let sel = pecah_baris_csv(baris)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}")))?;
        let ambil = |idx: Option<usize>| -> String {
            idx.and_then(|i| sel.get(i))
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        };
        let nama = ambil(Some(idx_nama));
        cek_teks_aman(&nama, "nama barang", 200, true)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}")))?;
        let satuan = ambil(Some(idx_satuan));
        cek_teks_aman(&satuan, "satuan", 64, true)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}")))?;
        let harga_ecer = urai_harga_jual_teks(&ambil(Some(idx_ecer)), "harga_eceran")
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}")))?;
        let harga_grosir = {
            let t = ambil(idx_grosir);
            if t.is_empty() {
                None
            } else {
                Some(parse_rupiah_non_negatif(&t, "harga_grosir").map_err(|e| {
                    ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}"))
                })?)
            }
        };
        let harga_beli = {
            let t = ambil(idx_beli);
            if t.is_empty() {
                None
            } else {
                let v = parse_rupiah_non_negatif(&t, "harga_beli").map_err(|e| {
                    ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}"))
                })?;
                if v <= 0 {
                    return Err(ErrorBarangKatalog::MasukanTidakValid(format!(
                        "Baris {no_baris}: harga_beli wajib lebih dari Rp 0 bila diisi."
                    )));
                }
                ada_harga_beli = true;
                Some(v)
            }
        };
        let sku_mentah = ambil(idx_sku);
        let sku = if sku_mentah.is_empty() {
            buat_sku_pendek_acak()?
        } else {
            cek_teks_aman(&sku_mentah, "SKU", 64, true).map_err(|e| {
                ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}"))
            })?;
            sku_mentah
        };
        let bc_mentah = ambil(idx_barcode);
        let barcode = if bc_mentah.is_empty() {
            None
        } else {
            cek_teks_aman(&bc_mentah, "barcode", 64, true).map_err(|e| {
                ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}"))
            })?;
            Some(bc_mentah)
        };
        let kategori = ambil(idx_kat);
        cek_teks_aman(&kategori, "kategori", 64, false)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}")))?;
        let avatar = ambil(idx_av);
        cek_teks_aman(&avatar, "avatar", 16, false)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(format!("Baris {no_baris}: {e}")))?;

        daftar.push(BarisSiapImpor {
            sku,
            nama,
            kategori,
            avatar,
            satuan,
            harga_ecer,
            harga_grosir,
            barcode,
            harga_beli,
        });
    }

    if daftar.is_empty() {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Tidak ada baris barang di file CSV.".to_owned(),
        ));
    }

    let (tenant_id, device_id): (Vec<u8>, Vec<u8>) = db
        .conn()
        .query_row(
            "SELECT tenant_id, device_id FROM device_state WHERE one = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca device_state: {e}")))?;
    let tenant16: [u8; 16] = tenant_id
        .try_into()
        .map_err(|_| ErrorBarangKatalog::Database("panjang tenant_id rusak".to_owned()))?;
    let device16: [u8; 16] = device_id
        .try_into()
        .map_err(|_| ErrorBarangKatalog::Database("panjang device_id rusak".to_owned()))?;

    let kunci_pub_opt = if ada_harga_beli {
        let anchor = muat_trust_anchor(db.conn())
            .map_err(|e| ErrorBarangKatalog::Database(format!("trust anchor: {e}")))?
            .ok_or_else(|| {
                ErrorBarangKatalog::MasukanTidakValid(
                    "Trust anchor server belum tersedia untuk mengenkripsi harga_beli.".to_owned(),
                )
            })?;
        let kunci = muat_kunci_publik_aktif_terverifikasi(db.conn(), &tenant16)
            .map_err(|e| ErrorBarangKatalog::Database(format!("kunci publik server: {e}")))?
            .ok_or_else(|| {
                ErrorBarangKatalog::MasukanTidakValid(
                    "Kunci publik server belum tersedia untuk mengenkripsi harga_beli.".to_owned(),
                )
            })?;
        Some((anchor, kunci))
    } else {
        None
    };

    let tx = db
        .conn_mut()
        .transaction()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal transaksi impor CSV: {e}")))?;

    for (idx, b) in daftar.iter().enumerate() {
        let no_baris = idx + 2;
        let sku_ada: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM product WHERE lower(trim(sku)) = lower(trim(?1)))",
                params![b.sku],
                |r| r.get(0),
            )
            .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek SKU: {e}")))?;
        if sku_ada {
            return Err(ErrorBarangKatalog::Duplikat(format!(
                "Baris {no_baris}: SKU \"{}\" sudah ada.",
                b.sku
            )));
        }
        if let Some(ref bc) = b.barcode {
            let bc_ada: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM product_unit WHERE barcode IS NOT NULL AND lower(trim(barcode)) = lower(trim(?1)))",
                    params![bc],
                    |r| r.get(0),
                )
                .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek barcode: {e}")))?;
            if bc_ada {
                return Err(ErrorBarangKatalog::Duplikat(format!(
                    "Baris {no_baris}: barcode \"{bc}\" sudah ada."
                )));
            }
        }
        let product_id = buat_uuid_v7_baru(sekarang_ms)
            .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat product_id: {e}")))?;
        let unit_id = buat_uuid_v7_baru(sekarang_ms)
            .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat unit_id: {e}")))?;

        tx.execute(
            "INSERT INTO product (product_id, sku, name, category, avatar_symbol, active, local_pending_sync)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, 1)",
            params![product_id.as_slice(), b.sku, b.nama, b.kategori, b.avatar],
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal insert produk CSV: {e}")))?;
        tx.execute(
            "INSERT INTO product_unit (unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, wholesale_price_rp, is_base, active, allow_fraction, local_pending_sync)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 1, 0, 1)",
            params![
                unit_id.as_slice(),
                product_id.as_slice(),
                b.satuan,
                SKALA_MILLI,
                b.barcode.as_deref(),
                b.harga_ecer,
                b.harga_grosir
            ],
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal insert satuan CSV: {e}")))?;

        if let (Some(beli), Some((anchor, kpub))) = (b.harga_beli, kunci_pub_opt.as_ref()) {
            let cmd_id = buat_uuid_v7_baru(sekarang_ms)
                .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat cmd_id: {e}")))?;
            let aad = KonteksAad {
                tenant_id: tenant16,
                device_id: device16,
                command_id: cmd_id,
                enc_key_id: kpub.kunci_publik.enc_key_id,
                line_no: 1,
                product_id,
            };
            let amplop = enkripsi_nominal_rupiah_terverifikasi(
                kpub,
                &anchor.verify_key_ed25519,
                kpub.alg_suite,
                &aad,
                beli,
            )
            .map_err(|e| ErrorBarangKatalog::Database(format!("gagal enkripsi harga_beli: {e}")))?;
            tx.execute(
                "INSERT INTO harga_beli_amplop_wo (
                     command_id, product_id, line_no, enc_key_id, alg_suite,
                     x25519_ephemeral_pub, mlkem_ciphertext, nonce, ciphertext_and_tag, created_at_ms
                 ) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    cmd_id.as_slice(),
                    product_id.as_slice(),
                    amplop.enc_key_id.as_slice(),
                    i64::from(amplop.alg_suite),
                    amplop.x25519_ephemeral_pub.as_slice(),
                    amplop.mlkem_ciphertext.as_slice(),
                    amplop.nonce.as_slice(),
                    amplop.ciphertext_and_tag.as_slice(),
                    sekarang_ms
                ],
            )
            .map_err(|e| ErrorBarangKatalog::Database(format!("gagal simpan amplop WO CSV: {e}")))?;
        }
    }

    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal commit impor CSV: {e}")))?;

    Ok(HasilImporCsv {
        jumlah_diimpor: daftar.len(),
        ada_harga_beli,
        pesan_peringatan_hapus: PERINGATAN_HAPUS_FILE_IMPOR.to_owned(),
    })
}
