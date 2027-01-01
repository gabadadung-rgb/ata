//! Aturan navigasi dan pengelompokan daftar barang untuk layar tipis (PR-2.6c).
//!
//! Seluruh keputusan urutan, penanda barang titipan, tombol kembali HP, dan
//! perpindahan keluar dari layar `MenyiapkanDataToko` berada di `ata-core`
//! agar UI Kotlin hanya meneruskan dan menampilkan hasilnya.

use super::tipe::Screen;

/// Menentukan apakah nilai `ownership_kind` dari database merupakan barang titipan.
///
/// Menjaga perilaku yang sama persis dengan `ownershipKind == "titipan"` di Kotlin `main`.
#[must_use]
pub fn apakah_barang_titipan(ownership_kind: &str) -> bool {
    ownership_kind == "titipan"
}

/// Mengurutkan daftar barang secara stabil agar barang yang punya satuan tampil lebih dulu.
///
/// Urutan relatif di dalam kelompok yang sama (mis. `ORDER BY name ASC` dari SQL) tetap dipertahankan,
/// sama persis dengan `sortedByDescending { it.units.isNotEmpty() }` di Kotlin `main`.
pub fn urutkan_barang_punya_satuan_dulu<T>(daftar: &mut [T], punya_satuan: impl Fn(&T) -> bool) {
    daftar.sort_by_key(|item| !punya_satuan(item));
}

/// Menentukan apakah tombol Kembali HP pada layar utama harus kembali ke Pilihan Awal.
///
/// Sama persis dengan aturan di `PengaturStateLayarKasir.kt` pada `main`:
/// hanya aktif bila `boleh_kembali == true` dan layar berada di `Masuk`, `BukaKasir`, atau `Jual`.
#[must_use]
pub const fn boleh_kembali_ke_pilihan_awal_di_layar(screen: Screen, boleh_kembali: bool) -> bool {
    boleh_kembali && matches!(screen, Screen::Masuk | Screen::BukaKasir | Screen::Jual)
}

/// Menentukan apakah layar `MenyiapkanDataToko` harus langsung berpindah ke `Siap`.
///
/// Sama persis dengan pemeriksaan `viewState.sync.initialSyncDone` di `PengaturStateLayarKasir.kt`.
#[must_use]
pub const fn harus_keluar_menyiapkan_data_toko(initial_sync_done: bool) -> bool {
    initial_sync_done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apakah_barang_titipan_cocok_persis_dengan_kotlin_main() {
        assert!(apakah_barang_titipan("titipan"));
        for bukan in ["milik_toko", "TITIPAN", " titipan ", "", "konsinyasi"] {
            assert!(
                !apakah_barang_titipan(bukan),
                "nilai '{bukan}' tidak boleh dianggap titipan"
            );
        }
    }

    #[test]
    fn urutkan_barang_stabil_punya_satuan_dulu() {
        let mut kosong: Vec<(&str, bool)> = vec![];
        urutkan_barang_punya_satuan_dulu(&mut kosong, |b| b.1);
        assert!(kosong.is_empty());

        let mut semua_punya = vec![("Apel", true), ("Beras", true), ("Coklat", true)];
        urutkan_barang_punya_satuan_dulu(&mut semua_punya, |b| b.1);
        assert_eq!(
            semua_punya,
            vec![("Apel", true), ("Beras", true), ("Coklat", true)]
        );

        let mut semua_kosong = vec![("Apel", false), ("Beras", false), ("Coklat", false)];
        urutkan_barang_punya_satuan_dulu(&mut semua_kosong, |b| b.1);
        assert_eq!(
            semua_kosong,
            vec![("Apel", false), ("Beras", false), ("Coklat", false)]
        );

        // Campuran dengan tie: urutan asli (alfabetis) di dalam tiap kelompok wajib terjaga.
        let mut campur = vec![
            ("Air", false),
            ("Beras", true),
            ("Cuka", false),
            ("Gula", true),
            ("Kopi", false),
            ("Minyak", true),
        ];
        urutkan_barang_punya_satuan_dulu(&mut campur, |b| b.1);
        assert_eq!(
            campur,
            vec![
                ("Beras", true),
                ("Gula", true),
                ("Minyak", true),
                ("Air", false),
                ("Cuka", false),
                ("Kopi", false),
            ]
        );
    }

    #[test]
    fn boleh_kembali_ke_pilihan_awal_dua_belas_kombinasi() {
        let semua_layar = [
            (Screen::Masuk, true),
            (Screen::BukaKasir, true),
            (Screen::Jual, true),
            (Screen::Bayar, false),
            (Screen::TutupKasir, false),
            (Screen::StatusSinkron, false),
            (Screen::Barang, false),
        ];
        for (layar, boleh_saat_flag_true) in semua_layar {
            assert_eq!(
                boleh_kembali_ke_pilihan_awal_di_layar(layar, true),
                boleh_saat_flag_true,
                "salah untuk layar {layar:?} saat boleh_kembali=true"
            );
            assert!(
                !boleh_kembali_ke_pilihan_awal_di_layar(layar, false),
                "wajib false untuk layar {layar:?} saat boleh_kembali=false"
            );
        }
    }

    #[test]
    fn harus_keluar_menyiapkan_data_toko_dua_kombinasi() {
        assert!(harus_keluar_menyiapkan_data_toko(true));
        assert!(!harus_keluar_menyiapkan_data_toko(false));
    }
}
