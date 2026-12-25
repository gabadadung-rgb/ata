# ADR-0004: Login PIN Argon2id, Batas Percobaan, dan Sesi Kasir

- **Tanggal:** 2026-12-25
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek

## Konteks
Tugas `1.4` di `docs/ROADMAP.md` meminta penerapan verifikasi PIN dengan Argon2id dan batas percobaan, buka kasir (`SESSION_OPEN`), kas masuk/keluar (`CASH_MOVE`), dan tutup kasir (`SESSION_CLOSE`), dengan bukti bahwa PIN salah berulang terkunci dan hanya satu sesi kasir yang boleh terbuka.

Pemilik proyek telah menyetujui:
1. **Library:** `argon2 = "=0.6.0"` (lisensi `MIT OR Apache-2.0`, pure Rust, fitur bawaan `alloc`, `getrandom`, `password-hash`). `getrandom` (`=0.4.4`) sudah tersedia di `Cargo.lock` dan tidak perlu ditambahkan sebagai dependensi langsung karena ID (`command_id`, `session_id`, `movement_id`) diteruskan oleh pemanggil.
2. **Aturan A1 (batas percobaan PIN dan lama penguncian):** penguncian bertahap/eksponensial sederhana:
   - Salah **5 kali** berturut-turut → akun terkunci **5 menit** (`300_000 ms`).
   - Jika masih salah setelah masa kunci lewat, lama kunci berlipat: **15 menit**, **30 menit**, maksimal **60 menit**.
   - Jika PIN benar setelah masa kunci lewat, `failed_tries` direset ke `0` dan `locked_until` dikosongkan (`NULL`).
3. **Aturan B1 (buka kunci akun offline):** `supervisor`, `manager`, atau `owner` yang aktif dan tidak terkunci boleh membuka kunci akun lain saat offline dengan memasukkan PIN-nya. Tidak boleh membuka kunci akunnya sendiri.
4. **Aturan C1 (izin sesi kasir):** semua 4 peran baku (`cashier`, `supervisor`, `manager`, `owner`) boleh buka kasir, kas masuk/keluar, dan tutup kasir. Setiap perintah tetap mencatat `actor_user_id` di header.
5. **Aturan D1 (pembatasan peran):** nilai `app_user.role` dibatasi ke 4 peran baku (`cashier`, `supervisor`, `manager`, `owner`) baik di kode Rust (`enum Peran`) maupun di database SQLite lewat migrasi baru `0002_batasi_peran_pengguna.sql` (trigger `BEFORE INSERT` dan `BEFORE UPDATE` tanpa mengedit migrasi lama).

## Keputusan
1. Menambahkan `argon2 = "=0.6.0"` di `crates/ata-core/Cargo.toml` dan mengunci versinya di `Cargo.lock`.
2. Menambahkan migrasi `crates/ata-core/migrations/0002_batasi_peran_pengguna.sql` dan menaikkan `VERSI_SKEMA_TERBARU` di `ata-core::db` dari `1` ke `2`.
3. Menempatkan aturan login PIN, buka kunci offline, buka kasir, kas masuk/keluar, dan tutup kasir di modul `ata-core::sesi`.
4. Setiap perubahan sesi (`buka_kasir`, `catat_kas`, `tutup_kasir`) dijalankan dalam satu transaksi `BEGIN IMMEDIATE`, menulis perintah Protobuf + rantai hash BLAKE3 ke tabel `command`, serta memajukan `device_state.next_seq` dan `device_state.head_hash`.
5. Saat `tutup_kasir`, `expected_cash = opening_cash + SUM(sale.total) + SUM(cash_movement.amount)` dan `difference = counted_cash - expected_cash`.

## Alasan
- `argon2` adalah implementasi RustCrypto murni Rust tanpa toolchain C dan sudah mendukung format string PHC serta garam acak bawaan.
- Penguncian bertahap melindungi akun dari tebakan cepat tanpa menghukum kasir terlalu lama bila hanya salah ketik.
- Mengizinkan atasan membuka kunci akun bawahan saat offline menjaga toko tetap beroperasi ketika internet putus.
- Trigger pada migrasi `0002` menegakkan batasan 4 peran baku di SQLite tanpa membangun ulang tabel `app_user` yang sudah dirujuk foreign key `cash_session`, dan tanpa menyentuh migrasi `0001`.

## Akibat
- Verifikasi Argon2id sengaja cukup berat; waktu eksekusinya wajib diukur ulang pada HP Android termurah di tugas `5.6`.
- `ata-core::sesi` bebas dari `unsafe`, `unwrap()`, `expect()`, `panic!`, `todo!()`, dan `unimplemented!()`.
