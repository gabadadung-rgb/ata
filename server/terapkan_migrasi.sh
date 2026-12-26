#!/usr/bin/env bash
# Menerapkan file migrasi SQL berurutan di server/migrations/ ke PostgreSQL.
# Dipakai oleh pengembangan lokal maupun GitHub Actions CI.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PGHOST="${PGHOST:-127.0.0.1}"
PGPORT="${PGPORT:-5432}"
PGUSER="${PGUSER:-ata_admin}"
PGDATABASE="${PGDATABASE:-ata}"

if [[ -n "${ATA_PSQL_CMD:-}" ]]; then
  read -r -a PSQL_BASE <<< "${ATA_PSQL_CMD}"
else
  if ! command -v psql >/dev/null 2>&1; then
    echo "GAGAL: perintah psql tidak ditemukan (atur ATA_PSQL_CMD atau pasang postgresql-client)." >&2
    exit 1
  fi
  PSQL_BASE=(psql -h "${PGHOST}" -p "${PGPORT}")
fi

shopt -s nullglob
files=("${ROOT}"/migrations/*.sql)
if [[ ${#files[@]} -eq 0 ]]; then
  echo "GAGAL: tidak ada file migrasi di ${ROOT}/migrations/" >&2
  exit 1
fi

for f in "${files[@]}"; do
  echo "==> Menerapkan migrasi: $(basename "$f")"
  "${PSQL_BASE[@]}" -v ON_ERROR_STOP=1 -U "${PGUSER}" -d "${PGDATABASE}" < "$f"
done

echo "==> Semua migrasi selesai."
