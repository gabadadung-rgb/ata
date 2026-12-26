-- Migrasi 0007: Pemeliharaan partisi otomatis, peran ata_maint, dan partisi bulan lama offline (BUG-0012).
-- Acuan: docs/Rancangan_Ata_revisi.md bagian 10.1 dan 11, docs/adr/ADR-0021-pemeliharaan-partisi.md.
--
-- Catatan:
-- - Migrasi lama (0001-0006) tidak diubah.
-- - Migrasi 0006_sync_downlink.sql tidak menambah tabel berpartisi baru.
-- - Peran ata_maint dibuat NOLOGIN NOINHERIT (kata sandi akun login ata_maint_worker
--   diatur di luar repo lewat secret manager / ALTER ROLE).
-- - Semua fungsi SECURITY DEFINER memakai search_path = pg_catalog, public, pg_temp,
--   dimiliki oleh peran migrasi/admin pemilik tabel, dan hak EXECUTE dicabut dari PUBLIC.

-- 1) Peran kemampuan pemeliharaan partisi (terpisah dari ata_app dan ata_outbox).
DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'ata_maint') THEN
    CREATE ROLE ata_maint NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOLOGIN;
  END IF;
END $$;

GRANT USAGE ON SCHEMA public TO ata_maint;

-- Pastikan peran pembuat migrasi bukan peran aplikasi/outbox/maint.
DO $$
BEGIN
  IF current_user IN ('ata_app', 'ata_outbox', 'ata_maint') THEN
    RAISE EXCEPTION 'migrasi 0007 wajib dijalankan oleh peran pemilik tabel/admin, bukan %', current_user;
  END IF;
END $$;

-- 2) Perkeras helper internal pembuat partisi (allowlist nama tabel, search_path ketat,
--    dan cabut akses langsung partisi anak dari PUBLIC, ata_app, ata_outbox, ata_maint).
CREATE OR REPLACE FUNCTION ata_create_monthly_partition(
  p_table text,
  p_month_start date
) RETURNS void
LANGUAGE plpgsql
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
  v_start date := date_trunc('month', p_month_start)::date;
  v_end   date := (v_start + interval '1 month')::date;
  v_name  text := format('%s_%s', p_table, to_char(v_start, 'YYYY_MM'));
BEGIN
  IF p_table NOT IN (
    'sale', 'sale_line', 'payment', 'payment_event', 'stock_movement', 'chain_checkpoint'
  ) THEN
    RAISE EXCEPTION 'tabel bulanan tidak diizinkan: %', p_table;
  END IF;

  EXECUTE format(
    'CREATE TABLE IF NOT EXISTS public.%I PARTITION OF public.%I FOR VALUES FROM (%L) TO (%L)',
    v_name, p_table, v_start, v_end
  );
  EXECUTE format('REVOKE ALL ON TABLE public.%I FROM PUBLIC, ata_app, ata_outbox, ata_maint', v_name);
END;
$$;

CREATE OR REPLACE FUNCTION ata_create_weekly_partition(
  p_table text,
  p_date date
) RETURNS void
LANGUAGE plpgsql
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
  v_start timestamptz := date_trunc('week', p_date::timestamptz AT TIME ZONE 'UTC') AT TIME ZONE 'UTC';
  v_end   timestamptz := v_start + interval '7 days';
  v_name  text := format('%s_%s', p_table, to_char(v_start AT TIME ZONE 'UTC', 'IYYY_"w"IW'));
BEGIN
  IF p_table <> 'command_log' THEN
    RAISE EXCEPTION 'tabel mingguan tidak diizinkan: %', p_table;
  END IF;

  EXECUTE format(
    'CREATE TABLE IF NOT EXISTS public.%I PARTITION OF public.%I FOR VALUES FROM (%L) TO (%L)',
    v_name, p_table, v_start, v_end
  );
  EXECUTE format('REVOKE ALL ON TABLE public.%I FROM PUBLIC, ata_app, ata_outbox, ata_maint', v_name);
END;
$$;

CREATE OR REPLACE FUNCTION ata_create_daily_partition(
  p_table text,
  p_date date
) RETURNS void
LANGUAGE plpgsql
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
  v_start timestamptz := (p_date::timestamp AT TIME ZONE 'UTC');
  v_end   timestamptz := v_start + interval '1 day';
  v_name  text := format('%s_%s', p_table, to_char(p_date, 'YYYY_MM_DD'));
BEGIN
  IF p_table <> 'outbox' THEN
    RAISE EXCEPTION 'tabel harian tidak diizinkan: %', p_table;
  END IF;

  EXECUTE format(
    'CREATE TABLE IF NOT EXISTS public.%I PARTITION OF public.%I FOR VALUES FROM (%L) TO (%L)',
    v_name, p_table, v_start, v_end
  );
  EXECUTE format('REVOKE ALL ON TABLE public.%I FROM PUBLIC, ata_app, ata_outbox, ata_maint', v_name);
END;
$$;

-- 3) Definisikan ulang ata_ensure_partitions sebagai SECURITY DEFINER dengan cakupan lebih lega:
--    - buku besar bulanan: bulan acuan + 3 bulan ke depan
--    - command_log mingguan: minggu acuan + 4 minggu ke depan
--    - outbox harian: hari acuan + 7 hari ke depan
CREATE OR REPLACE FUNCTION ata_ensure_partitions(p_ref_date date)
RETURNS void
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
  v_table  text;
  v_offset int;
BEGIN
  IF p_ref_date IS NULL THEN
    RAISE EXCEPTION 'p_ref_date tidak boleh NULL';
  END IF;

  PERFORM pg_advisory_xact_lock(hashtextextended('ata.partisi.rutin.v1', 0));

  FOREACH v_table IN ARRAY ARRAY[
    'sale', 'sale_line', 'payment', 'payment_event', 'stock_movement', 'chain_checkpoint'
  ]
  LOOP
    FOR v_offset IN 0..3 LOOP
      PERFORM ata_create_monthly_partition(
        v_table,
        (date_trunc('month', p_ref_date)::date + make_interval(months => v_offset))::date
      );
    END LOOP;
  END LOOP;

  FOR v_offset IN 0..4 LOOP
    PERFORM ata_create_weekly_partition(
      'command_log',
      (p_ref_date + (v_offset * 7))::date
    );
  END LOOP;

  FOR v_offset IN 0..7 LOOP
    PERFORM ata_create_daily_partition(
      'outbox',
      (p_ref_date + v_offset)::date
    );
  END LOOP;
END;
$$;

-- 4) Fungsi super sempit untuk kiriman lama dari perangkat offline (rancangan bagian 11).
--    Hanya membuat partisi bulanan untuk 6 tabel buku besar, tanpa menerima nama tabel bebas.
CREATE OR REPLACE FUNCTION ata_ensure_business_date_partition(p_business_date date)
RETURNS void
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public, pg_temp
AS $$
DECLARE
  v_today   date := (now() AT TIME ZONE 'UTC')::date;
  v_start   date;
  v_table   text;
BEGIN
  IF p_business_date IS NULL THEN
    RAISE EXCEPTION 'business_date tidak boleh NULL';
  END IF;

  IF p_business_date < DATE '2020-01-01' THEN
    RAISE EXCEPTION 'business_date terlalu lama (batas bawah 2020-01-01): %', p_business_date;
  END IF;

  IF p_business_date > (v_today + 31) THEN
    RAISE EXCEPTION 'business_date terlalu jauh di masa depan (batas atas %): %',
      (v_today + 31), p_business_date;
  END IF;

  v_start := date_trunc('month', p_business_date)::date;
  PERFORM pg_advisory_xact_lock(
    hashtextextended('ata.partisi.bulan.v1:' || to_char(v_start, 'YYYY_MM'), 0)
  );

  FOREACH v_table IN ARRAY ARRAY[
    'sale', 'sale_line', 'payment', 'payment_event', 'stock_movement', 'chain_checkpoint'
  ]
  LOOP
    PERFORM ata_create_monthly_partition(v_table, v_start);
  END LOOP;
END;
$$;

-- 5) Cabut seluruh hak EXECUTE dari PUBLIC dan peran non-admin terlebih dahulu,
--    lalu berikan hak paling minim sesuai ADR-0021 (Pilihan 1A).
REVOKE ALL ON FUNCTION ata_create_monthly_partition(text, date) FROM PUBLIC, ata_app, ata_outbox, ata_maint;
REVOKE ALL ON FUNCTION ata_create_weekly_partition(text, date) FROM PUBLIC, ata_app, ata_outbox, ata_maint;
REVOKE ALL ON FUNCTION ata_create_daily_partition(text, date) FROM PUBLIC, ata_app, ata_outbox, ata_maint;
REVOKE ALL ON FUNCTION ata_ensure_partitions(date) FROM PUBLIC, ata_app, ata_outbox, ata_maint;
REVOKE ALL ON FUNCTION ata_ensure_business_date_partition(date) FROM PUBLIC, ata_app, ata_outbox, ata_maint;

GRANT EXECUTE ON FUNCTION ata_ensure_partitions(date) TO ata_maint;
GRANT EXECUTE ON FUNCTION ata_ensure_business_date_partition(date) TO ata_app, ata_maint;

-- 6) Perluas partisi saat ini sesuai cakupan baru.
SELECT ata_ensure_partitions((now() AT TIME ZONE 'UTC')::date);
