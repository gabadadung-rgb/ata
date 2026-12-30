#!/usr/bin/env bash
# Gerbang pengecekan kualitas kode Proyek Ata.
# Dipakai di komputer lokal/cloud dan di GitHub Actions agar standarnya selalu sama.
#
# Mode:
#   ./gate.sh cepat   -> cek format dan paket Rust yang berubah (untuk sebelum commit)
#   ./gate.sh penuh   -> semua cek wajib: fmt, clippy, tes, cargo deny, gitleaks, pesan commit
#   ./gate.sh pg      -> terapkan migrasi & uji skema PostgreSQL 19 (lokal Docker atau CI)
#   ./gate.sh android -> build libata_ffi.so (arm64-v8a), binding Kotlin, dan APK debug
#   ./gate.sh malam   -> tes berat terjadwal malam hari (mati mendadak SIGKILL 1.000 kali)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

pemakaian() {
  echo "Pemakaian: ./gate.sh [cepat|penuh|pg|android|malam]" >&2
  exit 1
}

wajib_ada() {
  local alat="$1"
  if ! command -v "$alat" >/dev/null 2>&1; then
    echo "GAGAL: alat wajib '${alat}' tidak ditemukan di PATH." >&2
    exit 1
  fi
}

jalankan_cepat() {
  wajib_ada cargo
  wajib_ada rustfmt
  wajib_ada cargo-clippy

  echo "==> [cepat] Mengecek format kode (cargo fmt)..."
  cargo fmt --all -- --check

  local cek_semua=0
  declare -A crate_berubah=()

  while IFS= read -r baris; do
    [[ -z "$baris" ]] && continue
    local jalur="${baris:3}"
    # Jika file diganti nama (format: "lama -> baru"), ambil jalur tujuan.
    if [[ "$jalur" == *" -> "* ]]; then
      jalur="${jalur##* -> }"
    fi

    case "$jalur" in
      Cargo.toml|Cargo.lock|clippy.toml|gate.sh)
        cek_semua=1
        ;;
      crates/*)
        local sisa="${jalur#crates/}"
        local nama_crate="${sisa%%/*}"
        if [[ -f "crates/${nama_crate}/Cargo.toml" ]]; then
          crate_berubah["$nama_crate"]=1
        fi
        ;;
    esac
  done < <(git status --porcelain)

  if [[ "$cek_semua" -eq 1 ]]; then
    echo "==> [cepat] Konfigurasi akar berubah: menjalankan clippy dan tes seluruh workspace..."
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace --all-targets
  elif [[ ${#crate_berubah[@]} -gt 0 ]]; then
    local daftar_arg=()
    for nama in "${!crate_berubah[@]}"; do
      daftar_arg+=(-p "$nama")
    done
    echo "==> [cepat] Menjalankan clippy dan tes untuk paket berubah: ${!crate_berubah[*]}"
    cargo clippy "${daftar_arg[@]}" --all-targets -- -D warnings
    cargo test "${daftar_arg[@]}" --all-targets
  else
    echo "==> [cepat] Tidak ada perubahan kode Rust; cek format selesai."
  fi

  echo "==> GATE CEPAT HIJAU"
}

jalankan_penuh() {
  # Pastikan semua alat wajib tersedia; dilarang melewati pemeriksaan diam-diam.
  wajib_ada cargo
  wajib_ada rustfmt
  wajib_ada cargo-clippy
  wajib_ada cargo-deny
  wajib_ada gitleaks
  wajib_ada shellcheck

  echo "==> [1/10] Mengecek format kode (cargo fmt)..."
  cargo fmt --all -- --check

  echo "==> [2/10] Mengecek aturan kode & larangan jalan pintas (cargo clippy)..."
  cargo clippy --workspace --all-targets -- -D warnings

  echo "==> [3/10] Menjalankan semua tes unit & integrasi..."
  cargo test --workspace --all-targets

  echo "==> [4/10] Menjalankan semua doctest..."
  cargo test --workspace --doc

  echo "==> [5/10] Mengecek keamanan, lisensi, sumber, dan duplikasi paket (cargo deny)..."
  cargo deny check

  echo "==> [6/10] Memindai kebocoran rahasia (gitleaks)..."
  gitleaks git --redact --verbose .
  if ! git diff --cached --quiet; then
    echo "==> [6b/10] Memindai perubahan yang sudah di-stage (gitleaks --staged)..."
    gitleaks git --staged --redact --verbose .
  fi

  echo "==> [7/10] Memeriksa pesan commit terhadap larangan co-author..."
  "${ROOT}/scripts/cek-pesan-commit.sh" --range HEAD

  echo "==> [8/10] Memeriksa larangan #[allow], #[ignore], @Ignore, dan float di ata-core..."
  "${ROOT}/scripts/cek-aturan-kode.sh"

  echo "==> [8b/10] Memeriksa penghalang ketat Rust Core, Thin UI beserta tes jebakannya..."
  "${ROOT}/scripts/cek-thin-ui.sh"
  "${ROOT}/scripts/uji-cek-thin-ui.sh"
  "${ROOT}/scripts/cek-perubahan-penjaga.sh"

  echo "==> [9/10] Memeriksa agar file migrasi database lama tidak diedit atau dihapus..."
  "${ROOT}/scripts/cek-migrasi-lama.sh"

  echo "==> [10/10] Memeriksa skrip shell dengan shellcheck..."
  local skrip_sh=("${ROOT}/gate.sh" "${ROOT}/server/terapkan_migrasi.sh" "${ROOT}/server/tests/uji_skema_pg.sh" "${ROOT}"/scripts/*.sh)
  shellcheck "${skrip_sh[@]}"

  echo "==> GATE PENUH HIJAU"
}

jalankan_android() {
  wajib_ada cargo
  wajib_ada cargo-ndk
  wajib_ada unzip

  if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
    echo "GAGAL: variabel lingkungan ANDROID_NDK_HOME belum diatur." >&2
    exit 1
  fi

  local gradle_cmd=""
  if [[ -x "${ROOT}/android/gradlew" ]]; then
    gradle_cmd="${ROOT}/android/gradlew"
  elif command -v gradle >/dev/null 2>&1; then
    gradle_cmd="gradle"
  else
    echo "GAGAL: gradlew maupun gradle tidak ditemukan." >&2
    exit 1
  fi

  echo "==> [android 1/5] Membangun libata_ffi.so (arm64-v8a, dev-seed) dengan cargo-ndk..."
  cargo ndk -t arm64-v8a -o "${ROOT}/android/app/src/main/jniLibs" build -p ata-ffi --lib --features dev-seed

  echo "==> [android 2/5] Membangkitkan binding Kotlin lewat uniffi-bindgen..."
  cargo run -p ata-ffi --features cli --bin uniffi-bindgen -- \
    generate \
    --library "${ROOT}/android/app/src/main/jniLibs/arm64-v8a/libata_ffi.so" \
    --language kotlin \
    --out-dir "${ROOT}/android/app/src/main/java"

  echo "==> [android 3/5] Menjalankan unit test Kotlin (UUIDv7)..."
  "${gradle_cmd}" -p "${ROOT}/android" testDebugUnitTest --no-daemon

  echo "==> [android 4/5] Menyusun APK debug Android..."
  "${gradle_cmd}" -p "${ROOT}/android" assembleDebug --no-daemon

  local apk="${ROOT}/android/app/build/outputs/apk/debug/app-debug.apk"
  if [[ ! -f "$apk" ]]; then
    echo "GAGAL: APK debug tidak ditemukan di ${apk}." >&2
    exit 1
  fi

  echo "==> [android 5/5] Memeriksa isi library native di dalam APK debug..."
  local daftar_apk
  daftar_apk="$(unzip -l "$apk")"
  echo "$daftar_apk" | grep -E "lib/arm64-v8a/libata_ffi\.so$"
  echo "$daftar_apk" | grep -E "lib/arm64-v8a/libjnidispatch\.so$"

  echo "==> GATE ANDROID HIJAU (${apk})"
}

jalankan_pg() {
  echo "==> [pg 1/2] Menerapkan migrasi PostgreSQL 19..."
  "${ROOT}/server/terapkan_migrasi.sh"

  echo "==> [pg 2/2] Menjalankan tes skema, peran, RLS, dan partisi PostgreSQL 19..."
  "${ROOT}/server/tests/uji_skema_pg.sh"

  echo "==> GATE PG HIJAU"
}

jalankan_malam() {
  wajib_ada cargo

  echo "==> [malam] Menjalankan simulasi mati mendadak (SIGKILL) 1.000 kali..."
  ATA_CRASH_ITER=1000 cargo test -p ata-core --test mati_mendadak -- --nocapture

  echo "==> GATE MALAM HIJAU"
}

if [[ $# -ne 1 ]]; then
  pemakaian
fi

case "$1" in
  cepat)
    jalankan_cepat
    ;;
  penuh)
    jalankan_penuh
    ;;
  pg)
    jalankan_pg
    ;;
  android)
    jalankan_android
    ;;
  malam)
    jalankan_malam
    ;;
  *)
    pemakaian
    ;;
esac
