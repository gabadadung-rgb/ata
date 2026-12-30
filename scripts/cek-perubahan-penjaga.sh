#!/usr/bin/env bash
# Membandingkan perubahan branch saat ini terhadap basis main (ATA_MIGRATION_BASE / origin/main):
# 1. Daftar utang scripts/thin-ui-utang.txt TIDAK BOLEH bertambah baris aturannya.
# 2. Perubahan pada file penjaga, daftar utang, gate.sh, AGENTS.md, atau workflow CI
#    wajib ditandai persetujuan pemilik (label PR: disetujui-pemilik-penjaga).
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
LABEL_SETUJU="${ATA_PENJAGA_DISETUJUI:-false}"

# 1) Daftar utang tidak boleh bertambah jika sudah ada di basis.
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

# 2) File yang dilindungi tidak boleh diubah tanpa label persetujuan pemilik.
daftar_berubah="$(git diff --name-only "$BASIS" HEAD -- \
  scripts/cek-thin-ui.sh \
  scripts/uji-cek-thin-ui.sh \
  scripts/cek-perubahan-penjaga.sh \
  scripts/thin-ui-utang.txt \
  gate.sh \
  AGENTS.md \
  .github/workflows/ || true)"

if [[ -n "$daftar_berubah" && "$LABEL_SETUJU" != "true" ]]; then
  echo "GAGAL: berkas penjaga / gate / workflow / AGENTS.md berubah tanpa persetujuan pemilik:" >&2
  printf '%s\n' "$daftar_berubah" >&2
  echo "Pemilik perlu meninjau lalu menambahkan label PR 'disetujui-pemilik-penjaga' bila menyetujui." >&2
  exit 1
fi

echo "OK: cek-perubahan-penjaga lulus terhadap basis ${BASIS:0:12}."
