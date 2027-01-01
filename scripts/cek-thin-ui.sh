#!/usr/bin/env bash
# Penjaga ketat arsitektur "Rust Core, Thin UI" untuk kode Kotlin Android.
# Gagal (exit 1) jika ditemukan pelanggaran baru di luar daftar utang sementara
# (scripts/thin-ui-utang.txt) atau daftar izin jaringan (KlienSinkronHttps.kt).
#
# Pemakaian:
#   ./scripts/cek-thin-ui.sh                          # pindai android/*/src/{main,debug,release} rekursif
#   ./scripts/cek-thin-ui.sh [direktori_kotlin] [berkas_utang]
set -euo pipefail

ROOT="${ATA_THIN_UI_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
FILE_UTANG="${2:-${ROOT}/scripts/thin-ui-utang.txt}"

DIR_LIST=()
if [[ $# -ge 1 && -n "$1" ]]; then
  if [[ ! -d "$1" ]]; then
    echo "GAGAL: direktori Kotlin tidak ditemukan: $1" >&2
    exit 1
  fi
  DIR_LIST=("$1")
else
  shopt -s nullglob
  for d in "${ROOT}"/android/*/src/main "${ROOT}"/android/*/src/debug "${ROOT}"/android/*/src/release; do
    [[ -d "$d" ]] && DIR_LIST+=("$d")
  done
  shopt -u nullglob
  if [[ ${#DIR_LIST[@]} -eq 0 ]]; then
    echo "OK: cek-thin-ui dilewati karena direktori Kotlin belum ada (${ROOT}/android/*/src/{main,debug,release})."
    exit 0
  fi
fi

# Daftar izin eksplisit untuk klien jaringan dan parser protokol transport.
IZIN_JARINGAN="KlienSinkronHttps.kt"

# Cek apakah baris pelanggaran sudah tercatat di daftar utang sementara.
ada_di_utang() {
  local kode="$1"
  local nama_file="$2"
  local isi_baris="$3"

  [[ -f "$FILE_UTANG" ]] || return 1
  while IFS= read -r entri || [[ -n "$entri" ]]; do
    [[ -z "$entri" || "$entri" == \#* ]] && continue
    local e_kode e_file e_pola
    e_kode="${entri%%:*}"
    local sisa="${entri#*:}"
    e_file="${sisa%%:*}"
    e_pola="${sisa#*:}"
    if [[ "$kode" == "$e_kode" && "$nama_file" == "$e_file" && "$isi_baris" == *"$e_pola"* ]]; then
      return 0
    fi
  done < "$FILE_UTANG"
  return 1
}

pelanggaran=0

periksa_pola() {
  local kode="$1"
  local penjelasan="$2"
  local pola="$3"
  local file_izin="${4:-}"

  local berkas_list=()
  local d
  for d in "${DIR_LIST[@]}"; do
    while IFS= read -r -d '' f; do
      berkas_list+=("$f")
    done < <(find "$d" -name "*.kt" -type f -print0 | sort -z)
  done

  [[ ${#berkas_list[@]} -eq 0 ]] && return 0

  local f
  for f in "${berkas_list[@]}"; do
    local nama_file tampil_file
    nama_file="$(basename "$f")"
    tampil_file="${f#"${ROOT}/"}"
    if [[ -n "$file_izin" && "$nama_file" == "$file_izin" ]]; then
      continue
    fi

    local hasil_grep
    hasil_grep="$(grep -En "$pola" "$f" || true)"
    [[ -z "$hasil_grep" ]] && continue

    while IFS= read -r cocok; do
      local no_baris="${cocok%%:*}"
      local baris="${cocok#*:}"
      # Lewati komentar satu baris sederhana agar catatan penjelasan tidak memicu false positive.
      local trim="${baris#"${baris%%[![:space:]]*}"}"
      [[ "$trim" == //* || "$trim" == \** || "$trim" == /\** ]] && continue

      if ! ada_di_utang "$kode" "$nama_file" "$baris"; then
        echo "PELANGGARAN [${kode}] ${tampil_file}:${no_baris} — ${penjelasan}" >&2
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

# THIN-UI-04: Jaringan di luar daftar izin eksplisit (KlienSinkronHttps.kt).
periksa_pola "THIN-UI-04" \
  "jaringan dilarang di luar KlienSinkronHttps.kt" \
  'java\.net\.HttpURLConnection|java\.net\.URL|java\.net\.Socket|\bokhttp3\b|\bretrofit2\b' \
  "$IZIN_JARINGAN"

# THIN-UI-05: Parsing JSON/protokol di Kotlin di luar KlienSinkronHttps.kt.
periksa_pola "THIN-UI-05" \
  "parsing JSON/protokol dilarang di UI Kotlin" \
  'org\.json\.JSONObject|org\.json\.JSONArray|JSONObject\(|JSONArray\(' \
  "$IZIN_JARINGAN"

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
