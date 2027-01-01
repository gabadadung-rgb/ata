#!/usr/bin/env bash
# Tes jebakan otomatis untuk scripts/cek-thin-ui.sh dan lokasi .kt/.kts di cek-daftar-izin-berkas.sh.
# Membuktikan setiap aturan (THIN-UI-01 s.d. THIN-UI-09), symlink, jalur lengkap pengecualian,
# komentar /* */ inline, serta pengecualian eksplisit saja benar-benar bekerja.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PENJAGA="${ROOT}/scripts/cek-thin-ui.sh"
CEK_IZIN="${ROOT}/scripts/cek-daftar-izin-berkas.sh"
CONF="${ROOT}/scripts/ui-target.conf"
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

# 2) Uji positif: Kotlin tipis murni + lambda + satu jalur lengkap KlienSinkronHttps.kt -> wajib lolos.
SUB_OK="${TMP_DIR}/kasus_ok"
mkdir -p "${SUB_OK}/scripts" "${SUB_OK}/android/app/src/main/java/id/ata/kasir"
: > "${SUB_OK}/scripts/thin-ui-utang.txt"
cat > "${SUB_OK}/android/app/src/main/java/id/ata/kasir/LayarBersih.kt" << 'EOF'
// Hanya merender state dari Rust dan mengirim kejadian mentah.
fun LayarBersih(namaBarang: String, onKirim: (Long?) -> Unit) {
    val cb = { nominalRp: Long? -> onKirim(nominalRp) }
    val catatan = "Pastikan Gula Pasir tampil utuh." /* komentar x * y */
    println(namaBarang)
    println(catatan)
    cb(null)
}
EOF
cat > "${SUB_OK}/android/app/src/main/java/id/ata/kasir/KlienSinkronHttps.kt" << 'EOF'
import java.net.HttpURLConnection
import org.json.JSONObject
class KlienSinkronHttps
EOF
# Pengecualian eksplisit: src/test/, src/androidTest/, dan build/ tidak dilacak git.
mkdir -p "${SUB_OK}/android/app/src/test/java/id/ata" \
         "${SUB_OK}/android/app/src/androidTest/java/id/ata" \
         "${SUB_OK}/android/app/build/generated"
printf 'val x = a * b\n' > "${SUB_OK}/android/app/src/test/java/id/ata/Tes.kt"
printf 'val x = a * b\n' > "${SUB_OK}/android/app/src/androidTest/java/id/ata/TesInstr.kt"
printf 'val x = a * b\n' > "${SUB_OK}/android/app/build/generated/HasilBuild.kt"
"$PENJAGA" "$SUB_OK" "${SUB_OK}/scripts/thin-ui-utang.txt" > /dev/null
echo "  [OK] uji positif (UI tipis + jalur resmi KlienSinkronHttps.kt + src/test + src/androidTest + build tak dilacak) lolos"

# 3) Uji negatif pemindaian menyeluruh android/ (tolak secara bawaan).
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
  if out="$("$PENJAGA" "$akar" "${akar}/scripts/thin-ui-utang.txt" 2>&1)"; then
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
wajib_gagal_akar "src_toko" "THIN-UI-01" \
  "android/app/src/toko/java/id/ata/kasir/Toko.kt" \
  'val x = a * b'
wajib_gagal_akar "src_latihan" "THIN-UI-01" \
  "android/app/src/latihan/java/id/ata/kasir/Latihan.kt" \
  'val x = a * b'
wajib_gagal_akar "modul_bertingkat" "THIN-UI-01" \
  "android/fitur/bayar/src/main/kotlin/id/ata/Bayar.kt" \
  'val x = a * b'
wajib_gagal_akar "app_kotlin" "THIN-UI-01" \
  "android/app/kotlin/A.kt" \
  'val x = a * b'
wajib_gagal_akar "ext_kapital" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/A.KT" \
  'val x = a * b'
wajib_gagal_akar "klien_palsu" "THIN-UI-04" \
  "android/app/src/main/java/com/palsu/KlienSinkronHttps.kt" \
  'import java.net.HttpURLConnection'
wajib_gagal_akar "komentar_awal_baris" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/Komentar.kt" \
  '/* ok */ val x = a * b'

# 4) Uji symlink di bawah android/ wajib GAGAL.
AKAR_SYM="${TMP_DIR}/akar_symlink"
mkdir -p "${AKAR_SYM}/scripts" "${AKAR_SYM}/android/app/src/main/java/id/ata/kasir"
: > "${AKAR_SYM}/scripts/thin-ui-utang.txt"
printf 'val aman = 1\n' > "${TMP_DIR}/berkas_luar.kt"
ln -s "${TMP_DIR}/berkas_luar.kt" "${AKAR_SYM}/android/app/src/main/java/id/ata/kasir/Tautan.kt"
if out_sym="$("$PENJAGA" "$AKAR_SYM" "${AKAR_SYM}/scripts/thin-ui-utang.txt" 2>&1)"; then
  echo "GAGAL TES JEBAKAN [symlink]: symlink di bawah android/ seharusnya ditolak!" >&2
  exit 1
fi
if [[ "$out_sym" != *"[THIN-UI-SYMLINK]"* ]]; then
  echo "GAGAL TES JEBAKAN [symlink]: keluar gagal tetapi tidak menyebut [THIN-UI-SYMLINK]:" >&2
  echo "$out_sym" >&2
  exit 1
fi
echo "  [OK] jebakan symlink (THIN-UI-SYMLINK) tertangkap"

# 5) Uji berkas bernama build/ yang DILACAK git tetap wajib dipindai.
AKAR_BUILD="${TMP_DIR}/akar_build_tracked"
mkdir -p "${AKAR_BUILD}/scripts" "${AKAR_BUILD}/android/app/build/src"
: > "${AKAR_BUILD}/scripts/thin-ui-utang.txt"
printf 'val x = a * b\n' > "${AKAR_BUILD}/android/app/build/src/Dilacak.kt"
git -C "$AKAR_BUILD" init -q
git -C "$AKAR_BUILD" add android/app/build/src/Dilacak.kt
if out_b="$("$PENJAGA" "$AKAR_BUILD" "${AKAR_BUILD}/scripts/thin-ui-utang.txt" 2>&1)"; then
  echo "GAGAL TES JEBAKAN [build_tracked]: berkas dilacak git di build/ seharusnya tetap dipindai!" >&2
  exit 1
fi
if [[ "$out_b" != *"[THIN-UI-01]"* ]]; then
  echo "GAGAL TES JEBAKAN [build_tracked]: tidak menyebut [THIN-UI-01]:" >&2
  echo "$out_b" >&2
  exit 1
fi
echo "  [OK] jebakan build_tracked (THIN-UI-01) tertangkap"

# 6) Uji pencocokan thin-ui-utang.txt wajib jalur relatif lengkap (bukan nama berkas).
AKAR_UTANG="${TMP_DIR}/akar_utang_jalur"
mkdir -p "${AKAR_UTANG}/scripts" "${AKAR_UTANG}/android/app/src/main/java/com/palsu"
printf 'THIN-UI-01:android/app/src/main/java/id/ata/kasir/Sama.kt:val x = a * b\n' > "${AKAR_UTANG}/scripts/thin-ui-utang.txt"
printf 'val x = a * b\n' > "${AKAR_UTANG}/android/app/src/main/java/com/palsu/Sama.kt"
if out_u="$("$PENJAGA" "$AKAR_UTANG" "${AKAR_UTANG}/scripts/thin-ui-utang.txt" 2>&1)"; then
  echo "GAGAL TES JEBAKAN [utang_jalur_penuh]: nama berkas sama di jalur lain seharusnya DITOLAK!" >&2
  exit 1
fi
if [[ "$out_u" != *"[THIN-UI-01]"* ]]; then
  echo "GAGAL TES JEBAKAN [utang_jalur_penuh]: tidak menyebut [THIN-UI-01]:" >&2
  echo "$out_u" >&2
  exit 1
fi
echo "  [OK] jebakan utang_jalur_penuh (THIN-UI-01) tertangkap"

# 7) Uji .kt/.kts di luar android/ wajib GAGAL di cek-daftar-izin-berkas.sh.
for jalur_luar in "server/A.kt" "crates/ata-core/src/B.kts" "docs/C.KT"; do
  daftar_luar="${TMP_DIR}/daftar_luar.txt"
  printf '%s\n' "$jalur_luar" > "$daftar_luar"
  if out_l="$("$CEK_IZIN" "$CONF" "$daftar_luar" 2>&1)"; then
    echo "GAGAL TES JEBAKAN [kt_luar_android]: ${jalur_luar} seharusnya ditolak!" >&2
    exit 1
  fi
  if [[ "$out_l" != *"[DAFTAR-IZIN-LOKASI-KT]"* ]]; then
    echo "GAGAL TES JEBAKAN [kt_luar_android]: tidak menyebut [DAFTAR-IZIN-LOKASI-KT] untuk ${jalur_luar}:" >&2
    echo "$out_l" >&2
    exit 1
  fi
  echo "  [OK] jebakan kt_luar_android (DAFTAR-IZIN-LOKASI-KT) tertangkap di ${jalur_luar}"
done

# 7a) Uji izin jalur lengkap: gradlew, gradle-wrapper.jar, dan 5 font Plus Jakarta Sans lolos,
#     sedangkan .ttf/.jar/.bat/tanpa-ekstensi lain tetap GAGAL.
daftar_jalur_ok="${TMP_DIR}/daftar_jalur_ok.txt"
cat <<'EOF' > "$daftar_jalur_ok"
android/gradlew
android/gradle/wrapper/gradle-wrapper.jar
android/app/src/main/res/font/plus_jakarta_sans_regular.ttf
android/app/src/main/res/font/plus_jakarta_sans_medium.ttf
android/app/src/main/res/font/plus_jakarta_sans_semibold.ttf
android/app/src/main/res/font/plus_jakarta_sans_bold.ttf
android/app/src/main/res/font/plus_jakarta_sans_extrabold.ttf
android/app/src/main/res/font/plus_jakarta_sans_ofl.txt
EOF
if ! "$CEK_IZIN" "$CONF" "$daftar_jalur_ok" >/dev/null; then
  echo "GAGAL: daftar jalur lengkap yang diizinkan seharusnya lolos!" >&2
  exit 1
fi
echo "  [OK] uji positif berkas_jalur_izin lolos"

for jalur_tolak in \
  "android/app/src/main/res/font/font_lain.ttf" \
  "android/libs/lain.jar" \
  "android/gradlew.bat" \
  "android/skrip_tanpa_ekstensi"; do
  daftar_tolak="${TMP_DIR}/daftar_tolak.txt"
  printf '%s\n' "$jalur_tolak" > "$daftar_tolak"
  if out_t="$("$CEK_IZIN" "$CONF" "$daftar_tolak" 2>&1)"; then
    echo "GAGAL TES JEBAKAN [jalur_ext_tolak]: ${jalur_tolak} seharusnya ditolak!" >&2
    exit 1
  fi
  if [[ "$out_t" != *"[DAFTAR-IZIN-EXT]"* ]]; then
    echo "GAGAL TES JEBAKAN [jalur_ext_tolak]: tidak menyebut [DAFTAR-IZIN-EXT] untuk ${jalur_tolak}:" >&2
    echo "$out_t" >&2
    exit 1
  fi
  echo "  [OK] jebakan jalur_ext_tolak (DAFTAR-IZIN-EXT) tertangkap di ${jalur_tolak}"
done

# 7b) Uji source set test palsu (src/test atau src/androidTest di dalam src/main) wajib tetap dipindai.
wajib_gagal_akar "src_test_palsu_1" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/src/test/Buruk.kt" \
  'val x = a * b'
wajib_gagal_akar "src_test_palsu_2" "THIN-UI-01" \
  "android/app/src/main/java/src/androidTest/Buruk2.kt" \
  'val x = a * b'

# 7c) Uji lexer Kotlin: */ kode, * hargaSatuan, /* dan */ di dalam string, ${}, komentar bersarang, tak tertutup.
wajib_gagal_akar "tutup_komentar_dan_kode" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/TutupKode.kt" \
  '*/ val x = a * b'
wajib_gagal_akar "lanjutan_kali_harga" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/KaliHarga.kt" \
  $'val total = subtotal\n* hargaSatuan'
wajib_gagal_akar "komentar_dalam_string" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/StringKomentar.kt" \
  $'val buka = "/*"\nval x = a * b\nval tutup = "*/"'
wajib_gagal_akar "template_string_kode" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/Template.kt" \
  "$(cat <<'EOF'
val s = "${a * b}"
EOF
)"
wajib_gagal_akar "raw_string_template_kode" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/RawTemplate.kt" \
  "$(cat <<'EOF'
val r = """${/* ok */ harga + 1}"""
EOF
)"
wajib_gagal_akar "komentar_bersarang" "THIN-UI-01" \
  "android/app/src/main/java/id/ata/kasir/Bersarang.kt" \
  '/* luar /* dalam */ tetap */ val x = a * b'
wajib_gagal_akar "komentar_tak_tertutup" "THIN-UI-PARSE" \
  "android/app/src/main/java/id/ata/kasir/TakTutupKomentar.kt" \
  '/* komentar tidak ditutup'
wajib_gagal_akar "string_tak_tertutup" "THIN-UI-PARSE" \
  "android/app/src/main/java/id/ata/kasir/TakTutupString.kt" \
  'val s = "tidak ditutup'
wajib_gagal_akar "raw_string_tak_tertutup" "THIN-UI-PARSE" \
  "android/app/src/main/java/id/ata/kasir/TakTutupRaw.kt" \
  'val s = """tidak ditutup'

# 7d) Uji positif: KDoc berisi contoh hitungan wajib tetap lolos.
AKAR_KDOC="${TMP_DIR}/akar_kdoc_ok"
mkdir -p "${AKAR_KDOC}/scripts" "${AKAR_KDOC}/android/app/src/main/java/id/ata/kasir"
: > "${AKAR_KDOC}/scripts/thin-ui-utang.txt"
cat > "${AKAR_KDOC}/android/app/src/main/java/id/ata/kasir/KdocBersih.kt" << 'EOF'
/**
 * Contoh dokumentasi:
 * val total = harga * jumlah
 * * hargaSatuan
 * val tgl = LocalDate.now()
 * /* komentar bersarang aman */
 */
fun tampilAman(namaBarang: String, tanda: Char = '/') {
    val info = "Gula pasir ${namaBarang} /* bukan komentar */"
    println(info)
    println(tanda)
}
EOF
"$PENJAGA" "$AKAR_KDOC" "${AKAR_KDOC}/scripts/thin-ui-utang.txt" > /dev/null
echo "  [OK] uji positif KDoc berisi contoh hitungan lolos"

# 8) Uji terhadap kode Kotlin repo asli bila direktori android/ sudah ada.
if [[ -d "${ROOT}/android" ]]; then
  "$PENJAGA" > /dev/null
  echo "  [OK] repositori asli sesuai daftar utang sementara"
else
  echo "  [OK] direktori android/ tidak ada (belum dibuat); semua tes jebakan tetap lulus"
fi
echo "OK: seluruh tes jebakan cek-thin-ui lulus."
