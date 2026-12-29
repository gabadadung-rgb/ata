# Rencana `PR-3b` & Runbook: Alat Operator Kunci Enkripsi Server, Cadangan, dan Pemulihan (`4P.2`)

- **Status:** Draf rencana (belum ada kode CLI `ata-kunci`)
- **Acuan:** `docs/rfc/RFC-0021-spek-wire-format-dan-migrasi-sembako.md`, `docs/rfc/RFC-0022-spek-sesi-pemilik-dan-enkripsi-offline.md`, `docs/adr/ADR-0044-distribusi-kunci-publik-server-dan-tanda-tangan-v2.md`, `crates/ata-server/src/kunci_file.rs`, `crates/ata-server/src/kunci_enkripsi.rs`

## 1. Rancangan Perintah CLI `ata-kunci` (Belum Ditulis)

Semua perintah menulis berkas baru dengan izin ketat **`0600`** (`O_CREAT | O_EXCL` / tolak jika berkas tujuan sudah ada) agar **tidak pernah menimpa berkas kunci yang sudah ada**. Saat memperbarui daftar kunci privat, alat:
1. Memegang **kunci file eksklusif** (mis. `<keys-file>.lock` via `flock(LOCK_EX)`) dari **sebelum membaca berkas kunci** sampai **transaksi PostgreSQL selesai (commit/rollback)**.
2. Menulis ke berkas sementara baru di direktori yang sama (`<path>.tmp.<uuid>` izin `0600`), melakukan **`fsync` berkas sementara**.
3. Membuat salinan cadangan bertanggal (`<path>.bak.<timestamp>` izin `0600`) **tanpa menghapus kunci pensiun**.
4. Mengganti berkas secara atomik (`rename`), lalu melakukan **`fsync` pada direktori induk** agar perubahan metadata *rename* dijamin tersimpan ke disk.
5. **Tes wajib saat kode CLI ditulis:** uji **dua proses `rotasi` berjalan bersamaan** (kunci eksklusif mencegah saling timpa/kehilangan kunci pensiun dan hanya satu yang boleh maju berurutan).

| Subperintah | Tugas | Pengaman wajib |
|---|---|---|
| `ata-kunci buat-seed --out <path>` | Membuat *seed* Ed25519 baru (32 byte acak dari CSPRNG `aws-lc-rs`) untuk penandatanganan kunci publik v2. | Tolak jika `<path>` sudah ada. Izin `0600`. Cetak **hanya** `verify_key_ed25519_hex` (kunci publik), **tidak pernah** mencetak *seed*. |
| `ata-kunci buat-kunci --out <path>` | Membuat pasangan kunci privat `X25519`/`ML-KEM-768` pertama dengan `enc_key_id` UUIDv7 baru. | Tolak jika `<path>` sudah ada. Izin `0600`. Cetak hanya `enc_key_id`, `x25519_pub_hex`, dan ukuran `mlkem768_pub`. |
| `ata-kunci pasang --tenant-id <uuid> --alg-suite <1|2> --keys-file <path> --seed-file <path> --key-id <uuid> [--expected-verify-key <hex>]` | Menandatangani kunci publik v2 (`ata.server_enc_key.v2`), lalu memanggil `simpan_dan_siarkan_kunci_aktif_tx` (simpan ke `server_encryption_key` + `upsert` di `sync_change_log` dalam 1 transaksi). | Wajib pegang **kunci file eksklusif** dari sebelum baca berkas sampai transaksi DB selesai, cek izin `0600`, cek kecocokan *seed* terhadap *trust anchor* (`--expected-verify-key` **WAJIB** bila belum ada baris kunci di DB), dan pratinjau wajib sebelum `--ya`. |
| `ata-kunci rotasi --tenant-id <uuid> --alg-suite <1|2> --keys-file <path> --seed-file <path> --kunci-lama-id <uuid> [--expected-verify-key <hex>]` | Membuat kunci baru, **menyimpannya bersama seluruh kunci lama (kunci pensiun tetap disimpan)**, menandatangani v2, lalu memanggil `ganti_kunci_aktif_tx` (`delete` kunci lama **sebelum** `upsert` kunci baru dalam 1 transaksi). | Wajib pegang **kunci file eksklusif** dari sebelum baca berkas sampai transaksi DB selesai. Tulis temp + `fsync` + `rename` + **`fsync` direktori**. Tolak jika ada kunci yang hilang dari daftar baru. Wajib pratinjau sebelum `--ya`. |
| `ata-kunci cek --keys-file <path> --seed-file <path> [--tenant-id <uuid>]` | Memeriksa izin `0600`, integritas berkas, menurunkan `verify_key_ed25519_hex`, dan (bila `--tenant-id` diisi) memverifikasi tanda tangan v2 baris `active`/`retired` di PostgreSQL. | Hanya membaca; **tidak pernah** mengubah berkas/DB maupun mencetak byte rahasia. |

## 2. Mencegah *Seed* Ed25519 Salah Dipakai Menandatangani

Masalah: bila operator tanpa sengaja menunjuk berkas *seed* yang salah, HP yang sudah memegang *trust anchor* lama akan **menolak** kunci publik baru sehingga enkripsi terhenti.

Pengaman yang dirancang (wajib di `pasang` dan `rotasi`):
1. **Cocokkan dengan baris DB yang sudah ada (sumber kebenaran saat ini):** sebelum menandatangani kunci baru, CLI membaca baris `active` / `retired` terakhir untuk `tenant_id` di `server_encryption_key`, lalu **memverifikasi ulang tanda tangan v2 baris tersebut** menggunakan kunci publik yang diturunkan dari `--seed-file`. Jika gagal cocok → **berhenti dan tolak**.
2. **`--expected-verify-key <hex>`:** **WAJIB diisi bila belum ada baris kunci untuk `tenant_id` di database** (mis. pemasangan pertama kali), dan tetap dianjurkan sesudah *restore*. Nilai diambil dari catatan aman pemilik saat `buat-seed`. Jika tidak diisi saat DB kosong, atau jika nilainya berbeda dari kunci publik hasil penurunan `--seed-file` → **berhenti dan tolak**.
3. **Verifikasi langsung kunci baru sebelum commit:** setelah menandatangani kunci baru dengan *seed*, CLI wajib memverifikasi ulang hasil tanda tangannya memakai `KunciPublikServerBertanda::verifikasi` (`verify_strict`).

## 3. Penanganan Gagal di Tengah Jalan

| Skenario gagal | Keadaan setelah gagal | Tindakan pemulihan |
|---|---|---|
| **A. File kunci baru sudah tertulis, transaksi DB gagal / di-*rollback*** | Kunci baru ada di file (bersama seluruh kunci lama & pensiun), tetapi DB masih aktif pada kunci lama. Server dan HP tetap aman karena kunci lama tidak hilang. | Periksa penyebab error DB. Operator bisa (1) menjalankan ulang `rotasi` memakai `--use-existing-key-id <id_baru>` (tanpa membuat kunci baru lagi), atau (2) membiarkannya — kunci yang tidak pernah dipakai di DB tidak membahayakan data. |
| **B. Transaksi DB sudah commit, tetapi penggantian file gagal** | **Keadaan berbahaya** bila kunci baru sampai dipakai HP sebelum file privatnya tersimpan di disk. | **Urutan wajib `rotasi`:** **tulis, `fsync` file, `rename`, dan `fsync` direktori TERLEBIH DAHULU** (bersama seluruh kunci lama, di dalam kunci file eksklusif), **baru buka & commit transaksi DB**. Dengan urutan ini, skenario B secara normal tidak bisa terjadi. Jika listrik mati tepat setelah file & direktori ter-`fsync` dan sebelum DB commit, sistem jatuh ke skenario A yang aman. |
| **C. Gagal sebelum kedua langkah selesai** | File lama utuh, DB lama utuh. | Perbaiki penyebab (izin file / koneksi DB) lalu ulangi. |

## 4. Apakah Server Perlu *Restart* Setelah Rotasi?

- **Ya, pada rancangan saat ini (`PR-3` / `PR-3b`), server WAJIB di-*restart* (atau diberi sinyal *reload* terencana di tugas terpisah nanti) setelah `rotasi`**, karena:
  - `main.rs` saat ini memuat `ATA_SERVER_ENC_KEYS_FILE` dan `ATA_SERVER_ED25519_SEED_FILE` **sekali saat startup**.
  - `verify_key_ed25519` (*trust anchor*) tidak berubah selama hanya kunci enkripsi `X25519`/`ML-KEM-768` yang dirotasi, tetapi saat fitur dekripsi data server diaktifkan nanti, proses server wajib memuat kunci privat baru dari berkas agar bisa mendekripsi amplop baru.
- **Catatan wajib untuk fase `4E` (penerimaan barang / koreksi harga beli terenkripsi):** karena kunci baru ditulis ke `sync_change_log` saat `rotasi`, HP dapat mengunduh kunci baru dan mengirim data berkunci baru **sebelum server sempat di-*restart***. Karena itu pada `4E`, **data berkunci dengan `enc_key_id` yang belum dikenal proses server yang sedang berjalan WAJIB ditahan (antrean tunggu / retry sesudah *restart*), bukan ditolak atau dibuang.**
- Selama server belum mendekripsi data dengan kunci privat (`ROADMAP.md` sisa `4P.2` butir 4), *restart* tidak memutus transaksi kasir. Saat dekripsi sudah diaktifkan nanti, *restart* terjadwal wajib dijalankan **segera setelah `rotasi` berhasil**.

## 5. Runbook Cadangan (*Backup*) dan Pemulihan (*Restore*)

### 5.1 Cadangan (*Backup*)
1. **Kapan wajib mencadangkan:** segera setelah `buat-seed`, `buat-kunci`, dan setiap kali `rotasi` selesai.
2. **Apa yang dicadangkan:**
   - Berkas `ATA_SERVER_ED25519_SEED_FILE` (32 byte).
   - Berkas `ATA_SERVER_ENC_KEYS_FILE` (memuat **seluruh** kunci aktif dan pensiun).
3. **Cara mencadangkan (terpisah dari dump PostgreSQL; satu variabel `TS`, aman walau kedua berkas berbeda folder):**
   ```bash
   umask 077
   TS="$(date -u +%Y%m%dT%H%M%SZ)"
   BACKUP_DIR="/var/backups/ata-kunci"
   mkdir -p "$BACKUP_DIR"
   ARSIP="${BACKUP_DIR}/ata-kunci-${TS}.tar.gpg"
   CHECKSUM="${BACKUP_DIR}/ata-kunci-${TS}.sha256"

   tar -cf - \
     -C "$(dirname "$ATA_SERVER_ENC_KEYS_FILE")" "$(basename "$ATA_SERVER_ENC_KEYS_FILE")" \
     -C "$(dirname "$ATA_SERVER_ED25519_SEED_FILE")" "$(basename "$ATA_SERVER_ED25519_SEED_FILE")" \
     | gpg --batch --yes --symmetric --cipher-algo AES256 \
         --passphrase-file "$ATA_BACKUP_PASSPHRASE_FILE" -o "$ARSIP"

   (cd "$BACKUP_DIR" && sha256sum "$(basename "$ARSIP")" > "$(basename "$CHECKSUM")")
   ```
   *(Catatan: `gpg` dipilih karena sudah tersedia bawaan di Ubuntu; bila `age` terpasang, bagian pipe `gpg` boleh diganti `age -r "$ATA_BACKUP_AGE_RECIPIENT" -o "${BACKUP_DIR}/ata-kunci-${TS}.tar.age"` dengan pola variabel `TS` dan `tar -C ... -C ...` yang sama.)*
   - **Jangan** menyimpan arsip kunci di dalam folder backup database PostgreSQL yang sama dan **jangan** memasukkannya ke repo git.
   - Simpan arsip terenkripsi + `.sha256` di **dua lokasi aman terpisah** milik pemilik. Berkas passphrase/kunci dekripsi pemulihan disimpan offline oleh pemilik.
   - Seluruh kunci **pensiun** tetap wajib ada di backup sampai benar-benar berstatus `purged`.

### 5.2 Pemulihan (*Restore*)
1. Verifikasi *checksum*:
   ```bash
   (cd "$BACKUP_DIR" && sha256sum -c "$(basename "$CHECKSUM")")
   ```
2. Dekripsi **hanya** di host server tujuan dengan `umask 077` ke lokasi baru (jangan menimpa berkas lama bila masih ada):
   ```bash
   umask 077
   RESTORE_DIR="/var/lib/ata/kunci-restore"
   mkdir -p "$RESTORE_DIR"
   gpg --batch --yes --decrypt --passphrase-file "$ATA_BACKUP_PASSPHRASE_FILE" "$ARSIP" \
     | tar -C "$RESTORE_DIR" -xf -
   chmod 0600 "$RESTORE_DIR"/*
   ```
3. Jalankan `ata-kunci cek` terhadap berkas hasil restore dan PostgreSQL (`active`/`retired`) untuk memastikan tanda tangan v2 dan seluruh `enc_key_id` cocok.
4. Arahkan `ATA_SERVER_ENC_KEYS_FILE` dan `ATA_SERVER_ED25519_SEED_FILE` ke berkas hasil restore, lalu *restart* `ata-server`.
5. **Jika berkas kunci hilang permanen (tanpa cadangan):** *ciphertext* `harga_beli`/`harga_setor` yang sudah memakai kunci itu **tidak dapat dipulihkan**. Server harus menerbitkan pasangan kunci baru, menandai catatan lama sebagai tidak terbaca untuk ditinjau/diinput ulang pemilik (`COST_CORRECT`), dan **tidak boleh** menebak modal `Rp 0`.

### 5.3 Latihan Pemulihan (Wajib sebelum pilot `5.5`)
1. Siapkan direktori sementara terisolasi di mesin uji (bukan produksi).
2. Buat *seed* dan pasangan kunci dummy, lakukan 1 kali rotasi (sehingga ada 1 kunci pensiun + 1 kunci aktif), dan buat arsip backup terenkripsi + `.sha256`.
3. Hapus direktori sementara dummy (hanya direktori uji itu saja), lalu pulihkan dari arsip backup mengikuti bag. 5.2.
4. Uji:
   - `ata-kunci cek` lulus dan cocok dengan `server_encryption_key` di database uji.
   - `ata-server` bisa start memakai berkas hasil restore, dan `GET /v1/devices/trust-anchor` mengembalikan `verify_key_ed25519_hex` yang sama persis.
   - Satu amplop yang dienkripsi memakai kunci **pensiun** masih bisa didekripsi sesudah pemulihan.
5. Catat tanggal latihan, hasil, dan kendala (jika ada) di log operasional pemilik.
