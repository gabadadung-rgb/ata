# RFC-0025: Standar PIN 6 Digit dan Pembatasan Panjang di `buat_hash_pin`

- **Tanggal:** 2026-12-31
- **Status:** Disetujui — **Opsi B** (tanpa masa transisi; `login_pin` tidak diubah). Dicatat di `docs/adr/ADR-0048-pembatasan-panjang-buat-hash-pin.md`.
- **Terkait:** PR #135 (`pr-b-tutup-celah-izin-dan-pin-6`), PR #133 (`docs-adr-0046-0047`), `docs/adr/ADR-0004-login-pin-dan-sesi-kasir.md`, `docs/adr/ADR-0025-validasi-bootstrap-toko.md`, `docs/adr/ADR-0048-pembatasan-panjang-buat-hash-pin.md`

---

## 1. Masalah

1. Kode pada PR #135 merujuk `ADR-0046`, tetapi berkas `docs/adr/ADR-0046-*.md` **belum ada** di branch `pr-b-tutup-celah-izin-dan-pin-6` (saat ini masih terpisah di PR draf #133).
2. Sebelum perubahan di PR #135, aturan panjang PIN tidak seragam:
   - `crates/ata-core/src/pin_dan_bawaan.rs`: `BATAS_PANJANG_PIN = 12` (validasi ketikan UI `<= 12` digit ASCII).
   - `crates/ata-server/src/bootstrap.rs`: `MIN_PANJANG_PIN = 6`, `MAKS_PANJANG_PIN = 12`.
   - `crates/ata-core/src/sesi.rs:263` (`buat_hash_pin`): **tidak membatasi panjang maupun karakter** — hanya menolak `pin.trim().is_empty()`.
   - `crates/ata-core/src/sesi.rs:296` (`login_pin`): tidak membatasi panjang — langsung memverifikasi hash Argon2id.

## 2. Dampak pada Akun yang Sudah Ada

- **Akun ber-PIN lebih dari 6 digit (mis. 7–12 digit):**
  - Jika `validasi_input_pin_ffi` / UI membatasi input **maksimal 6 digit**, pengguna ber-PIN > 6 digit **tidak akan bisa mengetik PIN lengkapnya** dan langsung **terkunci dari login** meskipun `login_pin` sendiri tetap menerima hash Argon2id lama!
  - Akibatnya, sebelum batas input 6 digit diterapkan ke perangkat produksi, harus dipastikan tidak ada akun aktif ber-PIN > 6 digit (atau harus ada prosedur reset/ganti PIN ke tepat 6 digit oleh pemilik/admin).
- **Akun ber-PIN kurang dari 6 digit (mis. `"1234"`):**
  - Ditemukan pada beberapa tes lama (`crates/ata-core/tests/unduh_restore_pr4b.rs`, `crates/ata-server/tests/uji_gangguan_pg.rs`).
  - Selama `login_pin` tidak menolak `< 6` digit, akun lama tetap bisa masuk; namun akun baru lewat `ata-bootstrap-toko` wajib tepat 6 digit.

## 3. Pilihan Kebijakan untuk `buat_hash_pin` (`crates/ata-core/src/sesi.rs:263`)

| Pilihan | Deskripsi | Untung | Rugi |
| --- | --- | --- | --- |
| **Opsi A — Biarkan `buat_hash_pin` menerima panjang bebas (hanya batasi di bootstrap & input UI)** | `buat_hash_pin` tetap hanya menolak kosong; `bootstrap.rs` wajib tepat 6 digit; `validasi_input_pin_sedang_diketik` membatasi `<= 6`. | Tidak memutus tes lama (`"1234"`) maupun kode internal. | **Melanggar prinsip pertahanan berlapis (`ata-core` sendiri tidak menolak PIN lemah/panjang salah saat membuat hash).** |
| **Opsi B — Perketat `buat_hash_pin` wajib tepat 6 digit ASCII (`0-9`)** | `buat_hash_pin` menolak panjang != 6 atau non-digit ASCII (`ErrorSesi::PinTidakValid`). `login_pin` tetap memverifikasi hash lama agar akun transisi bisa diselamatkan bila diperlukan. | Satu aturan tunggal di `ata-core`; tidak mungkin membuat hash PIN 1 digit / 50 digit lewat jalur mana pun. | Perlu memperbarui tes lama yang memakai PIN `"1234"` (dan harus memastikan tidak ada akun produksi ber-PIN != 6 digit sebelum rilis). |
| **Opsi C — Tambah `buat_hash_pin_6_digit` di `ata-core`, pertahankan `buat_hash_pin` lama untuk tes/kompatibilitas** | Jalur produksi (`bootstrap.rs`, alur daftar/ganti PIN baru) wajib memanggil `buat_hash_pin_6_digit`. | Aman & tegas di jalur produksi tanpa merusak tes lama sekaligus. | Ada dua fungsi pembuatan hash; rawan salah panggil bila tidak diawasi review/penjaga. |

## 4. Saran

**Saran sementara: Opsi B** (karena repo ini masih pra-rilis dan belum ada akun produksi sungguhan; satu pintu tegas di `ata-core` paling sesuai prinsip zero trust & pertahanan berlapis).

## 5. Pertanyaan yang Menunggu Keputusan Pemilik

1. Untuk `buat_hash_pin`, Anda memilih **Opsi A**, **Opsi B**, atau **Opsi C**?
2. Untuk akun lama ber-PIN **> 6 digit** (jika kelak ada di toko pilot), apakah:
   - dipaksa reset/ganti PIN ke 6 digit sebelum rilis, atau
   - `validasi_input_pin_ffi` tetap dibuka sementara selama masa transisi?
3. Setelah disetujui, baru dibuatkan/diselaraskan `docs/adr/ADR-0046-standar-pin-6-digit.md` (dan selaraskan dengan PR #133).
