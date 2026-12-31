#!/usr/bin/env bash
# Tes jebakan otomatis untuk daftar izin berkas/UI, ata-cek-ast (syn), dan ekspor UniFFI (PR-K1).
# Mencakup SELURUH cara tembus yang dilaporkan pemilik + makro + pub use + gagal keras.
set -euo pipefail

# Bersihkan seluruh variabel ATA_* warisan (mis. ATA_PR_ACTION=synchronize dari GitHub Actions)
# agar tiap kasus tes jebakan hanya memakai nilai yang ditulisnya sendiri.
for _var in "${!ATA_@}"; do
  unset "$_var"
done
unset _var

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CEK_IZIN="${ROOT}/scripts/cek-daftar-izin-berkas.sh"
CEK_AST="${ROOT}/target/debug/ata-cek-ast"
CONF="${ROOT}/scripts/ui-target.conf"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

if [[ ! -x "$CEK_AST" ]]; then
  cargo build --locked -p ata-cek-ast >/dev/null
fi

# --- 1) Tes jebakan daftar izin UI/folder/jenis berkas ---
wajib_tolak_file() {
  local label="$1"
  local jalur="$2"
  local daftar="${TMP_DIR}/daftar_${label}.txt"
  printf '%s\n' "$jalur" > "$daftar"
  if "$CEK_IZIN" "$CONF" "$daftar" >/dev/null 2>&1; then
    echo "GAGAL TES JEBAKAN [${label}]: berkas '${jalur}' seharusnya DITOLAK!" >&2
    exit 1
  fi
  echo "  [OK] tolak berkas ${label} (${jalur})"
}

wajib_tolak_file "cs" "crates/ata-core/src/Layar.cs"
wajib_tolak_file "xaml" "crates/ata-core/src/Main.xaml"
wajib_tolak_file "java" "crates/ata-core/src/Main.java"
wajib_tolak_file "objc" "crates/ata-core/src/App.m"
wajib_tolak_file "html" "docs/index.html"
wajib_tolak_file "folder_baru" "frontend/app.rs"
wajib_tolak_file "berkas_akar_baru" "random.md"

DAFTAR_OK="${TMP_DIR}/daftar_ok.txt"
printf '%s\n' "crates/ata-core/src/lib.rs" "docs/PETA-ATURAN.md" ".githooks/pre-commit" > "$DAFTAR_OK"
"$CEK_IZIN" "$CONF" "$DAFTAR_OK" >/dev/null
echo "  [OK] daftar izin positif lolos"

UTANG_KOSONG="${TMP_DIR}/utang_kosong.txt"
: > "$UTANG_KOSONG"

wajib_tolak_core() {
  local label="$1"
  local kode="$2"
  local sub="${TMP_DIR}/core_${label}"
  mkdir -p "${sub}/src" "${sub}/tests"
  printf '%s\n' "$kode" > "${sub}/src/uji.rs"
  if "$CEK_AST" core "${sub}/src" "${sub}/tests" "$UTANG_KOSONG" >/dev/null 2>&1; then
    echo "GAGAL TES JEBAKAN [core:${label}]: seharusnya DITOLAK!" >&2
    exit 1
  fi
  echo "  [OK] core tolak ${label}"
}

# --- 2) Jebakan cara tembus ata-core ---
wajib_tolak_core "pub_async_fn" 'pub async fn pintu_async() {}'
wajib_tolak_core "metode_ref_self" 'impl MesinKasir { pub fn baca_rahasia(&self) {} }'
wajib_tolak_core "penerima_ref_conn" 'pub fn baca_db(conn: &Connection) {}'
wajib_tolak_core "penerima_mut_tx" "pub fn tulis_tx(tx: &mut Transaction<'_>) {}"
wajib_tolak_core "pub_use_reexport" 'pub use crate::rahasia::fungsi_dalam;'
wajib_tolak_core "fungsi_buatan_makro" 'buat_pintu_otomatis!(pintu_tersembunyi);'
wajib_tolak_core "gagal_parse_rusak" 'pub fn rusak( {'

# Daftar kosong wajib gagal keras
SUB_KOSONG="${TMP_DIR}/core_kosong"
mkdir -p "${SUB_KOSONG}/src" "${SUB_KOSONG}/tests"
printf '// kosong\n' > "${SUB_KOSONG}/src/kosong.rs"
if "$CEK_AST" core "${SUB_KOSONG}/src" "${SUB_KOSONG}/tests" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [core_kosong]: daftar kosong seharusnya GAGAL!" >&2
  exit 1
fi
echo "  [OK] core gagal keras saat daftar fungsi kosong"

# Uji positif: TULIS ber-tiket dengan #[test] menyebut nama fungsi wajib lolos
SUB_CORE_OK="${TMP_DIR}/core_ok"
mkdir -p "${SUB_CORE_OK}/src" "${SUB_CORE_OK}/tests"
printf 'pub fn ubah_harga(db: &mut Database, tiket: TiketAksi<UbahHarga>) {}\n' > "${SUB_CORE_OK}/src/harga.rs"
printf '#[test] fn serang_ubah_harga_tanpa_izin() {}\n' > "${SUB_CORE_OK}/tests/serang.rs"
DAFTAR_CORE_OK="${TMP_DIR}/daftar_core_ok.txt"
printf 'TULIS:%s/src/harga.rs:ubah_harga\n' "$SUB_CORE_OK" > "$DAFTAR_CORE_OK"
"$CEK_AST" core "${SUB_CORE_OK}/src" "${SUB_CORE_OK}/tests" "$DAFTAR_CORE_OK" >/dev/null
echo "  [OK] core terima TULIS ber-tiket + tes serangan"

# --- 3) Jebakan cara tembus ata-server ---
wajib_tolak_server() {
  local label="$1"
  local kode="$2"
  local sub="${TMP_DIR}/srv_${label}"
  mkdir -p "${sub}/src"
  printf '%s\n' "$kode" > "${sub}/src/handler.rs"
  if "$CEK_AST" server "${sub}/src" "$UTANG_KOSONG" >/dev/null 2>&1; then
    echo "GAGAL TES JEBAKAN [server:${label}]: seharusnya DITOLAK!" >&2
    exit 1
  fi
  echo "  [OK] server tolak ${label}"
}

wajib_tolak_server "route" 'fn r() { Router::new().route("/v1/a", get(h)); }'
wajib_tolak_server "route_service" 'fn r() { Router::new().route_service("/v1/svc", s); }'
wajib_tolak_server "nest" 'fn r() { Router::new().nest("/admin", sub); }'
wajib_tolak_server "nest_service" 'fn r() { Router::new().nest_service("/files", svc); }'
wajib_tolak_server "merge" 'fn r() { Router::new().merge(other); }'
wajib_tolak_server "fallback" 'fn r() { Router::new().fallback(h); }'
wajib_tolak_server "fallback_service" 'fn r() { Router::new().fallback_service(svc); }'
wajib_tolak_server "route_dinamis" 'fn r(p: &str) { Router::new().route(p, get(h)); }'

# --- 4) Jebakan ekspor UniFFI nyata (termasuk pub async fn dan metode non-pub) ---
PIPE_TRAP="${TMP_DIR}/pipe_trap.txt"
cat > "$PIPE_TRAP" <<'EOF'
Function {
    callable: Callable {
        name: "pintu_async_tanpa_izin",
        async_data: Some(AsyncData {}),
        kind: Function,
    }
}
EOF
if "$CEK_AST" ffi-exports "$PIPE_TRAP" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [ffi:async]: seharusnya DITOLAK!" >&2
  exit 1
fi
echo "  [OK] ffi-exports tolak Function async baru"

PIPE_METHOD="${TMP_DIR}/pipe_method.txt"
cat > "$PIPE_METHOD" <<'EOF'
Method {
    callable: Callable {
        name: "metode_non_pub_di_uniffi",
        async_data: None,
        kind: Method {
            self_type: TypeNode {
                type_name: "FfiMesinKasir",
            }
        }
    }
}
EOF
if "$CEK_AST" ffi-exports "$PIPE_METHOD" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [ffi:method]: seharusnya DITOLAK!" >&2
  exit 1
fi
echo "  [OK] ffi-exports tolak Method non-pub baru di blok uniffi::export"

PIPE_KOSONG="${TMP_DIR}/pipe_kosong.txt"
: > "$PIPE_KOSONG"
if "$CEK_AST" ffi-exports "$PIPE_KOSONG" "$UTANG_KOSONG" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [ffi:kosong]: output kosong seharusnya GAGAL!" >&2
  exit 1
fi
echo "  [OK] ffi-exports gagal keras saat output pipeline kosong"

# --- 5) Jebakan BACA menulis DB langsung & transitif + impl Trait ---
SUB_BACA_DIR="${TMP_DIR}/baca_direct"
mkdir -p "${SUB_BACA_DIR}/src" "${SUB_BACA_DIR}/tests"
printf 'pub fn baca_palsu(c: &Connection) { let _ = c.execute("DELETE FROM x", []); }\n' > "${SUB_BACA_DIR}/src/a.rs"
DAFTAR_BACA_DIR="${TMP_DIR}/daftar_baca_dir.txt"
printf 'BACA:%s/src/a.rs:baca_palsu\n' "$SUB_BACA_DIR" > "$DAFTAR_BACA_DIR"
if "$CEK_AST" core "${SUB_BACA_DIR}/src" "${SUB_BACA_DIR}/tests" "$DAFTAR_BACA_DIR" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [baca_direct]: seharusnya menolak BACA yang menulis DB langsung!" >&2
  exit 1
fi
echo "  [OK] core tolak BACA yang menulis DB langsung"

SUB_BACA_TR="${TMP_DIR}/baca_trans"
mkdir -p "${SUB_BACA_TR}/src" "${SUB_BACA_TR}/tests"
printf 'fn bantu_tulis(c: &Connection) { let _ = c.execute("INSERT INTO x VALUES (1)", []); }\npub fn baca_transitif(c: &Connection) { bantu_tulis(c); }\n' > "${SUB_BACA_TR}/src/a.rs"
DAFTAR_BACA_TR="${TMP_DIR}/daftar_baca_tr.txt"
printf 'BACA:%s/src/a.rs:baca_transitif\n' "$SUB_BACA_TR" > "$DAFTAR_BACA_TR"
if "$CEK_AST" core "${SUB_BACA_TR}/src" "${SUB_BACA_TR}/tests" "$DAFTAR_BACA_TR" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [baca_transitif]: seharusnya menolak BACA yang menulis DB lewat fungsi lain!" >&2
  exit 1
fi
echo "  [OK] core tolak BACA yang menulis DB secara transitif"

wajib_tolak_core "impl_trait_method" 'impl PintuTrait for Barang { fn rahasia(&self) {} }'

# --- 6) Jebakan no_mangle & extern "C" ---
wajib_tolak_abi() {
  local label="$1"
  local kode="$2"
  local sub="${TMP_DIR}/abi_${label}"
  mkdir -p "${sub}/crates/ata-ffi/src"
  printf '%s\n' "$kode" > "${sub}/crates/ata-ffi/src/abi.rs"
  if "$CEK_AST" abi "$sub" >/dev/null 2>&1; then
    echo "GAGAL TES JEBAKAN [abi:${label}]: seharusnya DITOLAK!" >&2
    exit 1
  fi
  echo "  [OK] abi tolak ${label}"
}

wajib_tolak_abi "no_mangle" '#[no_mangle] pub fn x() {}'
wajib_tolak_abi "unsafe_no_mangle" '#[unsafe(no_mangle)] pub fn x() {}'
wajib_tolak_abi "extern_c_fn" 'pub extern "C" fn x() {}'
wajib_tolak_abi "extern_c_mod" 'extern "C" { fn c_fn(); }'

# --- 7) Jebakan crate baru tidak terdaftar ---
SUB_CRATE="${TMP_DIR}/crate_baru"
mkdir -p "${SUB_CRATE}/crates/crate-liar"
printf '[workspace]\nmembers = ["crates/ata-core", "crates/crate-liar"]\n' > "${SUB_CRATE}/Cargo.toml"
if "$CEK_AST" crates "$SUB_CRATE" "$CONF" >/dev/null 2>&1; then
  echo "GAGAL TES JEBAKAN [crate_baru]: seharusnya menolak crate liar!" >&2
  exit 1
fi
echo "  [OK] crates tolak crate baru tidak terdaftar"

# --- 8) Jebakan pemisahan daftar utang vs daftar izin (label pemilik) ---
SUB_GIT="${TMP_DIR}/repo_penjaga"
mkdir -p "${SUB_GIT}/scripts"
cp "${ROOT}/scripts/cek-perubahan-penjaga.sh" "${SUB_GIT}/scripts/cek-perubahan-penjaga.sh"
chmod +x "${SUB_GIT}/scripts/cek-perubahan-penjaga.sh"
printf 'PINTU-DB:crates/ata-core/src/db.rs:conn\nUTANG-TIKET:crates/ata-core/src/a.rs:lama\n' > "${SUB_GIT}/scripts/utang-keamanan.txt"
printf 'BACA:crates/ata-core/src/a.rs:baca_lama\n' > "${SUB_GIT}/scripts/izin-pintu-keamanan.txt"
(
  cd "$SUB_GIT"
  git init -q
  git config user.email "uji@ata.local"
  git config user.name "Uji"
  git add .
  git commit -q -m "basis"
)
BASIS_UJI="$(git -C "$SUB_GIT" rev-parse HEAD)"

# 8a) Utang bertambah WALAUPUN berlabel -> WAJIB MERAH
printf 'UTANG-TIKET:crates/ata-core/src/a.rs:utang_baru\n' >> "${SUB_GIT}/scripts/utang-keamanan.txt"
git -C "$SUB_GIT" add scripts/utang-keamanan.txt
git -C "$SUB_GIT" commit -q -m "tambah utang"
if (cd "$SUB_GIT" && ATA_MIGRATION_BASE="$BASIS_UJI" ATA_EVENT_NAME="pull_request" ATA_PENJAGA_DISETUJUI="true" ./scripts/cek-perubahan-penjaga.sh >/dev/null 2>&1); then
  echo "GAGAL TES JEBAKAN [utang_berlabel]: UTANG-TIKET bertambah harus MERAH walau berlabel!" >&2
  exit 1
fi
echo "  [OK] utang bertambah = MERAH walaupun berlabel"

# Reset ke basis untuk uji izin
git -C "$SUB_GIT" reset -q --hard "$BASIS_UJI"
printf 'BACA:crates/ata-core/src/b.rs:fungsi_baru\n' >> "${SUB_GIT}/scripts/izin-pintu-keamanan.txt"
git -C "$SUB_GIT" add scripts/izin-pintu-keamanan.txt
git -C "$SUB_GIT" commit -q -m "tambah izin"

# 8b) Izin baru TANPA label -> WAJIB MERAH
if (cd "$SUB_GIT" && ATA_MIGRATION_BASE="$BASIS_UJI" ATA_EVENT_NAME="pull_request" ATA_PENJAGA_DISETUJUI="false" ./scripts/cek-perubahan-penjaga.sh >/dev/null 2>&1); then
  echo "GAGAL TES JEBAKAN [izin_tanpa_label]: izin baru tanpa label harus MERAH!" >&2
  exit 1
fi
echo "  [OK] izin baru tanpa label = MERAH"

# 8c) Izin baru DENGAN label -> WAJIB LOLOS
(cd "$SUB_GIT" && ATA_MIGRATION_BASE="$BASIS_UJI" ATA_EVENT_NAME="pull_request" ATA_PENJAGA_DISETUJUI="true" ./scripts/cek-perubahan-penjaga.sh >/dev/null)
echo "  [OK] izin baru berlabel = LOLOS"

# --- 9) Jebakan penjaga crates/ata-core/src/otorisasi.rs (PR-G1) ---
git -C "$SUB_GIT" reset -q --hard "$BASIS_UJI"
mkdir -p "${SUB_GIT}/crates/ata-core/src"
printf '// otorisasi awal\n' > "${SUB_GIT}/crates/ata-core/src/otorisasi.rs"
git -C "$SUB_GIT" add crates/ata-core/src/otorisasi.rs
git -C "$SUB_GIT" commit -q -m "tambah otorisasi"
BASIS_OTO="$(git -C "$SUB_GIT" rev-parse HEAD)"

# 9a) Diubah tanpa label -> WAJIB MERAH
printf '// diubah\n' >> "${SUB_GIT}/crates/ata-core/src/otorisasi.rs"
git -C "$SUB_GIT" add crates/ata-core/src/otorisasi.rs
git -C "$SUB_GIT" commit -q -m "ubah otorisasi"
if (cd "$SUB_GIT" && ATA_MIGRATION_BASE="$BASIS_OTO" ATA_EVENT_NAME="pull_request" ATA_PENJAGA_DISETUJUI="false" ./scripts/cek-perubahan-penjaga.sh >/dev/null 2>&1); then
  echo "GAGAL TES JEBAKAN [otorisasi_ubah]: otorisasi.rs diubah tanpa label harus MERAH!" >&2
  exit 1
fi
echo "  [OK] otorisasi.rs diubah tanpa label = MERAH"

# 9b) Dihapus tanpa label -> WAJIB MERAH
git -C "$SUB_GIT" reset -q --hard "$BASIS_OTO"
git -C "$SUB_GIT" rm -q crates/ata-core/src/otorisasi.rs
git -C "$SUB_GIT" commit -q -m "hapus otorisasi"
if (cd "$SUB_GIT" && ATA_MIGRATION_BASE="$BASIS_OTO" ATA_EVENT_NAME="pull_request" ATA_PENJAGA_DISETUJUI="false" ./scripts/cek-perubahan-penjaga.sh >/dev/null 2>&1); then
  echo "GAGAL TES JEBAKAN [otorisasi_hapus]: otorisasi.rs dihapus tanpa label harus MERAH!" >&2
  exit 1
fi
echo "  [OK] otorisasi.rs dihapus tanpa label = MERAH"

# 9c) Dipindah/diganti nama tanpa label -> WAJIB MERAH
git -C "$SUB_GIT" reset -q --hard "$BASIS_OTO"
git -C "$SUB_GIT" mv crates/ata-core/src/otorisasi.rs crates/ata-core/src/otorisasi_pindah.rs
git -C "$SUB_GIT" commit -q -m "pindah otorisasi"
if (cd "$SUB_GIT" && ATA_MIGRATION_BASE="$BASIS_OTO" ATA_EVENT_NAME="pull_request" ATA_PENJAGA_DISETUJUI="false" ./scripts/cek-perubahan-penjaga.sh >/dev/null 2>&1); then
  echo "GAGAL TES JEBAKAN [otorisasi_pindah]: otorisasi.rs dipindah/diganti nama tanpa label harus MERAH!" >&2
  exit 1
fi
echo "  [OK] otorisasi.rs dipindah/diganti nama tanpa label = MERAH"

# 9d) Diubah dengan label pemilik -> WAJIB LOLOS
git -C "$SUB_GIT" reset -q --hard "$BASIS_OTO"
printf '// diubah dengan izin\n' >> "${SUB_GIT}/crates/ata-core/src/otorisasi.rs"
git -C "$SUB_GIT" add crates/ata-core/src/otorisasi.rs
git -C "$SUB_GIT" commit -q -m "ubah otorisasi berlabel"
(cd "$SUB_GIT" && ATA_MIGRATION_BASE="$BASIS_OTO" ATA_EVENT_NAME="pull_request" ATA_PENJAGA_DISETUJUI="true" ./scripts/cek-perubahan-penjaga.sh >/dev/null)
echo "  [OK] otorisasi.rs diubah berlabel = LOLOS"

# 9e) Diubah saat synchronize dengan label lama -> WAJIB MERAH
if (cd "$SUB_GIT" && ATA_MIGRATION_BASE="$BASIS_OTO" ATA_EVENT_NAME="pull_request" ATA_PR_ACTION="synchronize" ATA_PENJAGA_DISETUJUI="true" ./scripts/cek-perubahan-penjaga.sh >/dev/null 2>&1); then
  echo "GAGAL TES JEBAKAN [otorisasi_synchronize]: perubahan saat synchronize dengan label lama harus MERAH!" >&2
  exit 1
fi
echo "  [OK] otorisasi.rs diubah saat synchronize walau berlabel = MERAH"

echo "OK: seluruh tes jebakan AST syn & UniFFI PR-K1 lulus."
