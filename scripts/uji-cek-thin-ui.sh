#!/usr/bin/env bash
# Tes jebakan otomatis untuk scripts/cek-thin-ui.sh.
# Membuktikan setiap aturan (THIN-UI-01 s.d. THIN-UI-07) benar-benar MENOLAK pelanggaran,
# sementara Kotlin tipis murni dan file jaringan yang diizinkan tetap LOLOS.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PENJAGA="${ROOT}/scripts/cek-thin-ui.sh"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

UTANG_KOSONG="${TMP_DIR}/utang_kosong.txt"
: > "$UTANG_KOSONG"

wajib_gagal() {
  local kode="$1"
  local nama_file="$2"
  local isi="$3"
  local sub="$TMP_DIR/kasus_${kode}"
  mkdir -p "$sub"
  printf '%s\n' "$isi" > "${sub}/${nama_file}"

  local out
  if out="$("$PENJAGA" "$sub" "$UTANG_KOSONG" 2>&1)"; then
    echo "GAGAL TES JEBAKAN [${kode}]: penjaga seharusnya menolak, tetapi malah lolos!" >&2
    exit 1
  fi
  if [[ "$out" != *"[${kode}]"* ]]; then
    echo "GAGAL TES JEBAKAN [${kode}]: keluar gagal tetapi tidak menyebut kode [${kode}]:" >&2
    echo "$out" >&2
    exit 1
  fi
  echo "  [OK] jebakan ${kode} tertangkap"
}

# 1) Uji negatif: tiap aturan wajib tertangkap.
wajib_gagal "THIN-UI-01" "LayarUji.kt" 'val harga: Double = 10.5'
wajib_gagal "THIN-UI-02" "LayarUji.kt" 'val salah = teks.contains("harga_beli")'
wajib_gagal "THIN-UI-03" "LayarUji.kt" 'import android.database.sqlite.SQLiteDatabase'
wajib_gagal "THIN-UI-04" "LayarUji.kt" 'import java.net.HttpURLConnection'
wajib_gagal "THIN-UI-05" "LayarUji.kt" 'val obj = JSONObject(raw)'
wajib_gagal "THIN-UI-06" "LayarUji.kt" 'Text(text = item.name.take(14))'
wajib_gagal "THIN-UI-07" "LayarUji.kt" 'if (user.role == "owner") tampilkan()'

# 2) Uji positif: Kotlin tipis murni + file jaringan yang diizinkan wajib lolos.
SUB_OK="${TMP_DIR}/kasus_ok"
mkdir -p "$SUB_OK"
cat > "${SUB_OK}/LayarBersih.kt" << 'EOF'
// Hanya merender state dari Rust dan mengirim kejadian mentah.
fun LayarBersih(nama: String, onKlik: () -> Unit) {
    println(nama)
    onKlik()
}
EOF
cat > "${SUB_OK}/KlienSinkronHttps.kt" << 'EOF'
import java.net.HttpURLConnection
import org.json.JSONObject
class KlienSinkronHttps
EOF
"$PENJAGA" "$SUB_OK" "$UTANG_KOSONG" > /dev/null
echo "  [OK] uji positif (UI tipis + KlienSinkronHttps yang diizinkan) lolos"

# 3) Uji terhadap kode Kotlin repo asli memakai daftar utang saat ini.
"$PENJAGA" "${ROOT}/android/app/src/main/java/id/ata/kasir" "${ROOT}/scripts/thin-ui-utang.txt" > /dev/null
echo "  [OK] repositori asli sesuai daftar utang sementara"
echo "OK: seluruh tes jebakan cek-thin-ui lulus."
