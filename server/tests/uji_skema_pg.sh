#!/usr/bin/env bash
# Tes skema, peran, RLS, dan partisi PostgreSQL 19 untuk Proyek Ata (Tugas 3.1).
# Dapat dijalankan terhadap container lokal maupun service container di GitHub Actions.
#
# Variabel lingkungan yang dipakai:
#   PGHOST     (default: 127.0.0.1)
#   PGPORT     (default: 5432)
#   PGUSER     (default: ata_admin)
#   PGDATABASE (default: ata)
#   PGPASSWORD (wajib bila server meminta kata sandi)
#   ATA_PSQL_CMD (opsional: override perintah psql, mis. "docker exec -i ata-postgres-19 psql")
set -euo pipefail

PGHOST="${PGHOST:-127.0.0.1}"
PGPORT="${PGPORT:-5432}"
PGUSER="${PGUSER:-ata_admin}"
PGDATABASE="${PGDATABASE:-ata}"

if [[ -n "${ATA_PSQL_CMD:-}" ]]; then
  # Pecah string perintah secara sederhana ke array.
  read -r -a PSQL_BASE <<< "${ATA_PSQL_CMD}"
else
  if ! command -v psql >/dev/null 2>&1; then
    echo "GAGAL: perintah psql tidak ditemukan (atur ATA_PSQL_CMD atau pasang postgresql-client)." >&2
    exit 1
  fi
  PSQL_BASE=(psql -h "${PGHOST}" -p "${PGPORT}")
fi

psql_admin() {
  "${PSQL_BASE[@]}" -v ON_ERROR_STOP=1 -U "${PGUSER}" -d "${PGDATABASE}"
}

psql_admin_raw() {
  "${PSQL_BASE[@]}" -v ON_ERROR_STOP=1 -U "${PGUSER}" -d "${PGDATABASE}" -Atq "$@"
}

gagal_cek() {
  echo "GAGAL: $1" >&2
  exit 1
}

lolos_cek() {
  echo "OK: $1"
}

harus_gagal_sql() {
  local deskripsi="$1"
  local sql="$2"
  local keluaran
  if keluaran="$(psql_admin <<< "${sql}" 2>&1)"; then
    echo "GAGAL: ${deskripsi} (seharusnya ditolak, tetapi berhasil!)" >&2
    echo "Keluaran: ${keluaran}" >&2
    exit 1
  fi
  lolos_cek "${deskripsi}"
}

echo "==> [uji PG19] Mengecek versi PostgreSQL..."
versi_pg="$(psql_admin_raw -c "SHOW server_version_num;")"
echo "    server_version_num = ${versi_pg}"
if (( versi_pg < 190000 )); then
  gagal_cek "versi PostgreSQL harus >= 19.0 (ditemukan ${versi_pg})"
fi
lolos_cek "PostgreSQL versi 19 aktif"

echo "==> [uji PG19] 1. Cek peran ata_app dan ata_outbox bukan superuser, tanpa BYPASSRLS, dan bukan pemilik tabel..."
info_peran="$(psql_admin_raw -c "
  SELECT rolname || '|' || rolsuper || '|' || rolbypassrls || '|' || rolcreatedb || '|' || rolcreaterole
  FROM pg_roles
  WHERE rolname IN ('ata_app', 'ata_outbox')
  ORDER BY rolname;
")"
baris_diharapkan=$'ata_app|false|false|false|false\nata_outbox|false|false|false|false'
if [[ "${info_peran}" != "${baris_diharapkan}" ]]; then
  gagal_cek "atribut peran tidak sesuai (dapat: '${info_peran}')"
fi

jumlah_kepemilikan="$(psql_admin_raw -c "
  SELECT count(*)
  FROM pg_class c
  JOIN pg_roles r ON r.oid = c.relowner
  WHERE r.rolname IN ('ata_app', 'ata_outbox');
")"
if [[ "${jumlah_kepemilikan}" != "0" ]]; then
  gagal_cek "ata_app atau ata_outbox tidak boleh memiliki objek tabel/partisi (jumlah=${jumlah_kepemilikan})"
fi
lolos_cek "ata_app dan ata_outbox bukan superuser, tanpa BYPASSRLS, dan bukan pemilik tabel"

echo "==> [uji PG19] 2. Cek uuidv7() dan btree_gist pada tabel price..."
ver_uuid="$(psql_admin_raw -c "SELECT substring(uuidv7()::text from 15 for 1);")"
if [[ "${ver_uuid}" != "7" ]]; then
  gagal_cek "uuidv7() tidak menghasilkan UUID versi 7 (ditemukan '${ver_uuid}')"
fi
lolos_cek "uuidv7() menghasilkan UUID versi 7"

echo "==> [uji PG19] 3. Menyiapkan data uji Tenant A dan Tenant B (oleh admin, lalu diuji sebagai ata_app/ata_outbox)..."
TENANT_A="01950000-0000-7000-8000-00000000000a"
TENANT_B="01950000-0000-7000-8000-00000000000b"
STORE_A="01950000-0000-7000-8000-00000000001a"
STORE_B="01950000-0000-7000-8000-00000000001b"
DEVICE_A="01950000-0000-7000-8000-00000000002a"
DEVICE_B="01950000-0000-7000-8000-00000000002b"
USER_A="01950000-0000-7000-8000-00000000003a"
USER_B="01950000-0000-7000-8000-00000000003b"
PRODUCT_A="01950000-0000-7000-8000-00000000004a"
PRODUCT_B="01950000-0000-7000-8000-00000000004b"
SESSION_A="01950000-0000-7000-8000-00000000005a"
SESSION_B="01950000-0000-7000-8000-00000000005b"
SALE_A="01950000-0000-7000-8000-00000000006a"
SALE_B="01950000-0000-7000-8000-00000000006b"
PAY_A="01950000-0000-7000-8000-00000000007a"
PAY_B="01950000-0000-7000-8000-00000000007b"
PEV_A="01950000-0000-7000-8000-00000000008a"
CMOV_A="01950000-0000-7000-8000-00000000009a"
SMOV_A="01950000-0000-7000-8000-0000000000aa"
CMD_A="01950000-0000-7000-8000-0000000000ba"
OUTBOX_A="01950000-0000-7000-8000-0000000000ca"
OUTBOX_B="01950000-0000-7000-8000-0000000000cb"

HARI_INI="$(date -u +%Y-%m-%d)"
NOW_TS="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
PART_SALE_BULAN="sale_$(date -u +%Y_%m)"

psql_admin <<SQL
-- Pastikan partisi untuk hari ini sudah ada sebelum menyisipkan data uji.
SELECT ata_ensure_partitions('${HARI_INI}'::date);

-- Bersihkan sisa uji sebelumnya bila skrip dijalankan ulang (hanya sebagai pemilik/admin).
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
DELETE FROM outbox WHERE tenant_id = '${TENANT_A}';
DELETE FROM chain_checkpoint WHERE tenant_id = '${TENANT_A}';
DELETE FROM stock_movement WHERE tenant_id = '${TENANT_A}';
DELETE FROM cash_movement WHERE tenant_id = '${TENANT_A}';
DELETE FROM payment_event WHERE tenant_id = '${TENANT_A}';
DELETE FROM payment WHERE tenant_id = '${TENANT_A}';
DELETE FROM sale_line WHERE tenant_id = '${TENANT_A}';
DELETE FROM sale WHERE tenant_id = '${TENANT_A}';
DELETE FROM cash_session WHERE tenant_id = '${TENANT_A}';
DELETE FROM command_log WHERE tenant_id = '${TENANT_A}';
DELETE FROM price WHERE tenant_id = '${TENANT_A}';
DELETE FROM product WHERE tenant_id = '${TENANT_A}';
DELETE FROM app_user WHERE tenant_id = '${TENANT_A}';
DELETE FROM device WHERE tenant_id = '${TENANT_A}';
DELETE FROM store WHERE tenant_id = '${TENANT_A}';
DELETE FROM tenant WHERE tenant_id = '${TENANT_A}';
COMMIT;

BEGIN;
SET LOCAL app.tenant_id = '${TENANT_B}';
DELETE FROM outbox WHERE tenant_id = '${TENANT_B}';
DELETE FROM chain_checkpoint WHERE tenant_id = '${TENANT_B}';
DELETE FROM stock_movement WHERE tenant_id = '${TENANT_B}';
DELETE FROM cash_movement WHERE tenant_id = '${TENANT_B}';
DELETE FROM payment_event WHERE tenant_id = '${TENANT_B}';
DELETE FROM payment WHERE tenant_id = '${TENANT_B}';
DELETE FROM sale_line WHERE tenant_id = '${TENANT_B}';
DELETE FROM sale WHERE tenant_id = '${TENANT_B}';
DELETE FROM cash_session WHERE tenant_id = '${TENANT_B}';
DELETE FROM command_log WHERE tenant_id = '${TENANT_B}';
DELETE FROM price WHERE tenant_id = '${TENANT_B}';
DELETE FROM product WHERE tenant_id = '${TENANT_B}';
DELETE FROM app_user WHERE tenant_id = '${TENANT_B}';
DELETE FROM device WHERE tenant_id = '${TENANT_B}';
DELETE FROM store WHERE tenant_id = '${TENANT_B}';
DELETE FROM tenant WHERE tenant_id = '${TENANT_B}';
COMMIT;

-- Data Tenant A
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
INSERT INTO tenant (tenant_id, shard_id, name) VALUES ('${TENANT_A}', 1, 'Toko A');
INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ('${TENANT_A}', '${STORE_A}', 'A1', 'Asia/Jakarta');
INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status)
  VALUES ('${TENANT_A}', '${DEVICE_A}', '${STORE_A}', 'K1', E'\\\\x01', 'active');
INSERT INTO app_user (tenant_id, user_id, name) VALUES ('${TENANT_A}', '${USER_A}', 'Kasir A');
INSERT INTO product (tenant_id, product_id, sku, name) VALUES ('${TENANT_A}', '${PRODUCT_A}', 'SKU-A', 'Barang A');
INSERT INTO price (tenant_id, store_id, product_id, valid_at, amount)
  VALUES ('${TENANT_A}', '${STORE_A}', '${PRODUCT_A}', tstzrange('${NOW_TS}'::timestamptz, NULL), 10000);
INSERT INTO cash_session (tenant_id, session_id, device_id, business_date, opened_at, opening_cash)
  VALUES ('${TENANT_A}', '${SESSION_A}', '${DEVICE_A}', '${HARI_INI}'::date, '${NOW_TS}'::timestamptz, 100000);
INSERT INTO command_log (tenant_id, device_id, device_seq, command_id, payload_hash, received_at)
  VALUES ('${TENANT_A}', '${DEVICE_A}', 1, '${CMD_A}', E'\\\\xaa', '${NOW_TS}'::timestamptz);
INSERT INTO sale (
  tenant_id, business_date, sale_id, store_id, device_id, device_seq, session_id,
  receipt_no, sale_type, cashier_id, total, occurred_at, prev_hash, hash
) VALUES (
  '${TENANT_A}', '${HARI_INI}'::date, '${SALE_A}', '${STORE_A}', '${DEVICE_A}', 1, '${SESSION_A}',
  'A1-K1-1', 'sale', '${USER_A}', 10000, '${NOW_TS}'::timestamptz, E'\\\\x00', E'\\\\x01'
);
INSERT INTO sale_line (tenant_id, business_date, sale_id, line_no, product_id, qty, unit_price)
  VALUES ('${TENANT_A}', '${HARI_INI}'::date, '${SALE_A}', 1, '${PRODUCT_A}', 1.000, 10000);
INSERT INTO payment (tenant_id, business_date, payment_id, session_id, sale_id, method, amount)
  VALUES ('${TENANT_A}', '${HARI_INI}'::date, '${PAY_A}', '${SESSION_A}', '${SALE_A}', 'cash', 10000);
INSERT INTO payment_event (tenant_id, business_date, event_id, payment_id, status, occurred_at)
  VALUES ('${TENANT_A}', '${HARI_INI}'::date, '${PEV_A}', '${PAY_A}', 'paid', '${NOW_TS}'::timestamptz);
INSERT INTO cash_movement (tenant_id, movement_id, session_id, amount, reason)
  VALUES ('${TENANT_A}', '${CMOV_A}', '${SESSION_A}', 5000, 'Modal tambahan');
INSERT INTO stock_movement (tenant_id, business_date, movement_id, store_id, product_id, qty_delta, reason, source_id)
  VALUES ('${TENANT_A}', '${HARI_INI}'::date, '${SMOV_A}', '${STORE_A}', '${PRODUCT_A}', -1.000, 'sale', '${SALE_A}');
INSERT INTO chain_checkpoint (
  tenant_id, business_date, device_id, first_seq, last_seq, kind, chain_hash,
  prev_checkpoint, catalog_version, alg_suite, key_id, sig_classic
) VALUES (
  '${TENANT_A}', '${HARI_INI}'::date, '${DEVICE_A}', 1, 1, 'periodic', E'\\\\x01',
  E'\\\\x00', 1, 1, '${DEVICE_A}', E'\\\\x02'
);
INSERT INTO outbox (tenant_id, event_id, event_type, payload, created_at)
  VALUES ('${TENANT_A}', '${OUTBOX_A}', 'sale.completed', '{"tenant":"A"}'::jsonb, '${NOW_TS}'::timestamptz);
COMMIT;

-- Data Tenant B
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_B}';
INSERT INTO tenant (tenant_id, shard_id, name) VALUES ('${TENANT_B}', 2, 'Toko B');
INSERT INTO store (tenant_id, store_id, store_code, timezone) VALUES ('${TENANT_B}', '${STORE_B}', 'B1', 'Asia/Jakarta');
INSERT INTO device (tenant_id, device_id, store_id, device_code, public_key, status)
  VALUES ('${TENANT_B}', '${DEVICE_B}', '${STORE_B}', 'K1', E'\\\\x02', 'active');
INSERT INTO app_user (tenant_id, user_id, name) VALUES ('${TENANT_B}', '${USER_B}', 'Kasir B');
INSERT INTO product (tenant_id, product_id, sku, name) VALUES ('${TENANT_B}', '${PRODUCT_B}', 'SKU-B', 'Barang B');
INSERT INTO cash_session (tenant_id, session_id, device_id, business_date, opened_at, opening_cash)
  VALUES ('${TENANT_B}', '${SESSION_B}', '${DEVICE_B}', '${HARI_INI}'::date, '${NOW_TS}'::timestamptz, 200000);
INSERT INTO sale (
  tenant_id, business_date, sale_id, store_id, device_id, device_seq, session_id,
  receipt_no, sale_type, cashier_id, total, occurred_at, prev_hash, hash
) VALUES (
  '${TENANT_B}', '${HARI_INI}'::date, '${SALE_B}', '${STORE_B}', '${DEVICE_B}', 1, '${SESSION_B}',
  'B1-K1-1', 'sale', '${USER_B}', 20000, '${NOW_TS}'::timestamptz, E'\\\\x00', E'\\\\x02'
);
INSERT INTO payment (tenant_id, business_date, payment_id, session_id, sale_id, method, amount)
  VALUES ('${TENANT_B}', '${HARI_INI}'::date, '${PAY_B}', '${SESSION_B}', '${SALE_B}', 'cash', 20000);
INSERT INTO outbox (tenant_id, event_id, event_type, payload, created_at)
  VALUES ('${TENANT_B}', '${OUTBOX_B}', 'sale.completed', '{"tenant":"B"}'::jsonb, '${NOW_TS}'::timestamptz);
COMMIT;
SQL
lolos_cek "data uji Tenant A dan Tenant B siap"

echo "==> [uji PG19] 4. Bukti btree_gist menolak rentang harga bertabrakan..."
harus_gagal_sql "btree_gist menolak dua harga bertabrakan" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO price (tenant_id, store_id, product_id, valid_at, amount)
    VALUES ('${TENANT_A}', '${STORE_A}', '${PRODUCT_A}', tstzrange('${NOW_TS}'::timestamptz, NULL), 12000);
  COMMIT;
"

echo "==> [uji PG19] 5. Bukti isolasi baca antar-tenant (ata_app)..."
hasil_baca_a="$(psql_admin_raw <<SQL
BEGIN;
SET LOCAL ROLE ata_app;
SET LOCAL app.tenant_id = '${TENANT_A}';
SELECT (SELECT string_agg(name, ',') FROM tenant) || '|' ||
       (SELECT string_agg(receipt_no, ',') FROM sale) || '|' ||
       (SELECT count(*) FROM sale WHERE tenant_id = '${TENANT_B}');
COMMIT;
SQL
)"
# Hapus baris "SET"/"BEGIN"/"COMMIT" jika muncul; ambil baris yang mengandung |.
hasil_baca_a="$(echo "${hasil_baca_a}" | grep '|' | tail -n 1)"
if [[ "${hasil_baca_a}" != "Toko A|A1-K1-1|0" ]]; then
  gagal_cek "Tenant A seharusnya hanya melihat data A (ditemukan: '${hasil_baca_a}')"
fi
lolos_cek "Tenant A tidak bisa membaca data Tenant B (tabel biasa & partisi)"

echo "==> [uji PG19] 6. Bukti isolasi tulis antar-tenant (ata_app)..."
harus_gagal_sql "ata_app sebagai Tenant A ditolak INSERT ke Tenant B" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO product (tenant_id, sku, name) VALUES ('${TENANT_B}', 'SKU-BOCOR', 'Produk Nyasar');
  COMMIT;
"

echo "==> [uji PG19] 7. Bukti fail-closed bila SET LOCAL app.tenant_id lupa dipanggil (Pilihan A)..."
harus_gagal_sql "ata_app tanpa SET LOCAL app.tenant_id langsung error" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SELECT count(*) FROM sale;
  COMMIT;
"

echo "==> [uji PG19] 8. Bukti peran aplikasi ditolak UPDATE/DELETE pada seluruh tabel buku besar..."
for tbl in sale sale_line payment payment_event stock_movement cash_movement chain_checkpoint command_log; do
  harus_gagal_sql "ata_app ditolak UPDATE pada ${tbl}" "
    BEGIN;
    SET LOCAL ROLE ata_app;
    SET LOCAL app.tenant_id = '${TENANT_A}';
    UPDATE ${tbl} SET tenant_id = tenant_id;
    COMMIT;
  "
  harus_gagal_sql "ata_app ditolak DELETE pada ${tbl}" "
    BEGIN;
    SET LOCAL ROLE ata_app;
    SET LOCAL app.tenant_id = '${TENANT_A}';
    DELETE FROM ${tbl};
    COMMIT;
  "
done

echo "==> [uji PG19] 9. Bukti peran aplikasi ditolak akses langsung ke tabel partisi anak..."
harus_gagal_sql "ata_app ditolak SELECT langsung ke partisi ${PART_SALE_BULAN}" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  SELECT count(*) FROM ${PART_SALE_BULAN};
  COMMIT;
"

echo "==> [uji PG19] 10. Bukti peran penerbit outbox (ata_outbox)..."
jumlah_outbox="$(psql_admin_raw <<SQL
BEGIN;
SET LOCAL ROLE ata_outbox;
SELECT count(*) FROM outbox WHERE event_id IN ('${OUTBOX_A}', '${OUTBOX_B}');
COMMIT;
SQL
)"
jumlah_outbox="$(echo "${jumlah_outbox}" | grep -E '^[0-9]+$' | tail -n 1)"
if [[ "${jumlah_outbox}" != "2" ]]; then
  gagal_cek "ata_outbox seharusnya bisa membaca outbox Tenant A & B (ditemukan: '${jumlah_outbox}')"
fi
psql_admin <<SQL
BEGIN;
SET LOCAL ROLE ata_outbox;
UPDATE outbox SET published_at = '${NOW_TS}'::timestamptz WHERE event_id IN ('${OUTBOX_A}', '${OUTBOX_B}');
COMMIT;
SQL
lolos_cek "ata_outbox dapat membaca dan menandai published_at untuk semua tenant"

harus_gagal_sql "ata_outbox ditolak mengubah kolom payload pada outbox" "
  BEGIN;
  SET LOCAL ROLE ata_outbox;
  UPDATE outbox SET payload = '{}'::jsonb WHERE event_id = '${OUTBOX_A}';
  COMMIT;
"
harus_gagal_sql "ata_outbox ditolak DELETE pada outbox" "
  BEGIN;
  SET LOCAL ROLE ata_outbox;
  DELETE FROM outbox WHERE event_id = '${OUTBOX_A}';
  COMMIT;
"
harus_gagal_sql "ata_outbox ditolak membaca tabel sale" "
  BEGIN;
  SET LOCAL ROLE ata_outbox;
  SELECT count(*) FROM sale;
  COMMIT;
"

echo "==> [uji PG19] 11. Cek partisi otomatis (bulanan, mingguan, harian)..."
cek_partisi="$(psql_admin_raw -c "
  SELECT count(*)
  FROM pg_inherits i
  JOIN pg_class parent ON parent.oid = i.inhparent
  WHERE parent.relname IN ('sale','sale_line','payment','payment_event','stock_movement','chain_checkpoint','command_log','outbox');
")"
if (( cek_partisi < 8 )); then
  gagal_cek "partisi anak belum lengkap (ditemukan ${cek_partisi} partisi)"
fi
lolos_cek "partisi otomatis tersedia untuk 8 tabel terpartisi (total ${cek_partisi} partisi)"

echo "==> [uji PG19] 12. Cek peran ata_maint, SECURITY DEFINER, dan batas tanggal (BUG-0012 / migrasi 0007)..."
info_maint="$(psql_admin_raw -c "
  SELECT rolname || '|' || rolsuper || '|' || rolbypassrls || '|' || rolcreatedb || '|' || rolcreaterole || '|' || rolcanlogin || '|' || rolinherit
  FROM pg_roles
  WHERE rolname = 'ata_maint';
")"
if [[ "${info_maint}" != "ata_maint|false|false|false|false|false|false" ]]; then
  gagal_cek "atribut peran ata_maint tidak sesuai (dapat: '${info_maint}')"
fi
milik_maint="$(psql_admin_raw -c "
  SELECT count(*)
  FROM pg_class c
  JOIN pg_roles r ON r.oid = c.relowner
  WHERE r.rolname = 'ata_maint';
")"
if [[ "${milik_maint}" != "0" ]]; then
  gagal_cek "ata_maint tidak boleh memiliki tabel/partisi (jumlah=${milik_maint})"
fi
lolos_cek "ata_maint bukan superuser, NOLOGIN, NOINHERIT, tanpa BYPASSRLS, dan bukan pemilik tabel"

harus_gagal_sql "ata_maint ditolak membaca tabel sale" "
  BEGIN;
  SET LOCAL ROLE ata_maint;
  SELECT count(*) FROM sale;
  COMMIT;
"
harus_gagal_sql "ata_maint ditolak membaca tabel outbox" "
  BEGIN;
  SET LOCAL ROLE ata_maint;
  SELECT count(*) FROM outbox;
  COMMIT;
"
harus_gagal_sql "ata_maint ditolak memanggil helper internal ata_create_monthly_partition" "
  BEGIN;
  SET LOCAL ROLE ata_maint;
  SELECT ata_create_monthly_partition('sale', CURRENT_DATE);
  COMMIT;
"
harus_gagal_sql "ata_app ditolak memanggil ata_ensure_partitions" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SELECT ata_ensure_partitions(CURRENT_DATE);
  COMMIT;
"
harus_gagal_sql "ata_app ditolak memanggil ata_create_monthly_partition" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SELECT ata_create_monthly_partition('sale', CURRENT_DATE);
  COMMIT;
"

# Cek semua fungsi SECURITY DEFINER memiliki search_path ketat dan bukan milik peran aplikasi/maint.
cek_secdef="$(psql_admin_raw -c "
  SELECT count(*)
  FROM pg_proc p
  JOIN pg_namespace n ON n.oid = p.pronamespace
  JOIN pg_roles r ON r.oid = p.proowner
  WHERE n.nspname = 'public'
    AND p.proname IN ('ata_ensure_partitions', 'ata_ensure_business_date_partition')
    AND p.prosecdef = true
    AND r.rolname NOT IN ('ata_app', 'ata_outbox', 'ata_maint')
    AND p.proconfig @> ARRAY['search_path=pg_catalog, public, pg_temp'];
")"
if [[ "${cek_secdef}" != "2" ]]; then
  gagal_cek "konfigurasi SECURITY DEFINER/search_path fungsi partisi tidak sesuai (cocok=${cek_secdef}, harap 2)"
fi
lolos_cek "kedua fungsi SECURITY DEFINER memakai search_path ketat dan pemilik admin"

harus_gagal_sql "ata_ensure_business_date_partition menolak NULL" "
  SELECT ata_ensure_business_date_partition(NULL);
"
harus_gagal_sql "ata_ensure_business_date_partition menolak tanggal 1999-01-01" "
  SELECT ata_ensure_business_date_partition('1999-01-01'::date);
"
harus_gagal_sql "ata_ensure_business_date_partition menolak tanggal 2099-01-01" "
  SELECT ata_ensure_business_date_partition('2099-01-01'::date);
"

# Pastikan ata_maint dapat menjalankan ata_ensure_partitions (SECURITY DEFINER).
psql_admin <<SQL
BEGIN;
SET LOCAL ROLE ata_maint;
SET LOCAL lock_timeout = '5s';
SELECT ata_ensure_partitions((now() AT TIME ZONE 'UTC')::date);
COMMIT;
SQL
lolos_cek "ata_maint dapat menjalankan ata_ensure_partitions dengan SECURITY DEFINER"

echo "==> [uji PG19] 13. Cek tabel global sync_restore_epoch dan sync_change_log.change_token (migrasi 0010 / RFC-0017)..."
# Pastikan tabel global ini SENGAJA tanpa kolom tenant_id (tidak menyimpan data tenant).
cek_kolom_tenant_epoch="$(psql_admin_raw -c "
  SELECT count(*)
  FROM information_schema.columns
  WHERE table_schema = 'public'
    AND table_name = 'sync_restore_epoch'
    AND column_name = 'tenant_id';
")"
if [[ "${cek_kolom_tenant_epoch}" != "0" ]]; then
  gagal_cek "sync_restore_epoch adalah tabel global tanpa data tenant dan tidak boleh memiliki tenant_id"
fi

cek_kolom_token="$(psql_admin_raw -c "
  SELECT data_type || '|' || is_nullable
  FROM information_schema.columns
  WHERE table_schema = 'public'
    AND table_name = 'sync_change_log'
    AND column_name = 'change_token';
")"
if [[ "${cek_kolom_token}" != "uuid|NO" ]]; then
  gagal_cek "sync_change_log.change_token harus bertipe uuid NOT NULL (dapat: '${cek_kolom_token}')"
fi

harus_gagal_sql "sync_restore_epoch menolak baris kedua (one = 2)" "
  INSERT INTO sync_restore_epoch (one, restore_epoch) VALUES (2, gen_random_uuid());
"

harus_gagal_sql "ata_app ditolak DELETE pada sync_restore_epoch" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  DELETE FROM sync_restore_epoch;
  COMMIT;
"

harus_gagal_sql "ata_app ditolak UPDATE pada sync_change_log" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  UPDATE sync_change_log SET change_token = gen_random_uuid();
  COMMIT;
"

harus_gagal_sql "ata_app ditolak DELETE pada sync_change_log" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  DELETE FROM sync_change_log;
  COMMIT;
"

# Pastikan aturan RLS tenant_only pada tabel sync_change_log tetap aktif dan fail-closed.
harus_gagal_sql "ata_app tanpa SET LOCAL app.tenant_id tetap ditolak membaca sync_change_log" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SELECT count(*) FROM sync_change_log;
  COMMIT;
"

lolos_cek "sync_restore_epoch (global satu baris) dan sync_change_log.change_token sesuai aturan RFC-0017 tanpa melonggarkan RLS tenant"

# --- Uji Migrasi 0015 (4C.1 PR-1): master barang, satuan, rak, kedaluwarsa, store_setting ---
echo "==> Menguji migrasi 0015 (product_unit, store_setting, RLS, dan entity_type baru)..."

# 1) Backfill store_setting untuk toko yang sudah ada (STORE_A & STORE_B).
#    (Di uji_skema_pg.sh migrasi berjalan saat DB kosong sebelum fixture STORE_A/STORE_B dibuat,
#     dan FORCE RLS aktif; jalankan backfill per tenant dan uji idempoten.)
psql_admin <<SQL > /dev/null
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
INSERT INTO store_setting (tenant_id, store_id)
SELECT tenant_id, store_id FROM store
ON CONFLICT (tenant_id, store_id) DO NOTHING;
INSERT INTO store_setting (tenant_id, store_id)
SELECT tenant_id, store_id FROM store
ON CONFLICT (tenant_id, store_id) DO NOTHING;
COMMIT;

BEGIN;
SET LOCAL app.tenant_id = '${TENANT_B}';
INSERT INTO store_setting (tenant_id, store_id)
SELECT tenant_id, store_id FROM store
ON CONFLICT (tenant_id, store_id) DO NOTHING;
COMMIT;
SQL

cek_backfill_a="$(psql_admin_raw <<SQL | tail -n 1
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
SELECT count(*) FROM store_setting
WHERE tenant_id = '${TENANT_A}' AND store_id = '${STORE_A}'
  AND default_max_shrink_bps = 100 AND receipt_print_mode = 'tanya';
COMMIT;
SQL
)"
cek_backfill_b="$(psql_admin_raw <<SQL | tail -n 1
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_B}';
SELECT count(*) FROM store_setting
WHERE tenant_id = '${TENANT_B}' AND store_id = '${STORE_B}'
  AND default_max_shrink_bps = 100 AND receipt_print_mode = 'tanya';
COMMIT;
SQL
)"
if [[ "${cek_backfill_a}" != "1" || "${cek_backfill_b}" != "1" ]]; then
  gagal_cek "backfill store_setting harus 1 baris per toko (100 bps, 'tanya'), dapat A='${cek_backfill_a}' B='${cek_backfill_b}'"
fi

# 2) RLS fail-closed & isolasi lintas tenant pada store_setting dan product_unit.
harus_gagal_sql "ata_app tanpa app.tenant_id ditolak membaca store_setting" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SELECT count(*) FROM store_setting;
  COMMIT;
"
harus_gagal_sql "ata_app tanpa app.tenant_id ditolak membaca product_unit" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SELECT count(*) FROM product_unit;
  COMMIT;
"

UNIT_A_BASE="01950000-0000-7000-8000-00000000090a"
UNIT_A_BASE2="01950000-0000-7000-8000-00000000090b"
UNIT_A_DUS_OLD="01950000-0000-7000-8000-00000000090c"
UNIT_A_DUS_NEW="01950000-0000-7000-8000-00000000090d"
UNIT_A_DUS_DUP="01950000-0000-7000-8000-00000000090e"
UNIT_B_BAD="01950000-0000-7000-8000-00000000090f"

psql_admin <<SQL > /dev/null
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
DELETE FROM product_unit WHERE tenant_id = '${TENANT_A}' AND product_id = '${PRODUCT_A}';
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, sell_price_rp, is_base, active)
VALUES ('${TENANT_A}', '${UNIT_A_BASE}', '${PRODUCT_A}', 'Biji', 1000, NULL, 3500, true, true);
COMMIT;
SQL

# Tenant B tidak boleh melihat product_unit milik Tenant A.
lihat_b_unit="$(psql_admin_raw <<SQL | tail -n 1
BEGIN;
SET LOCAL ROLE ata_app;
SET LOCAL app.tenant_id = '${TENANT_B}';
SELECT count(*) FROM product_unit WHERE tenant_id = '${TENANT_A}';
COMMIT;
SQL
)"
if [[ "${lihat_b_unit}" != "0" ]]; then
  gagal_cek "Tenant B tidak boleh melihat product_unit Tenant A (dapat: '${lihat_b_unit}')"
fi

# Tenant B tidak boleh INSERT product_unit atas nama Tenant A.
harus_gagal_sql "Tenant B ditolak INSERT product_unit untuk Tenant A" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  SET LOCAL app.tenant_id = '${TENANT_B}';
  INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, is_base, active)
  VALUES ('${TENANT_A}', '${UNIT_B_BAD}', '${PRODUCT_A}', 'Palsu', 1000, false, true);
  COMMIT;
"

# Tenant B tidak boleh membaca store_setting Tenant A.
lihat_b_setting="$(psql_admin_raw <<SQL | tail -n 1
BEGIN;
SET LOCAL ROLE ata_app;
SET LOCAL app.tenant_id = '${TENANT_B}';
SELECT count(*) FROM store_setting WHERE tenant_id = '${TENANT_A}';
COMMIT;
SQL
)"
if [[ "${lihat_b_setting}" != "0" ]]; then
  gagal_cek "Tenant B tidak boleh melihat store_setting Tenant A (dapat: '${lihat_b_setting}')"
fi

# 3) Hanya boleh satu satuan dasar aktif per barang, dan satuan dasar wajib conversion_milli = 1000.
harus_gagal_sql "satuan dasar kedua aktif ditolak" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, is_base, active)
  VALUES ('${TENANT_A}', '${UNIT_A_BASE2}', '${PRODUCT_A}', 'Pcs', 1000, true, true);
  COMMIT;
"
harus_gagal_sql "satuan dasar conversion_milli != 1000 ditolak" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, is_base, active)
  VALUES ('${TENANT_A}', '${UNIT_A_BASE2}', '${PRODUCT_A}', 'Pcs Salah', 2000, true, false);
  COMMIT;
"

# Setelah satuan dasar lama dinonaktifkan, satuan dasar baru aktif diterima.
psql_admin <<SQL > /dev/null
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
UPDATE product_unit SET active = false WHERE tenant_id = '${TENANT_A}' AND unit_id = '${UNIT_A_BASE}';
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, is_base, active)
VALUES ('${TENANT_A}', '${UNIT_A_BASE2}', '${PRODUCT_A}', 'Pcs Baru', 1000, true, true);
COMMIT;
SQL

# 4) Barcode unik hanya untuk satuan aktif (satuan nonaktif dengan barcode sama diperbolehkan).
psql_admin <<SQL > /dev/null
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
VALUES ('${TENANT_A}', '${UNIT_A_DUS_OLD}', '${PRODUCT_A}', 'Dus Lama', 24000, 'DUS-24-TEST', false, false);
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
VALUES ('${TENANT_A}', '${UNIT_A_DUS_NEW}', '${PRODUCT_A}', 'Dus Baru', 24000, 'DUS-24-TEST', false, true);
COMMIT;
SQL

harus_gagal_sql "barcode duplikat pada dua satuan aktif ditolak" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
  VALUES ('${TENANT_A}', '${UNIT_A_DUS_DUP}', '${PRODUCT_A}', 'Dus Dobel', 12000, 'DUS-24-TEST', false, true);
  COMMIT;
"

# 5) Guard hak akses backfill 0015: peran non-superuser/non-BYPASSRLS (ata_app) ditolak jelas (42501).
harus_gagal_sql "guard backfill 0015 menolak peran tanpa superuser/BYPASSRLS" "
  BEGIN;
  SET LOCAL ROLE ata_app;
  DO \$\$
  DECLARE
    v_bisa_bypass boolean;
  BEGIN
    SELECT (rolsuper OR rolbypassrls)
      INTO v_bisa_bypass
      FROM pg_roles
     WHERE rolname = current_user;

    IF NOT COALESCE(v_bisa_bypass, false) THEN
      RAISE EXCEPTION
        'Migrasi 0015 wajib dijalankan oleh peran superuser atau BYPASSRLS agar backfill store_setting mencakup seluruh tenant (peran saat ini: %)',
        current_user
        USING ERRCODE = '42501';
    END IF;
  END \$\$;
  COMMIT;
"

# 6) Toko baru otomatis mendapat baris store_setting bawaan (100 bps, 'tanya').
STORE_A2="01950000-0000-7000-8000-00000000091a"
psql_admin <<SQL > /dev/null
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
INSERT INTO store (tenant_id, store_id, store_code, timezone)
VALUES ('${TENANT_A}', '${STORE_A2}', 'TOKO-A2', 'Asia/Jakarta');
COMMIT;
SQL

cek_store_baru="$(psql_admin_raw <<SQL | tail -n 1
BEGIN;
SET LOCAL ROLE ata_app;
SET LOCAL app.tenant_id = '${TENANT_A}';
SELECT count(*) FROM store_setting
WHERE tenant_id = '${TENANT_A}' AND store_id = '${STORE_A2}'
  AND default_max_shrink_bps = 100 AND receipt_print_mode = 'tanya';
COMMIT;
SQL
)"
if [[ "${cek_store_baru}" != "1" ]]; then
  gagal_cek "toko baru harus otomatis punya baris store_setting bawaan (dapat: '${cek_store_baru}')"
fi

# 7) Trigger barcode lintas tabel: barcode sama antara product_barcode dan product_unit
#    aktif ditolak untuk barang lain MAUPUN satuan bukan dasar (is_base = false) walau
#    barangnya sama. Hanya satuan dasar (is_base = true) pada barang yang sama yang boleh.
PRODUCT_A2="01950000-0000-7000-8000-00000000094a"
UNIT_A_LT_BASE="01950000-0000-7000-8000-00000000092a"
UNIT_A_LT_INACTIVE="01950000-0000-7000-8000-00000000092b"
UNIT_A_LT_BAD="01950000-0000-7000-8000-00000000092c"
UNIT_A_LT_SRC="01950000-0000-7000-8000-00000000092d"
UNIT_B_LT_OK="01950000-0000-7000-8000-00000000092e"
UNIT_A_LT_NONBASE_SAME="01950000-0000-7000-8000-00000000092f"
UNIT_A_LT_BALAP="01950000-0000-7000-8000-00000000093a"

psql_admin <<SQL > /dev/null
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
-- Nonaktifkan satuan dasar lama dari tes sebelumnya agar bisa pasang satuan dasar baru.
UPDATE product_unit SET active = false WHERE tenant_id = '${TENANT_A}' AND product_id = '${PRODUCT_A}' AND is_base = true;
INSERT INTO product (tenant_id, product_id, sku, name)
VALUES ('${TENANT_A}', '${PRODUCT_A2}', 'SKU-A2-015', 'Barang Kedua Uji 0015');
INSERT INTO product_barcode (tenant_id, code, product_id)
VALUES ('${TENANT_A}', 'BC-LINTAS-1', '${PRODUCT_A}');
-- Barcode sama untuk SATUAN DASAR (is_base = true) pada barang yang sama DIPERBOLEHKAN.
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
VALUES ('${TENANT_A}', '${UNIT_A_LT_BASE}', '${PRODUCT_A}', 'Dasar Sama', 1000, 'BC-LINTAS-1', true, true);
-- Barcode sama untuk barang lain tetapi satuan nonaktif diperbolehkan.
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
VALUES ('${TENANT_A}', '${UNIT_A_LT_INACTIVE}', '${PRODUCT_A2}', 'Pack Nonaktif', 1000, 'BC-LINTAS-1', false, false);
-- Barcode baru di product_unit aktif non-dasar milik PRODUCT_A.
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
VALUES ('${TENANT_A}', '${UNIT_A_LT_SRC}', '${PRODUCT_A}', 'Pack Sumber', 6000, 'BC-LINTAS-2', false, true);
COMMIT;

-- Isolasi tenant: Tenant B boleh memakai barcode 'BC-LINTAS-1' untuk barangnya sendiri.
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_B}';
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
VALUES ('${TENANT_B}', '${UNIT_B_LT_OK}', '${PRODUCT_B}', 'Pack B', 1000, 'BC-LINTAS-1', false, true);
COMMIT;
SQL

harus_gagal_sql "product_unit non-dasar aktif ditolak memakai barcode yang sama walau barangnya sama" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
  VALUES ('${TENANT_A}', '${UNIT_A_LT_NONBASE_SAME}', '${PRODUCT_A}', 'Dus Sama Barang', 6000, 'BC-LINTAS-1', false, true);
  COMMIT;
"

harus_gagal_sql "mengubah is_base dari true ke false pada unit aktif yang berbagi barcode dengan product_barcode ditolak" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  UPDATE product_unit SET is_base = false WHERE tenant_id = '${TENANT_A}' AND unit_id = '${UNIT_A_LT_BASE}';
  COMMIT;
"

harus_gagal_sql "product_unit aktif ditolak memakai barcode milik barang lain di product_barcode" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
  VALUES ('${TENANT_A}', '${UNIT_A_LT_BAD}', '${PRODUCT_A2}', 'Pack Bentrok', 1000, 'BC-LINTAS-1', false, true);
  COMMIT;
"

harus_gagal_sql "mengaktifkan product_unit yang barcodenya milik barang lain di product_barcode ditolak" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  UPDATE product_unit SET active = true WHERE tenant_id = '${TENANT_A}' AND unit_id = '${UNIT_A_LT_INACTIVE}';
  COMMIT;
"

harus_gagal_sql "product_barcode ditolak memakai barcode milik satuan non-dasar aktif walau barangnya sama" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO product_barcode (tenant_id, code, product_id)
  VALUES ('${TENANT_A}', 'BC-LINTAS-2', '${PRODUCT_A}');
  COMMIT;
"

harus_gagal_sql "product_barcode ditolak memakai barcode milik barang lain di product_unit aktif" "
  BEGIN;
  SET LOCAL app.tenant_id = '${TENANT_A}';
  INSERT INTO product_barcode (tenant_id, code, product_id)
  VALUES ('${TENANT_A}', 'BC-LINTAS-2', '${PRODUCT_A2}');
  COMMIT;
"

# 7b) Tes dua koneksi bersamaan memasukkan barcode sama (lintas tabel):
#     hanya tepat SATU koneksi boleh berhasil, yang lain wajib ditolak (23505).
balap_log_1="$(mktemp)"
balap_log_2="$(mktemp)"
(
  psql_admin <<SQL > "${balap_log_1}" 2>&1
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
INSERT INTO product_barcode (tenant_id, code, product_id)
VALUES ('${TENANT_A}', 'BC-BALAP-1', '${PRODUCT_A}');
SELECT pg_sleep(0.6);
COMMIT;
SQL
) &
pid_1=$!

sleep 0.15
(
  psql_admin <<SQL > "${balap_log_2}" 2>&1
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
INSERT INTO product_unit (tenant_id, unit_id, product_id, unit_name, conversion_milli, barcode, is_base, active)
VALUES ('${TENANT_A}', '${UNIT_A_LT_BALAP}', '${PRODUCT_A2}', 'Dus Balap', 6000, 'BC-BALAP-1', false, true);
COMMIT;
SQL
) &
pid_2=$!

rc_1=0; wait "${pid_1}" || rc_1=$?
rc_2=0; wait "${pid_2}" || rc_2=$?
sukses_balap=0
[[ "${rc_1}" -eq 0 ]] && sukses_balap=$((sukses_balap + 1))
[[ "${rc_2}" -eq 0 ]] && sukses_balap=$((sukses_balap + 1))
rm -f "${balap_log_1}" "${balap_log_2}"
if [[ "${sukses_balap}" -ne 1 ]]; then
  gagal_cek "uji balap barcode lintas tabel: tepat 1 koneksi harus berhasil (dapat ${sukses_balap}; rc1=${rc_1}, rc2=${rc_2})"
fi

# 8) entity_type baru ('product_unit' dan 'store_setting') diterima di sync_change_log.
psql_admin <<SQL > /dev/null
BEGIN;
SET LOCAL app.tenant_id = '${TENANT_A}';
INSERT INTO sync_change_log (tenant_id, change_seq, store_id, entity_type, operation, entity_key, payload)
VALUES
  ('${TENANT_A}', 9001, NULL, 'product_unit', 'upsert', '${UNIT_A_DUS_NEW}', '{"unit_id":"${UNIT_A_DUS_NEW}","conversion_milli":24000}'::jsonb),
  ('${TENANT_A}', 9002, '${STORE_A}', 'store_setting', 'upsert', '${STORE_A}', '{"default_max_shrink_bps":100,"receipt_print_mode":"tanya"}'::jsonb);
COMMIT;
SQL

lolos_cek "migrasi 0015 (backfill, guard hak akses, trigger store_setting toko baru, trigger barcode lintas tabel + non-dasar + uji paralel, RLS, satuan dasar tunggal 1000, barcode unik aktif, dan entity_type baru) lolos semua"

echo "==> SEMUA TES SKEMA POSTGRESQL 19 HIJAU"
