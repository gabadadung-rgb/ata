#!/usr/bin/env bash
# Gerbang pengecekan kualitas kode Proyek Ata.
# Dipakai di komputer lokal/cloud dan di GitHub Actions agar standarnya selalu sama.
#
# Mode:
#   ./gate.sh cepat  -> cek format dan paket Rust yang berubah (untuk sebelum commit)
#   ./gate.sh penuh  -> semua cek wajib: fmt, clippy, tes, cargo deny, gitleaks, pesan commit
#   ./gate.sh malam  -> tes berat terjadwal malam hari (mati mendadak SIGKILL 1.000 kali)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

pemakaian() {
  echo "Pemakaian: ./gate.sh [cepat|penuh|malam]" >&2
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

  echo "==> [1/7] Mengecek format kode (cargo fmt)..."
  cargo fmt --all -- --check

  echo "==> [2/7] Mengecek aturan kode & larangan jalan pintas (cargo clippy)..."
  cargo clippy --workspace --all-targets -- -D warnings

  echo "==> [3/7] Menjalankan semua tes unit & integrasi..."
  cargo test --workspace --all-targets

  echo "==> [4/7] Menjalankan semua doctest..."
  cargo test --workspace --doc

  echo "==> [5/7] Mengecek keamanan, lisensi, sumber, dan duplikasi paket (cargo deny)..."
  cargo deny check

  echo "==> [6/7] Memindai kebocoran rahasia (gitleaks)..."
  gitleaks git --redact --verbose .
  if ! git diff --cached --quiet; then
    echo "==> [6b/7] Memindai perubahan yang sudah di-stage (gitleaks --staged)..."
    gitleaks git --staged --redact --verbose .
  fi

  echo "==> [7/7] Memeriksa pesan commit terhadap larangan co-author..."
  "${ROOT}/scripts/cek-pesan-commit.sh" --range HEAD

  echo "==> GATE PENUH HIJAU"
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
  malam)
    jalankan_malam
    ;;
  *)
    pemakaian
    ;;
esac
