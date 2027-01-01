#!/usr/bin/env bash
# Tes jebakan otomatis untuk scripts/cek-thin-ui.sh.
# Membuktikan setiap aturan (THIN-UI-01 s.d. THIN-UI-07) benar-benar MENOLAK pelanggaran,
# termasuk hitungan biasa (+ - * / += sum sumOf), nama variabel tersamar ("harga * jumlah"),
# dan validasi nilai isian di Kotlin, sementara UI tipis murni tetap LOLOS.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PENJAGA="${ROOT}/scripts/cek-thin-ui.sh"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

UTANG_KOSONG="${TMP_DIR}/utang_kosong.txt"
: > "$UTANG_KOSONG"

wajib_gagal() {
  local label="$1"
  local kode="$2"
  local nama_file="$3"
  local isi="$4"
  local sub="$TMP_DIR/kasus_${label}"
  mkdir -p "$sub"
  printf '%s\n' "$isi" > "${sub}/${nama_file}"

  local out
  if out="$("$PENJAGA" "$sub" "$UTANG_KOSONG" 2>&1)"; then
    echo "GAGAL TES JEBAKAN [${label}]: penjaga seharusnya menolak, tetapi malah lolos!" >&2
    exit 1
  fi
  if [[ "$out" != *"[${kode}]"* ]]; then
    echo "GAGAL TES JEBAKAN [${label}]: keluar gagal tetapi tidak menyebut kode [${kode}]:" >&2
    echo "$out" >&2
    exit 1
  fi
  echo "  [OK] jebakan ${label} (${kode}) tertangkap"
}

# 1) Uji negatif: tiap aturan + hitungan biasa + variabel tersamar + validasi isian.
wajib_gagal "01_float" "THIN-UI-01" "LayarUji.kt" 'val harga: Double = 10.5'
wajib_gagal "01_tersamar_kali" "THIN-UI-01" "LayarUji.kt" 'val hasil = x * y'
wajib_gagal "01_tersamar_bagi" "THIN-UI-01" "LayarUji.kt" 'val hasil = a / b'
wajib_gagal "01_tambah_harga" "THIN-UI-01" "LayarUji.kt" 'val baru = totalBayar + 500'
wajib_gagal "01_kurang_stok" "THIN-UI-01" "LayarUji.kt" 'val sisa = stokAwal - 1'
wajib_gagal "01_plus_eq" "THIN-UI-01" "LayarUji.kt" 'totalHarga += nominal'
wajib_gagal "01_sum" "THIN-UI-01" "LayarUji.kt" 'val s = daftar.sum()'
wajib_gagal "01_sumof" "THIN-UI-01" "LayarUji.kt" 'val s = baris.sumOf { it.nilai }'
wajib_gagal "02_modal" "THIN-UI-02" "LayarUji.kt" 'val salah = teks.contains("harga_beli")'
wajib_gagal "02_validasi_harga" "THIN-UI-02" "LayarUji.kt" 'if (hargaInput <= 0) error("salah")'
wajib_gagal "02_validasi_isi" "THIN-UI-02" "LayarUji.kt" 'if (isiDus < 1) error("salah")'
wajib_gagal "03_sqlite" "THIN-UI-03" "LayarUji.kt" 'import android.database.sqlite.SQLiteDatabase'
wajib_gagal "04_jaringan" "THIN-UI-04" "LayarUji.kt" 'import java.net.HttpURLConnection'
wajib_gagal "05_json" "THIN-UI-05" "LayarUji.kt" 'val obj = JSONObject(raw)'
wajib_gagal "06_take" "THIN-UI-06" "LayarUji.kt" 'Text(text = item.name.take(14))'
wajib_gagal "06_substring_before" "THIN-UI-06" "LayarUji.kt" 'Text(text = namaBarang.substringBefore(" ("))'
wajib_gagal "06_substring_after" "THIN-UI-06" "LayarUji.kt" 'Text(text = item.name.substringAfter(" "))'
wajib_gagal "07_role" "THIN-UI-07" "LayarUji.kt" 'if (user.role == "owner") tampilkan()'
wajib_gagal "08_tanggal_bisnis_rumus" "THIN-UI-08" "LayarUji.kt" 'val nilai = hari.year * 10_000 + hari.monthValue * 100 + hari.dayOfMonth'
wajib_gagal "08_local_date_now" "THIN-UI-08" "LayarUji.kt" 'val tgl = LocalDate.now(ZoneId.of("Asia/Jakarta"))'
wajib_gagal "09_math_abs" "THIN-UI-09" "LayarUji.kt" 'import kotlin.math.abs'
wajib_gagal "09_selisih_banding" "THIN-UI-09" "LayarUji.kt" 'if (selisih > 0L) "Lebih"'

# 2) Uji positif: Kotlin tipis murni + file jaringan yang diizinkan + lambda -> wajib lolos.
SUB_OK="${TMP_DIR}/kasus_ok"
mkdir -p "$SUB_OK"
cat > "${SUB_OK}/LayarBersih.kt" << 'EOF'
// Hanya merender state dari Rust dan mengirim kejadian mentah.
fun LayarBersih(namaBarang: String, onKirim: (Long?) -> Unit) {
    val cb = { nominalRp: Long? -> onKirim(nominalRp) }
    val catatan = "Pastikan Gula Pasir tampil utuh."
    println(namaBarang)
    println(catatan)
    cb(null)
}
EOF
cat > "${SUB_OK}/KlienSinkronHttps.kt" << 'EOF'
import java.net.HttpURLConnection
import org.json.JSONObject
class KlienSinkronHttps
EOF
"$PENJAGA" "$SUB_OK" "$UTANG_KOSONG" > /dev/null
echo "  [OK] uji positif (UI tipis + lambda -> + KlienSinkronHttps yang diizinkan) lolos"

# 2b) Uji negatif pemindaian rekursif default android/*/src/{main,debug,release} untuk semua paket.
wajib_gagal_akar() {
  local label="$1"
  local kode="$2"
  local rel_path="$3"
  local isi="$4"
  local akar="$TMP_DIR/akar_${label}"
  mkdir -p "${akar}/scripts" "$(dirname "${akar}/${rel_path}")"
  : > "${akar}/scripts/thin-ui-utang.txt"
  printf '%s\n' "$isi" > "${akar}/${rel_path}"

  local out
  if out="$(ATA_THIN_UI_ROOT="$akar" "$PENJAGA" 2>&1)"; then
    echo "GAGAL TES JEBAKAN [${label}]: penjaga seharusnya menolak ${rel_path}, tetapi malah lolos!" >&2
    exit 1
  fi
  if [[ "$out" != *"[${kode}]"* ]]; then
    echo "GAGAL TES JEBAKAN [${label}]: keluar gagal tetapi tidak menyebut kode [${kode}]:" >&2
    echo "$out" >&2
    exit 1
  fi
  echo "  [OK] jebakan ${label} (${kode}) tertangkap di ${rel_path}"
}

wajib_gagal_akar "folder_dalam" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/ui/masuk/komponen/dalem/BurukDalam.kt" \
  'val harga: Double = 10.5'
wajib_gagal_akar "debug_variant" "THIN-UI-07" \
  "android/app/src/debug/java/id/ata/kasir/BurukDebug.kt" \
  'if (user.role == "owner") tampilkan()'
wajib_gagal_akar "release_variant" "THIN-UI-02" \
  "android/app/src/release/java/id/ata/kasir/BurukRelease.kt" \
  'if (hargaInput <= 0) error("salah")'
wajib_gagal_akar "paket_lain" "THIN-UI-05" \
  "android/app/src/main/java/com/lain/fitur/BurukPaket.kt" \
  'val obj = JSONObject(raw)'
wajib_gagal_akar "modul_lain" "THIN-UI-03" \
  "android/modul-lain/src/main/kotlin/org/contoh/BurukModul.kt" \
  'import android.database.sqlite.SQLiteDatabase'

# 3) Uji terhadap kode Kotlin repo asli bila direktori Kotlin sudah ada.
if [[ -d "${ROOT}/android" ]]; then
  "$PENJAGA" > /dev/null
  echo "  [OK] repositori asli sesuai daftar utang sementara"
else
  echo "  [OK] direktori Kotlin tidak ada (belum dibuat); semua tes jebakan tetap lulus"
fi
echo "OK: seluruh tes jebakan cek-thin-ui lulus."
