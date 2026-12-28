# ADR-0034: `epoch` Boleh Kosong Saat `cursor = 0` untuk Mencegah Kebuntuan HP Baru (`RFC-0017`)

- **Tanggal:** 2026-12-28
- **Status:** Diterima
- **Disetujui oleh:** Pemilik proyek (saat peninjauan rencana PR 3 `RFC-0017`)
- **Melengkapi / mengoreksi sebagian:** `docs/adr/ADR-0033-penanda-restore-epoch-dan-change-token.md` (poin 7 — `ADR-0033` tidak diubah)
- **Terkait:**
  - `docs/rfc/RFC-0017-penanda-restore-unduh-ulang.md` (bagian 5, 6, 7)
  - `docs/BUG.md` (`BUG-0057`)
  - `crates/ata-server/src/enroll.rs` (`BalasanDaftarPerangkat`)
  - `tla/UnduhRestore.tla`, `tla/UnduhRestore.cfg`, `tla/UnduhRestoreEpochWajib.cfg`, `tla/UnduhRestoreTanpaToken.cfg`

## Konteks

Pada `ADR-0033` poin 7 dan `RFC-0017` bagian 5 awal, ditetapkan bahwa `GET /v1/sync/downlink` mewajibkan query parameter `epoch` pada **semua** permintaan, termasuk saat `cursor = 0`.

Saat meninjau rencana PR 3, ditemukan kebuntuan (*deadlock* kemajuan):
- Balasan pendaftaran perangkat `POST /v1/devices/enroll` (`BalasanDaftarPerangkat` di `crates/ata-server/src/enroll.rs`) hanya mengembalikan `device_id`, `store_id`, `store_code`, `device_code`, dan `status`. **Tidak ada `restore_epoch`.**
- Nilai `restore_epoch` baru diketahui HP dari balasan paket unduh (`DownlinkPacket.restore_epoch`).
- Akibatnya, HP baru yang baru selesai didaftarkan (`cursor = 0`, belum punya `epoch`) akan selalu ditolak `409 UPDATE_REQUIRED` dan tidak pernah bisa menyelesaikan unduh pertamanya.
- Model `tla/UnduhRestore.tla` versi awal tidak menangkap masalah ini karena memulai dari `clientEpoch = 1` dan hanya memeriksa invarian keselamatan (*safety*), bukan kemajuan (*liveness*).

## Keputusan

Aturan `GET /v1/sync/downlink` dan perilaku HP dikoreksi sebagai berikut:

1. **`cursor = 0`, `epoch` tidak dikirim (kosong):**
   - **Diizinkan.** Server membalas `200 OK` dengan `DownlinkPacket.restore_epoch` berisi epoch aktif server (dan `last_change_token` bila ada baris yang dikembalikan).
   - `cursor_token` tidak diperlukan saat `cursor = 0` (jika tetap dikirim dengan format rusak -> `400 Bad Request`).
2. **`cursor = 0`, `epoch` dikirim tetapi tidak cocok dengan `server_epoch` (epoch lama saat unduh ulang):**
   - Server membalas HTTP **`409 Conflict`** dengan `{ "code": "RESYNC_REQUIRED", "server_epoch": "...", "detail": "..." }`.
   - Aturan ini seragam dengan `NeedResync` di `tla/UnduhRestore.tla`: jika HP memang mengirim `epoch`, server wajib memeriksanya agar unduh ulang yang terkena restore ganda tidak diam-diam melanjutkan halaman 1 dari epoch lama.
3. **`cursor > 0`:**
   - `epoch` **dan** `cursor_token` **wajib dikirim**. Jika salah satu hilang -> HTTP **`409 Conflict`** dengan `{ "code": "UPDATE_REQUIRED", "detail": "..." }`.
   - Jika format UUID rusak -> HTTP **`400 Bad Request`**.
   - Jika `epoch != server_epoch`, `cursor > last_seq`, atau `cursor_token != token_baris_server` -> HTTP **`409 Conflict`** dengan `{ "code": "RESYNC_REQUIRED", "server_epoch": "...", "detail": "..." }`.
4. **Perilaku HP (PR 4) saat `cursor > 0` tetapi belum menyimpan `epoch`:**
   - HP langsung memulai unduh ulang aman (staging) dari `cursor = 0` tanpa mengirim `epoch`, sehingga langsung belajar `server_epoch` dari server tanpa menunggu `409 UPDATE_REQUIRED`.
5. **Kunci JSON standar untuk balasan `409`:**
   - Memakai kunci **`"code"`** (`"UPDATE_REQUIRED"` / `"RESYNC_REQUIRED"`) sesuai `RFC-0017` bagian 5 (dan `"detail"`, ditambah `"server_epoch"` pada `RESYNC_REQUIRED`).

## Bukti Formal TLA+

Model `tla/UnduhRestore.tla` diperbaiki agar:
- HP baru mulai dari `clientEpoch = 0` (tidak tahu epoch server).
- Menambahkan `CONSTANT RequireEpochAtZero` dan properti kemajuan (*liveness*) `EventuallyInitialSync == <>initialSyncDone` dengan *fairness* jaringan (`WF_vars(NetReconnect)`, `SF_vars(ClientPullOrDetect)`, `SF_vars(StagingStep)`).
- **Uji negatif aturan lama** (`tla/UnduhRestoreEpochWajib.cfg`, `RequireEpochAtZero = TRUE`): TLC **menemukan kebuntuan** (`EXIT=13`, `Error: Temporal property EventuallyInitialSync was violated`).
- **Uji aturan baru** (`tla/UnduhRestore.cfg`, `RequireEpochAtZero = FALSE`, `CheckToken = TRUE`): TLC **lolos** (`EXIT=0`, 55.542 state unik, semua invarian keselamatan + `EventuallyInitialSync` terpenuhi).
- **Uji negatif tanpa token** (`tla/UnduhRestoreTanpaToken.cfg`, `CheckToken = FALSE`, `RequireEpochAtZero = FALSE`): TLC tetap **menemukan pelanggaran `NoSilentMiss`** (`EXIT=12`).

## Alasan

- Aman karena saat `cursor = 0`, HP tidak memiliki baris sebelumnya untuk dibandingkan dan selalu mengunduh katalog lengkap dari awal.
- Tetap menutup seluruh celah `BUG-0057` saat `cursor > 0` maupun saat `epoch` lama dikirim di tengah unduh ulang.
- Tidak perlu menambah kolom atau mengubah kontrak `POST /v1/devices/enroll`.

## Akibat

- CI menjalankan ketiga konfigurasi TLC (`UnduhRestore.cfg`, `UnduhRestoreTanpaToken.cfg`, dan `UnduhRestoreEpochWajib.cfg`).
- PR 3 `RFC-0017` wajib mengikuti aturan ini dan menyertakan tes "HP baru bisa menyelesaikan unduh pertama".
- PR 4 `RFC-0017` wajib menangani HP dengan `cursor > 0` dan `server_restore_epoch IS NULL` agar langsung mengunduh ulang dari `cursor = 0`.
