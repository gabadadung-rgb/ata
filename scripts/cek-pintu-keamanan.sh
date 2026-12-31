#!/usr/bin/env bash
# Pagar pintu keamanan baru di ata-core, ata-ffi, dan ata-server (PR-K1).
# Gagal (exit 1) jika ditemukan:
# 1. PINTU-DB: akses DB langsung publik baru (conn, conn_mut, dengan_db).
# 2. PINTU-CORE: fungsi pub pengubah data baru (&mut Database / &mut Connection)
#    tanpa TiketAksi<...> atau tanpa tes serangan bernama mengandung nama fungsi.
# 3. PINTU-FFI: fungsi pub baru di crates/ata-ffi/src/ (di luar daftar utang).
# 4. PINTU-SERVER: route HTTP baru di crates/ata-server/src/ (di luar daftar utang).
#
# Pemakaian:
#   ./scripts/cek-pintu-keamanan.sh [root_repo] [berkas_utang]
set -euo pipefail

ROOT_DEFAULT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT_SCAN="${1:-$ROOT_DEFAULT}"
FILE_UTANG="${2:-${ROOT_DEFAULT}/scripts/utang-keamanan.txt}"

python3 - "$ROOT_SCAN" "$FILE_UTANG" <<'PY'
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
utang_path = pathlib.Path(sys.argv[2])

utang = set()
if utang_path.is_file():
    for raw in utang_path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if line and not line.startswith("#"):
            utang.add(line)

gagal = False

def catat_gagal(kode: str, entri: str, pesan: str) -> None:
    global gagal
    gagal = True
    print(f"GAGAL [{kode}]: {entri} — {pesan}", file=sys.stderr)

def kumpulkan_nama_tes(core_dir: pathlib.Path) -> set[str]:
    names = set()
    for base in [core_dir / "tests", core_dir / "src"]:
        if not base.is_dir():
            continue
        for p in base.rglob("*.rs"):
            text = p.read_text(encoding="utf-8")
            for m in re.finditer(r'#\[test\]\s*(?:async\s+)?fn\s+([a-zA-Z0-9_]+)', text):
                names.add(m.group(1))
    return names

# 1 & 2) PINTU-DB dan PINTU-CORE di crates/ata-core/src
core_dir = root / "crates" / "ata-core"
core_src = core_dir / "src"
if core_src.is_dir():
    tes_names = kumpulkan_nama_tes(core_dir)
    for p in sorted(core_src.rglob("*.rs")):
        rel = p.relative_to(root).as_posix()
        text = p.read_text(encoding="utf-8")
        for m in re.finditer(r'pub\s+(?:const\s+)?fn\s+([a-zA-Z0-9_]+)\s*(?:<[^>]*>)?\s*\(([^)]*)\)', text, re.S):
            name, args = m.group(1), m.group(2)
            if name in {"conn", "conn_mut", "dengan_db"}:
                entri = f"PINTU-DB:{rel}:{name}"
                if entri not in utang:
                    catat_gagal("PINTU-DB", entri, "jalan belakang akses DB publik baru dilarang")
            if re.search(r'&mut\s+(?:crate::db::)?Database|&mut\s+(?:rusqlite::)?Connection', args):
                entri = f"PINTU-CORE:{rel}:{name}"
                if entri in utang:
                    continue
                if "TiketAksi<" not in args:
                    catat_gagal("PINTU-CORE", entri, "fungsi pengubah data baru wajib menerima TiketAksi<...>")
                    continue
                if not any(name in tn for tn in tes_names):
                    catat_gagal("PINTU-CORE", entri, f"fungsi ber-tiket baru belum memiliki #[test] yang menyebut '{name}'")

# 3) PINTU-FFI di crates/ata-ffi/src (kecuali src/bin/)
ffi_src = root / "crates" / "ata-ffi" / "src"
if ffi_src.is_dir():
    for p in sorted(ffi_src.rglob("*.rs")):
        rel = p.relative_to(root).as_posix()
        if "/bin/" in rel:
            continue
        text = p.read_text(encoding="utf-8")
        for m in re.finditer(r'^\s*pub\s+fn\s+([a-zA-Z0-9_]+)', text, re.M):
            name = m.group(1)
            entri = f"PINTU-FFI:{rel}:{name}"
            if entri not in utang:
                catat_gagal("PINTU-FFI", entri, "pintu ekspor FFI baru belum disetujui di daftar izin/utang")

# 4) PINTU-SERVER di crates/ata-server/src
srv_src = root / "crates" / "ata-server" / "src"
if srv_src.is_dir():
    for p in sorted(srv_src.rglob("*.rs")):
        rel = p.relative_to(root).as_posix()
        text = p.read_text(encoding="utf-8")
        for m in re.finditer(r'\.route\(\s*"([^"]+)"', text):
            route = m.group(1)
            entri = f"PINTU-SERVER:{rel}:{route}"
            if entri not in utang:
                catat_gagal("PINTU-SERVER", entri, "route HTTP server baru belum disetujui di daftar izin/utang")

if gagal:
    sys.exit(1)

print("OK: cek-pintu-keamanan lulus (tidak ada pintu baru di luar daftar utang).")
PY
