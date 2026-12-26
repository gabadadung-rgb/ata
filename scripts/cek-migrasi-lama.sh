#!/usr/bin/env bash
# Menjaga aturan kontrak: file migrasi database lama di server/migrations/*.sql
# tidak boleh diedit, diganti nama, atau dihapus setelah masuk branch utama.
# Hanya penambahan file migrasi baru (status A) yang diizinkan.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

DIR_MIGRASI="server/migrations"
if [[ ! -d "$DIR_MIGRASI" ]]; then
  echo "OK: direktori ${DIR_MIGRASI} belum ada."
  exit 0
fi

# Tentukan commit basis: prioritaskan ATA_MIGRATION_BASE dari CI.
BASIS="${ATA_MIGRATION_BASE:-}"
if [[ -z "$BASIS" ]]; then
  if git rev-parse --verify origin/main >/dev/null 2>&1; then
    BASIS="$(git merge-base origin/main HEAD 2>/dev/null || true)"
  fi
fi

if [[ -z "$BASIS" ]]; then
  echo "OK: tidak ada referensi basis migrasi (ATA_MIGRATION_BASE / origin/main); pemeriksaan dilewati."
  exit 0
fi

# Hanya file dengan status selain A (Added) yang dianggap melanggar.
# Diterima: A (Added). Ditolak: M (Modified), D (Deleted), R* (Renamed), C* (Copied), T (Type changed).
pelanggaran="$(git diff --name-status --diff-filter=MDCRTX "$BASIS" HEAD -- "$DIR_MIGRASI/*.sql" || true)"

# Periksa juga perubahan belum ter-commit pada file migrasi lama yang sudah ada di basis.
if [[ -z "$pelanggaran" ]]; then
  pelanggaran="$(git diff --name-status --diff-filter=MDCRTX "$BASIS" -- "$DIR_MIGRASI/*.sql" || true)"
fi

if [[ -n "$pelanggaran" ]]; then
  echo "GAGAL: file migrasi lama di ${DIR_MIGRASI}/ tidak boleh diubah atau dihapus:" >&2
  echo "$pelanggaran" >&2
  echo "Buat file migrasi baru (nomor berikutnya) untuk mengubah skema." >&2
  exit 1
fi

echo "OK: tidak ada file migrasi lama yang diubah atau dihapus terhadap basis ${BASIS:0:12}."
