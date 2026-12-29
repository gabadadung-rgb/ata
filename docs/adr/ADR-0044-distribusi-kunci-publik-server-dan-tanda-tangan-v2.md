# ADR-0044: Distribusi Kunci Publik Enkripsi Server (`ServerEncKeyChange`), Tanda Tangan v2, *Trust Anchor* TLS, dan Penyimpanan File Kunci `0600`

- **Tanggal:** 2026-12-29
- **Status:** Usulan (menunggu tinjauan PR draf pemilik atas rincian teknis; lima keputusan pokok sudah ditetapkan pemilik pada 2026-12-29)
- **Disetujui oleh:** Pemilik proyek (5 keputusan pokok, 2026-12-29)
- **Acuan:** `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md`, `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md`, `docs/adr/ADR-0042-enkripsi-antrean-offline-aws-lc-rs.md`, `docs/adr/ADR-0043-kunci-format-v2-pembulatan-device-seq-dan-migrasi.md`, `server/migrations/0014_kunci_enkripsi_dan_antibocor.sql`

## Konteks

Untuk menyelesaikan pengiriman kunci publik enkripsi server ke HP (`ServerEncKeyChange` pada `4P.2`), terdapat lima hal yang belum dirinci di `RFC-0021`/`RFC-0022`:
1. Apakah `ServerEncKeyChange` membawa field `status`.
2. Bagaimana HP memperoleh kunci verifikasi publik Ed25519 (*trust anchor*) yang dipercaya.
3. Bagaimana server menyimpan dan memuat kunci privat `X25519`/`ML-KEM-768` dan *seed* Ed25519.
4. Apa yang terjadi pada HP versi lama saat ada baris `entity_type = 'server_enc_key'` di `sync_change_log` (terbukti di `crates/ata-core/src/sinkron_turun.rs:562-565` dan `1668-1671`, HP lama akan gagal dengan `PaketTidakKonsisten("entity perubahan kosong")` dan macet).
5. Apakah migrasi server `0015` (pelacakan status unduh kunci per perangkat untuk `jumlah_hp_belum_rotasi`) dibuat sekarang atau ditunda.

## Keputusan

1. **Bentuk `ServerEncKeyChange` (tanpa field `status`):**
   - Field proto hanya `enc_key_id`, `alg_suite`, `x25519_pub`, `mlkem768_pub`, dan `signature_ed25519`.
   - Perubahan siklus hidup kunci memakai `DownlinkChange.operation`: `CHANGE_OP_UPSERT` (pasang kunci aktif) dan `CHANGE_OP_DELETE` (kunci tidak boleh dipakai untuk enkripsi baru).
2. **Tanda tangan Ed25519 v2 (`ata.server_enc_key.v2`):**
   - Menggantikan format v1 (`ata.server_enc_key.v1`) dengan ikut mengikat **`tenant_id`** (16 byte) dan **`alg_suite`** (4 byte little-endian), di samping `enc_key_id`, `x25519_pub`, panjang `mlkem768_pub`, dan `mlkem768_pub`.
   - Mencegah pemakaian ulang atau pemalsuan kunci lintas tenant maupun lintas algoritma.
3. ***Trust anchor* Ed25519 di HP (Pilihan 2B — hanya lewat TLS, tidak boleh ditimpa downlink):**
   - HP baru menerima kunci verifikasi Ed25519 (32 byte) hanya melalui TLS pada balasan `POST /v1/devices/enroll` dan menyimpannya terpisah di tabel lokal `server_enc_verify_key`.
   - `DownlinkPacket` / `ServerEncKeyChange` **tidak boleh menimpa** `server_enc_verify_key`.
   - **Urutan wajib HP yang sudah terdaftar:** HP harus mengambil `server_enc_verify_key` **terlebih dahulu sebelum** memanggil `GET /v1/sync/downlink`. Jika HP **belum punya *trust anchor*** dan gagal mengambilnya, **SELURUH downlink menunggu dan `sync_cursor` tidak maju** (diulang dengan backoff; **jangan melewati `ServerEncKeyChange`**; enkripsi data sensitif baru ditahan), **tetapi penjualan dan kirim penjualan (uplink `POST /v1/commands`) wajib tetap berjalan normal**. Jika nilai server berbeda dari yang sudah tersimpan, HP menolak dan memberi peringatan pemilik.
   - **Tes wajib tambahan:** saat `server_enc_verify_key` kosong dan pengambilan *trust anchor* gagal, pastikan seluruh downlink menunggu, `sync_cursor` tidak maju, `ServerEncKeyChange` tidak dilewati, dan penjualan/uplink `POST /v1/commands` tetap berjalan.
   - **Catatan jujur (`BUG-0002`, `BUG-0011`, `BUG-0026`):** autentikasi perangkat (mTLS / tanda tangan Ed25519 per permintaan) **belum terpasang** di server saat ini. TLS-only cukup melindungi kunci publik dari penyadap/pengubah jaringan selama sertifikat valid, tetapi belum membuktikan identitas pemanggil; `tenant_id` sementara dibaca dari query parameter bersama pengecekan `device_id` (dan wajib diturunkan dari identitas perangkat terautentikasi setelah tugas autentikasi perangkat selesai sebelum `5.5`).
4. **Penyimpanan kunci privat server (Pilihan 3A — file `0600` + env var):**
   - Kunci privat `X25519`/`ML-KEM-768` (aktif & pensiun) serta *seed* Ed25519 disimpan di berkas terpisah di luar repo git dan di luar database PostgreSQL dengan izin **`0600`**.
   - Path diberikan lewat env var (`ATA_SERVER_ENC_KEYS_FILE` dan `ATA_SERVER_ED25519_SEED_FILE`). Server wajib menolak start bila izin berkas lebih longgar dari `0600` di Linux.
   - Cadangan wajib terenkripsi (terpisah dari dump database) disertai *checksum* SHA-256, mencakup seluruh kunci pensiun sampai `purged`. Pemulihan wajib memverifikasi kecocokan kunci publik terhadap `server_encryption_key` dan tanda tangan v2 sebelum trafik dibuka; bila berkas hilang permanen, *ciphertext* lama tidak bisa didekripsi dan tidak boleh ditebak `Rp 0`.
5. **Kompatibilitas HP lama (Pilihan 2 — `409 UPDATE_REQUIRED`, uplink tidak terblokir):**
   - HP baru menandai dukungan dengan mengirim query parameter `max_entity_tag=16` pada `GET /v1/sync/downlink`.
   - Server membalas `409 Conflict` (`{"code": "UPDATE_REQUIRED"}`) **khusus pada `/v1/sync/downlink` hanya jika** (`max_entity_tag` tidak ada atau `< 16`) **DAN** tenant sudah memiliki baris `server_enc_key` di `sync_change_log`. HP baru dengan `max_entity_tag >= 16` **tidak pernah** ditolak oleh aturan ini.
   - **Jalur kirim penjualan (`POST /v1/commands` / uplink) WAJIB tetap berjalan normal** dan tidak boleh ikut terblokir (terbukti di kode saat ini: `ata-sync-worker` dan `ata-downlink-worker` di `crates/ata-core/src/ui/mod.rs:231-250` memakai thread dan koordinator terpisah, serta `UPDATE_REQUIRED` di `pekerja_unduh.rs:256-258` hanya mengisi status error unduhan).
6. **Penundaan migrasi server `0015`:**
   - Migrasi `0015` (pelacakan status unduh kunci per perangkat untuk menghitung `jumlah_hp_belum_rotasi` otomatis) ditunda. Migrasi `0001`–`0014` server dan `0001`–`0008` lokal tidak diubah.
   - Selama `0015` belum dibuat, `hapus_kunci_pensiun_aman` tetap dilarang disambungkan ke endpoint mana pun.

## Alasan

- Menghindari field `status` yang duplikat dengan `DownlinkChange.operation` menjaga format proto minimal.
- Mengikat `tenant_id` dan `alg_suite` di tanda tangan v2 menutup celah replay/substitusi lintas tenant dan lintas algoritma.
- Memisahkan *trust anchor* (`server_enc_verify_key`) dari jalur downlink memastikan downlink yang disusupi tidak dapat mengganti kunci penanda tangan.
- Memilih `409 UPDATE_REQUIRED` khusus di downlink mencegah HP lama macet akibat tag proto `16` tanpa menghentikan kasir berjualan maupun mengirim antrean penjualan.

## Akibat

- Implementasi kode (`unduh.proto`, `ata-core` migrasi lokal `0009` + tanda tangan v2, `ata-server` muat file `0600` + `UPDATE_REQUIRED` + `ServerEncKeyChange`, serta `ata-ffi`/Android) baru dimulai setelah PR draf dokumen ini disetujui pemilik.
- Kode `4P.2` tahap 1 yang sudah ada di `ata-core` (`KunciPublikServerBertanda` v1) akan diperbarui ke v2 pada tahap implementasi berikutnya.
