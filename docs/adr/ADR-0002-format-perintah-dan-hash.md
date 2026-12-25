# ADR-0002: Format Perintah Protobuf dan Rantai Hash BLAKE3

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek

## Konteks
Tugas `1.2` di `docs/ROADMAP.md` meminta pembuatan format perintah Protobuf dan rantai hash BLAKE3 sesuai `docs/Rancangan_Ata_teknis.md` bagian 2, dengan contoh byte tetap (*golden vector*) sebagai tes dan pemeriksaan bahwa mengubah satu byte membuat verifikasi gagal.

Pemilik proyek telah menyetujui:
1. Penambahan library `blake3 = "=1.8.9"` dan `prost = "=0.14.6"`.
2. Penggunaan `prost-build` (`=0.14.6`) dengan file skema `.proto` resmi (pilihan 2B).
3. Penggunaan `blake3` fitur `pure` agar 100% Rust tanpa compiler C (pilihan 3B).
4. Kategori `CASH_MOVE` sesuai `docs/Rancangan_Ata_akuntansi.md` bagian 1 (`ListrikAir`, `Gaji`, `Sewa`, `Perlengkapan`, `AmbilPribadi`, `SetorBank`, `Lainnya`) dan kolom `tax` tetap ada di `SaleLine` (bernilai `0` di MVP).

## Keputusan
1. Menambahkan dependensi terkunci di `crates/ata-core/Cargo.toml`:
   - `blake3 = { version = "=1.8.9", features = ["pure"] }`
   - `prost = "=0.14.6"`
   - `[build-dependencies]`: `prost-build = "=0.14.6"`
2. Menyimpan skema Protobuf resmi di `crates/ata-core/proto/perintah.proto` dan mengompilasinya lewat `crates/ata-core/build.rs`.
3. Mengikuti rumus hash dari `docs/Rancangan_Ata_teknis.md` bagian 2.2:
   - `awal = BLAKE3_derive_key("pos.genesis.v1", tenant_id || device_id)`
   - `hash = BLAKE3_derive_key("pos.chain.v1", prev_hash || len_le4(header) || header || len_le4(body) || body)`
4. Byte `header` dan `body` dibuat sekali saat perintah dibentuk, disimpan apa adanya, dan tidak disusun ulang saat dikirim atau diverifikasi.
5. Menambahkan pemasangan `protobuf-compiler` (`protoc`) pada workflow GitHub Actions (`.github/workflows/ci.yml`) agar build CI sama dengan lingkungan pengembangan.

## Alasan
- File `.proto` memudahkan kompatibilitas lintas bahasa (server, Android/Kotlin, iOS/Swift, dll.) dan menjaga nomor kolom tetap terdokumentasi jelas.
- Fitur `pure` pada `blake3` menghilangkan ketergantungan pada toolchain C/assembly saat kompilasi lintas platform.
- Semua library berlisensi `Apache-2.0` / kompatibel dengan `deny.toml`.

## Akibat
- Mesin pengembang dan CI membutuhkan `protobuf-compiler` (`protoc`) terpasang.
- `ata-core::perintah` bebas dari `unsafe`, `unwrap()`, `expect()`, `panic!`, `todo!()`, dan `unimplemented!()`.
- Validasi panjang ID (16 byte), hash (32 byte), versi format, urutan `device_seq`, dan kategori `CASH_MOVE` dijalankan setiap kali perintah dibuat atau diverifikasi.
- `deny.toml` tetap mengaktifkan `multiple-versions = "deny"` dan hanya mengecualikan 4 versi lama dependensi perantara (`hashbrown@0.15.5`, `syn@2.0.119`, `windows-link@0.2.1`, `windows-sys@0.61.2`) dari `prost-build` dan `proptest`. Keempat paket ini hanya dipakai saat build/tes atau khusus target Windows, bukan di runtime kasir Linux/Android.
