# ADR-0045: Penghalang Ketat "Rust Core, Thin UI"

- **Tanggal:** 2026-12-30
- **Status:** Usulan *(menunggu persetujuan pemilik)*
- **Pengusul:** Permintaan langsung pemilik setelah uji HP (Tahap 1)

## Konteks
Pada uji langsung di HP asli ditemukan beberapa celah akibat logika bisnis dan pemotongan teks masih ada di Kotlin (contoh: `.take(14)` memotong `"Air Mineral 600ml"` menjadi `"Air Mineral 60"`, `bagiBulatHalfAwayFromZero` di `LayarJualSatuan.kt`, validasi barang di `LayarTambahBarang.kt`, dan parsing JSON QR di `ParserQrDaftar.kt`).

## Keputusan
1. **UI Kotlin bersifat tipis (Thin UI):** hanya merender *state* dari Rust, menerima kejadian/teks mentah, navigasi, dan akses perangkat keras. Seluruh logika bisnis tetap di `ata-core` lewat UniFFI (tanpa *zero-copy* dan tanpa `unsafe`).
2. **Penghalang otomatis wajib di `gate.sh penuh` dan CI:**
   - `scripts/cek-thin-ui.sh` memeriksa 7 aturan (`THIN-UI-01` s.d. `THIN-UI-07`).
   - `scripts/uji-cek-thin-ui.sh` adalah tes jebakan otomatis yang membuktikan ketujuh aturan benar-benar gagal saat dilanggar dan lulus untuk UI tipis serta `KlienSinkronHttps.kt`.
3. **Baseline utang sementara (`scripts/thin-ui-utang.txt`):** hanya berisi pelanggaran lama yang ditemukan pada audit Tahap 2 agar bisa dipindahkan bertahap per PR kecil. Berkas ini **hanya boleh menyusut** sampai kosong (`0` pelanggaran).
4. **Larangan tegas:** tidak boleh menambah pengecualian baru, mengubah/melemahkan skrip penjaga, atau mematikan cek tanpa **persetujuan tertulis pemilik proyek**.

## Daftar Aturan Penjaga
| Kode | Larangan di Kotlin |
|---|---|
| `THIN-UI-01` | Hitungan, pembulatan, *float* uang, atau skala `milli` (`1_000L`) |
| `THIN-UI-02` | Validasi `harga_beli` / `harga_setor` |
| `THIN-UI-03` | Akses database langsung (`SQLiteDatabase`, `Room`, `rawQuery`, `execSQL`) |
| `THIN-UI-04` | Jaringan di luar `KlienSinkronHttps.kt` |
| `THIN-UI-05` | Parsing JSON protokol di luar `KlienSinkronHttps.kt` |
| `THIN-UI-06` | Pemotongan nama/ukuran barang dengan `.take(...)` |
| `THIN-UI-07` | Pengecekan peran string langsung (`role == "owner"` dll.) |

## Celah yang Masih Ada (Jujur)
- Pemeriksaan berbasis pola teks (`grep`) belum bisa mendeteksi logika bisnis yang ditulis dengan nama variabel/fungsi tersamar atau operasi `+ - * /` umum pada angka tanpa `1_000L`. Review kode dan tes arsitektur tetap diperlukan.
- `KlienSinkronHttps.kt` masih diizinkan memakai `java.net.HttpURLConnection` dan `org.json` untuk transport HTTPS.
- Perlindungan branch `main` di GitHub (required status checks + larangan force push) harus diaktifkan oleh pemilik dari pengaturan repositori GitHub.

## Akibat
- Setiap PR baru yang menyelipkan logika bisnis ke Kotlin langsung gagal di `./gate.sh penuh` dan CI.
- Tahap 2 memindahkan seluruh entri di `scripts/thin-ui-utang.txt` ke `ata-core` hingga kosong.
