use ata_core::perintah::{
    CashMoveBody, CashMoveCategory, CommandHeader, CommandType, ErrorPerintah, PaymentMethod,
    PerintahTersandi, SaleCompleteBody, SaleLine, SalePayment, SessionCloseBody, SessionOpenBody,
    VERSI_FORMAT_V1, buat_perintah, hash_awal, hitung_hash, verifikasi_perintah, verifikasi_rantai,
};
use proptest::prelude::*;

fn id_tetap(awal: u8) -> [u8; 16] {
    let mut out = [0u8; 16];
    let mut i: u8 = 0;
    for b in &mut out {
        *b = awal.wrapping_add(i);
        i = i.wrapping_add(1);
    }
    out
}

fn header_contoh(device_seq: u64, command_type: CommandType, seed: u8) -> CommandHeader {
    CommandHeader {
        format_version: VERSI_FORMAT_V1,
        tenant_id: id_tetap(0x10).to_vec(),
        store_id: id_tetap(0x20).to_vec(),
        device_id: id_tetap(0x30).to_vec(),
        device_seq,
        command_id: id_tetap(seed).to_vec(),
        command_type: command_type as i32,
        occurred_at_ms: 1_798_156_800_000, // 2026-12-25T00:00:00Z
        business_date: 20_261_225,
        catalog_version: 1,
        actor_user_id: id_tetap(0x40).to_vec(),
    }
}

fn perintah_session_open(prev_hash: [u8; 32], seq: u64) -> Result<PerintahTersandi, ErrorPerintah> {
    let header = header_contoh(seq, CommandType::SessionOpen, 0x50);
    let body = SessionOpenBody {
        session_id: id_tetap(0x60).to_vec(),
        opening_cash: 200_000,
    };
    buat_perintah(&header, &body, prev_hash)
}

#[derive(Clone, Copy, Debug)]
enum BagianPerintah {
    Header,
    Body,
    PrevHash,
    Hash,
}

fn ubah_satu_byte_dan_cek_gagal(mut perintah: PerintahTersandi, bagian: BagianPerintah) {
    match bagian {
        BagianPerintah::Header => perintah.header[0] ^= 0x01,
        BagianPerintah::Body => perintah.body[0] ^= 0x01,
        BagianPerintah::PrevHash => perintah.prev_hash[0] ^= 0x01,
        BagianPerintah::Hash => perintah.hash[0] ^= 0x01,
    }

    let hasil = verifikasi_perintah(&perintah);
    assert!(
        matches!(hasil, Err(ErrorPerintah::HashTidakCocok)),
        "ubah 1 byte pada {bagian:?} harus gagal HashTidakCocok, dapat: {hasil:?}"
    );
}

#[test]
fn mengubah_satu_byte_di_mana_pun_membuat_verifikasi_gagal() {
    let tenant = id_tetap(0x10);
    let device = id_tetap(0x30);
    let genesis = hash_awal(&tenant, &device);
    let p = perintah_session_open(genesis, 1).unwrap();

    // Pastikan awalnya lolos.
    assert!(verifikasi_perintah(&p).is_ok());

    for bagian in [
        BagianPerintah::Header,
        BagianPerintah::Body,
        BagianPerintah::PrevHash,
        BagianPerintah::Hash,
    ] {
        ubah_satu_byte_dan_cek_gagal(p.clone(), bagian);
    }
}

#[test]
fn contoh_byte_tetap_genesis_dan_perintah_session_open() {
    let tenant = id_tetap(0x10);
    let device = id_tetap(0x30);
    let genesis = hash_awal(&tenant, &device);
    let p = perintah_session_open(genesis, 1).unwrap();

    // Hitung ulang manual sesuai rumus teknis bagian 2.2:
    // awal = BLAKE3_derive_key("pos.genesis.v1", tenant_id || device_id)
    let mut bahan_awal = Vec::with_capacity(32);
    bahan_awal.extend_from_slice(&tenant);
    bahan_awal.extend_from_slice(&device);
    let genesis_ref = blake3::derive_key("pos.genesis.v1", &bahan_awal);
    assert_eq!(genesis, genesis_ref);

    // hash = BLAKE3_derive_key("pos.chain.v1", prev_hash || len_le4(header) || header || len_le4(body) || body)
    let mut bahan_hash = Vec::new();
    bahan_hash.extend_from_slice(&genesis_ref);
    bahan_hash.extend_from_slice(&(u32::try_from(p.header.len()).unwrap()).to_le_bytes());
    bahan_hash.extend_from_slice(&p.header);
    bahan_hash.extend_from_slice(&(u32::try_from(p.body.len()).unwrap()).to_le_bytes());
    bahan_hash.extend_from_slice(&p.body);
    let hash_ref = blake3::derive_key("pos.chain.v1", &bahan_hash);
    assert_eq!(p.hash, hash_ref);

    // Header dan body tidak kosong serta bisa di-encode ulang menjadi byte identik.
    assert!(!p.header.is_empty());
    assert!(!p.body.is_empty());
    let p2 = perintah_session_open(genesis, 1).unwrap();
    assert_eq!(p.header, p2.header);
    assert_eq!(p.body, p2.body);
    assert_eq!(p.prev_hash, p2.prev_hash);
    assert_eq!(p.hash, p2.hash);
}

#[test]
fn rantai_empat_perintah_mvp_lolos_verifikasi() {
    let tenant = id_tetap(0x10);
    let device = id_tetap(0x30);
    let genesis = hash_awal(&tenant, &device);

    // 1. SESSION_OPEN
    let p1 = perintah_session_open(genesis, 1).unwrap();

    // 2. SALE_COMPLETE (tunai, tax = 0 di MVP)
    let h2 = header_contoh(2, CommandType::SaleComplete, 0x51);
    let b2 = SaleCompleteBody {
        sale_id: id_tetap(0x70).to_vec(),
        session_id: id_tetap(0x60).to_vec(),
        receipt_no: "TK01-D01-20261225-0001".to_string(),
        lines: vec![SaleLine {
            line_no: 1,
            product_id: id_tetap(0x80).to_vec(),
            name: "Beras 5kg".to_string(),
            qty_milli: 1_500,
            unit_price: 3_333,
            discount: 0,
            tax: 0,
            locked_subtotal_rp: None,
            unit_id: None,
            unit_name: None,
            conversion_milli: None,
        }],
        payments: vec![SalePayment {
            payment_id: id_tetap(0x90).to_vec(),
            method: PaymentMethod::Cash as i32,
            amount: 5_000,
            provider: String::new(),
            provider_ref: String::new(),
        }],
        total: 5_000,
        paid: 10_000,
        change_due: 5_000,
        cart_discount: 0,
    };
    let p2 = buat_perintah(&h2, &b2, p1.hash).unwrap();

    // 3. CASH_MOVE (kategori listrik/air)
    let h3 = header_contoh(3, CommandType::CashMove, 0x52);
    let b3 = CashMoveBody {
        movement_id: id_tetap(0xA0).to_vec(),
        session_id: id_tetap(0x60).to_vec(),
        amount: -25_000,
        category: CashMoveCategory::ListrikAir as i32,
        reason: "Token listrik".to_string(),
    };
    let p3 = buat_perintah(&h3, &b3, p2.hash).unwrap();

    // 4. SESSION_CLOSE (termasuk uang yang disetor)
    let h4 = header_contoh(4, CommandType::SessionClose, 0x53);
    let b4 = SessionCloseBody {
        session_id: id_tetap(0x60).to_vec(),
        counted_cash: 180_000,
        difference: 0,
        deposited_cash: 150_000,
    };
    let p4 = buat_perintah(&h4, &b4, p3.hash).unwrap();

    let rantai = vec![p1, p2, p3, p4];
    assert!(verifikasi_rantai(&tenant, &device, &rantai).is_ok());
}

#[test]
fn verifikasi_rantai_menolak_putus_loncat_duplikat_dan_tenant_lain() {
    let tenant = id_tetap(0x10);
    let device = id_tetap(0x30);
    let genesis = hash_awal(&tenant, &device);

    let p1 = perintah_session_open(genesis, 1).unwrap();
    let p2 = perintah_session_open(p1.hash, 2).unwrap();

    // Tenant lain tidak cocok dengan genesis rantai.
    let tenant_lain = id_tetap(0x99);
    assert!(matches!(
        verifikasi_rantai(&tenant_lain, &device, &[p1.clone(), p2.clone()]),
        Err(ErrorPerintah::RantaiPutus { device_seq: 1 })
    ));

    // Nomor urut melompat (1 lalu 3).
    let p3_loncat = perintah_session_open(p1.hash, 3).unwrap();
    assert!(matches!(
        verifikasi_rantai(&tenant, &device, &[p1.clone(), p3_loncat]),
        Err(ErrorPerintah::UrutanTidakSesuai {
            diharapkan: 2,
            ditemukan: 3
        })
    ));

    // Nomor urut duplikat (1 lalu 1).
    let p1_dup = perintah_session_open(p1.hash, 1).unwrap();
    assert!(matches!(
        verifikasi_rantai(&tenant, &device, &[p1.clone(), p1_dup]),
        Err(ErrorPerintah::UrutanTidakSesuai {
            diharapkan: 2,
            ditemukan: 1
        })
    ));

    // prev_hash tidak tersambung ke p1.hash.
    let p2_putus = perintah_session_open([0xFFu8; 32], 2).unwrap();
    assert!(matches!(
        verifikasi_rantai(&tenant, &device, &[p1, p2_putus]),
        Err(ErrorPerintah::RantaiPutus { device_seq: 2 })
    ));
}

#[test]
fn validasi_menolak_masukan_salah_dan_tidak_panic() {
    let genesis = hash_awal(&id_tetap(0x10), &id_tetap(0x30));

    // device_seq = 0 ditolak.
    let h_seq0 = header_contoh(0, CommandType::SessionOpen, 0x50);
    let body_open = SessionOpenBody {
        session_id: id_tetap(0x60).to_vec(),
        opening_cash: 0,
    };
    assert!(matches!(
        buat_perintah(&h_seq0, &body_open, genesis),
        Err(ErrorPerintah::UrutanNol)
    ));

    // format_version tidak didukung ditolak.
    let mut h_ver = header_contoh(1, CommandType::SessionOpen, 0x50);
    h_ver.format_version = 99;
    assert!(matches!(
        buat_perintah(&h_ver, &body_open, genesis),
        Err(ErrorPerintah::VersiTidakDidukung(99))
    ));

    // tenant_id bukan 16 byte ditolak.
    let mut h_id = header_contoh(1, CommandType::SessionOpen, 0x50);
    h_id.tenant_id = vec![1, 2, 3];
    assert!(matches!(
        buat_perintah(&h_id, &body_open, genesis),
        Err(ErrorPerintah::PanjangIdSalah { .. })
    ));

    // CASH_MOVE kategori Lainnya tanpa catatan ditolak.
    let h_cash = header_contoh(1, CommandType::CashMove, 0x52);
    let b_cash = CashMoveBody {
        movement_id: id_tetap(0xA0).to_vec(),
        session_id: id_tetap(0x60).to_vec(),
        amount: -10_000,
        category: CashMoveCategory::Lainnya as i32,
        reason: "   ".to_string(),
    };
    assert!(matches!(
        buat_perintah(&h_cash, &b_cash, genesis),
        Err(ErrorPerintah::AlasanWajib)
    ));

    // Byte acak/rusak pada header tidak menyebabkan panic.
    let rusak = PerintahTersandi {
        header: vec![0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
        body: vec![0x01, 0x02],
        prev_hash: genesis,
        hash: hitung_hash(&genesis, &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF], &[0x01, 0x02]).unwrap(),
    };
    assert!(matches!(
        verifikasi_perintah(&rusak),
        Err(ErrorPerintah::DecodeProtobuf(_))
    ));
}

#[test]
fn awalan_panjang_mencegah_tabrakan_header_dan_body() {
    let prev = [0x11u8; 32];
    let h1 = hitung_hash(&prev, b"AB", b"C").unwrap();
    let h2 = hitung_hash(&prev, b"A", b"BC").unwrap();
    assert_ne!(h1, h2);
}

proptest! {
    #[test]
    fn membalik_satu_bit_pada_header_atau_body_selalu_ubah_hash(
        header in prop::collection::vec(any::<u8>(), 1..128),
        body in prop::collection::vec(any::<u8>(), 1..128),
        prev in any::<[u8; 32]>(),
        pilih_body in any::<bool>(),
        indeks in any::<usize>(),
        bit in 0u8..8,
    ) {
        let asli = hitung_hash(&prev, &header, &body).unwrap();
        let mut h_ubah = header.clone();
        let mut b_ubah = body.clone();

        if pilih_body {
            let pos = indeks % b_ubah.len();
            b_ubah[pos] ^= 1u8 << bit;
        } else {
            let pos = indeks % h_ubah.len();
            h_ubah[pos] ^= 1u8 << bit;
        }

        let baru = hitung_hash(&prev, &h_ubah, &b_ubah).unwrap();
        prop_assert_ne!(asli, baru);
    }
}

#[test]
fn locked_subtotal_rp_dan_format_version_ikut_hash_perintah() {
    use ata_core::perintah::VERSI_FORMAT_V2;
    use prost::Message;

    let genesis = hash_awal(&id_tetap(0x10), &id_tetap(0x30));
    let mut header_v2 = header_contoh(1, CommandType::SaleComplete, 0x51);
    header_v2.format_version = VERSI_FORMAT_V2;

    let mut body_v2 = SaleCompleteBody {
        sale_id: id_tetap(0x70).to_vec(),
        session_id: id_tetap(0x60).to_vec(),
        receipt_no: "STRUK-V2".to_owned(),
        lines: vec![SaleLine {
            line_no: 1,
            product_id: id_tetap(0x80).to_vec(),
            name: "Gula".to_owned(),
            qty_milli: 278,
            unit_price: 18_000,
            discount: 0,
            tax: 0,
            locked_subtotal_rp: Some(5_000),
            unit_id: None,
            unit_name: None,
            conversion_milli: None,
        }],
        payments: vec![SalePayment {
            payment_id: id_tetap(0x90).to_vec(),
            method: PaymentMethod::Cash as i32,
            amount: 5_000,
            provider: String::new(),
            provider_ref: String::new(),
        }],
        total: 5_000,
        paid: 5_000,
        change_due: 0,
        cart_discount: 0,
    };

    let p_v2 = buat_perintah(&header_v2, &body_v2, genesis).unwrap();
    let v_ok = verifikasi_perintah(&p_v2).unwrap();
    assert_eq!(v_ok.format_version, VERSI_FORMAT_V2);

    // Mengubah locked_subtotal_rp (5.000 -> 5.001) wajib gagal verifikasi hash.
    body_v2.lines[0].locked_subtotal_rp = Some(5_001);
    let mut palsu_nominal = p_v2.clone();
    palsu_nominal.body = body_v2.encode_to_vec();
    assert!(verifikasi_perintah(&palsu_nominal).is_err());

    // Menghapus locked_subtotal_rp (Some -> None) wajib gagal verifikasi hash.
    body_v2.lines[0].locked_subtotal_rp = None;
    let mut palsu_hapus = p_v2.clone();
    palsu_hapus.body = body_v2.encode_to_vec();
    assert!(verifikasi_perintah(&palsu_hapus).is_err());

    // Mengubah format_version (2 -> 1) wajib gagal verifikasi hash.
    let mut header_palsu = header_v2;
    header_palsu.format_version = VERSI_FORMAT_V1;
    let mut palsu_versi = p_v2;
    palsu_versi.header = header_palsu.encode_to_vec();
    assert!(verifikasi_perintah(&palsu_versi).is_err());

    // Perintah format lama (v1 tanpa locked_subtotal_rp) tetap diterima.
    let header_v1 = header_contoh(1, CommandType::SaleComplete, 0x51);
    let p_v1 = buat_perintah(&header_v1, &body_v2, genesis).unwrap();
    assert_eq!(
        verifikasi_perintah(&p_v1).unwrap().format_version,
        VERSI_FORMAT_V1
    );
}
