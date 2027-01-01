#!/usr/bin/env bash
set -euo pipefail

# Skrip ini dijalankan dari direktori kerja `android/` oleh
# reactivecircus/android-emulator-runner melalui satu baris:
#   bash ../scripts/tes-emulator-android.sh
# sehingga seluruh perintah berjalan dalam satu sesi bash yang konsisten.

./gradlew --no-daemon :app:connectedDebugAndroidTest

OUTPUT_DIR="app/build/outputs/connected_android_test_additional_output/debugAndroidTest/connected"
if [[ ! -d "$OUTPUT_DIR" ]]; then
  echo "GAGAL: folder additionalTestOutputDir tidak ditemukan: ${OUTPUT_DIR}" >&2
  exit 1
fi

echo "Isi ${OUTPUT_DIR}:"
find "$OUTPUT_DIR" -maxdepth 3 -ls

for nama in \
  01_masuk_awal.png \
  02_daftar_akun.png \
  03_buka_kasir.png \
  04_shift_dibuka.png \
  05_daftar_akun_terbuka.png \
  06_keypad_pin.png \
  07_pin_salah.png \
  08_terkunci.png; do
  ditemukan="$(find "$OUTPUT_DIR" -type f -name "$nama" -size +0c -print -quit)"
  if [[ -z "$ditemukan" ]]; then
    echo "GAGAL: screenshot tidak ditemukan atau kosong di ${OUTPUT_DIR}: ${nama}" >&2
    exit 1
  fi
done

echo "OK: seluruh 8 screenshot emulator ditemukan dan tidak kosong di ${OUTPUT_DIR}."
