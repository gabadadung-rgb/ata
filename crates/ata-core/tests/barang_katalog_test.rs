//! Tes alur sah dan penolakan untuk `barang_katalog` (`PR 1a`):
//! - Sesi Kelola Barang 5 menit berbasis jam monotonik (`ADR-0050`)
//! - SKU pendek acak `BRG-XXXXXX` (`ADR-0051`)
//! - Nama sama minta konfirmasi, sedangkan barcode & SKU dobel tetap ditolak
//! - Masukan rusak, non-Owner, dan harga beli tanpa kunci server ditolak

use std::error::Error;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use ata_core::barang_katalog::{
    ErrorBarangKatalog, InputBarangSederhana, StatusSimpanBarang, cocok_kueri_barang,
    daftar_satuan_bawaan,
};
use ata_core::db::{Database, KunciDb};
use ata_core::harga_beli_wo::ErrorHargaBeliWo;
use ata_core::id_uuid::ErrorUuid;
use ata_core::jam_sistem::ErrorJam;
use ata_core::otorisasi::{TambahBarang, TiketAksi, terbitkan_tiket_tambah_barang};
use ata_core::sesi::buat_hash_pin;
use ata_core::sesi_kelola_barang::BATAS_DIAM_KELOLA_BARANG_MS;
use ata_core::ui::{Action, MesinKasir, PembuatId, Screen, SumberJam, UiError, UiErrorCode};

type HasilUji = Result<(), Box<dyn Error>>;

struct JamGeser {
    wall_ms: AtomicI64,
    boot_ms: AtomicI64,
    tanggal_bisnis: u32,
}

impl JamGeser {
    fn geser_boot_ms(&self, delta: i64) {
        self.boot_ms.fetch_add(delta, Ordering::SeqCst);
    }

    fn atur_boot_ms(&self, nilai: i64) {
        self.boot_ms.store(nilai, Ordering::SeqCst);
    }
}

impl SumberJam for JamGeser {
    fn sekarang_ms(&self) -> Result<i64, ErrorJam> {
        Ok(self.wall_ms.load(Ordering::SeqCst))
    }
    fn boot_ms(&self) -> Result<i64, ErrorJam> {
        Ok(self.boot_ms.load(Ordering::SeqCst))
    }
    fn tanggal_bisnis(&self) -> Result<u32, ErrorJam> {
        Ok(self.tanggal_bisnis)
    }
}

struct IdUrut(Mutex<u8>);

impl PembuatId for IdUrut {
    fn id_baru(&self) -> Result<[u8; 16], ErrorUuid> {
        let mut g = self.0.lock().map_err(|_| ErrorUuid::KunciRusak)?;
        *g = g.wrapping_add(1);
        Ok([*g; 16])
    }
}

const TENANT_ID: [u8; 16] = [0x11; 16];
const DEVICE_ID: [u8; 16] = [0x22; 16];
const STORE_ID: [u8; 16] = [0x33; 16];
const OWNER_ID: [u8; 16] = [0xA1; 16];
const KASIR_ID: [u8; 16] = [0xB1; 16];
const PIN_OWNER: &str = "123456";
const PIN_KASIR: &str = "654321";

fn buat_mesin_dan_jam() -> Result<(MesinKasir, Arc<JamGeser>), Box<dyn Error>> {
    let jam = Arc::new(JamGeser {
        wall_ms: AtomicI64::new(1_767_225_600_000),
        boot_ms: AtomicI64::new(10_000),
        tanggal_bisnis: 20270101,
    });
    let id_gen = Arc::new(IdUrut(Mutex::new(0x50)));
    let kunci = KunciDb::dari_bytes([0x77; 32]);
    let mesin = MesinKasir::buka_memori(&kunci, jam.clone(), id_gen, 1)?;

    let hash_owner = buat_hash_pin(PIN_OWNER)?;
    let hash_kasir = buat_hash_pin(PIN_KASIR)?;

    let hasil_db: Result<(), String> =
        mesin.dengan_db(|db: &mut Database| -> Result<Result<(), String>, UiError> {
            let conn = db.conn();
            let genesis = [0u8; 32];
            if let Err(e) = conn.execute(
                "INSERT INTO device_state (one, tenant_id, device_id, store_id, store_code, device_code, next_seq, head_hash, initial_sync_done)
                 VALUES (1, ?1, ?2, ?3, 'TOKO1', 'HP1', 1, ?4, 1)",
                rusqlite::params![TENANT_ID.as_slice(), DEVICE_ID.as_slice(), STORE_ID.as_slice(), genesis.as_slice()],
            ) {
                return Ok(Err(format!("isi device_state: {e}")));
            }
            if let Err(e) = conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Budi Pemilik', 'owner', ?2, 1)",
                rusqlite::params![OWNER_ID.as_slice(), hash_owner],
            ) {
                return Ok(Err(format!("isi owner: {e}")));
            }
            if let Err(e) = conn.execute(
                "INSERT INTO app_user (user_id, name, role, pin_hash, active)
                 VALUES (?1, 'Siti Kasir', 'cashier', ?2, 1)",
                rusqlite::params![KASIR_ID.as_slice(), hash_kasir],
            ) {
                return Ok(Err(format!("isi kasir: {e}")));
            }
            Ok(Ok(()))
        })?;
    hasil_db.map_err(std::io::Error::other)?;

    Ok((mesin, jam))
}

fn tiket_dengan_pin(
    mesin: &MesinKasir,
    jam: &Arc<JamGeser>,
    pin: &str,
) -> Result<TiketAksi<TambahBarang>, UiError> {
    let pengguna = mesin.pengguna_login()?;
    mesin
        .dengan_db(|db| {
            Ok(terbitkan_tiket_tambah_barang(
                db,
                pengguna.as_ref(),
                pin,
                jam.as_ref(),
            ))
        })?
        .map_err(|e| {
            ata_core::ui::peta_error_buat_barang(ata_core::buat_barang::ErrorBuatBarang::Otorisasi(
                e,
            ))
        })
}

#[test]
fn sku_pendek_nama_sama_konfirmasi_dan_barcode_sku_dobel_ditolak() -> HasilUji {
    let (mesin, jam) = buat_mesin_dan_jam()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let _ = mesin.dispatch(Action::Navigate(Screen::Barang))?;

    let input_awal = InputBarangSederhana {
        nama: "Beras Pandan 5kg".to_owned(),
        harga_jual_teks: "75000".to_owned(),
        harga_beli_teks: String::new(),
        satuan: "Karung".to_owned(),
        barcode: "8991234567890".to_owned(),
        sku_opsional: String::new(),
        konfirmasi_nama_sama: false,
    };

    let tiket = tiket_dengan_pin(&mesin, &jam, PIN_OWNER)?;
    let hasil_1 = mesin.simpan_barang_sederhana_sesi_wo(&input_awal, tiket)?;
    let sku_1 = match hasil_1 {
        StatusSimpanBarang::Tersimpan {
            sku, pesan_sukses, ..
        } => {
            assert!(sku.starts_with("BRG-"));
            assert_eq!(sku.len(), 10);
            assert!(pesan_sukses.contains("Beras Pandan 5kg"));
            assert!(pesan_sukses.contains(&sku));
            sku
        }
        StatusSimpanBarang::PerluKonfirmasiNamaSama { .. } => {
            return Err("barang pertama tidak boleh dianggap nama sama".into());
        }
    };
    assert!(mesin.sesi_kelola_barang_aktif()?);

    // Nama sama (case-insensitive) tanpa konfirmasi -> peringatan, bukan ditolak keras.
    let nama_sama = InputBarangSederhana {
        nama: "beras pandan 5kg".to_owned(),
        harga_jual_teks: "76000".to_owned(),
        harga_beli_teks: String::new(),
        satuan: "Karung".to_owned(),
        barcode: "8990000000001".to_owned(),
        sku_opsional: String::new(),
        konfirmasi_nama_sama: false,
    };
    let hasil_peringatan = mesin
        .simpan_barang_sederhana_sesi_wo(&nama_sama, mesin.ambil_tiket_sesi_kelola_barang()?)?;
    assert!(matches!(
        hasil_peringatan,
        StatusSimpanBarang::PerluKonfirmasiNamaSama { .. }
    ));

    // Lanjut simpan setelah pengguna menyetujui konfirmasi nama sama (tanpa ketik PIN ulang).
    let mut nama_sama_ok = nama_sama;
    nama_sama_ok.konfirmasi_nama_sama = true;
    let hasil_2 = mesin
        .simpan_barang_sederhana_sesi_wo(&nama_sama_ok, mesin.ambil_tiket_sesi_kelola_barang()?)?;
    assert!(matches!(hasil_2, StatusSimpanBarang::Tersimpan { .. }));

    // Barcode dobel tetap ditolak keras walaupun konfirmasi_nama_sama = true.
    let dup_bc = InputBarangSederhana {
        nama: "Gula Pasir 1kg".to_owned(),
        harga_jual_teks: "18000".to_owned(),
        harga_beli_teks: String::new(),
        satuan: "Kg".to_owned(),
        barcode: "8991234567890".to_owned(),
        sku_opsional: String::new(),
        konfirmasi_nama_sama: true,
    };
    let err_bc =
        mesin.simpan_barang_sederhana_sesi_wo(&dup_bc, mesin.ambil_tiket_sesi_kelola_barang()?);
    assert!(matches!(err_bc, Err(ErrorBarangKatalog::Duplikat(m)) if m.contains("Barcode")));

    // SKU dobel tetap ditolak keras walaupun konfirmasi_nama_sama = true.
    let dup_sku = InputBarangSederhana {
        nama: "Minyak Goreng 1L".to_owned(),
        harga_jual_teks: "19000".to_owned(),
        harga_beli_teks: String::new(),
        satuan: "Liter".to_owned(),
        barcode: String::new(),
        sku_opsional: sku_1,
        konfirmasi_nama_sama: true,
    };
    let err_sku =
        mesin.simpan_barang_sederhana_sesi_wo(&dup_sku, mesin.ambil_tiket_sesi_kelola_barang()?);
    assert!(matches!(err_sku, Err(ErrorBarangKatalog::Duplikat(m)) if m.contains("SKU")));

    Ok(())
}

#[test]
fn sesi_kelola_barang_terkunci_diam_mundur_latar_keluar_menu_dan_logout() -> HasilUji {
    let (mesin, jam) = buat_mesin_dan_jam()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    let _ = mesin.dispatch(Action::Navigate(Screen::Barang))?;

    // 1. Buka sesi & kedaluwarsa setelah 5 menit diam.
    mesin.buka_sesi_kelola_barang(tiket_dengan_pin(&mesin, &jam, PIN_OWNER)?)?;
    assert!(mesin.sesi_kelola_barang_aktif()?);
    jam.geser_boot_ms(BATAS_DIAM_KELOLA_BARANG_MS);
    assert!(!mesin.sesi_kelola_barang_aktif()?);

    // 2. Jam monotonik mundur wajib mengunci sesi.
    mesin.buka_sesi_kelola_barang(tiket_dengan_pin(&mesin, &jam, PIN_OWNER)?)?;
    assert!(mesin.sesi_kelola_barang_aktif()?);
    jam.atur_boot_ms(1_000);
    assert!(!mesin.sesi_kelola_barang_aktif()?);

    // 3. Aplikasi ke latar (ON_STOP -> kunci_sesi_kelola_barang).
    mesin.buka_sesi_kelola_barang(tiket_dengan_pin(&mesin, &jam, PIN_OWNER)?)?;
    assert!(mesin.sesi_kelola_barang_aktif()?);
    mesin.kunci_sesi_kelola_barang()?;
    assert!(!mesin.sesi_kelola_barang_aktif()?);

    // 4. Keluar dari menu Barang.
    mesin.buka_sesi_kelola_barang(tiket_dengan_pin(&mesin, &jam, PIN_OWNER)?)?;
    assert!(mesin.sesi_kelola_barang_aktif()?);
    let _ = mesin.dispatch(Action::Navigate(Screen::BukaKasir))?;
    assert!(!mesin.sesi_kelola_barang_aktif()?);

    // 5. Logout wajib mengunci sesi.
    let _ = mesin.dispatch(Action::Navigate(Screen::Barang))?;
    mesin.buka_sesi_kelola_barang(tiket_dengan_pin(&mesin, &jam, PIN_OWNER)?)?;
    assert!(mesin.sesi_kelola_barang_aktif()?);
    let _ = mesin.dispatch(Action::Logout)?;
    assert!(!mesin.sesi_kelola_barang_aktif()?);

    Ok(())
}

#[test]
fn masukan_rusak_dan_harga_beli_tanpa_kunci_server_ditolak() -> HasilUji {
    let (mesin, jam) = buat_mesin_dan_jam()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: OWNER_ID,
        pin: PIN_OWNER.to_owned(),
    })?;
    mesin.buka_sesi_kelola_barang(tiket_dengan_pin(&mesin, &jam, PIN_OWNER)?)?;

    let kasus_salah = [
        InputBarangSederhana {
            nama: "   ".to_owned(),
            harga_jual_teks: "5000".to_owned(),
            harga_beli_teks: String::new(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
            konfirmasi_nama_sama: false,
        },
        InputBarangSederhana {
            nama: "Sabun".to_owned(),
            harga_jual_teks: "0".to_owned(),
            harga_beli_teks: String::new(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
            konfirmasi_nama_sama: false,
        },
        InputBarangSederhana {
            nama: "Sabun".to_owned(),
            harga_jual_teks: "abc".to_owned(),
            harga_beli_teks: String::new(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
            konfirmasi_nama_sama: false,
        },
        InputBarangSederhana {
            nama: "Sabun".to_owned(),
            harga_jual_teks: "5000".to_owned(),
            harga_beli_teks: "0".to_owned(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
            konfirmasi_nama_sama: false,
        },
        InputBarangSederhana {
            nama: "Sabun".to_owned(),
            harga_jual_teks: "5000".to_owned(),
            harga_beli_teks: "-1000".to_owned(),
            satuan: "Pcs".to_owned(),
            barcode: String::new(),
            sku_opsional: String::new(),
            konfirmasi_nama_sama: false,
        },
    ];

    for input in &kasus_salah {
        let hasil =
            mesin.simpan_barang_sederhana_sesi_wo(input, mesin.ambil_tiket_sesi_kelola_barang()?);
        assert!(matches!(
            hasil,
            Err(ErrorBarangKatalog::MasukanTidakValid(_))
        ));
    }

    let tanpa_kunci = InputBarangSederhana {
        nama: "Garam".to_owned(),
        harga_jual_teks: "3000".to_owned(),
        harga_beli_teks: "2000".to_owned(),
        satuan: "Bungkus".to_owned(),
        barcode: String::new(),
        sku_opsional: String::new(),
        konfirmasi_nama_sama: false,
    };
    let hasil_kunci = mesin
        .simpan_barang_sederhana_sesi_wo(&tanpa_kunci, mesin.ambil_tiket_sesi_kelola_barang()?);
    assert!(matches!(
        hasil_kunci,
        Err(ErrorBarangKatalog::HargaBeliWo(
            ErrorHargaBeliWo::KunciServerBelumAda
        ))
    ));

    let jumlah_produk: Result<i64, rusqlite::Error> = mesin.dengan_db(|db| {
        Ok(db
            .conn()
            .query_row("SELECT COUNT(*) FROM product", [], |r| r.get(0)))
    })?;
    assert_eq!(jumlah_produk?, 0);

    Ok(())
}

#[test]
fn non_owner_ditolak_buka_sesi_kelola_barang() -> HasilUji {
    let (mesin, jam) = buat_mesin_dan_jam()?;
    let _ = mesin.dispatch(Action::Login {
        user_id: KASIR_ID,
        pin: PIN_KASIR.to_owned(),
    })?;

    let err = tiket_dengan_pin(&mesin, &jam, PIN_KASIR);
    assert!(matches!(err, Err(e) if e.code == UiErrorCode::Unauthorized));
    assert!(!mesin.sesi_kelola_barang_aktif()?);

    assert!(daftar_satuan_bawaan().contains(&"Pcs".to_owned()));
    assert!(cocok_kueri_barang(
        "Kopi Sachet",
        "BRG-K7M4P9",
        &["89977"],
        "kopi"
    ));
    Ok(())
}
