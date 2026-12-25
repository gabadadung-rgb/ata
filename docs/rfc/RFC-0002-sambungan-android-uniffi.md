# RFC-0002: Sambungan Android (Kotlin, Jetpack Compose) ke `ata-core` lewat UniFFI

- **Tanggal:** 2026-12-25
- **Status:** Diterima (A1–G1) — disetujui pemilik proyek
- **Terkait:** `docs/ROADMAP.md` (tugas `2.1`), `docs/Rancangan_Ata_revisi.md` (bagian 4.2, 17.1–17.2), `docs/Rancangan_Ata_teknis.md` (bagian 4), `ADR-0003`, `ADR-0007`, `ADR-0008`, `Cargo.toml`, `deny.toml`, `gate.sh`, `.github/workflows/ci.yml`
- **ADR hasil keputusan:** `docs/adr/ADR-0008-sambungan-android-uniffi.md`

## Masalah
Tugas `2.1` di `docs/ROADMAP.md` berbunyi:
> "Buat proyek Android (Kotlin, Compose) yang memanggil `ata-core` lewat UniFFI, tampilkan versinya. Cek: muncul di emulator atau HP."

Ada tiga hal teknis yang harus diputuskan sebelum menulis kode:
1. **`ata-core` melarang keras `unsafe`** (`#![forbid(unsafe_code)]` di `crates/ata-core/src/lib.rs` dan `[workspace.lints.rust]` di `Cargo.toml`). Kode sambungan UniFFI biasanya menghasilkan blok `unsafe` untuk berkomunikasi lewat batas bahasa (FFI), sehingga wajib dipisah di crate tersendiri (sesuai ROADMAP `0.3`).
2. **Penambahan library dan alat baru** (Rust, cross-compile Android, Gradle/Kotlin/Compose, JNA, Android SDK/NDK di CI) berdampak pada `Cargo.lock`, `deny.toml` (terutama lisensi `MPL-2.0` milik `uniffi` dan aturan `multiple-versions = "deny"`), serta durasi/menit GitHub Actions.
3. **Pengembangan dilakukan di cloud (laptop pemilik rusak)**, sehingga pembuktian awal dilakukan lewat GitHub Actions, sedangkan pengecekan tampilan di emulator/HP fisik tetap harus dicatat dengan jujur untuk diuji pemilik nanti.

## 1. Usulan Library dan Alat Baru (Versi Terkunci)

### A. Rust & Cross-Compile Android
| Alat / Crate | Versi Terkunci | Lisensi | Alasan |
|---|---|---|---|
| `uniffi` (di `crates/ata-ffi`) | `=0.33.0` | `MPL-2.0` | Generator resmi binding multi-bahasa (Kotlin & Swift) dari Mozilla sesuai rancangan bagian 4.2. Dipakai juga sebagai *binary* `uniffi-bindgen` (`features = ["cli"]`) untuk menghasilkan file Kotlin dari library `.so`/metadata, agar versi generator selalu 100% sama dengan runtime. *(Catatan: hasil cek `cargo info uniffi` menunjukkan versi terbaru `0.33.0`.)* |
| `cargo-ndk` (alat CI, bukan dependensi kode) | `=4.1.2` | `Apache-2.0 OR MIT` | Mempermudah kompilasi silang crate Rust ke `.so` Android dengan memilih linker/toolchain NDK yang tepat dan menaruh hasilnya langsung di `jniLibs/<abi>/`. *(Hasil cek `cargo info cargo-ndk`: versi `4.1.2`, MSRV `1.86`.)* |

**Dampak ke `Cargo.lock` dan `deny.toml`:**
- `Cargo.lock` akan bertambah dengan crate `uniffi =0.33.0` beserta dependensi perantaranya (termasuk `uniffi_core`, `uniffi_macros`, `uniffi_bindgen` jika memakai fitur `cli`, dan lainnya).
- **`deny.toml` bagian `[licenses]`:** saat ini `MPL-2.0` **belum** ada di daftar izin. Pilihan penanganannya dibahas di bagian Pilihan (D1 vs D2).
- **`deny.toml` bagian `[bans]`:** karena `multiple-versions = "deny"` aktif, dependensi perantara `uniffi` bisa memunculkan duplikasi versi. Daftar `skip` baru (jika ada) hanya akan ditambahkan secara spesifik per crate dan versi setelah dijalankan `cargo deny check` secara nyata — tidak ditebak sekarang.
- **Catatan SQLCipher saat cross-compile Android:** di `Cargo.lock`, `ata-core` memakai `rusqlite =0.44.0` dengan `bundled-sqlcipher`, yang menarik `libsqlite3-sys =0.41.0` dan `sqlcipher-src` (`libtomcrypt-1.18.2`). Tidak ada crate `openssl-sys` di `Cargo.lock`. Namun keberhasilan kompilasi silang kode C SQLCipher + `libtomcrypt` memakai Android NDK **belum diuji** dan wajib dibuktikan di job CI Android nanti.

### B. Android (Gradle, Kotlin, Jetpack Compose, JNA)
Disimpan terpusat di `android/gradle/libs.versions.toml` agar mudah diaudit dan dikunci satu tempat:

| Alat / Dependensi | Versi Usulan (Terkunci) | Alasan |
|---|---|---|
| Gradle Wrapper | `9.6.1` (atau `9.6.0`+) | Syarat minimum AGP 9.5 (`>= 9.6.0`). Versi persis akan diverifikasi saat Gradle wrapper dibuat dan diuji di CI. |
| Android Gradle Plugin (AGP) | `9.5.3` (atau seri `9.5.x` stabil) | Rilis stabil terbaru (AGP 9.x memiliki dukungan Kotlin bawaan). |
| Kotlin (KGP) | `2.5.0` (atau bawaan AGP 9.5) | Mendukung plugin Compose Compiler resmi untuk Kotlin 2.x. |
| Plugin Compose Compiler | `org.jetbrains.kotlin.plugin.compose` (mengikuti versi Kotlin) | Wajib sejak Kotlin 2.0 untuk Jetpack Compose. |
| Jetpack Compose BOM | `2026.11.01` | Menyelaraskan versi modul inti Compose (`ui`, `ui-tooling-preview`, `material3`) secara konsisten. |
| `androidx.activity:activity-compose` | `1.13.0` | Menyediakan `setContent {}` dan `enableEdgeToEdge()` untuk layar Compose tunggal. |
| `androidx.core:core-ktx` | `1.19.0` | Bantuan dasar AndroidX Kotlin. |
| `net.java.dev.jna:jna` (`@aar`) | `5.19.1` | Runtime wajib bagi binding Kotlin resmi UniFFI untuk memanggil fungsi native di file `.so` pada Android. *(Harus pakai artefak `@aar` di Android agar native library JNA ikut terkemas ke APK.)* |

> **Catatan kejujuran soal versi:** versi `uniffi = 0.33.0`, `cargo-ndk = 4.1.2`, `net.java.dev.jna:jna = 5.19.1`, `Compose BOM = 2026.11.01`, `activity-compose = 1.13.0`, dan `core-ktx = 1.19.0` berasal dari pemeriksaan `cargo info` dan pencarian katalog resmi/Maven per 25 Desember 2026. Kompatibilitas penuh kombinasi AGP `9.5.x` + Gradle `9.6.x` + Kotlin `2.5.0` + `Compose BOM 2026.11.01` akan dibuktikan langsung lewat build di GitHub Actions saat tahap implementasi; jika ada ketidakcocokan minor, penyesuaian akan dilaporkan sebelum digabung.

### C. Android SDK / NDK di GitHub Actions
- **JDK:** OpenJDK `21` (di VM cloud terpasang `21.0.13.0.3`; AGP 9.x membutuhkan minimal JDK 17).
- **Android SDK (`compileSdk` / `targetSdk`):** usulan `compileSdk = 36` dan `targetSdk = 36` (AGP 9.x memakai Build Tools `36.0.0` sebagai minimum dan sudah tersedia luas di runner `ubuntu-latest`). `minSdk = 26` (Android 8.0 Oreo — mendukung perangkat kasir murah yang umum di ritel Indonesia sekaligus punya dukungan baik untuk Java time/Keystore modern).
- **Android NDK:** gunakan versi NDK LTS yang sudah terpasang di runner `ubuntu-latest` GitHub Actions (misalnya NDK `27.x`/`29.x` dari variabel `$ANDROID_NDK_HOME` yang diperiksa dan dicetak versinya di langkah CI, atau dikunci ke versi stabil yang tersedia di runner). Alasannya: menghemat waktu unduh dan menit CI.

## 2. Pilihan Struktur Folder, Crate, dan ABI

### A. Nama dan Lokasi Crate Sambungan UniFFI
- **Usulan (A1):** `crates/ata-ffi/`
  - `Cargo.toml` akar menambahkan `"crates/ata-ffi"` ke `workspace.members`.
  - `crate-type = ["lib", "cdylib"]` (`cdylib` menghasilkan `libata_ffi.so` untuk Android; `lib` memungkinkan `ata-ffi` diuji lewat `cargo test` biasa di Linux).
  - `ata-core` tetap memakai `#![forbid(unsafe_code)]` dan **tidak** bergantung pada `uniffi`.
  - `crates/ata-ffi` hanya membungkus API publik `ata-core` tanpa logika bisnis, uang, stok, atau database sendiri.
  - Aturan clippy (`unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`) tetap ketat di kode tulis tangan `ata-ffi`; khusus `unsafe_code` pada `crates/ata-ffi` akan disesuaikan seminimal mungkin jika memang dibutuhkan oleh makro `uniffi::setup_scaffolding!()`. (Akan dicek dulu saat kompilasi pertama; jika `uniffi` 0.33.0 lolos `forbid(unsafe_code)` tanpa penyesuaian, maka tetap `forbid`.)
- **Alternatif (A2):** menaruh `uniffi` langsung di `ata-core` di balik feature flag. **Ditolak** karena bertentangan dengan ROADMAP `0.3` dan mengancam jaminan `#![forbid(unsafe_code)]` di `ata-core`.

### B. Proyek Android
- **Lokasi:** `android/` di akar repo.
  ```text
  android/
  ├── build.gradle.kts
  ├── settings.gradle.kts
  ├── gradle.properties
  ├── gradle/
  │   ├── libs.versions.toml
  │   └── wrapper/
  └── app/
      ├── build.gradle.kts
      └── src/main/
          ├── AndroidManifest.xml
          ├── java/id/ata/kasir/MainActivity.kt
          ├── java/uniffi/ata_ffi/   (hasil generate uniffi-bindgen; diusulkan di-gitignore & dibuat saat build)
          └── jniLibs/               (hasil cargo-ndk; di-gitignore & dibuat saat build)
  ```
- **Package name / `applicationId`:** `id.ata.kasir` (sementara dapat diubah jika pemilik punya domain khusus; silakan konfirmasi).
- **`minSdk` / `targetSdk` / `compileSdk`:** `26` / `36` / `36`.
- **File biner `.so` dan kode hasil generate:** dimasukkan ke `.gitignore` (tidak di-commit ke repo) agar repo tetap ringan dan tidak pernah terjadi perbedaan antara kode Rust dan binding Kotlin.

### C. Arsitektur ABI Android & Strategi Hemat Menit CI
| ABI | Kegunaan | Dibangun saat tiap PR? |
|---|---|---|
| `arm64-v8a` | Mayoritas HP dan tablet Android fisik modern | **Ya** (target utama bukti APK nyata) |
| `x86_64` | Emulator Android di laptop/CI (PC Intel/AMD) | **Opsional / terjadwal malam & rilis** (atau saat diuji di emulator) |

- **Alasan:** mengompilasi SQLCipher + `ata-core` + `uniffi` untuk satu ABI jauh lebih cepat dan hemat jatah menit GitHub Actions dibandingkan dua ABI sekaligus. Untuk rilis / workflow malam / saat pemilik mau mencoba di emulator x86_64, build bisa ditambah `-t x86_64`.
- *(Alternatif: bangun keduanya di tiap PR — lebih yakin `x86_64` tidak patah, tetapi menggandakan waktu kompilasi Rust/C di CI.)*

## 3. Alur Pemanggilan `versi_core()` dari Kotlin/Compose lewat UniFFI

Alurnya sesederhana mungkin untuk tugas `2.1`:
1. Di `crates/ata-core/src/lib.rs` sudah ada:
   ```rust
   pub const fn versi_core() -> &'static str {
       env!("CARGO_PKG_VERSION")
   }
   ```
   Tidak ada perubahan logika di `ata-core`.
2. Di `crates/ata-ffi/src/lib.rs`, fungsi tipis diekspor memakai makro proc-macro UniFFI (tanpa file `.udl` terpisah agar tidak menulis kontrak dua kali):
   ```rust
   #[uniffi::export]
   pub fn versi_core() -> String {
       ata_core::versi_core().to_owned()
   }

   uniffi::setup_scaffolding!();
   ```
   Dan sebuah binari kecil `src/bin/uniffi-bindgen.rs` (atau CLI `uniffi-bindgen`) membangkitkan file Kotlin ke `android/app/src/main/java/uniffi/ata_ffi/ata_ffi.kt`.
3. Di `android/app/src/main/java/id/ata/kasir/MainActivity.kt`, Jetpack Compose hanya memanggil `versiCore()` dan menampilkannya di layar:
   - Judul sederhana: `Ata Kasir`
   - Teks versi: `Versi ata-core: <hasil versiCore()>`
   - UI tidak melakukan perhitungan apa pun dan tidak menyentuh database.
4. Ada juga tes unit Rust di `crates/ata-ffi` untuk memastikan pembungkus `versi_core()` mengembalikan nilai yang persis sama dengan `ata_core::versi_core()`.

## 4. Perubahan pada `gate.sh` dan `.github/workflows/ci.yml`

### A. Perubahan pada `gate.sh`
- `./gate.sh cepat` dan `./gate.sh penuh` **tetap fokus pada Rust workspace** (fmt, clippy, test, doctest, `cargo deny`, `gitleaks`, cek pesan commit). Karena `crates/ata-ffi` masuk workspace Rust, kode Rust-nya otomatis ikut diperiksa oleh `gate.sh cepat` dan `gate.sh penuh`.
- Tambahkan satu mode baru atau jaga terpisah: `./gate.sh android` (opsional, dipanggil oleh job Android di CI dan bisa dijalankan lokal jika Android SDK/NDK terpasang). Tujuannya agar `./gate.sh penuh` tetap hijau di mesin yang hanya punya Rust (seperti VM cloud saat ini) tanpa mematikan atau melemahkan pemeriksaan apa pun.

### B. Perubahan pada `.github/workflows/ci.yml`
- Pertahankan job `gate-penuh` yang sudah ada agar gate Rust tetap cepat.
- Tambahkan **job terpisah** `android-debug`:
  - `runs-on: ubuntu-latest`
  - Dipicu pada push/PR yang menyentuh `android/**`, `crates/ata-ffi/**`, `crates/ata-core/**`, `Cargo.toml`, `Cargo.lock`, atau `.github/workflows/ci.yml` (dan bisa dijalankan manual lewat `workflow_dispatch`).
  - Langkah:
    1. Checkout repo & pasang Rust stable + target `aarch64-linux-android` (dan `x86_64-linux-android` jika opsi dua ABI dipilih).
    2. Pasang JDK 21 dan pastikan Android SDK/NDK tersedia (cetak versinya di log).
    3. Cache Rust (`Swatinem/rust-cache@v2`) dan cache Gradle (`gradle/actions/setup-gradle`).
    4. Pasang `cargo-ndk` versi `4.1.2`.
    5. Jalankan `cargo ndk -t arm64-v8a -o android/app/src/main/jniLibs build -p ata-ffi --lib`.
    6. Jalankan `uniffi-bindgen` untuk membangkitkan binding Kotlin ke `android/app/src/main/java`.
    7. Jalankan `./gradlew assembleDebug` di folder `android/` (plus cek unit test Kotlin jika ada).
    8. Unggah `app-debug.apk` sebagai artifact GitHub Actions (`actions/upload-artifact`) agar bisa diunduh dan dicoba langsung di HP Android pemilik.

## 5. Pilihan yang Perlu Diputuskan Pemilik

| Topik | Pilihan 1 (Disarankan) | Pilihan 2 |
|---|---|---|
| **A. Lokasi & nama crate FFI** | `crates/ata-ffi/` terpisah dari `ata-core` | Fitur opsional di `ata-core` *(tidak disarankan, melanggar ROADMAP 0.3)* |
| **B. Cara definisi UniFFI** | Proc-macro `#[uniffi::export]` (tanpa file `.udl`) | File `.udl` terpisah |
| **C. ABI Android di CI tiap PR** | `arm64-v8a` saja di tiap PR; tambah `x86_64` di malam/rilis (hemat menit) | `arm64-v8a` dan `x86_64` di setiap PR |
| **D. Lisensi `MPL-2.0` di `deny.toml`** | Pengecualian khusus `[[licenses.exceptions]]` hanya untuk crate `uniffi*` (lebih ketat, konsisten dengan `ADR-0003`) | Menambah `"MPL-2.0"` ke `[licenses].allow` global |
| **E. Package name Android** | `id.ata.kasir` | Nama paket lain pilihan pemilik |
| **F. `minSdk` / `targetSdk`** | `minSdk = 26` (Android 8.0), `targetSdk = 36`, `compileSdk = 36` | `minSdk = 24` (Android 7.0) jika ingin mendukung HP lebih lama |
| **G. Cara menjalankan build Android** | Job terpisah `android-debug` di CI + `./gate.sh android` | Menggabungkan build Android ke dalam `gate-penuh` *(memperlambat gate Rust)* |

## Untung Rugi
- **Untung (semua Pilihan 1):**
  - `ata-core` tetap 100% bebas `unsafe` dan tidak tercemar ketergantungan platform.
  - Binding Kotlin selalu dihasilkan dari kode Rust terbaru sehingga tidak mudah usang.
  - `deny.toml` tetap ketat dengan pengecualian lisensi sesempit mungkin.
  - Gate Rust tetap cepat dan tidak terhambat waktu unduh/build Gradle; artifact APK debug tetap dihasilkan otomatis di GitHub Actions sehingga bisa dicoba di HP pemilik walau laptop sedang rusak.
- **Rugi:**
  - Ada tambahan waktu dan konsumsi menit GitHub Actions untuk job `android-debug` (diminimalkan dengan cache Rust + Gradle serta build `arm64-v8a` saja per PR).
  - Menambah beban pemeliharaan dependensi Gradle/Kotlin/AGP dan satu crate baru (`ata-ffi`).
  - `cargo-ndk` + `sqlcipher-src` di NDK perlu diuji di CI pertama kali; bisa jadi butuh penyesuaian kecil pada flag linker/env NDK.

## Saran
Gunakan seluruh **Pilihan 1** (A1, B1, C1, D1, E1, F1, G1).

## Catatan Jujur: Bukti GitHub Actions vs Pengecekan Manual di HP/Emulator
**Yang BISA dibuktikan di GitHub Actions:**
- Crate `crates/ata-ffi` lolos `cargo fmt`, `cargo clippy`, tes unit Rust, `cargo deny`, dan `gitleaks`.
- Cross-compile `ata-ffi` + `ata-core` (termasuk SQLCipher/`libtomcrypt`) ke `libata_ffi.so` untuk `arm64-v8a` berhasil tanpa error linker.
- `uniffi-bindgen` berhasil membangkitkan kode Kotlin yang cocok dan terkompilasi bersama `MainActivity.kt` (Jetpack Compose).
- Gradle berhasil menghasilkan file `app-debug.apk` yang utuh dan memuat `libata_ffi.so` serta library native JNA (`libjnidispatch.so`) di dalam ZIP APK (dapat dicek dengan `unzip -l`).

**Yang BELUM bisa dibuktikan di GitHub Actions (wajib dicek pemilik di HP Android / emulator):**
- APK benar-benar bisa dipasang (*install*) tanpa error kompatibilitas di perangkat Android nyata.
- Aplikasi terbuka tanpa *crash* saat runtime ketika JNA memuat `libata_ffi.so` dan memanggil `versiCore()`.
- Teks `Versi ata-core: 0.1.0` benar-benar tampil rapi dan terbaca di layar HP/emulator (sesuai syarat **Cek** pada tugas `2.1` di `docs/ROADMAP.md`).
- Untuk itu, tugas `2.1` di `docs/ROADMAP.md` baru boleh dicentang `[x]` **setelah** pemilik memasang APK dari artifact GitHub Actions di HP Android / emulator dan mengonfirmasi versinya muncul.
