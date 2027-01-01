#!/usr/bin/env bash
# Pagar daftar izin folder dan jenis berkas (PR-K1).
# Menolak semua folder tingkat atas, berkas akar, dan ekstensi berkas yang tidak
# terdaftar di scripts/ui-target.conf (termasuk C#, XAML, Java, Objective-C, HTML,
# dan bahasa UI lain apa pun). Tidak pernah dilewati walau folder UI belum ada.
#
# Pemakaian:
#   ./scripts/cek-daftar-izin-berkas.sh [berkas_conf] [berkas_daftar_file]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

CONF="${1:-${ROOT}/scripts/ui-target.conf}"
DAFTAR_OVERRIDE="${2:-}"

if [[ ! -f "$CONF" ]]; then
  echo "GAGAL: berkas konfigurasi daftar izin tidak ditemukan: ${CONF}" >&2
  exit 1
fi

dir_izin=""
berkas_akar_izin=""
ekstensi_izin=""
berkas_tanpa_ekstensi_izin=""
berkas_jalur_izin=""

while IFS= read -r baris || [[ -n "$baris" ]]; do
  [[ -z "$baris" || "$baris" == \#* ]] && continue
  kunci="${baris%%=*}"
  nilai="${baris#*=}"
  case "$kunci" in
    dir_izin) dir_izin="$nilai" ;;
    berkas_akar_izin) berkas_akar_izin="$nilai" ;;
    ekstensi_izin) ekstensi_izin="$nilai" ;;
    berkas_tanpa_ekstensi_izin) berkas_tanpa_ekstensi_izin="$nilai" ;;
    berkas_jalur_izin) berkas_jalur_izin="$nilai" ;;
  esac
done < "$CONF"

ada_di_daftar() {
  local target="$1"
  local daftar="$2"
  local item
  for item in $daftar; do
    if [[ "$item" == "$target" ]]; then
      return 0
    fi
  done
  return 1
}

gagal=0
periksa_satu() {
  local jalur="$1"
  [[ -z "$jalur" ]] && return 0

  if [[ "$jalur" != */* ]]; then
    if ! ada_di_daftar "$jalur" "$berkas_akar_izin"; then
      echo "GAGAL [DAFTAR-IZIN-AKAR]: berkas akar tidak diizinkan: ${jalur}" >&2
      gagal=1
    fi
    return 0
  fi

  local dir_atas="${jalur%%/*}"
  if ! ada_di_daftar "$dir_atas" "$dir_izin"; then
    echo "GAGAL [DAFTAR-IZIN-FOLDER]: folder '${dir_atas}/' tidak diizinkan (${jalur})" >&2
    gagal=1
  fi

  if ada_di_daftar "$jalur" "$berkas_tanpa_ekstensi_izin"; then
    return 0
  fi

  if ada_di_daftar "$jalur" "$berkas_jalur_izin"; then
    return 0
  fi

  local nama="${jalur##*/}"
  if [[ "$nama" == *.* ]]; then
    local ext=".${nama##*.}"
    local ext_kecil="${ext,,}"
    if ! ada_di_daftar "$ext_kecil" "$ekstensi_izin"; then
      echo "GAGAL [DAFTAR-IZIN-EXT]: jenis berkas '${ext_kecil}' tidak diizinkan (${jalur})" >&2
      gagal=1
    fi
    if [[ ( "$ext_kecil" == ".kt" || "$ext_kecil" == ".kts" ) && "$dir_atas" != "android" ]]; then
      echo "GAGAL [DAFTAR-IZIN-LOKASI-KT]: berkas '${ext_kecil}' hanya diizinkan di bawah android/ (${jalur})" >&2
      gagal=1
    fi
  else
    echo "GAGAL [DAFTAR-IZIN-EXT]: berkas tanpa ekstensi tidak terdaftar: ${jalur}" >&2
    gagal=1
  fi
}

if [[ -n "$DAFTAR_OVERRIDE" ]]; then
  while IFS= read -r jalur || [[ -n "$jalur" ]]; do
    periksa_satu "$jalur"
  done < "$DAFTAR_OVERRIDE"
else
  while IFS= read -r jalur || [[ -n "$jalur" ]]; do
    periksa_satu "$jalur"
  done < <(git ls-files)
fi

if [[ "$gagal" -ne 0 ]]; then
  echo "Perbarui scripts/ui-target.conf hanya dengan persetujuan tertulis pemilik proyek." >&2
  exit 1
fi

echo "OK: seluruh folder dan jenis berkas sesuai daftar izin (${CONF})."
