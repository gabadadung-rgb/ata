#!/usr/bin/env bash
# Penjaga ketat arsitektur "Rust Core, Thin UI" untuk kode Kotlin Android.
# Prinsip tolak secara bawaan (fail-closed):
# - Memindai SELURUH berkas *.kt (tanpa peduli huruf besar/kecil) di bawah android/.
# - Pengecualian test HANYA untuk source set asli: segmen "src" PERTAMA pada jalur
#   harus diikuti tepat oleh "test" atau "androidTest". Folder src/test di dalam
#   src/main tetap dipindai.
# - Folder hasil build hanya dikecualikan bila berkas TIDAK dilacak git.
# - Symlink di bawah direktori pindai (android/) = GAGAL.
# - Penghapusan komentar memakai lexer Kotlin (string "...", """...""", ${}, literal char,
#   komentar // dan /* ... */ bersarang). Komentar/string tak tertutup = GAGAL.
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

# Cek source set test asli: segmen "src" PERTAMA wajib diikuti "test" atau "androidTest".
adalah_source_set_test() {
  local rel="$1"
  local bagian=()
  IFS='/' read -r -a bagian <<< "$rel"
  local i
  for ((i = 0; i < ${#bagian[@]}; i++)); do
    if [[ "${bagian[$i]}" == "src" ]]; then
      local next="${bagian[$((i + 1))]:-}"
      if [[ "$next" == "test" || "$next" == "androidTest" ]]; then
        return 0
      fi
      return 1
    fi
  done
  return 1
}

# 3) Kumpulkan seluruh *.kt (case-insensitive) dengan pengecualian eksplisit saja.
berkas_list=()
while IFS= read -r -d '' f; do
  rel="${f#"${TARGET_ROOT}/"}"
  if [[ "$MODE_ANDROID" -eq 1 ]]; then
    if adalah_source_set_test "$rel"; then
      continue
    fi
    if [[ "/$rel" == */build/* && -z "${DILACAK_GIT[$rel]:-}" ]]; then
      continue
    fi
  fi
  berkas_list+=("$f")
done < <(find "$SCAN_DIR" -type f -iname "*.kt" -print0 | sort -z)

# 4) Pra-proses setiap berkas dengan lexer Kotlin untuk menghapus komentar secara akurat
# sambil mempertahankan nomor baris. Komentar atau string tidak tertutup = GAGAL.
CACHE_BERSIH="$(mktemp -d)"
trap 'rm -rf "$CACHE_BERSIH"' EXIT

declare -A BERKAS_BERSIH=()
hapus_komentar_kotlin() {
  local src="$1"
  local dst="$2"
  python3 - "$src" "$dst" << 'PY'
import sys

class ParseError(Exception):
    pass

src_path, dst_path = sys.argv[1], sys.argv[2]
with open(src_path, "r", encoding="utf-8") as fh:
    text = fh.read()

n = len(text)
i = 0
out = []

def emit_space_keep_nl(ch):
    out.append("\n" if ch == "\n" else " ")

def scan_block_comment():
    global i
    # posisi awal berada di '/*'
    out.append("  ")
    i += 2
    depth = 1
    while i < n and depth > 0:
        if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
            out.append("  ")
            i += 2
            depth += 1
        elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
            out.append("  ")
            i += 2
            depth -= 1
        else:
            emit_space_keep_nl(text[i])
            i += 1
    if depth != 0:
        raise ParseError("komentar blok /* tidak tertutup")

def scan_raw_string():
    global i
    out.append('"""')
    i += 3
    while i < n:
        if text[i] == "$" and i + 1 < n and text[i + 1] == "{":
            out.append("${")
            i += 2
            scan_code(end_on_brace=True)
        elif text[i:i + 3] == '"""':
            # Konsumsi seluruh tanda kutip beruntun penutup raw string sesuai aturan Kotlin.
            j = i + 3
            while j < n and text[j] == '"':
                j += 1
            out.append(text[i:j])
            i = j
            return
        else:
            out.append(text[i])
            i += 1
    raise ParseError('string raw """ tidak tertutup')

def scan_normal_string():
    global i
    out.append('"')
    i += 1
    while i < n:
        ch = text[i]
        if ch == "\\":
            if i + 1 >= n:
                raise ParseError('escape di akhir string " tidak tertutup')
            out.append(text[i:i + 2])
            i += 2
        elif ch == "$" and i + 1 < n and text[i + 1] == "{":
            out.append("${")
            i += 2
            scan_code(end_on_brace=True)
        elif ch == '"':
            out.append('"')
            i += 1
            return
        elif ch == "\n":
            raise ParseError('string " tidak tertutup sebelum akhir baris')
        else:
            out.append(ch)
            i += 1
    raise ParseError('string " tidak tertutup')

def scan_char_literal():
    global i
    out.append("'")
    i += 1
    if i >= n:
        raise ParseError("literal char ' tidak tertutup")
    if text[i] == "\\":
        if i + 1 >= n:
            raise ParseError("escape pada literal char ' tidak tertutup")
        if text[i + 1] == "u" and i + 5 < n:
            out.append(text[i:i + 6])
            i += 6
        else:
            out.append(text[i:i + 2])
            i += 2
    else:
        if text[i] == "\n":
            raise ParseError("literal char ' tidak tertutup sebelum akhir baris")
        out.append(text[i])
        i += 1
    if i >= n or text[i] != "'":
        raise ParseError("literal char ' tidak tertutup")
    out.append("'")
    i += 1

def scan_code(end_on_brace=False):
    global i
    brace_depth = 0
    while i < n:
        ch = text[i]
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                out.append(" ")
                i += 1
        elif ch == "/" and i + 1 < n and text[i + 1] == "*":
            scan_block_comment()
        elif text[i:i + 3] == '"""':
            scan_raw_string()
        elif ch == '"':
            scan_normal_string()
        elif ch == "'":
            scan_char_literal()
        elif end_on_brace and ch == "{":
            brace_depth += 1
            out.append("{")
            i += 1
        elif end_on_brace and ch == "}":
            if brace_depth == 0:
                out.append("}")
                i += 1
                return
            brace_depth -= 1
            out.append("}")
            i += 1
        else:
            out.append(ch)
            i += 1
    if end_on_brace:
        raise ParseError("ekspresi template ${ tidak tertutup")

try:
    scan_code(end_on_brace=False)
except ParseError as exc:
    sys.stderr.write(f"{exc}\n")
    sys.exit(2)

with open(dst_path, "w", encoding="utf-8") as fh:
    fh.write("".join(out))
PY
}

idx=0
for f in "${berkas_list[@]}"; do
  rel_file="${f#"${TARGET_ROOT}/"}"
  dst="${CACHE_BERSIH}/${idx}.kt"
  idx=$((idx + 1))
  if err_msg="$(hapus_komentar_kotlin "$f" "$dst" 2>&1)"; then
    BERKAS_BERSIH["$f"]="$dst"
  else
    echo "PELANGGARAN [THIN-UI-PARSE] ${rel_file}: ${err_msg}" >&2
    pelanggaran=$((pelanggaran + 1))
  fi
done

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
    local rel_file bersih
    rel_file="${f#"${TARGET_ROOT}/"}"
    if [[ -n "$jalur_izin" && "$rel_file" == "$jalur_izin" ]]; then
      continue
    fi
    bersih="${BERKAS_BERSIH[$f]:-}"
    [[ -z "$bersih" ]] && continue

    local hasil_grep
    hasil_grep="$(grep -En "$pola" "$bersih" || true)"
    [[ -z "$hasil_grep" ]] && continue

    while IFS= read -r cocok; do
      local no_baris="${cocok%%:*}"
      local baris="${cocok#*:}"
      local trim="${baris#"${baris%%[![:space:]]*}"}"
      [[ -z "$trim" ]] && continue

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
  'BigDecimal|\.toDouble\(|\.toFloat\(|\bFloat\b|\bDouble\b|bagiBulat|[*/%][[:space:]]*1_?000L|\b1_?000L\b|\.sum\(\)|\.sumOf[[:space:]]*\{|\+=[[:space:]]*[A-Za-z0-9_]*(harga|price|jumlah|qty|stok|stock|total|subtotal|diskon|discount|bayar|paid|kembalian|change|satuan|unit|nominal|rp|milli|isi|conversion)|\b(harga|price|jumlah|qty|stok|stock|total|subtotal|diskon|discount|bayar|paid|kembalian|change|satuan|unit|nominal|rp|milli|isi|conversion)[A-Za-z0-9_]*[[:space:]]*([+*/]|\+=|-=|-[^>])|=[[:space:]]*[A-Za-z_][A-Za-z0-9_]*[[:space:]]*[*/][[:space:]]*[A-Za-z0-9_]+|^[[:space:]]*[*/][[:space:]]*[A-Za-z0-9_]*(harga|price|jumlah|qty|stok|stock|total|subtotal|diskon|discount|bayar|paid|kembalian|change|satuan|unit|nominal|rp|milli|isi|conversion)|\$\{[^}]*[A-Za-z0-9_][[:space:]]*[*/][[:space:]]*[A-Za-z0-9_]'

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
