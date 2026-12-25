# ADR-0001: Aturan Perhitungan Uang dan Penambahan `proptest`

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek

## Konteks
Tugas `1.1` di `docs/ROADMAP.md` meminta tipe uang dan jumlah barang, pembulatan setengah ke atas, diskon, total, kembalian, serta tes berbasis sifat (*property-based testing*) memakai `proptest`.

Saat meninjau rancangan, ada tiga hal yang perlu diputuskan secara eksplisit:
1. Penambahan library baru `proptest` untuk pengujian.
2. Perilaku pembulatan "setengah ke atas" ketika nilai bernilai negatif (mis. jika kelak dipakai untuk retur).
3. Bentuk diskon yang didukung di tahap awal.

## Keputusan
1. Menambahkan `proptest = "=1.12.0"` pada bagian `[dev-dependencies]` di `crates/ata-core/Cargo.toml` (tidak masuk ke build produksi). Versi dikunci di `Cargo.lock` dan telah lolos `cargo deny check`.
2. Pembulatan setengah ke atas menggunakan aturan **setengah menjauh dari nol** (*half away from zero*), misalnya `1,5 × 3.333 = 4.999,5 → 5.000` dan `-1,5 × 3.333 = -4.999,5 → -5.000`.
3. Diskon mendukung dua bentuk tanpa angka pecahan (`float`):
   - **Nominal rupiah** (`Diskon::Nominal(Rupiah)`).
   - **Persentase dalam basis poin** (`Diskon::PersenBps(u16)` dengan rentang `0..=10.000`, misalnya `10% = 1.000`).
4. `hitung_nilai_baris` mengizinkan jumlah negatif untuk menjaga simetri retur (`nilai(-q) = -nilai(q)`), sedangkan `hitung_rincian_baris` untuk baris keranjang penjualan mewajibkan `qty_milli > 0`.

## Alasan
- `proptest` sudah direncanakan pada `docs/Rancangan_Ata_revisi.md` bagian `17.2` dan berlisensi `MIT OR Apache-2.0`.
- Pembulatan *half away from zero* menjaga simetri antara penjualan dan retur sehingga selisih pembulatan tidak timpang.
- Basis poin menjaga seluruh perhitungan tetap bilangan bulat murni (`i64` / `i128`) tanpa `float`.

## Akibat
- Semua pengujian acak uang berjalan otomatis di `./gate.sh penuh` dan GitHub Actions.
- Modul `ata-core::uang` tidak mengandung `float`, `unwrap`, `expect`, `panic`, atau `unsafe`.
- Perhitungan pajak dan promosi berversi tetap menunggu konfirmasi akuntan dan tugas lanjutan.
