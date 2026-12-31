#!/usr/bin/env bash
# Pagar pintu keamanan berbasis AST syn & ekspor UniFFI nyata (PR-K1).
# Gagal keras (exit 1) bila:
# - alat ata-cek-ast atau uniffi-bindgen gagal dibangun / dijalankan
# - pustaka host libata_ffi.so tidak ditemukan
# - ada berkas tidak terbaca / gagal di-parse
# - daftar pintu kosong
# - ada fungsi/metode publik, pub use, makro, route server, atau pintu UniFFI baru di luar daftar
set -euo pipefail

ROOT_DEFAULT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT_SCAN="${1:-$ROOT_DEFAULT}"
FILE_IZIN="${2:-${ROOT_DEFAULT}/scripts/izin-pintu-keamanan.txt}"
FILE_UTANG="${3:-${ROOT_DEFAULT}/scripts/utang-keamanan.txt}"

if [[ ! -f "$FILE_IZIN" ]]; then
  echo "GAGAL: berkas daftar izin tidak ditemukan: ${FILE_IZIN}" >&2
  exit 1
fi
if [[ ! -f "$FILE_UTANG" ]]; then
  echo "GAGAL: berkas daftar utang tidak ditemukan: ${FILE_UTANG}" >&2
  exit 1
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

cd "$ROOT_DEFAULT"

# 1) Bangun alat pemeriksa AST (crate terpisah crates/ata-cek-ast).
cargo build --locked -p ata-cek-ast >/dev/null
CEK_AST="${ROOT_DEFAULT}/target/debug/ata-cek-ast"
if [[ ! -x "$CEK_AST" ]]; then
  echo "GAGAL: biner ata-cek-ast tidak ditemukan di ${CEK_AST}." >&2
  exit 1
fi

# 2) Bangun libata_ffi.so host dan uniffi-bindgen untuk membaca ekspor UniFFI NYATA.
cargo build --locked -p ata-ffi --lib --features dev-seed >/dev/null
cargo build --locked -p ata-ffi --features cli --bin uniffi-bindgen >/dev/null

LIB_FFI="${ROOT_DEFAULT}/target/debug/libata_ffi.so"
BINDGEN="${ROOT_DEFAULT}/target/debug/uniffi-bindgen"

if [[ ! -f "$LIB_FFI" ]]; then
  echo "GAGAL: pustaka host FFI tidak ditemukan di ${LIB_FFI} (tidak boleh dilewati)." >&2
  exit 1
fi
if [[ ! -x "$BINDGEN" ]]; then
  echo "GAGAL: biner uniffi-bindgen tidak ditemukan di ${BINDGEN}." >&2
  exit 1
fi

PIPE_OUT="${TMP_DIR}/uniffi_pipeline.txt"
"$BINDGEN" pipeline --library "$LIB_FFI" python --pass last --no-diff > "$PIPE_OUT"
if [[ ! -s "$PIPE_OUT" ]]; then
  echo "GAGAL: output uniffi-bindgen pipeline kosong." >&2
  exit 1
fi

# 3) Jalankan pemeriksaan AST pada ata-core, ata-server, ekspor UniFFI nyata, ABI, dan crate baru.
(cd "$ROOT_SCAN" && "$CEK_AST" core "crates/ata-core/src" "crates/ata-core/tests" "$FILE_IZIN" "$FILE_UTANG")
(cd "$ROOT_SCAN" && "$CEK_AST" server "crates/ata-server/src" "$FILE_IZIN")
"$CEK_AST" ffi-exports "$PIPE_OUT" "$FILE_IZIN"
"$CEK_AST" abi "$ROOT_SCAN"
"$CEK_AST" crates "$ROOT_SCAN" "${ROOT_DEFAULT}/scripts/ui-target.conf"

echo "OK: seluruh pagar AST ata-cek-ast dan ekspor UniFFI nyata lulus."
