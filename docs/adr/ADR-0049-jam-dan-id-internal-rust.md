# ADR-0049: Jam dan Pembuat ID Internal di `ata-core`

- **Tanggal:** 2027-01-01
- **Status:** Diterima (disetujui pemilik proyek pada PR #138)
- **Dasar:** `docs/rfc/RFC-0026-jam-dan-id-internal-rust.md`
- **Terkait:** `docs/adr/ADR-0004-login-pin-dan-sesi-kasir.md`, `docs/adr/ADR-0045-penghalang-ketat-thin-ui.md`, `crates/ata-core/migrations/0013_jangkar_jam_keamanan.sql`

## Konteks

UI Android dan seluruh pemanggil FFI dianggap lingkungan tidak aman (*zero trust*). Sebelumnya:
- `FfiMesinKasir::buka` menerima `FfiSumberJam` dan `FfiPembuatId` dari luar.
- `buat_uuid_v7_baru_ffi(sekarang_ms)` dan `tanggal_bisnis_wib_ffi(epoch_ms)` menerima waktu dari pemanggil.
- Kunci PIN (`app_user.locked_until`) dan TTL tiket izin (`TiketAksi`) masih memakai jam dinding sehingga dapat dilewati dengan memajukan jam HP.

## Keputusan

1. **Hapus `FfiSumberJam` dan `FfiPembuatId` (Opsi A):** `FfiMesinKasir::buka` tidak lagi menerima sumber jam maupun pembuat ID dari luar, baik pada build rilis maupun debug aplikasi. Tidak ada feature Cargo baru di `ata-ffi` (mencegah *feature unification*). Tes Rust tetap dapat menyuntikkan jam/ID tiruan melalui `MesinKasir::buka` (non-FFI).
2. **Hapus `tanggal_bisnis_wib_ffi`** dan ubah **`buat_uuid_v7_baru_ffi()`** agar tidak menerima parameter waktu.
3. **Sumber jam internal Rust (Opsi 1):** promosikan `rustix = "=1.1.7"` (sudah ada di `Cargo.lock`) menjadi dependensi langsung `ata-core` untuk membaca `CLOCK_BOOTTIME` di Linux/Android tanpa `unsafe` buatan sendiri. Gagal membaca `CLOCK_BOOTTIME` = **tolak (*fail-closed*)**.
4. **Migrasi baru `0013_jangkar_jam_keamanan.sql`** (tanpa mengubah migrasi lama `0001`–`0012`):
   - `app_user.locked_until_boot_ms INTEGER`
   - `device_state.last_seen_wall_ms INTEGER NOT NULL DEFAULT 0`
5. **Aturan kunci PIN (`CLOCK_BOOTTIME` saja; jam dinding TIDAK PERNAH membuka kunci):**
   - Misal `D = durasi_kunci_ms(failed_tries)` (bila baris korup terkunci dengan `failed_tries < 5`, pakai konservatif 60 menit).
   - `boot_now >= locked_until_boot_ms` → **terbuka**.
   - `boot_now < locked_until_boot_ms - D` → set `locked_until_boot_ms = boot_now + D`, **simpan**, **terkunci**.
   - Selain itu → **terkunci**.
   - Baris lama yang punya `locked_until IS NOT NULL` namun `locked_until_boot_ms IS NULL` dianggap **terkunci selama `D` penuh** (`boot_now + D`).
   - Status terkunci pada `ViewState.users` memakai aturan yang sama.
   - Tidak memakai `boot_id`, tidak memakai `last_lock_set_boot_ms`, dan tidak memakai logika clamp jam dinding.
6. **`TiketAksi<TambahBarang>`** memakai `CLOCK_BOOTTIME` untuk pemeriksaan TTL 60 detik (tetap *fail-closed* bila jam boot mundur atau gagal dibaca).
7. **`last_seen_wall_ms`** hanya dipakai untuk peringatan jam mundur (bukan pemblokir penjualan dan bukan pembuka kunci PIN). Reset ke waktu resmi server dilakukan saat sinkronisasi online berhasil; dampak ke UUIDv7 hanya pada urutan *timestamp* lintas loncatan jam, sementara keunikan tetap dijamin 74 bit acak/urut dan urutan perintah di server tetap memakai `device_seq` + `head_hash`.
8. **Waktu buka kunci di UI (`ViewState.users` dan error `AkunTerkunci`)** selalu dihitung sebagai `sekarang_ms + (locked_until_boot_ms - boot_now)`, bukan kolom jam dinding lama `locked_until` yang bisa sudah lewat padahal akun masih terkunci.

## Aturan Tetap (Tidak Boleh Ditawar): Offline-First

- Kasir **tidak boleh lumpuh** saat offline.
- Tidak ada pemeriksaan keamanan yang membuat **login, buka kasir, jual, bayar, atau tutup kasir** menunggu jaringan atau jawaban server.
- Sinkronisasi selalu berjalan di latar belakang dan **tidak memegang kunci yang memblokir layar**.
- Server mati, menggantung, atau menolak: transaksi **tetap tersimpan di HP** (antrean keluar / `command`) dan dikirim ulang nanti.
- Jam HP salah (maju atau mundur) **tidak menghentikan penjualan**.

## Akibat

- Perubahan ekspor UniFFI menyentuh `scripts/izin-pintu-keamanan.txt` (berkas penjaga). Label `disetujui-pemilik-penjaga` harus dipasang oleh pemilik proyek, bukan oleh agen.
- Dua tes lompatan waktu di `ata-ffi` (`masuk_buka_kasir.rs`, `langkah_b_izin_dan_pin.rs`) memindahkan asersi lompatan waktunya ke tes `ata-core` lewat `MesinKasir::buka` tanpa mengurangi cakupan tes.
- Batas jujur tetap berlaku: perangkat di-root, offline penuh tanpa sumber waktu server, dan *rollback* salinan lama DB tetap berada di luar jaminan perangkat lokal semata.
