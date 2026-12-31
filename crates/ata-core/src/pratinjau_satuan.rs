//! Sumber kebenaran tunggal untuk pembacaan satuan/harga dari database,
//! perhitungan baris jual satuan, pratinjau jual satuan, format jumlah,
//! dan aksi stepper `+` / `−` di `ata-core`.
//!
//! Seluruh fungsi memakai bilangan bulat `i64`/`i128` tanpa `float`.

use crate::db::Database;
use crate::hitung_satuan::hitung_stok_dasar_milli;
use crate::penjualan::{
    ErrorPenjualan, InfoKeranjang, InputHapusBaris, InputUbahJumlah, hapus_baris, ubah_jumlah_baris,
};
use crate::perintah::PANJANG_ID;
use crate::uang::{
    ErrorUang, JumlahMilli, Rupiah, SKALA_MILLI, bagi_bulat_setengah_jauh_dari_nol,
    hitung_nilai_baris,
};
use rusqlite::{Connection, OptionalExtension};

/// Data satuan dan harga yang dibaca langsung dari database (`product` + `product_unit` + `price`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSatuanDb {
    pub unit_name: String,
    pub conversion_milli: i64,
    pub unit_price: i64,
    pub allow_fraction: bool,
}

/// Hasil pratinjau layar Jual Satuan (Utuh / Berat / Nominal) yang dihitung dari database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasilPratinjauSatuan {
    pub teks_jumlah: String,
    pub total_rp: i64,
    pub catatan: String,
    pub qty_milli: Option<i64>,
    pub nominal_terkunci_rp: Option<i64>,
    pub pesan_gagal: Option<String>,
}

/// Format bilangan bulat dengan pemisah ribuan titik (`18000` -> `"18.000"`).
pub fn format_ribuan_id(nilai: i64) -> String {
    let negatif = nilai < 0;
    let abs = nilai.unsigned_abs().to_string();
    let mut out = String::with_capacity(abs.len() + abs.len() / 3 + 1);
    if negatif {
        out.push('-');
    }
    let bytes = abs.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(*b as char);
    }
    out
}

/// Memformat jumlah perseribu (`1000` -> `"1"`, `1500` -> `"1,5"`, `278` -> `"0,278"`).
pub fn format_qty_milli(qty_milli: i64) -> String {
    let utuh = qty_milli / SKALA_MILLI;
    let sisa = (qty_milli % SKALA_MILLI).abs();
    if sisa == 0 {
        return utuh.to_string();
    }
    let pecahan_full = format!("{sisa:03}");
    let pecahan = pecahan_full.trim_end_matches('0');
    format!("{utuh},{pecahan}")
}

/// Mengonversi isi satuan bilangan bulat dari isian pemilik ke skala perseribu (`milli`).
pub fn konversi_isi_utuh_ke_milli(isi_utuh: i64) -> Result<i64, ErrorPenjualan> {
    if isi_utuh <= 0 {
        return Err(ErrorPenjualan::JumlahTidakPositif {
            keterangan: format!("isi satuan wajib > 0 (diterima {isi_utuh})"),
        });
    }
    isi_utuh
        .checked_mul(SKALA_MILLI)
        .ok_or(ErrorPenjualan::LuapanAritmetika)
}

/// Membaca satuan aktif, isi konversi, `allow_fraction`, dan harga jual resmi dari SQLite.
/// Dipakai bersama oleh pratinjau layar dan penyimpanan transaksi `tambah_barang_satuan`.
pub fn baca_satuan_dan_harga_conn(
    conn: &Connection,
    product_id: &[u8; PANJANG_ID],
    unit_id: &[u8; PANJANG_ID],
    sekarang_ms: i64,
) -> Result<DataSatuanDb, ErrorPenjualan> {
    let active: Option<i64> = conn
        .query_row(
            "SELECT active FROM product WHERE product_id = ?1",
            [&product_id[..]],
            |r| r.get(0),
        )
        .optional()?;
    match active {
        None => return Err(ErrorPenjualan::ProdukTidakDitemukan),
        Some(0) => return Err(ErrorPenjualan::ProdukNonaktif),
        Some(_) => {}
    }

    let unit_row: Option<(String, i64, Option<i64>, i64, i64)> = conn
        .query_row(
            "SELECT unit_name, conversion_milli, sell_price_rp, active, allow_fraction
             FROM product_unit
             WHERE unit_id = ?1 AND product_id = ?2",
            (&unit_id[..], &product_id[..]),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((unit_name, conversion_milli, sell_price_rp, unit_aktif, allow_fraction_i64)) =
        unit_row
    else {
        return Err(ErrorPenjualan::SatuanTidakCocok);
    };
    if unit_aktif == 0 {
        return Err(ErrorPenjualan::SatuanNonaktif { unit_name });
    }
    if conversion_milli <= 0 {
        return Err(ErrorPenjualan::DataRusak(format!(
            "conversion_milli satuan '{unit_name}' tidak valid ({conversion_milli})"
        )));
    }
    let allow_fraction = allow_fraction_i64 != 0;

    let unit_price = if let Some(p) = sell_price_rp {
        p
    } else {
        let harga_dasar: Option<i64> = conn
            .query_row(
                "SELECT amount FROM price
                 WHERE product_id = ?1
                   AND valid_from <= ?2
                   AND (valid_to IS NULL OR ?2 < valid_to)
                 ORDER BY valid_from DESC
                 LIMIT 1",
                (&product_id[..], sekarang_ms),
                |r| r.get(0),
            )
            .optional()?;
        let Some(dasar) = harga_dasar else {
            return Err(ErrorPenjualan::HargaTidakDitemukan);
        };
        let pembilang = i128::from(dasar)
            .checked_mul(i128::from(conversion_milli))
            .ok_or(ErrorPenjualan::LuapanAritmetika)?;
        bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(SKALA_MILLI))?
    };
    if unit_price <= 0 {
        return Err(ErrorPenjualan::DataRusak(format!(
            "harga satuan '{unit_name}' wajib > 0 (diterima {unit_price})"
        )));
    }

    Ok(DataSatuanDb {
        unit_name,
        conversion_milli,
        unit_price,
        allow_fraction,
    })
}

/// Satu-satunya fungsi hitung baris jual satuan/nominal yang dipakai bersama oleh
/// pratinjau layar dan penyimpanan ke database (`tambah_barang_satuan`).
/// Mengembalikan `(qty_milli, locked_subtotal_rp, line_total)`.
pub fn hitung_baris_jual_satuan(
    satuan: &DataSatuanDb,
    qty_milli_opt: Option<i64>,
    nominal_terkunci_opt: Option<i64>,
) -> Result<(i64, Option<i64>, i64), ErrorPenjualan> {
    let (qty_milli, locked_subtotal_rp, line_total) = match (qty_milli_opt, nominal_terkunci_opt) {
        (None, Some(nom)) => {
            if nom <= 0 {
                return Err(ErrorPenjualan::JumlahTidakPositif {
                    keterangan: format!("nominal_terkunci_rp wajib > 0 (diterima {nom})"),
                });
            }
            if !satuan.allow_fraction {
                return Err(ErrorPenjualan::NominalTidakDiizinkan {
                    unit_name: satuan.unit_name.clone(),
                });
            }
            let pembilang = i128::from(nom)
                .checked_mul(i128::from(SKALA_MILLI))
                .ok_or(ErrorPenjualan::LuapanAritmetika)?;
            let qty = bagi_bulat_setengah_jauh_dari_nol(pembilang, i128::from(satuan.unit_price))?;
            if qty <= 0 {
                return Err(ErrorPenjualan::Uang(ErrorUang::JumlahHarusPositif {
                    nilai: qty,
                }));
            }
            (qty, Some(nom), nom)
        }
        (Some(qty), None) => {
            if qty <= 0 {
                return Err(ErrorPenjualan::Uang(ErrorUang::JumlahHarusPositif {
                    nilai: qty,
                }));
            }
            if !satuan.allow_fraction && qty % SKALA_MILLI != 0 {
                return Err(ErrorPenjualan::PecahanTidakDiizinkan {
                    unit_name: satuan.unit_name.clone(),
                });
            }
            let total = hitung_nilai_baris(
                JumlahMilli::dari_i64(qty),
                Rupiah::dari_i64(satuan.unit_price),
            )?
            .nilai();
            (qty, None, total)
        }
        _ => {
            return Err(ErrorPenjualan::DataRusak(
                "tepat satu dari qty_milli atau nominal_terkunci_rp harus diisi".to_owned(),
            ));
        }
    };

    let _ = hitung_stok_dasar_milli(qty_milli, Some(satuan.conversion_milli))
        .map_err(|e| ErrorPenjualan::DataRusak(format!("satuan/jumlah tidak valid: {e}")))?;

    Ok((qty_milli, locked_subtotal_rp, line_total))
}

fn hasil_gagal(teks_jumlah: &str, pesan: impl Into<String>) -> HasilPratinjauSatuan {
    let p = pesan.into();
    HasilPratinjauSatuan {
        teks_jumlah: teks_jumlah.to_owned(),
        total_rp: 0,
        catatan: p.clone(),
        qty_milli: None,
        nominal_terkunci_rp: None,
        pesan_gagal: Some(p),
    }
}

/// Mode penjualan satuan yang dipilih kasir (enum, bukan teks bebas).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeJualSatuan {
    /// Jual per satuan utuh (biji, bungkus, dus, atau satuan dasar).
    Utuh,
    /// Jual berdasarkan berat dalam gram.
    Berat,
    /// Jual berdasarkan nominal rupiah yang dikunci.
    Nominal,
}

/// Menentukan mode jual efektif berdasarkan apakah satuan mengizinkan pecahan.
///
/// Sama persis dengan aturan `if (satuan.bolehPecahan) modeAwal else ModeJualSatuan.UTUH`
/// di `LayarJualSatuan.kt` pada `main`.
#[must_use]
pub const fn mode_jual_yang_diizinkan(
    mode_diminta: ModeJualSatuan,
    boleh_pecahan: bool,
) -> ModeJualSatuan {
    if boleh_pecahan {
        mode_diminta
    } else {
        ModeJualSatuan::Utuh
    }
}

/// Menghitung pratinjau jual satuan dengan membaca harga, isi, dan `allow_fraction`
/// langsung dari database serta memakai `hitung_baris_jual_satuan` yang sama persis
/// dengan saat menyimpan ke keranjang.
pub fn pratinjau_jual_satuan_db(
    db: &Database,
    product_id: &[u8; PANJANG_ID],
    unit_id: &[u8; PANJANG_ID],
    mode: ModeJualSatuan,
    teks_input: &str,
    sekarang_ms: i64,
) -> Result<HasilPratinjauSatuan, ErrorPenjualan> {
    let satuan = baca_satuan_dan_harga_conn(db.conn(), product_id, unit_id, sekarang_ms)?;
    let bersih = teks_input.trim();
    if bersih.is_empty() {
        return Ok(hasil_gagal(
            "-",
            "Isian masih kosong. Masukkan angka lebih dari 0.",
        ));
    }
    let Ok(angka) = bersih.parse::<i64>() else {
        return Ok(hasil_gagal(
            "-",
            "Isian harus berupa angka bulat tanpa tanda lain.",
        ));
    };
    if angka <= 0 {
        return Ok(hasil_gagal("-", "Angka harus lebih dari 0."));
    }

    match mode {
        ModeJualSatuan::Utuh => {
            let Some(qty_milli) = angka.checked_mul(SKALA_MILLI) else {
                return Ok(hasil_gagal("-", "Jumlah terlalu besar."));
            };
            match hitung_baris_jual_satuan(&satuan, Some(qty_milli), None) {
                Ok((_, _, line_total)) => {
                    let dasar_milli =
                        hitung_stok_dasar_milli(qty_milli, Some(satuan.conversion_milli))
                            .map_err(|e| ErrorPenjualan::DataRusak(e.to_string()))?;
                    Ok(HasilPratinjauSatuan {
                        teks_jumlah: format!(
                            "{angka} {} (= {} satuan dasar)",
                            satuan.unit_name,
                            format_qty_milli(dasar_milli)
                        ),
                        total_rp: line_total,
                        catatan: "Dijual utuh tanpa pecahan.".to_owned(),
                        qty_milli: Some(qty_milli),
                        nominal_terkunci_rp: None,
                        pesan_gagal: None,
                    })
                }
                Err(e) => Ok(hasil_gagal("-", e.to_string())),
            }
        }
        ModeJualSatuan::Berat => match hitung_baris_jual_satuan(&satuan, Some(angka), None) {
            Ok((qty_milli, _, line_total)) => Ok(HasilPratinjauSatuan {
                teks_jumlah: format!("{} gram", format_ribuan_id(qty_milli)),
                total_rp: line_total,
                catatan: "Subtotal dihitung dari berat dan dibulatkan setengah menjauh dari nol."
                    .to_owned(),
                qty_milli: Some(qty_milli),
                nominal_terkunci_rp: None,
                pesan_gagal: None,
            }),
            Err(_) if !satuan.allow_fraction => Ok(hasil_gagal(
                "-",
                format!(
                    "Satuan '{}' tidak boleh dijual pecahan / berat. Pilih cara jual Utuh.",
                    satuan.unit_name
                ),
            )),
            Err(e) => Ok(hasil_gagal("-", e.to_string())),
        },
        ModeJualSatuan::Nominal => match hitung_baris_jual_satuan(&satuan, None, Some(angka)) {
            Ok((qty_milli, _, line_total)) => Ok(HasilPratinjauSatuan {
                teks_jumlah: format!("{} gram", format_ribuan_id(qty_milli)),
                total_rp: line_total,
                catatan: format!(
                    "Total dikunci Rp {} (tidak dihitung ulang dari berat).",
                    format_ribuan_id(line_total)
                ),
                qty_milli: None,
                nominal_terkunci_rp: Some(line_total),
                pesan_gagal: None,
            }),
            Err(_) if !satuan.allow_fraction => Ok(hasil_gagal(
                "-",
                format!(
                    "Satuan '{}' tidak boleh dijual per nominal rupiah. Pilih cara jual Utuh.",
                    satuan.unit_name
                ),
            )),
            Err(ErrorPenjualan::Uang(ErrorUang::JumlahHarusPositif { .. })) => Ok(hasil_gagal(
                "0 gram",
                "Nominal terlalu kecil (kurang dari 1 gram).",
            )),
            Err(e) => Ok(hasil_gagal("-", e.to_string())),
        },
    }
}

/// Menangani kejadian tombol `+` / `−` di keranjang aktif.
/// Rust membaca jumlah saat ini dari database, lalu menambah/mengurangi 1 satuan
/// atau menghapus baris jika jumlah sudah `<= 1` saat `−` ditekan.
pub fn ubah_qty_baris_stepper_db(
    db: &mut Database,
    cart_id: &[u8; PANJANG_ID],
    line_no: i64,
    expected_revision: i64,
    tambah: bool,
) -> Result<InfoKeranjang, ErrorPenjualan> {
    let qty: Option<i64> = db
        .conn()
        .query_row(
            "SELECT qty_milli FROM cart_line WHERE cart_id = ?1 AND line_no = ?2",
            (&cart_id[..], line_no),
            |r| r.get(0),
        )
        .optional()?;
    let Some(qty_saat_ini) = qty else {
        return Err(ErrorPenjualan::BarisTidakDitemukan { line_no });
    };

    if tambah {
        let qty_baru = qty_saat_ini
            .checked_add(SKALA_MILLI)
            .ok_or(ErrorPenjualan::LuapanAritmetika)?;
        ubah_jumlah_baris(
            db,
            &InputUbahJumlah {
                cart_id: *cart_id,
                line_no,
                qty_milli: qty_baru,
                expected_revision,
            },
        )
    } else if qty_saat_ini > SKALA_MILLI {
        let qty_baru = qty_saat_ini
            .checked_sub(SKALA_MILLI)
            .ok_or(ErrorPenjualan::LuapanAritmetika)?;
        ubah_jumlah_baris(
            db,
            &InputUbahJumlah {
                cart_id: *cart_id,
                line_no,
                qty_milli: qty_baru,
                expected_revision,
            },
        )
    } else {
        hapus_baris(
            db,
            &InputHapusBaris {
                cart_id: *cart_id,
                line_no,
                expected_revision,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{ModeJualSatuan, mode_jual_yang_diizinkan};

    #[test]
    fn mode_jual_yang_diizinkan_enam_kombinasi() {
        assert_eq!(
            mode_jual_yang_diizinkan(ModeJualSatuan::Utuh, true),
            ModeJualSatuan::Utuh
        );
        assert_eq!(
            mode_jual_yang_diizinkan(ModeJualSatuan::Berat, true),
            ModeJualSatuan::Berat
        );
        assert_eq!(
            mode_jual_yang_diizinkan(ModeJualSatuan::Nominal, true),
            ModeJualSatuan::Nominal
        );
        assert_eq!(
            mode_jual_yang_diizinkan(ModeJualSatuan::Utuh, false),
            ModeJualSatuan::Utuh
        );
        assert_eq!(
            mode_jual_yang_diizinkan(ModeJualSatuan::Berat, false),
            ModeJualSatuan::Utuh
        );
        assert_eq!(
            mode_jual_yang_diizinkan(ModeJualSatuan::Nominal, false),
            ModeJualSatuan::Utuh
        );
    }
}
