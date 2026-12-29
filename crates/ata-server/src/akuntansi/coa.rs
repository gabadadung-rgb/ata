//! Bagan akun awal (13 akun) sesuai `docs/adr/ADR-0038-bagan-akun-awal-4b.md`.

use super::{ErrorAkuntansi, set_tenant_lokal};
use tokio_postgres::Client;
use uuid::Uuid;

/// Satu definisi akun baku untuk ditanam ke tabel `account`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefinisiAkun {
    pub code: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
}

/// Daftar 13 akun awal (12 MVP + `1210 Piutang Non-Tunai (Belum Diverifikasi)`).
///
/// Akun sembako (`1130`, `1220`, `1230`, `2110`, `2120`, `4210`, `4220`, `4910`,
/// `5230`, `5240`, `5910`) sengaja belum dimasukkan pada tugas `4B.1`.
pub const AKUN_MVP: [DefinisiAkun; 13] = [
    DefinisiAkun {
        code: "1110",
        name: "Kas Laci",
        kind: "asset",
    },
    DefinisiAkun {
        code: "1120",
        name: "Kas Toko / Bank",
        kind: "asset",
    },
    DefinisiAkun {
        code: "1210",
        name: "Piutang Non-Tunai (Belum Diverifikasi)",
        kind: "asset",
    },
    DefinisiAkun {
        code: "1310",
        name: "Persediaan",
        kind: "asset",
    },
    DefinisiAkun {
        code: "3110",
        name: "Modal / Setoran Pemilik",
        kind: "equity",
    },
    DefinisiAkun {
        code: "3120",
        name: "Ekuitas Saldo Awal",
        kind: "equity",
    },
    DefinisiAkun {
        code: "3130",
        name: "Prive Pemilik",
        kind: "equity",
    },
    DefinisiAkun {
        code: "4110",
        name: "Penjualan",
        kind: "revenue",
    },
    DefinisiAkun {
        code: "4120",
        name: "Potongan Penjualan",
        kind: "revenue",
    },
    DefinisiAkun {
        code: "5110",
        name: "Beban HPP",
        kind: "expense",
    },
    DefinisiAkun {
        code: "5210",
        name: "Beban Operasional",
        kind: "expense",
    },
    DefinisiAkun {
        code: "5220",
        name: "Beban Gaji & Upah",
        kind: "expense",
    },
    DefinisiAkun {
        code: "5250",
        name: "Selisih Kas",
        kind: "expense",
    },
];

/// Menanam 13 akun awal di dalam transaksi aktif yang sudah menyetel `app.tenant_id`.
pub async fn seed_akun_mvp_tx(
    tx: &tokio_postgres::Transaction<'_>,
    tenant_id: Uuid,
) -> Result<u64, ErrorAkuntansi> {
    let mut ditambah = 0u64;
    for akun in AKUN_MVP {
        let hasil = tx
            .execute(
                "INSERT INTO account (tenant_id, code, name, kind)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (tenant_id, code) DO NOTHING",
                &[&tenant_id, &akun.code, &akun.name, &akun.kind],
            )
            .await?;
        ditambah = ditambah.saturating_add(hasil);
    }
    Ok(ditambah)
}

/// Menanam 13 akun awal untuk satu tenant secara idempoten (`ON CONFLICT DO NOTHING`).
///
/// Mengembalikan jumlah baris akun yang baru dimasukkan.
pub async fn seed_akun_mvp(client: &mut Client, tenant_id: Uuid) -> Result<u64, ErrorAkuntansi> {
    let tx = client.transaction().await?;
    set_tenant_lokal(&tx, tenant_id).await?;
    let ditambah = seed_akun_mvp_tx(&tx, tenant_id).await?;
    tx.commit().await?;
    Ok(ditambah)
}

#[cfg(test)]
mod tests {
    use super::AKUN_MVP;
    use std::collections::HashSet;

    #[test]
    fn daftar_akun_mvp_berisi_13_kode_unik_dan_jenis_sah() {
        assert_eq!(AKUN_MVP.len(), 13);
        let mut kode_unik = HashSet::new();
        for akun in AKUN_MVP {
            assert!(kode_unik.insert(akun.code), "kode duplikat: {}", akun.code);
            assert!(matches!(
                akun.kind,
                "asset" | "liability" | "equity" | "revenue" | "expense"
            ));
        }
    }
}
