#!/usr/bin/env bash
# Pemeriksa pesan commit dan deskripsi Pull Request.
# Dipakai bersama oleh hook commit-msg, gate.sh penuh, dan GitHub Actions
# agar aturan larangan co-author selalu sama di semua tempat.
set -euo pipefail

POLA_TERLARANG='Co-Authored-By|Generated with|Claude-Session'

pemakaian() {
  echo "Pemakaian:" >&2
  echo "  $0 --file <path-file-pesan>" >&2
  echo "  $0 --range <rentang-git>" >&2
  echo "  $0 --stdin <label>" >&2
  exit 1
}

cek_teks() {
  local label="$1"
  local isi="$2"
  local temuan=""

  if temuan="$(printf '%s\n' "$isi" | grep -Ein "$POLA_TERLARANG" || true)"; then
    if [[ -n "$temuan" ]]; then
      echo "DITOLAK: ${label} mengandung teks yang dilarang oleh kontrak kerja:" >&2
      printf '%s\n' "$temuan" >&2
      echo "Hapus baris Co-Authored-By, Generated with, atau Claude-Session." >&2
      return 1
    fi
  fi
  return 0
}

if [[ $# -ne 2 ]]; then
  pemakaian
fi

MODE="$1"
ARG="$2"

case "$MODE" in
  --file)
    if [[ ! -f "$ARG" ]]; then
      echo "File pesan commit tidak ditemukan: $ARG" >&2
      exit 1
    fi
    ISI="$(cat "$ARG")"
    cek_teks "Pesan commit" "$ISI"
    ;;
  --range)
    # Periksa setiap commit dalam rentang git yang diberikan.
    mapfile -t DAFTAR_SHA < <(git rev-list "$ARG")
    if [[ ${#DAFTAR_SHA[@]} -eq 0 ]]; then
      echo "Tidak ada commit yang diperiksa untuk rentang: $ARG"
      exit 0
    fi
    GAGAL=0
    for sha in "${DAFTAR_SHA[@]}"; do
      PESAN="$(git log -n 1 --format=%B "$sha")"
      if ! cek_teks "Commit ${sha:0:7}" "$PESAN"; then
        GAGAL=1
      fi
    done
    exit "$GAGAL"
    ;;
  --stdin)
    ISI="$(cat)"
    cek_teks "$ARG" "$ISI"
    ;;
  *)
    pemakaian
    ;;
esac
