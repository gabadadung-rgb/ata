#!/usr/bin/env bash
# Memeriksa aturan kontrak kerja secara otomatis di CI (gate.sh penuh):
# 1. Dilarang mematikan peringatan (#[allow(...)]) di crates/ata-core dan crates/ata-ffi.
# 2. Dilarang melewati tes (#[ignore] di Rust, @Ignore di Kotlin/Android).
# 3. Dilarang memakai tipe float (f32 / f64) di crates/ata-core/src (uang & jumlah wajib int64).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

gagal=0

cek_pola() {
  local judul="$1"
  local pola="$2"
  shift 2

  local target=()
  local jalur
  for jalur in "$@"; do
    if [[ -e "$jalur" ]]; then
      target+=("$jalur")
    fi
  done

  if [[ ${#target[@]} -eq 0 ]]; then
    return 0
  fi

  local temuan=""
  if command -v rg >/dev/null 2>&1; then
    temuan="$(rg -n --no-heading -e "$pola" "${target[@]}" || true)"
  else
    temuan="$(grep -rnE "$pola" "${target[@]}" || true)"
  fi

  if [[ -n "$temuan" ]]; then
    echo "GAGAL: ditemukan pelanggaran '${judul}':" >&2
    echo "$temuan" >&2
    gagal=1
  fi
}

cek_pola "larangan #[allow(...)] di Rust" '#\[allow\(' \
  crates/ata-core/src crates/ata-core/tests crates/ata-ffi/src crates/ata-ffi/tests crates/ata-server/src crates/ata-server/tests

cek_pola "larangan #[ignore] di tes Rust" '#\[ignore(\(|\]|\s)' \
  crates/ata-core/src crates/ata-core/tests crates/ata-ffi/src crates/ata-ffi/tests crates/ata-server/src crates/ata-server/tests

cek_pola "larangan @Ignore di tes Android" '@Ignore\b' \
  android/app/src

cek_pola "larangan float (f32/f64) di ata-core/src dan ata-server/src" '\b(f32|f64)\b' \
  crates/ata-core/src crates/ata-server/src

if [[ "$gagal" -ne 0 ]]; then
  echo "Perbaiki pelanggaran di atas atau ajukan pengecualian tertulis lewat ADR." >&2
  exit 1
fi

echo "OK: tidak ditemukan #[allow(...)], #[ignore], @Ignore, maupun float di ata-core/src dan ata-server/src."
