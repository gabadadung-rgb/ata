# RFC-0007: API Rust HTTPS Penerima Perintah Server (`ata-server`)

- **Tanggal:** 2026-12-26
- **Status:** Disetujui (lihat `docs/adr/ADR-0016-api-terima-perintah-server.md`)
- **Terkait:** `docs/ROADMAP.md` tugas `3.2`, `docs/Rancangan_Ata_revisi.md` bagian 6, 10, 10.1–10.3, 13.1, 17.1–17.2, `docs/Rancangan_Ata_teknis.md` bagian 2.1–2.4, `docs/adr/ADR-0014-postgresql-19-dan-skema-server.md`, `docs/adr/ADR-0015-perketat-gate-ci.md`

## Masalah
Tugas `3.2` meminta API Rust HTTPS yang menerima perintah dari perangkat kasir sesuai `revisi 10.2` dan `teknis 2.4`, dengan syarat:
1. Kirim ganda tercatat sekali (`DUPLICATE`).
2. Nomor urut melompat dibalas `GAP`.
3. Hash salah atau rantai putus ditahan di `quarantined_command` (`HASH_MISMATCH`).
4. Koneksi aplikasi wajib memakai peran `ata_app` (bukan superuser/pemilik tabel) dan menjalankan `SET LOCAL app.tenant_id` di awal setiap transaksi (Pilihan A, *fail-closed*).
5. Tidak mengubah file migrasi lama (`server/migrations/0001–0003`).

Beberapa detail belum ditetapkan di rancangan:
- Format bungkus HTTP untuk `POST /v1/commands`.
- Nilai `durable_seq` sebelum backup pusat aktif (tugas `5.5`).
- Cara menentukan `tenant_id` sebelum pendaftaran perangkat/mTLS (tugas `3.3`).
- Cakupan jenis perintah pada tugas `3.2`.
- Daftar crate Rust baru beserta versinya.

## Pilihan
1. **Format bungkus HTTP:**
   - **A:** JSON (`Content-Type: application/json`) dengan field byte di-encode hex (`header`, `body`, `prev_hash`, `hash`).
   - **B:** Protobuf biner dengan pesan wrapper baru.
2. **Nilai `durable_seq` sebelum backup pusat aktif:**
   - **A:** Selalu kembalikan `0` sampai backup/replikasi pusat aktif dan teruji di tugas `5.5`.
   - **B:** Samakan dengan `last_seq` (berisiko melanggar `NoLoss` bila server dipulihkan dari backup).
3. **Identitas tenant sementara sebelum tugas `3.3`:**
   - **A:** Baca `tenant_id` dari `CommandHeader` Protobuf, jalankan `SET LOCAL app.tenant_id`, lalu cocokkan dengan baris `device` berstatus `active`.
   - **B:** Wajibkan header HTTP `X-Tenant-Id` tambahan.
4. **Cakupan jenis perintah:**
   - **A:** Dukung ke-5 perintah MVP (`SESSION_OPEN`, `SALE_COMPLETE`, `CASH_MOVE`, `SESSION_CLOSE`, `CHECKPOINT`). Untuk `cash_movement.category` yang belum punya kolom di migrasi `0001`, simpan nama kategori di awal `reason` dan di JSON `outbox`.
   - **B:** Hanya `SALE_COMPLETE` saja (mengharuskan fixture manual `cash_session` di setiap tes).

## Untung Rugi
- **Pilihan A pada semua poin** menjaga keamanan data (`durable_seq = 0` mencegah penghapusan antrean kasir terlalu dini), mudah diuji dan di-debug, memakai ulang `ata-core` tanpa duplikasi aturan, tidak mengubah migrasi lama, dan mendukung alur lengkap satu sesi kasir.
- Kekurangan: autentikasi mTLS/kunci perangkat belum aktif sampai tugas `3.3` dan `5.5`, dan format JSON sedikit lebih besar dari Protobuf biner murni.

## Saran
Gunakan **Pilihan A** untuk seluruh poin dan tambahkan crate `tokio`, `axum`, `axum-server` (fitur `tls-rustls`), `rustls`, `tokio-postgres`, `deadpool-postgres`, `uuid`, serta dev-dependency `reqwest` dan `rcgen` dengan versi terkunci (`=`).
