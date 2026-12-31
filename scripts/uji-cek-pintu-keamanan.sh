#!/usr/bin/env bash
# Tes jebakan otomatis untuk cek-daftar-izin-berkas.sh dan cek-pintu-keamanan.sh (PR-K1).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CEK_IZIN="${ROOT}/scripts/cek-daftar-izin-berkas.sh"
CEK_PINTU="${ROOT}/scripts/cek-pintu-keamanan.sh"
CONF="${ROOT}/scripts/ui-target.conf"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

# --- 1) Tes jebakan daftar izin UI/folder/jenis berkas ---
wajib_tolak_file() {
  local label="$1"
  local jalur="$2"
  local daftar="${TMP_DIR}/daftar_${label}.txt"
  printf '%s\n' "$jalur" > "$daftar"
  if "$CEK_IZIN" "$CONF" "$daftar" >/dev/null 2>&1; then
    echo "GAGAL TES JEBAKAN [${label}]: berkas '${jalur}' seharusnya DITOLAK!" >&2
    exit 1
  fi
  echo "  [OK] tolak berkas ${label} (${jalur})"
}

wajib_tolak_file "cs" "crates/ata-core/src/Layar.cs"
wajib_tolak_file "xaml" "crates/ata-core/src/Main.xaml"
wajib_tolak_file "java" "crates/ata-core/src/Main.java"
wajib_tolak_file "objc" "crates/ata-core/src/App.m"
wajib_tolak_file "html" "docs/index.html"
wajib_tolak_file "folder_baru" "frontend/app.rs"
wajib_tolak_file "berkas_akar_baru" "random.md"

# Uji positif daftar izin
DAFTAR_OK="${TMP_DIR}/daftar_ok.txt"
printf '%s\n' "crates/ata-core/src/lib.rs" "docs/PETA-ATURAN.md" ".githooks/pre-commit" > "$DAFTAR_OK"
"$CEK_IZIN" "$CONF" "$DAFTAR_OK" >/dev/null
echo "  [OK] daftar izin positif lolos"

# --- 2) Tes jebakan pintu keamanan baru ---
UTANG_KOSONG="${TMP_DIR}/utang_kosong.txt"
: > "$UTANG_KOSONG"

# 2a) PINTU-DB baru
SUB_DB="${TMP_DIR}/db"
mkdir -p "${SUB_DB}/crates/ata-core/src"
printf '%s\n' 'pub fn conn(&self) {}' > "${SUB_DB}/crates/ata-core/src/db.rs"
if "$CEK_PINTU" "$SUB_DB" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [PINTU-DB]: seharusnya menolak pub fn conn!" >&2
  exit 1
fi
echo "  [OK] tolak PINTU-DB baru"

# 2b) PINTU-CORE tanpa TiketAksi
SUB_CORE="${TMP_DIR}/core_no_ticket"
mkdir -p "${SUB_CORE}/crates/ata-core/src"
printf '%s\n' 'pub fn ubah_harga(db: &mut Database) {}' > "${SUB_CORE}/crates/ata-core/src/harga.rs"
if "$CEK_PINTU" "$SUB_CORE" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [PINTU-CORE tanpa tiket]: seharusnya ditolak!" >&2
  exit 1
fi
echo "  [OK] tolak PINTU-CORE tanpa TiketAksi"

# 2c) PINTU-CORE dengan TiketAksi tetapi tanpa tes
SUB_CORE_NOTEST="${TMP_DIR}/core_no_test"
mkdir -p "${SUB_CORE_NOTEST}/crates/ata-core/src"
printf '%s\n' 'pub fn ubah_harga(db: &mut Database, tiket: TiketAksi<UbahHarga>) {}' > "${SUB_CORE_NOTEST}/crates/ata-core/src/harga.rs"
if "$CEK_PINTU" "$SUB_CORE_NOTEST" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [PINTU-CORE tanpa tes]: seharusnya ditolak!" >&2
  exit 1
fi
echo "  [OK] tolak PINTU-CORE ber-tiket tanpa tes serangan"

# 2d) PINTU-CORE dengan TiketAksi DAN tes -> wajib LOLOS
SUB_CORE_OK="${TMP_DIR}/core_ok"
mkdir -p "${SUB_CORE_OK}/crates/ata-core/src" "${SUB_CORE_OK}/crates/ata-core/tests"
printf '%s\n' 'pub fn ubah_harga(db: &mut Database, tiket: TiketAksi<UbahHarga>) {}' > "${SUB_CORE_OK}/crates/ata-core/src/harga.rs"
printf '%s\n' '#[test] fn serang_ubah_harga_ditolak() {}' > "${SUB_CORE_OK}/crates/ata-core/tests/serang.rs"
"$CEK_PINTU" "$SUB_CORE_OK" "$UTANG_KOSONG" >/dev/null
echo "  [OK] terima PINTU-CORE ber-tiket lengkap dengan tes"

# 2e) PINTU-FFI baru
SUB_FFI="${TMP_DIR}/ffi"
mkdir -p "${SUB_FFI}/crates/ata-ffi/src"
printf '%s\n' 'pub fn pintu_rahasia_ffi() {}' > "${SUB_FFI}/crates/ata-ffi/src/baru.rs"
if "$CEK_PINTU" "$SUB_FFI" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [PINTU-FFI]: seharusnya ditolak!" >&2
  exit 1
fi
echo "  [OK] tolak PINTU-FFI baru"

# 2f) PINTU-SERVER baru
SUB_SRV="${TMP_DIR}/srv"
mkdir -p "${SUB_SRV}/crates/ata-server/src"
printf '%s\n' 'Router::new().route("/v1/rahasia", post(x));' > "${SUB_SRV}/crates/ata-server/src/handler.rs"
if "$CEK_PINTU" "$SUB_SRV" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [PINTU-SERVER]: seharusnya ditolak!" >&2
  exit 1
fi
echo "  [OK] tolak PINTU-SERVER baru"

# --- 3) Uji terhadap repositori asli ---
"$CEK_IZIN" >/dev/null
"$CEK_PINTU" >/dev/null
echo "OK: seluruh tes jebakan PR-K1 lulus."
