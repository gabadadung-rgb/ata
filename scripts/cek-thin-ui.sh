#!/usr/bin/env bash
# Penjaga ketat arsitektur "Rust Core, Thin UI" untuk kode Kotlin Android.
# Prinsip tolak secara bawaan (fail-closed):
# - Memindai SELURUH berkas *.kt (tanpa peduli huruf besar/kecil) di bawah android/.
# - Kecualikan HANYA: */src/test/, */src/androidTest/, dan folder hasil build yang TIDAK dilacak git.
#   Berkas yang dilacak git tetap dipindai walau berada di folder bernama build.
# - Symlink di bawah direktori pindai (android/) = GAGAL.
# - Pengecualian KlienSinkronHttps.kt dan pencocokan thin-ui-utang.txt memakai jalur relatif lengkap.
# - Tidak ada variabel lingkungan yang dapat mengalihkan direktori pindai saat dipanggil tanpa argumen.
#
# Pemakaian:
#   ./scripts/cek-thin-ui.sh
#   ./scripts/cek-thin-ui.sh <direktori_uji_atau_akar_repo> <berkas_utang>
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

MODE_ANDROID=1
if [[ $# -ge 1 && -n "$1" ]]; then
  if [[ ! -d "$1" ]]; then
    echo "GAGAL: direktori Kotlin tidak ditemukan: $1" >&2
    exit 1
  fi
  TARGET_ROOT="$(cd "$1" && pwd)"
  FILE_UTANG="${2:-${TARGET_ROOT}/scripts/thin-ui-utang.txt}"
  if [[ -d "${TARGET_ROOT}/android" ]]; then
    SCAN_DIR="${TARGET_ROOT}/android"
    SCAN_LABEL="android/"
    MODE_ANDROID=1
  else
    SCAN_DIR="$TARGET_ROOT"
    SCAN_LABEL="$TARGET_ROOT"
    MODE_ANDROID=0
  fi
else
  TARGET_ROOT="$ROOT"
  FILE_UTANG="${ROOT}/scripts/thin-ui-utang.txt"
  SCAN_DIR="${ROOT}/android"
  SCAN_LABEL="android/"
  if [[ ! -d "$SCAN_DIR" ]]; then
    echo "OK: cek-thin-ui dilewati karena direktori android/ belum ada (${SCAN_DIR})."
    exit 0
  fi
fi

# Satu jalur lengkap resmi untuk klien jaringan HTTPS dan parser protokol transport.
IZIN_JARINGAN_JALUR="android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt"

pelanggaran=0

# 1) Tolak semua symlink di bawah direktori yang dipindai.
while IFS= read -r -d '' sym; do
  rel_sym="${sym#"${TARGET_ROOT}/"}"
  echo "PELANGGARAN [THIN-UI-SYMLINK] ${rel_sym} — symlink dilarang di bawah ${SCAN_LABEL}" >&2
  pelanggaran=$((pelanggaran + 1))
done < <(find "$SCAN_DIR" -type l -print0 | sort -z)

# 2) Bangun himpunan berkas yang dilacak git (bila TARGET_ROOT berada dalam repo git).
declare -A DILACAK_GIT=()
if git -C "$TARGET_ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  while IFS= read -r -d '' tracked; do
    DILACAK_GIT["$tracked"]=1
  done < <(git -C "$TARGET_ROOT" ls-files -z)
fi

# 3) Kumpulkan seluruh *.kt (case-insensitive) dengan pengecualian eksplisit saja.
berkas_list=()
while IFS= read -r -d '' f; do
  rel="${f#"${TARGET_ROOT}/"}"
  if [[ "$MODE_ANDROID" -eq 1 ]]; then
    if [[ "/$rel" == */src/test/* || "/$rel" == */src/androidTest/* ]]; then
      continue
    fi
    if [[ "/$rel" == */build/* && -z "${DILACAK_GIT[$rel]:-}" ]]; then
      continue
    fi
  fi
  berkas_list+=("$f")
done < <(find "$SCAN_DIR" -type f -iname "*.kt" -print0 | sort -z)

# Cek apakah baris pelanggaran tercatat di daftar utang sementara (jalur relatif lengkap).
ada_di_utang() {
  local kode="$1"
  local rel_file="$2"
  local isi_baris="$3"

  [[ -f "$FILE_UTANG" ]] || return 1
  while IFS= read -r entri || [[ -n "$entri" ]]; do
    [[ -z "$entri" || "$entri" == \#* ]] && continue
    local e_kode e_file e_pola
    e_kode="${entri%%:*}"
    local sisa="${entri#*:}"
    e_file="${sisa%%:*}"
    e_pola="${sisa#*:}"
    if [[ "$kode" == "$e_kode" && "$rel_file" == "$e_file" && "$isi_baris" == *"$e_pola"* ]]; then
      return 0
    fi
  done < "$FILE_UTANG"
  return 1
}

periksa_pola() {
  local kode="$1"
  local penjelasan="$2"
  local pola="$3"
  local jalur_izin="${4:-}"

  [[ ${#berkas_list[@]} -eq 0 ]] && return 0

  local f
  for f in "${berkas_list[@]}"; do
    local rel_file
    rel_file="${f#"${TARGET_ROOT}/"}"
    if [[ -n "$jalur_izin" && "$rel_file" == "$jalur_izin" ]]; then
      continue
    fi

    # Hapus komentar blok satu baris /* ... */ tanpa membuang kode sesudahnya pada baris yang sama.
    local hasil_grep
    hasil_grep="$(sed -E 's:/\*([^*]|\*+[^*/])*\*+/::g' "$f" | grep -En "$pola" || true)"
    [[ -z "$hasil_grep" ]] && continue

    while IFS= read -r cocok; do
      local no_baris="${cocok%%:*}"
      local baris="${cocok#*:}"
      # Lewati hanya komentar satu baris // atau lanjutan komentar blok multiline (*).
      local trim="${baris#"${baris%%[![:space:]]*}"}"
      [[ -z "$trim" || "$trim" == //* || "$trim" == \** ]] && continue

      if ! ada_di_utang "$kode" "$rel_file" "$baris"; then
        echo "PELANGGARAN [${kode}] ${rel_file}:${no_baris} — ${penjelasan}" >&2
        echo "  ${trim}" >&2
        pelanggaran=$((pelanggaran + 1))
      fi
    done <<< "$hasil_grep"
  done
}

# THIN-UI-01: Hitungan uang/jumlah/stok/satuan (+ - * / += sum sumOf),
# float, skala milli, maupun perkalian/pembagian dengan nama variabel tersamar.
periksa_pola "THIN-UI-01" \
  "hitungan/pembulatan/float/skala milli/sum wajib di ata-core" \
  'BigDecimal|\.toDouble\(|\.toFloat\(|\bFloat\b|\bDouble\b|bagiBulat|[*/%][[:space:]]*1_?000L|\b1_?000L\b|\.sum\(\)|\.sumOf[[:space:]]*\{|\+=[[:space:]]*[A-Za-z0-9_]*(harga|price|jumlah|qty|stok|stock|total|subtotal|diskon|discount|bayar|paid|kembalian|change|satuan|unit|nominal|rp|milli|isi|conversion)|\b(harga|price|jumlah|qty|stok|stock|total|subtotal|diskon|discount|bayar|paid|kembalian|change|satuan|unit|nominal|rp|milli|isi|conversion)[A-Za-z0-9_]*[[:space:]]*([+*/]|\+=|-=|-[^>])|=[[:space:]]*[A-Za-z_][A-Za-z0-9_]*[[:space:]]*[*/][[:space:]]*[A-Za-z0-9_]+'

# THIN-UI-02: Validasi nilai isian bisnis dan aturan modal/harga sensitif di Kotlin.
periksa_pola "THIN-UI-02" \
  "validasi nilai isian atau aturan harga_beli/harga_setor wajib di ata-core" \
  'harga_beli|harga_setor|\b(harga|price|isi|stok|stock|qty|jumlah|nominal|hari|pengingat|diskon|bayar|total|subtotal)[A-Za-z0-9_]*[[:space:]]*(<=|<|>=|>)[[:space:]]*[0-9]+'

# THIN-UI-03: Akses database langsung di Kotlin (seluruh DB wajib lewat ata-core/SQLCipher).
periksa_pola "THIN-UI-03" \
  "akses database langsung dilarang di Kotlin" \
  'SQLiteDatabase|android\.database\.sqlite|androidx\.room|\brawQuery\(|\bexecSQL\('

# THIN-UI-04: Jaringan di luar satu jalur lengkap yang diizinkan.
periksa_pola "THIN-UI-04" \
  "jaringan dilarang di luar ${IZIN_JARINGAN_JALUR}" \
  'java\.net\.HttpURLConnection|java\.net\.URL|java\.net\.Socket|\bokhttp3\b|\bretrofit2\b' \
  "$IZIN_JARINGAN_JALUR"

# THIN-UI-05: Parsing JSON/protokol di Kotlin di luar satu jalur lengkap yang diizinkan.
periksa_pola "THIN-UI-05" \
  "parsing JSON/protokol dilarang di luar ${IZIN_JARINGAN_JALUR}" \
  'org\.json\.JSONObject|org\.json\.JSONArray|JSONObject\(|JSONArray\(' \
  "$IZIN_JARINGAN_JALUR"

# THIN-UI-06: Pemotongan nama/ukuran barang di layar kasir.
periksa_pola "THIN-UI-06" \
  "dilarang memotong nama/ukuran barang dengan .take()/.substring*()/.drop*()" \
  '(item\.name|namaBarang|line\.name)[^;\n]*\.(take|substringBefore|substringAfter|substring|drop|dropLast)\('

# THIN-UI-07: Aturan izin/peran string langsung di UI (harus enum/keputusan dari ata-core).
periksa_pola "THIN-UI-07" \
  "aturan izin/peran string langsung dilarang di Kotlin" \
  'role[[:space:]]*==[[:space:]]*"(owner|supervisor|cashier)"'

# THIN-UI-08: Perhitungan tanggal bisnis YYYYMMDD di Kotlin (wajib satu sumber di ata-core).
periksa_pola "THIN-UI-08" \
  "perhitungan tanggal bisnis YYYYMMDD/LocalDate.now wajib di ata-core" \
  '\.year[[:space:]]*\*[[:space:]]*10_?000|\.monthValue[[:space:]]*\*[[:space:]]*100|\bLocalDate\.now\('

# THIN-UI-09: Perhitungan absolut uang atau klasifikasi selisih kas di Kotlin.
periksa_pola "THIN-UI-09" \
  "hitungan abs/selisih kas wajib di ata-core" \
  'kotlin\.math\.abs|\babs\([[:space:]]*[A-Za-z0-9_]*(selisih|difference|diff|kas|cash|harga|price|total|nominal|rp)|(\bselisih\b|\.difference\b)[[:space:]]*(==|!=|<=|<|>=|>)[[:space:]]*-?[0-9]+L?'

if [[ "$pelanggaran" -gt 0 ]]; then
  echo "GAGAL: ditemukan ${pelanggaran} pelanggaran baru Thin UI." >&2
  echo "Pindahkan logika ke ata-core lewat ata-ffi. Dilarang menambah pengecualian tanpa persetujuan tertulis pemilik." >&2
  exit 1
fi

echo "OK: cek-thin-ui lulus (tidak ada pelanggaran baru di luar utang sementara)."
