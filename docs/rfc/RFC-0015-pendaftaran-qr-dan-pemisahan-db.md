# RFC-0015: Pendaftaran QR, Pemisahan Database, dan Unduhan Awal (`4.2b.5`)

- **Tanggal:** 2026-12-27
- **Status:** Disetujui dengan 1 tambahan (dituangkan ke `docs/adr/ADR-0029-pendaftaran-qr-dan-pemisahan-db.md`)
- **Terkait:** `docs/ROADMAP.md` tugas `4.2b.5`, `docs/Rancangan_Ata_teknis.md` bagian 2 dan 4, `docs/Rancangan_Ata_revisi.md` bagian 4.3, 6, 13, dan 17, `docs/rfc/RFC-0014-sambungan-android-ke-server.md`, `docs/adr/ADR-0017-daftar-perangkat.md`, `docs/adr/ADR-0024-sambungan-android-ke-server.md`, `docs/adr/ADR-0026-kode-daftar-dan-device-code.md`, `docs/adr/ADR-0027-status-unduh-dan-backoff-otomatis.md`, `docs/adr/ADR-0028-ekspor-ffi-sinkron-device-registered-dan-jeda-unduh.md`, `docs/adr/ADR-0029-pendaftaran-qr-dan-pemisahan-db.md`, `docs/BUG.md` (`BUG-0039`, `BUG-0042`, `BUG-0045`)

## Masalah
Setelah PR `#33` (`4.2b.4`) selesai, Android sudah bisa bereaksi otomatis terhadap perubahan `ata-core` (`subscribe`/`unsubscribe`), menjeda/melanjutkan pekerja unduh, dan menjalankan pemicu berkala tiap 30 detik. Namun HP belum bisa mendaftar ke server tanpa mengetik `tenant_id` dan kode daftar secara manual, belum memisahkan `ata.db` (mode contoh) dari `ata_toko.db` (mode terdaftar), belum memiliki layar **"Menyiapkan data toko..."**, serta masih terdapat prasyarat `BUG-0039`, `BUG-0042`, dan `BUG-0045`.

> **Hubungan dengan `RFC-0014`:** Mekanisme **pindai 1 QR** (cara utama) dan **tempel 1 teks** (cadangan) pada RFC ini **menggantikan "form pendaftaran"** yang sebelumnya disebut pada `RFC-0014` (`4.2b.5`). Pengguna tidak diminta mengetik `tenant_id` maupun `enrollment_code` secara manual.

---

## Arah yang Dipilih Pemilik (Dasar Penyusunan RFC)
- **Format QR & tempel teks:** `1A` — JSON ringkas satu baris berversi.
- **Alamat server:** `2A` — wajib `https://` di CLI maupun Android, tanpa pengecualian.
- **QR di CLI:** `4A` — tambah `qrcode = "=0.15.0"` dengan `default-features = false` di `crates/ata-server/Cargo.toml`; flag `--server-url` bersifat **opsional** (bila tidak diisi, CLI mencetak peringatan bahwa QR tidak dibuat).
- **Kode error `device_state` sudah ada (`BUG-0042`):** `5B` — tambah varian `UiErrorCode::AlreadyRegistered`.
- **Pemecahan kerja & `zeroize`:** setuju dibagi menjadi **4 PR kecil** (`4.2b.5a`–`4.2b.5d`) dan memakai langsung `zeroize = "=1.9.2"` yang sudah ada di `Cargo.lock` (`BUG-0045`).

---

## 1. Format isi QR dan cadangan tempel teks (`1A`)

Isi QR dan teks cadangan **wajib sama persis** sehingga Android cukup memiliki satu parser dan satu validator. Data memuat versi format, alamat server, `tenant_id`, dan kode daftar 128-bit sekali pakai (`enrollment_code`). Kode perangkat (`device_code`) dan kode toko (`store_code`) tidak dijadikan sumber kebenaran di QR karena server mengembalikannya pada balasan `POST /v1/devices/enroll` (`ADR-0026`).

Contoh isi (JSON satu baris):
```json
{"v":1,"url":"https://toko.contoh.id","tenant_id":"0194...","code":"a1b2..."}
```

**Aturan validasi & keamanan isi QR / tempel teks:**
- Wajib berupa objek JSON valid, ukuran maksimal 1.024 byte, tanpa karakter kontrol.
- `v` wajib bilangan bulat `1`.
- `url` wajib lolos validasi HTTPS (`https://`, punya host, tanpa `user:pass@`, tanpa *query*, tanpa *fragment*, tanpa spasi/karakter kontrol).
- `tenant_id` wajib UUID valid.
- `code` wajib tepat 32 karakter hex (16 byte / 128-bit).
- Field `code` maupun isi mentah QR/tempel teks **tidak pernah** dicatat ke log aplikasi atau laporan bug.
- Setelah pendaftaran selesai atau dibatalkan, teks yang ditempel di kotak input langsung dikosongkan.

## 2. Alamat server wajib HTTPS (`2A`)

Validasi diterapkan di dua sisi:
1. **CLI `ata-buat-kode-daftar`:** saat `--server-url` diisi, wajib `https://` dengan aturan yang sama.
2. **Android:** baik saat mem-parsing QR/tempel teks maupun di `KlienSinkronHttps.validasiBaseUrlHttps` (`android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt:508`).

## 3. Konfirmasi nama server sebelum `enroll` (mencegah QR palsu)

Sebelum HP membuat tanda tangan bukti kepemilikan dan mengirim `POST /v1/devices/enroll` ke jaringan:
1. Setelah QR berhasil dipindai atau teks berhasil ditempel dan lolos validasi format, HP **tidak** langsung mendaftar diam-diam.
2. Aplikasi menampilkan layar/dialog konfirmasi yang memperlihatkan **alamat/nama server** secara jelas (misalnya `host` / URL `https://toko.contoh.id`) dan meminta kasir/pemilik menekan tombol konfirmasi (misalnya **"Ya, daftarkan ke server ini"** atau **"Batal"**).
3. Apabila server yang tampil tidak dikenali, pengguna dapat membatalkan tanpa membuang kode daftar sekali pakai dan tanpa menyimpan status `"mendaftar"`.

## 4. Pembedaan HTTP `409` pada `POST /v1/devices/enroll`

Berdasarkan implementasi aktual server di `crates/ata-server/src/handler.rs:163-182`, server mengembalikan dua error `409 Conflict` yang berbeda:

| Kode HTTP | Field JSON `error` | Penyebab | Perilaku & pesan awam di Android |
|---|---|---|---|
| `409 Conflict` | `ENROLLMENT_CODE_ALREADY_USED` | Kode daftar sudah pernah dipakai sebelumnya (berurutan maupun serentak). | Beri tahu pengguna bahwa kode daftar sudah dipakai dan minta **kode daftar baru** dari admin. Jangan mengulang otomatis dengan kode lama. |
| `409 Conflict` | `DEVICE_CONFLICT` | Konflik identitas perangkat di server (misalnya `device_code` atau `public_key` sudah terdaftar). | Beri tahu pengguna bahwa kode perangkat atau kunci perangkat bentrok dengan data yang sudah terdaftar, dan minta admin memeriksa/menerbitkan kode baru (tanpa menampilkan detail SQL mentah). |

*(Penanganan status lain yang juga dipetakan: `201 Created` sukses; `410 Gone` untuk `ENROLLMENT_CODE_EXPIRED` / `ENROLLMENT_CODE_REVOKED`; `404 Not Found` untuk `ENROLLMENT_CODE_NOT_FOUND`; `403 Forbidden` untuk `INVALID_PROOF_SIGNATURE` / `FORBIDDEN`; `400 Bad Request` untuk `INVALID_ENROLLMENT_REQUEST`; `5xx`/timeout sebagai gangguan sementara.)*

**Rencana tes untuk pembedaan `409`:**
- Di unit test JVM Android (`KlienSinkronHttpsTest` / tes klien daftar, ditulis sebelum kode produksi):
  - Simulasikan `409` dengan `{"error":"ENROLLMENT_CODE_ALREADY_USED"}` → pastikan menghasilkan error bertipe khusus kode sudah dipakai (bukan konflik perangkat).
  - Simulasikan `409` dengan `{"error":"DEVICE_CONFLICT","detail":"..."}` → pastikan menghasilkan error bertipe khusus konflik perangkat (bukan kode sudah dipakai).
  - Simulasikan `409` dengan JSON rusak atau `error` tidak dikenal → pastikan dipetakan sebagai `BalasanRusak` yang aman (tidak crash dan tidak menebak).

## 5. Kemampuan pemindai yang ada untuk membaca QR

Pemindai yang ada **sudah bisa membaca QR 100% offline**:
- `android/app/build.gradle.kts:52` memakai `libs.mlkit.barcode.scanning` (model *bundled* `17.3.0`).
- `android/app/src/main/java/id/ata/kasir/PemindaiKamera.kt:280` memakai `Barcode.FORMAT_ALL_FORMATS` yang sudah mencakup `Barcode.FORMAT_QR_CODE`.
- Pada PR-4 (`4.2b.5d`), `DialogPemindaiKamera` cukup ditambah parameter opsional untuk judul, petunjuk, dan filter `Barcode.FORMAT_QR_CODE` saat dipakai di layar pendaftaran agar tidak salah membaca barcode barang di sekitar.

## 6. Cara CLI menampilkan QR (`4A`)

- Tambahkan `qrcode = { version = "=0.15.0", default-features = false }` di `crates/ata-server/Cargo.toml` saja.
  - Lisensi `MIT OR Apache-2.0` sudah diizinkan `deny.toml` tanpa perlu pengecualian lisensi baru.
  - Wajib lulus `cargo deny check` (termasuk aturan `multiple-versions = "deny"`).
- Pada CLI `ata-buat-kode-daftar`:
  - Flag `--server-url` bersifat **opsional** agar tes lama (`kode_daftar_cli_pg.rs`) tetap berjalan tanpa diubah.
  - Jika `--server-url` **tidak diisi**: CLI tetap mencetak kode daftar seperti biasa, **disertai peringatan jelas** bahwa QR dan teks pendaftaran tidak dibuat karena `--server-url` belum diberikan.
  - Jika `--server-url` **diisi**: validasi wajib `https://`, susun JSON satu baris `1A`, tampilkan QR Unicode di terminal (dengan *quiet zone* dan opsi warna terbalik untuk terminal latar gelap), lalu cetak 1 baris teks JSON cadangan di bawahnya.

## 7. Prasyarat `BUG-0039`, `BUG-0042`, dan `BUG-0045`

- **`BUG-0039` (wajib sebelum `4.2b.5`):** pindahkan `hash_kode_daftar` (`"ata.enroll.code.v1"`) dan `pesan_bukti_kunci` (`b"ata.enroll.pop.v1"`) dari `crates/ata-server/src/enroll.rs` ke `ata-core` (satu sumber kebenaran). Fungsi di `ata-core` **menerima `tenant_id` sebagai byte mentah 16 byte (`&[u8; 16]`), tanpa menambah dependensi `uuid` baru di `ata-core`**. `ata-server` memanggil ulang dari `ata-core` dengan meneruskan `tenant_id.as_bytes()`. Di `ata-ffi`, ekspor `buat_bukti_daftar_ed25519(seed, tenant_id, enrollment_code)` yang mengembalikan `(public_key, proof_signature)` sehingga seed privat cukup melintasi batas FFI sekali saja.
- **`BUG-0042` (wajib sebelum `4.2b.5`):** di `crates/ata-core/src/ui.rs:1480`, pisahkan pemetaan error `simpan_identitas_perangkat`:
  - Kesalahan validasi `store_code`/`device_code` → `UiErrorCode::InvalidInput`.
  - Baris `device_state` sudah ada → `UiErrorCode::AlreadyRegistered` (`5B`).
  - Error SQLite asli → `UiErrorCode::DbError` tanpa meneruskan teks SQL/path mentah ke Kotlin.
- **`BUG-0045`:** gunakan `zeroize = "=1.9.2"` (sudah ada di `Cargo.lock`, tidak menambah crate baru ke `Cargo.lock`) sebagai dependensi langsung di `ata-ffi` untuk membungkus buffer seed Ed25519 (`Zeroizing`), menggantikan loop `black_box` manual. Di Kotlin, selalu panggil `seed.fill(0)` di blok `finally` segera setelah pemanggilan FFI selesai. *(Pertahanan mendalam; *garbage collector* JVM/ART tetap mungkin menyalin memori sebelum `fill(0)`.)*

## 8. Pemisahan `ata.db` dan `ata_toko.db`, serta pemulihan bila aplikasi mati saat mendaftar

### Pemisahan file (data lama tidak pernah dihapus/ditimpa)
- **Mode contoh offline (debug saja):** `ata.db` + `ata_db_key.bin` (tetap utuh seperti sekarang).
- **Mode perangkat terdaftar:** `ata_toko.db` + `ata_toko_db_key.bin` (kunci SQLCipher terpisah, pola *fail-closed* `PenyimpanKunciDb.kt`, dibungkus kunci utama Android Keystore yang sama).
- **Seed Ed25519 perangkat:** `ata_device_seed.bin` (32 byte acak `SecureRandom`, dibungkus AES-256-GCM Android Keystore, ditulis atomik `.tmp` + `fsync` + `rename` di `noBackupFilesDir`).
- **Status konfigurasi lokal** (`noBackupFilesDir` / `SharedPreferences`, `android:allowBackup="false"` aktif): `mode_aktif`, `server_url`, dan `status_daftar` (`belum` / `mendaftar` / `terdaftar`).

### Pilihan awal pada APK debug
- `DataContohDev.kt` tidak lagi memanggil `isiDataContohDev()` otomatis saat startup.
- Jika `ata_toko.db` belum terdaftar, build **debug** menampilkan pilihan:
  1. **"Daftarkan perangkat ke toko"** → membuka `ata_toko.db` tanpa data contoh.
  2. **"Coba mode contoh (offline)"** → membuka `ata.db` lama dan memanggil `isiDataContohDev()`.
- Build **release** (tanpa `dev-seed`) langsung membuka layar pendaftaran jika `ata_toko.db` belum terdaftar.

### Pemulihan mati mendadak (3 titik)
1. **Mati sebelum `POST /v1/devices/enroll` terkirim (atau saat layar konfirmasi server):** kode belum terpakai. Saat dibuka lagi, pengguna mengulang dengan QR/teks yang sama (selama belum kedaluwarsa 15 menit).
2. **Mati sesudah seed + penanda `"mendaftar"` disimpan, sebelum identitas tersimpan di `ata_toko.db`:** saat dibuka lagi, periksa dulu apakah `ata_toko.db` sudah memiliki `device_state` (`device_registered == true`):
   - Bila **belum ada**, tampilkan pemberitahuan bahwa pendaftaran sebelumnya terputus dan **minta kode daftar baru** dari admin (kode lama sekali pakai, tidak dipakai ulang; perangkat yatim di server dicabut nanti lewat alat admin `BUG-0003` / `5.1`).
   - Bila **sudah ada** (aplikasi mati tepat di antara commit `ata_toko.db` dan update `status_daftar`), perlakukan sebagai **sudah terdaftar**, ubah `status_daftar = "terdaftar"`, lalu lanjut ke tahap 3.
3. **Mati sesudah `device_state` tersimpan, sebelum unduhan awal selesai (`initial_sync_done == 0`):** jangan minta kode daftar baru. Langsung pasang `KlienSinkronHttps`, tampilkan layar **"Menyiapkan data toko..."**, dan lanjutkan unduhan dari `sync_cursor` terakhir sampai `has_more == false`.

### Kegagalan `POST /v1/devices/enroll` saat aplikasi tetap hidup
Sebelum mengirim HTTP, aplikasi sudah menulis `ata_device_seed.bin` dan `status_daftar = "mendaftar"`. Aturan konservatifnya: **bila tidak ada kepastian bahwa server belum memakai kode daftar, QR lama tidak boleh dipakai ulang.**

| Kasus kegagalan | Nasib `status_daftar` | Nasib `seed` (`ata_device_seed.bin`) | Boleh coba lagi QR yang sama? | Rencana tes (unit test JVM) |
|---|---|---|---|---|
| **Timeout** (`SocketTimeoutException`) — *server mungkin sudah memakai kodenya* | Tetap **`"mendaftar"`** | Dipertahankan (tidak ditimpa diam-diam) | **Tidak.** Minta kode daftar baru dari admin. | Mock server tidur > `readTimeout` → cek status tetap `"mendaftar"`, seed tidak dihapus, UI meminta kode baru (tidak auto-retry). |
| **`5xx`** (`500`/`502`/`503`/`504`) — *server bisa saja sudah commit sebelum gagal membalas* | Tetap **`"mendaftar"`** | Dipertahankan | **Tidak.** Minta kode daftar baru (aman terhadap konsumsi parsial). | Mock `503` → cek status tetap `"mendaftar"`, seed tidak dihapus, tidak auto-retry. |
| **`400`** (`INVALID_ENROLLMENT_REQUEST`) | Kembali ke **`"belum"`** (server menolak sebelum konsumsi kode) | Dipertahankan / boleh dipakai ulang saat mencoba lagi | **Ya**, hanya setelah data/input QR diperbaiki. | Mock `400 {"error":"INVALID_ENROLLMENT_REQUEST"}` → cek status kembali `"belum"`, tidak mengunci pengguna. |
| **`403`** (`INVALID_PROOF_SIGNATURE` / `FORBIDDEN`) | Kembali ke **`"belum"`** (server menolak sebelum konsumsi kode) | Dipertahankan (cek logika tanda tangan; jangan buang kode bila belum dipakai) | **Ya**, bila masalah bukti tanda tangan / konfigurasi sudah diperbaiki (atau buat kode baru bila admin mencurigai penyalahgunaan). | Mock `403 {"error":"INVALID_PROOF_SIGNATURE"}` dan `FORBIDDEN` → cek pemetaan error jelas & status `"belum"`. |
| **`404`** (`ENROLLMENT_CODE_NOT_FOUND`) | Kembali ke **`"belum"`** | Dipertahankan (belum terdaftar di server) | **Tidak.** Kode tidak ditemukan/salah tenant; minta QR baru. | Mock `404 {"error":"ENROLLMENT_CODE_NOT_FOUND"}` → cek pesan kode tidak ditemukan & status `"belum"`. |
| **`409`** (`ENROLLMENT_CODE_ALREADY_USED`) | Kembali ke **`"belum"`** | Dipertahankan (belum dipakai oleh HP ini bila bukan balasan ganda) | **Tidak.** Kode sudah dipakai; minta kode baru. | Mock `409 {"error":"ENROLLMENT_CODE_ALREADY_USED"}` → cek error bertipe khusus kode sudah dipakai. |
| **`409`** (`DEVICE_CONFLICT`) | Kembali ke **`"belum"`** | Dipertahankan (tunggu pemeriksaan admin bila konflik `public_key`) | **Tidak.** Minta admin memeriksa `device_code`/`public_key` dan terbitkan kode baru. | Mock `409 {"error":"DEVICE_CONFLICT","detail":"..."}` → cek error bertipe khusus konflik perangkat (bukan kode sudah dipakai). |
| **`410`** (`ENROLLMENT_CODE_EXPIRED` / `ENROLLMENT_CODE_REVOKED`) | Kembali ke **`"belum"`** | Dipertahankan | **Tidak.** Kode kedaluwarsa/dicabut; minta QR baru. | Mock `410` untuk kedua kode → cek pesan sesuai & status `"belum"`. |
| **Balasan rusak** (JSON rusak, `error` tak dikenal, status HTTP asing, atau `201` field kurang) — *server mungkin sudah memakai kodenya* | Tetap **`"mendaftar"`** | Dipertahankan | **Tidak.** Minta kode daftar baru dari admin. | Mock `201 {rusak`, `201` tanpa `store_code`, dan `409 {rusak` → cek `BalasanRusak`, status tetap `"mendaftar"`, tidak crash. |

*(Catatan: bila pengguna kemudian sengaja menekan **"Mulai daftar ulang dengan kode baru"**, barulah `ata_device_seed.bin` diganti dengan seed baru sebelum mengirim `POST /v1/devices/enroll` yang baru.)*

## 9. Layar "Menyiapkan data toko..." (progres sesuai `RFC-0014`)

- Tampil selama perangkat sudah terdaftar (`device_registered == true`) tetapi `initial_sync_done == false`.
- Mengikuti `RFC-0014` bagian 2: menampilkan **progres halaman/jumlah perubahan** yang sedang/sudah diterima dari unduhan otomatis serta **pemberitahuan bahwa aplikasi akan mencoba lagi otomatis** bila jaringan putus atau gagal.
- **Field baru di `SyncView` dan `FfiSyncView` (dikerjakan di PR-1 / `4.2b.5a`):**
  - `downlink_pages_done: u64` — jumlah halaman paket unduhan yang berhasil diterapkan pada sesi berjalan.
  - `downlink_changes_done: u64` — jumlah perubahan data yang berhasil diterapkan pada sesi berjalan.
  - Diperbarui setiap kali satu halaman unduhan berhasil diterapkan oleh pekerja unduh latar, lalu dikirim lewat `subscribe`.
- **Apakah perlu disimpan di database?**
  - **Tidak perlu untuk MVP (disimpan di memori `DalamMesin`, tanpa migrasi DB baru).**
  - *Alasan:* angka halaman dan jumlah perubahan ini hanya dipakai untuk tampilan progres sementara di layar **"Menyiapkan data toko..."**. Posisi unduhan yang **sebenarnya** sudah tersimpan permanen di `device_state.sync_cursor` dan `initial_sync_done` (migrasi `0007`). Jika aplikasi mati di tengah unduhan awal lalu dibuka lagi, unduhan tetap dilanjutkan dari `sync_cursor` terakhir tanpa ada data yang hilang atau ganda, dan angka progres cukup mulai menghitung lagi untuk gelombang lanjutan tersebut.
  - *Bila kelak ingin angka kumulatif tetap utuh melewati restart aplikasi:* wajib ditambahkan lewat **migrasi lokal baru** (misalnya `0008_...sql`), tidak boleh mengedit migrasi `0007`.
- **Tanpa tombol "Unduh" atau "Coba lagi" manual.**
- Selama layar ini aktif, `ata-core` tetap menolak `Login`, `OpenSession`, `AddItem`, dan `PayCash` dengan `UiErrorCode::DeviceNotReady`.
- Begitu halaman terakhir diterima dengan `has_more == false` dan `initial_sync_done` menjadi `1`, layar otomatis berpindah ke **Masuk**.

## 10. Jangan melanjutkan unduhan bila aplikasi sudah di latar saat baru dipasang

- `PengendaliSiklusSinkron.saatKlienSiapDiDepan()` (`PengendaliSiklusSinkron.kt:57`) sudah memeriksa `if (!aplikasiAktif || !klienTerpasang) return`.
- Di `KasirViewModel.pasangKlienSinkron()` (`KasirViewModel.kt:162–175`), tambahkan guard eksplisit: bila `!pengendali.aplikasiAktif` saat pemasangan klien selesai di `executorSinkron`, panggil `instance.jedaUnduh()` agar pekerja unduh dipastikan tetap dijeda sampai `MainActivity.onStart()` berikutnya.

## 11. Pemecahan menjadi 4 PR kecil & aturan kerja wajib

Pada **setiap PR**, mengikuti `.agents/rules/kontrak-kerja.md`:
- **Tes ditulis terlebih dahulu dan ditunjukkan gagal** sebelum menulis kode produksi.
- Semua pemeriksaan dijalankan lewat **`./gate.sh penuh`** di CI GitHub (laptop pemilik sedang rusak).
- Sebelum tugas `4.2b.5` dinyatakan selesai secara keseluruhan, wajib dilakukan **tes dan penilaian adversarial** pada 6 area (keamanan, kondisi balap/paralel, masukan rusak/ekstrem, isolasi tenant, batas memori/beban, dan hal yang belum teruji), serta dicatat temuan yang ditunda di `docs/BUG.md`.

Urutan 4 PR kecil:
1. **PR-1 (`4.2b.5a` — Core & FFI prasyarat):** tutup `BUG-0039` (`tenant_id: &[u8; 16]` tanpa crate `uuid` baru di `ata-core`), `BUG-0042` (`AlreadyRegistered`), `BUG-0045` sisi Rust (`zeroize = "=1.9.2"` dari `Cargo.lock`), serta tambahkan progres unduhan (`downlink_pages_done` dan `downlink_changes_done`) di `SyncView` dan `FfiSyncView` (di memori `DalamMesin`, tanpa migrasi DB baru) **beserta tesnya**.
2. **PR-2 (`4.2b.5b` — Server CLI QR):** tambah `qrcode = "=0.15.0"` (`default-features = false`) di `crates/ata-server/Cargo.toml`, validasi `--server-url https://...` (opsional; tanpa flag tampilkan peringatan QR tidak dibuat), cetak QR Unicode terminal + 1 baris teks JSON cadangan.
3. **PR-3 (`4.2b.5c` — Android logika & penyimpanan):** parser QR/teks `1A`, klien `POST /v1/devices/enroll` (termasuk pembedaan `409 ENROLLMENT_CODE_ALREADY_USED` vs `DEVICE_CONFLICT` dan seluruh baris tabel kegagalan bagian 8), pemisahan `ata.db` vs `ata_toko.db`, `ata_device_seed.bin` (Android Keystore + `fill(0)`), pemulihan `"mendaftar"`, guard latar, serta unit test JVM lengkap.
4. **PR-4 (`4.2b.5d` — Android layar UI & pemindai QR):** pilihan awal debug, layar pendaftaran (**Pindai QR** + **Tempel teks**), layar/dialog konfirmasi nama server sebelum `enroll`, layar pemulihan `"mendaftar"`, dan layar **"Menyiapkan data toko..."** (dengan progres sesuai `RFC-0014`, tanpa tombol unduh manual).

## 12. Belum diuji & Risiko

### Belum diuji
- Pemindaian QR asli dari layar terminal laptop ke kamera HP fisik (terutama kontras layar gelap vs terang dan fokus kamera di perangkat termurah).
- Enkripsi dan dekripsi Android Keystore asli pada `ata_toko_db_key.bin` dan `ata_device_seed.bin`.
- Alur pendaftaran *end-to-end* HP → server HTTPS asli → unduhan awal penuh → login → jual → kirim antrean → verifikasi saldo di PostgreSQL (baru bisa diuji setelah server HTTPS tersedia di tugas `5.5`).
- Uji mati paksa nyata (*force close* / cabut daya) tepat di tengah `POST /v1/devices/enroll` dan di tengah unduhan awal.
- Efek *garbage collector* JVM/ART terhadap sisa salinan byte seed di RAM sebelum `fill(0)`.

### Risiko
- **QR palsu / salah server (Sedang):** dimitigasi dengan kewajiban `https://` (`2A`) serta layar konfirmasi nama server sebelum mengirim `POST /v1/devices/enroll`.
- **Ketidaksesuaian kode `409` atau balasan server rusak (Sedang):** dimitigasi dengan parser ketat dan pemisahan eksplisit `ENROLLMENT_CODE_ALREADY_USED` vs `DEVICE_CONFLICT` beserta tes unit JVM.
- **Perangkat yatim di server bila HP mati saat `"mendaftar"` (Rendah–Sedang):** kode sekali pakai tidak dipakai ulang; pembersihan perangkat yatim menunggu alat admin pencabutan (`BUG-0003` / `5.1`).
- **Kehilangan kunci DB jika file kunci terpisah rusak/hilang (Sedang):** dimitigasi dengan penulisan atomik `.tmp` + `fsync` + `rename` dan perilaku *fail-closed* (`ata.db` lama tidak pernah dihapus atau ditimpa).
- **Dependensi baru `qrcode = "=0.15.0"` (Rendah):** dikunci versinya, `default-features = false`, lisensi `MIT OR Apache-2.0`, wajib lulus `cargo deny check` di CI.
