#!/usr/bin/env bash
# Membandingkan perubahan branch saat ini terhadap basis main (ATA_MIGRATION_BASE / origin/main):
# 1. Daftar utang scripts/thin-ui-utang.txt TIDAK BOLEH bertambah baris aturannya
#    (berlaku di SEMUA event: pull_request, push, main, dan lokal).
# 2. Perubahan pada file penjaga, daftar utang, gate.sh, AGENTS.md, atau workflow CI
#    wajib ditandai persetujuan pemilik (label PR: disetujui-pemilik-penjaga).
#    - Pada event pull_request: WAJIB aktif (memblokir merge).
#    - Pada event push non-main: label PR tidak tersedia pada payload push sehingga
#      pengecekan label dijalankan di event pull_request (bukan dilonggarkan).
#    - Pada event push ke main (setelah merge): diff terhadap main kosong -> lulus.
#    - Pada lokal (ATA_EVENT_NAME kosong): tetap menolak tanpa persetujuan.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BASIS="${ATA_MIGRATION_BASE:-}"
if [[ -z "$BASIS" ]]; then
  if git rev-parse --verify origin/main >/dev/null 2>&1; then
    BASIS="$(git merge-base origin/main HEAD 2>/dev/null || true)"
  fi
fi

if [[ -z "$BASIS" ]]; then
  echo "OK: tidak ada referensi basis (ATA_MIGRATION_BASE / origin/main); cek perubahan penjaga dilewati."
  exit 0
fi

FILE_UTANG="scripts/thin-ui-utang.txt"
EVENT_NAME="${ATA_EVENT_NAME:-}"
REF_NAME="${ATA_REF_NAME:-}"
PR_ACTION="${ATA_PR_ACTION:-}"
LABEL_SETUJU="${ATA_PENJAGA_DISETUJUI:-false}"

# Pada commit baru (synchronize), label lama TIDAK BOLEH otomatis berlaku.
if [[ "$PR_ACTION" == "synchronize" ]]; then
  LABEL_SETUJU="false"
fi

# 1) Daftar utang tidak boleh bertambah jika sudah ada di basis (SEMUA event).
if git cat-file -e "${BASIS}:${FILE_UTANG}" 2>/dev/null; then
  if [[ -f "$FILE_UTANG" ]]; then
    utang_lama="$(git show "${BASIS}:${FILE_UTANG}" | grep -E '^THIN-UI-' | sort -u || true)"
    utang_baru="$(grep -E '^THIN-UI-' "$FILE_UTANG" | sort -u || true)"
    tambahan="$(comm -13 <(printf '%s\n' "$utang_lama") <(printf '%s\n' "$utang_baru") | sed '/^$/d' || true)"
    if [[ -n "$tambahan" ]]; then
      echo "GAGAL: daftar utang ${FILE_UTANG} BERTAMBAH dibanding basis ${BASIS:0:12}:" >&2
      printf '%s\n' "$tambahan" >&2
      echo "Daftar utang hanya boleh menyusut. Dilarang menambah pengecualian tanpa persetujuan pemilik." >&2
      exit 1
    fi
  fi
fi

# 1b) Daftar utang keamanan (hanya UTANG-TIKET dan PINTU-DB) tidak boleh bertambah
#     di SEMUA event, WALAUPUN berlabel pemilik.
FILE_UTANG_KEAMANAN="scripts/utang-keamanan.txt"
if git cat-file -e "${BASIS}:${FILE_UTANG_KEAMANAN}" 2>/dev/null; then
  if [[ -f "$FILE_UTANG_KEAMANAN" ]]; then
    keam_lama="$(git show "${BASIS}:${FILE_UTANG_KEAMANAN}" | grep -E '^(UTANG-TIKET|PINTU-DB):' | sort -u || true)"
    keam_baru="$(grep -E '^(UTANG-TIKET|PINTU-DB):' "$FILE_UTANG_KEAMANAN" | sort -u || true)"
    tambahan_keam="$(comm -13 <(printf '%s\n' "$keam_lama") <(printf '%s\n' "$keam_baru") | sed '/^$/d' || true)"
    if [[ -n "$tambahan_keam" ]]; then
      echo "GAGAL: daftar utang ${FILE_UTANG_KEAMANAN} BERTAMBAH dibanding basis ${BASIS:0:12}:" >&2
      printf '%s\n' "$tambahan_keam" >&2
      echo "UTANG-TIKET dan PINTU-DB hanya boleh berkurang (ditolak walaupun berlabel)." >&2
      exit 1
    fi
  fi
fi

# 2) File yang dilindungi tidak boleh diubah tanpa label persetujuan pemilik.
if [[ "$EVENT_NAME" == "push" && "$REF_NAME" != "main" ]]; then
  echo "OK: event push pada branch fitur (${REF_NAME}) — pengecekan label PR dijalankan pada event pull_request."
  exit 0
fi

daftar_berubah="$(git diff --name-only "$BASIS" HEAD -- \
  scripts/cek-thin-ui.sh \
  scripts/uji-cek-thin-ui.sh \
  scripts/cek-perubahan-penjaga.sh \
  scripts/thin-ui-utang.txt \
  scripts/ui-target.conf \
  scripts/cek-daftar-izin-berkas.sh \
  scripts/cek-pintu-keamanan.sh \
  scripts/uji-cek-pintu-keamanan.sh \
  scripts/utang-keamanan.txt \
  scripts/izin-pintu-keamanan.txt \
  crates/ata-cek-ast/ \
  crates/ata-core/src/otorisasi.rs \
  gate.sh \
  AGENTS.md \
  .github/workflows/ || true)"

if [[ -n "$daftar_berubah" && "$LABEL_SETUJU" != "true" ]]; then
  echo "GAGAL: berkas penjaga / gate / workflow / AGENTS.md berubah tanpa persetujuan pemilik:" >&2
  printf '%s\n' "$daftar_berubah" >&2
  if [[ "$PR_ACTION" == "synchronize" ]]; then
    echo "Alasan: ada commit baru (synchronize), sehingga label persetujuan lama tidak berlaku lagi." >&2
  fi
  echo "Pemilik perlu meninjau commit terbaru lalu memasang label PR 'disetujui-pemilik-penjaga' bila menyetujui." >&2
  exit 1
fi

echo "OK: cek-perubahan-penjaga lulus terhadap basis ${BASIS:0:12}."
