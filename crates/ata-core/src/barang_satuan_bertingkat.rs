//! Katalog barang bertingkat `PR 1b`: satuan bawaan + `"Lainnya"` bebas,
//! satuan bertingkat dengan konversi pecahan bulat (`milli`, tanpa float),
//! harga eceran, harga grosir opsional, barcode per satuan, timbang/pecahan,
//! kategori, avatar/simbol, dan petunjuk sesi PIN dari Rust.

use std::collections::BTreeSet;

use rusqlite::{TransactionBehavior, params};

use crate::barang_katalog::{
    ErrorBarangKatalog, StatusSimpanBarang, buat_sku_pendek_acak, cek_duplikat_sku_atau_barcode,
};
use crate::buat_barang::{
    InputSimpanBarangBaru, cek_teks_aman, simpan_barang_baru_dalam_tx, urai_harga_jual_teks,
    validasi_product_create,
};
use crate::db::Database;
use crate::enkripsi_offline::KonteksAad;
use crate::enkripsi_sesi_dan_rotasi::enkripsi_nominal_rupiah_terverifikasi;
use crate::harga_beli_wo::ErrorHargaBeliWo;
use crate::id_uuid::buat_uuid_v7_baru;
use crate::kunci_server_lokal::{muat_kunci_publik_aktif_terverifikasi, muat_trust_anchor};
use crate::otorisasi::{TambahBarang, TiketAksi};
use crate::perintah::{ProductCreateBody, ProductUnitDraft};
use crate::sesi::baca_device_state;
use crate::tanggal::tanggal_bisnis_wib_dari_ms;
use crate::uang::{SKALA_MILLI, parse_rupiah_non_negatif};
use crate::ui::SumberJam;

/// Label opsi satuan bebas di UI (teks resmi dari Rust).
pub const SATUAN_LAINNYA_LABEL: &str = "Lainnya";

/// Daftar kategori barang baku UMKM Indonesia.
pub const KATEGORI_BAWAAN: &[&str] = &[
    "Sembako",
    "Minuman",
    "Makanan Ringan",
    "Mi & Instan",
    "Rokok",
    "Kebutuhan Mandi",
    "Kebutuhan Rumah",
    "Bumbu Dapur",
    "Obat & Kesehatan",
    "Alat Tulis",
    "Lainnya",
];

/// Pilihan avatar/simbol barang (mengikuti gaya visual katalog v7).
pub const AVATAR_BAWAAN: &[&str] = &[
    "📦", "🍚", "🍜", "🥤", "🚬", "🍬", "🧴", "🧼", "🧂", "🥚", "☕", "🍞", "🥫", "🛢️", "✏️", "🧺",
];

/// Petunjuk resmi sesi PIN 5 menit (`ADR-0050`) yang dirender langsung oleh Kotlin.
#[must_use]
pub const fn petunjuk_sesi_kelola_barang() -> &'static str {
    "Cukup sekali. Barang berikutnya tidak perlu PIN (terkunci otomatis setelah 5 menit diam sejak sentuhan terakhir, keluar menu, ke latar, atau logout)."
}

/// Mengembalikan daftar kategori baku dari `ata-core`.
#[must_use]
pub fn daftar_kategori_bawaan() -> Vec<String> {
    KATEGORI_BAWAAN.iter().map(|s| (*s).to_owned()).collect()
}

/// Mengembalikan daftar avatar/simbol barang baku dari `ata-core`.
#[must_use]
pub fn daftar_avatar_bawaan() -> Vec<String> {
    AVATAR_BAWAAN.iter().map(|s| (*s).to_owned()).collect()
}

/// Mengurai teks isi konversi (mis. `"10"`, `"40"`, `"0,1"`, `"0.25"`) menjadi
/// bilangan bulat perseribu (`milli`) **tanpa float**.
///
/// Menolak string kosong, `0`, negatif, huruf/simbol aneh, lebih dari 3 angka
/// di belakang koma/titik, atau overflow `i64`.
pub fn urai_konversi_milli_teks(teks: &str) -> Result<i64, ErrorBarangKatalog> {
    let bersih = teks.trim();
    if bersih.is_empty() {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Isi konversi satuan wajib diisi (lebih dari 0).".to_owned(),
        ));
    }
    if bersih.starts_with('-') || bersih.starts_with('+') {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Isi konversi satuan harus angka positif.".to_owned(),
        ));
    }

    let mut bagian = bersih.split([',', '.']);
    let bulat_str = bagian.next().unwrap_or("");
    let pecahan_str = bagian.next();
    if bagian.next().is_some() {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Format isi konversi tidak valid (hanya boleh satu koma atau titik).".to_owned(),
        ));
    }
    if bulat_str.is_empty() || !bulat_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Isi konversi harus berupa angka (contoh: 10, 40, atau 0,1).".to_owned(),
        ));
    }

    let bagian_bulat = bulat_str.parse::<i64>().map_err(|_| {
        ErrorBarangKatalog::MasukanTidakValid("Isi konversi terlalu besar.".to_owned())
    })?;
    let bagian_pecahan: i64 = match pecahan_str {
        None | Some("") => {
            if pecahan_str == Some("") {
                return Err(ErrorBarangKatalog::MasukanTidakValid(
                    "Angka di belakang koma/titik tidak boleh kosong.".to_owned(),
                ));
            }
            0
        }
        Some(p) => {
            if p.len() > 3 || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(ErrorBarangKatalog::MasukanTidakValid(
                    "Isi konversi maksimal 3 angka di belakang koma (contoh: 0,1 atau 0,25)."
                        .to_owned(),
                ));
            }
            let nilai = p.parse::<i64>().map_err(|_| {
                ErrorBarangKatalog::MasukanTidakValid("Bagian pecahan tidak valid.".to_owned())
            })?;
            match p.len() {
                1 => nilai * 100,
                2 => nilai * 10,
                _ => nilai,
            }
        }
    };

    let total = bagian_bulat
        .checked_mul(SKALA_MILLI)
        .and_then(|v| v.checked_add(bagian_pecahan))
        .ok_or_else(|| {
            ErrorBarangKatalog::MasukanTidakValid("Isi konversi melebihi batas.".to_owned())
        })?;
    if total <= 0 {
        return Err(ErrorBarangKatalog::MasukanTidakValid(
            "Isi konversi satuan harus lebih dari 0.".to_owned(),
        ));
    }
    Ok(total)
}

/// Masukan mentah satu satuan bertingkat tambahan dari UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputSatuanTambahanMentah {
    pub nama_satuan: String,
    pub isi_konversi_teks: String,
    pub harga_eceran_teks: String,
    pub harga_grosir_teks: String,
    pub barcode: String,
    pub boleh_pecahan: bool,
}

/// Masukan mentah form barang lengkap `PR 1b`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputBarangBertingkat {
    pub nama: String,
    pub kategori: String,
    pub avatar_simbol: String,
    pub satuan_dasar: String,
    pub harga_eceran_dasar_teks: String,
    pub harga_grosir_dasar_teks: String,
    pub harga_beli_teks: String,
    pub barcode_dasar: String,
    pub sku_opsional: String,
    pub boleh_pecahan_dasar: bool,
    pub satuan_tambahan: Vec<InputSatuanTambahanMentah>,
    pub konfirmasi_nama_sama: bool,
}

fn urai_harga_opsional(teks: &str, label: &str) -> Result<Option<i64>, ErrorBarangKatalog> {
    let bersih = teks.trim();
    if bersih.is_empty() {
        return Ok(None);
    }
    let nilai = parse_rupiah_non_negatif(bersih, label)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    if nilai <= 0 {
        return Err(ErrorBarangKatalog::MasukanTidakValid(format!(
            "{label} wajib lebih dari Rp 0 bila diisi."
        )));
    }
    Ok(Some(nilai))
}

fn sku_sudah_ada(db: &Database, sku: &str) -> Result<bool, ErrorBarangKatalog> {
    db.conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM product WHERE lower(trim(sku)) = lower(trim(?1)))",
            [sku],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek duplikat SKU: {e}")))
}

fn nama_sudah_ada(db: &Database, nama: &str) -> Result<bool, ErrorBarangKatalog> {
    db.conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM product WHERE lower(trim(name)) = lower(trim(?1)))",
            [nama],
            |r| r.get(0),
        )
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal cek duplikat nama: {e}")))
}

fn pilih_sku_unik(db: &Database, sku_manual: &str) -> Result<String, ErrorBarangKatalog> {
    if !sku_manual.is_empty() {
        cek_teks_aman(sku_manual, "SKU", 64, true)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
        return Ok(sku_manual.to_owned());
    }
    for _ in 0..10 {
        let kandidat = buat_sku_pendek_acak()?;
        if !sku_sudah_ada(db, &kandidat)? {
            return Ok(kandidat);
        }
    }
    Err(ErrorBarangKatalog::Database(
        "gagal membuat SKU unik".to_owned(),
    ))
}

struct SatuanSiapSimpan {
    draft: ProductUnitDraft,
    grosir_rp: Option<i64>,
}

/// Menyimpan barang beserta satuan bertingkat, harga grosir opsional, barcode per satuan,
/// flag timbang/pecahan, kategori, avatar/simbol, dan opsional amplop `harga_beli` *write-only*
/// dalam **satu transaksi SQLite atomik**.
pub fn simpan_barang_bertingkat_wo(
    db: &mut Database,
    tiket: TiketAksi<TambahBarang>,
    jam: &dyn SumberJam,
    input: &InputBarangBertingkat,
) -> Result<StatusSimpanBarang, ErrorBarangKatalog> {
    let nama = input.nama.trim();
    cek_teks_aman(nama, "Nama barang", 200, true)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let kategori = input.kategori.trim();
    cek_teks_aman(kategori, "Kategori", 64, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let avatar = input.avatar_simbol.trim();
    cek_teks_aman(avatar, "Avatar", 16, false)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let satuan_dasar = input.satuan_dasar.trim();
    cek_teks_aman(satuan_dasar, "Satuan dasar", 64, true)
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;

    let harga_eceran_dasar =
        urai_harga_jual_teks(&input.harga_eceran_dasar_teks, "Harga eceran satuan dasar")
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
    let harga_grosir_dasar =
        urai_harga_opsional(&input.harga_grosir_dasar_teks, "Harga grosir satuan dasar")?;
    let harga_beli_rp = urai_harga_opsional(&input.harga_beli_teks, "Harga beli")?;

    let sekarang_ms = jam
        .sekarang_ms()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca jam sistem: {e}")))?;
    let boot_ms = jam
        .boot_ms()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca jam monotonik: {e}")))?;
    let business_date = tanggal_bisnis_wib_dari_ms(sekarang_ms);

    let sku = pilih_sku_unik(db, input.sku_opsional.trim())?;
    let mut barcode_dilihat = BTreeSet::new();
    let mut daftar_barcode_produk = Vec::new();

    let bc_dasar_bersih = input.barcode_dasar.trim();
    let bc_dasar_opt = if bc_dasar_bersih.is_empty() {
        None
    } else {
        cek_teks_aman(bc_dasar_bersih, "Barcode satuan dasar", 64, true)
            .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
        let kunci = bc_dasar_bersih.to_ascii_lowercase();
        barcode_dilihat.insert(kunci);
        daftar_barcode_produk.push(bc_dasar_bersih.to_owned());
        Some(bc_dasar_bersih.to_owned())
    };
    cek_duplikat_sku_atau_barcode(db, &sku, bc_dasar_opt.as_deref())?;

    let base_unit_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat unit_id: {e}")))?;
    let mut daftar_satuan = Vec::with_capacity(1 + input.satuan_tambahan.len());
    daftar_satuan.push(SatuanSiapSimpan {
        draft: ProductUnitDraft {
            unit_id: base_unit_id.to_vec(),
            unit_name: satuan_dasar.to_owned(),
            conversion_milli: SKALA_MILLI,
            barcode: bc_dasar_opt,
            sell_price_rp: Some(harga_eceran_dasar),
            is_base: true,
            active: true,
            allow_fraction: input.boleh_pecahan_dasar,
        },
        grosir_rp: harga_grosir_dasar,
    });

    for (idx, tambahan) in input.satuan_tambahan.iter().enumerate() {
        let label_no = idx + 1;
        let nama_sat = tambahan.nama_satuan.trim();
        cek_teks_aman(
            nama_sat,
            &format!("Nama satuan tambahan #{label_no}"),
            64,
            true,
        )
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
        let conversion_milli = urai_konversi_milli_teks(&tambahan.isi_konversi_teks)?;
        let harga_eceran = urai_harga_jual_teks(
            &tambahan.harga_eceran_teks,
            &format!("Harga eceran satuan #{label_no}"),
        )
        .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
        let harga_grosir = urai_harga_opsional(
            &tambahan.harga_grosir_teks,
            &format!("Harga grosir satuan #{label_no}"),
        )?;
        let bc_bersih = tambahan.barcode.trim();
        let bc_opt = if bc_bersih.is_empty() {
            None
        } else {
            cek_teks_aman(bc_bersih, &format!("Barcode satuan #{label_no}"), 64, true)
                .map_err(|e| ErrorBarangKatalog::MasukanTidakValid(e.to_string()))?;
            let kunci = bc_bersih.to_ascii_lowercase();
            if !barcode_dilihat.insert(kunci) {
                return Err(ErrorBarangKatalog::Duplikat(format!(
                    "Barcode \"{bc_bersih}\" dipakai lebih dari satu satuan pada barang ini."
                )));
            }
            cek_duplikat_sku_atau_barcode(db, &sku, Some(bc_bersih))?;
            daftar_barcode_produk.push(bc_bersih.to_owned());
            Some(bc_bersih.to_owned())
        };
        let unit_id = buat_uuid_v7_baru(sekarang_ms)
            .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat unit_id: {e}")))?;
        daftar_satuan.push(SatuanSiapSimpan {
            draft: ProductUnitDraft {
                unit_id: unit_id.to_vec(),
                unit_name: nama_sat.to_owned(),
                conversion_milli,
                barcode: bc_opt,
                sell_price_rp: Some(harga_eceran),
                is_base: false,
                active: true,
                allow_fraction: tambahan.boleh_pecahan,
            },
            grosir_rp: harga_grosir,
        });
    }

    if !input.konfirmasi_nama_sama && nama_sudah_ada(db, nama)? {
        return Ok(StatusSimpanBarang::PerluKonfirmasiNamaSama {
            pesan_peringatan: format!(
                "Barang bernama \"{nama}\" sudah ada di katalog. Tetap simpan sebagai barang baru?"
            ),
        });
    }

    let command_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat command_id: {e}")))?;
    let product_id = buat_uuid_v7_baru(sekarang_ms)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buat product_id: {e}")))?;

    let req = InputSimpanBarangBaru {
        command_id,
        catalog_version: 1,
        body: ProductCreateBody {
            product_id: product_id.to_vec(),
            sku: sku.clone(),
            name: nama.to_owned(),
            active: true,
            barcodes: daftar_barcode_produk,
            ownership_kind: "milik_sendiri".to_owned(),
            primary_location: String::new(),
            backup_location: String::new(),
            track_expiry: false,
            expiry_alert_days: Some(30),
            max_shrink_bps: None,
            min_stock_milli: 0,
            units: daftar_satuan.iter().map(|s| s.draft.clone()).collect(),
        },
    };
    let _ = validasi_product_create(&req.body)
        .map_err(|e| ErrorBarangKatalog::HargaBeliWo(ErrorHargaBeliWo::BuatBarang(e)))?;

    let tx = db
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal buka transaksi: {e}")))?;
    let state = baca_device_state(&tx)
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal baca device_state: {e}")))?;

    // Bila harga_beli diisi, wajib ada kunci publik server & terenkripsi sebelum tulis DB.
    let amplop_opt = if let Some(nominal) = harga_beli_rp {
        let anchor = muat_trust_anchor(&tx)
            .map_err(|_| ErrorBarangKatalog::HargaBeliWo(ErrorHargaBeliWo::KunciServerBelumAda))?
            .ok_or(ErrorBarangKatalog::HargaBeliWo(
                ErrorHargaBeliWo::KunciServerBelumAda,
            ))?;
        let kunci_aktif = muat_kunci_publik_aktif_terverifikasi(&tx, &state.tenant_id)
            .map_err(|_| ErrorBarangKatalog::HargaBeliWo(ErrorHargaBeliWo::KunciServerBelumAda))?
            .ok_or(ErrorBarangKatalog::HargaBeliWo(
                ErrorHargaBeliWo::KunciServerBelumAda,
            ))?;
        let aad = KonteksAad {
            tenant_id: state.tenant_id,
            device_id: state.device_id,
            command_id,
            enc_key_id: kunci_aktif.kunci_publik.enc_key_id,
            line_no: 1,
            product_id,
        };
        let amplop = enkripsi_nominal_rupiah_terverifikasi(
            &kunci_aktif,
            &anchor.verify_key_ed25519,
            kunci_aktif.alg_suite,
            &aad,
            nominal,
        )
        .map_err(|e| {
            ErrorBarangKatalog::HargaBeliWo(ErrorHargaBeliWo::EnkripsiGagal(e.to_string()))
        })?;
        Some(amplop)
    } else {
        None
    };

    let hasil = simpan_barang_baru_dalam_tx(
        &tx,
        &tiket,
        &state,
        sekarang_ms,
        boot_ms,
        business_date,
        &req,
    )
    .map_err(|e| ErrorBarangKatalog::HargaBeliWo(ErrorHargaBeliWo::BuatBarang(e)))?;

    tx.execute(
        "UPDATE product SET category = ?1, avatar_symbol = ?2, local_pending_sync = 1 WHERE product_id = ?3",
        params![kategori, avatar, hasil.product_id.as_slice()],
    )
    .map_err(|e| ErrorBarangKatalog::Database(format!("gagal simpan kategori/avatar: {e}")))?;

    for s in &daftar_satuan {
        if let Some(grosir) = s.grosir_rp {
            tx.execute(
                "UPDATE product_unit SET wholesale_price_rp = ?1, local_pending_sync = 1 WHERE unit_id = ?2",
                params![grosir, s.draft.unit_id.as_slice()],
            )
            .map_err(|e| ErrorBarangKatalog::Database(format!("gagal simpan harga grosir: {e}")))?;
        } else {
            tx.execute(
                "UPDATE product_unit SET local_pending_sync = 1 WHERE unit_id = ?1",
                params![s.draft.unit_id.as_slice()],
            )
            .map_err(|e| ErrorBarangKatalog::Database(format!("gagal tandai satuan lokal: {e}")))?;
        }
    }

    if let Some(amplop) = amplop_opt {
        tx.execute(
            "INSERT INTO harga_beli_amplop_wo (
                 command_id, product_id, line_no, enc_key_id, alg_suite,
                 x25519_ephemeral_pub, mlkem_ciphertext, nonce, ciphertext_and_tag, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                command_id.as_slice(),
                hasil.product_id.as_slice(),
                1i64,
                amplop.enc_key_id.as_slice(),
                i64::from(amplop.alg_suite),
                amplop.x25519_ephemeral_pub.as_slice(),
                amplop.mlkem_ciphertext.as_slice(),
                amplop.nonce.as_slice(),
                amplop.ciphertext_and_tag.as_slice(),
                sekarang_ms.max(0),
            ],
        )
        .map_err(|e| {
            ErrorBarangKatalog::Database(format!("gagal simpan amplop harga beli: {e}"))
        })?;
    }

    tx.commit()
        .map_err(|e| ErrorBarangKatalog::Database(format!("gagal commit transaksi: {e}")))?;

    Ok(StatusSimpanBarang::Tersimpan {
        product_id: hasil.product_id,
        sku: sku.clone(),
        pesan_sukses: format!("Barang \"{nama}\" disimpan (SKU {sku})."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urai_konversi_milli_bulat_dan_pecahan() {
        assert_eq!(urai_konversi_milli_teks("10").unwrap(), 10_000);
        assert_eq!(urai_konversi_milli_teks("40").unwrap(), 40_000);
        assert_eq!(urai_konversi_milli_teks("0,1").unwrap(), 100);
        assert_eq!(urai_konversi_milli_teks("0.1").unwrap(), 100);
        assert_eq!(urai_konversi_milli_teks("0,25").unwrap(), 250);
        assert_eq!(urai_konversi_milli_teks("1,125").unwrap(), 1_125);
        for salah in ["", "0", "-1", "0,0", "0,1234", "1,2,3", "abc", "1,"] {
            assert!(
                urai_konversi_milli_teks(salah).is_err(),
                "input '{salah}' wajib ditolak"
            );
        }
    }

    #[test]
    fn daftar_kategori_avatar_dan_petunjuk_pin_tidak_kosong() {
        assert!(!daftar_kategori_bawaan().is_empty());
        assert!(!daftar_avatar_bawaan().is_empty());
        let petunjuk = petunjuk_sesi_kelola_barang();
        assert!(petunjuk.contains("Cukup sekali"));
        assert!(petunjuk.contains("5 menit diam"));
        assert!(petunjuk.contains("sentuhan terakhir"));
        assert_eq!(SATUAN_LAINNYA_LABEL, "Lainnya");
    }

    #[test]
    fn simpan_barang_bertingkat_wo_terdaftar() {
        type FnSimpan = fn(
            &mut Database,
            TiketAksi<TambahBarang>,
            &dyn SumberJam,
            &InputBarangBertingkat,
        ) -> Result<StatusSimpanBarang, ErrorBarangKatalog>;
        let _f: FnSimpan = simpan_barang_bertingkat_wo;
    }
}
