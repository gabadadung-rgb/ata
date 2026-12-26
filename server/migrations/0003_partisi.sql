-- Migrasi 0003: Fungsi pembuat partisi otomatis dan pembuatan partisi awal.
-- Acuan: docs/Rancangan_Ata_revisi.md bagian 10.1 dan ADR-0014.
--
-- Jadwal partisi:
-- - Bulanan untuk buku besar: sale, sale_line, payment, payment_event, stock_movement, chain_checkpoint
-- - Mingguan untuk command_log
-- - Harian untuk outbox
--
-- Catatan keamanan: partisi anak TIDAK diberi GRANT langsung kepada ata_app atau ata_outbox.
-- Akses aplikasi wajib selalu melewati tabel induk agar hak akses dan RLS konsisten.

CREATE OR REPLACE FUNCTION ata_create_monthly_partition(
  p_table text,
  p_month_start date
) RETURNS void
LANGUAGE plpgsql
AS $$
DECLARE
  v_start date := date_trunc('month', p_month_start)::date;
  v_end   date := (v_start + interval '1 month')::date;
  v_name  text := format('%s_%s', p_table, to_char(v_start, 'YYYY_MM'));
BEGIN
  EXECUTE format(
    'CREATE TABLE IF NOT EXISTS %I PARTITION OF %I FOR VALUES FROM (%L) TO (%L)',
    v_name, p_table, v_start, v_end
  );
  -- Cabut semua akses langsung pada partisi anak dari PUBLIC, ata_app, dan ata_outbox.
  EXECUTE format('REVOKE ALL ON TABLE %I FROM PUBLIC, ata_app, ata_outbox', v_name);
END;
$$;

CREATE OR REPLACE FUNCTION ata_create_weekly_partition(
  p_table text,
  p_date date
) RETURNS void
LANGUAGE plpgsql
AS $$
DECLARE
  v_start timestamptz := date_trunc('week', p_date::timestamptz AT TIME ZONE 'UTC') AT TIME ZONE 'UTC';
  v_end   timestamptz := v_start + interval '7 days';
  v_name  text := format('%s_%s', p_table, to_char(v_start AT TIME ZONE 'UTC', 'IYYY_"w"IW'));
BEGIN
  EXECUTE format(
    'CREATE TABLE IF NOT EXISTS %I PARTITION OF %I FOR VALUES FROM (%L) TO (%L)',
    v_name, p_table, v_start, v_end
  );
  EXECUTE format('REVOKE ALL ON TABLE %I FROM PUBLIC, ata_app, ata_outbox', v_name);
END;
$$;

CREATE OR REPLACE FUNCTION ata_create_daily_partition(
  p_table text,
  p_date date
) RETURNS void
LANGUAGE plpgsql
AS $$
DECLARE
  v_start timestamptz := (p_date::timestamp AT TIME ZONE 'UTC');
  v_end   timestamptz := v_start + interval '1 day';
  v_name  text := format('%s_%s', p_table, to_char(p_date, 'YYYY_MM_DD'));
BEGIN
  EXECUTE format(
    'CREATE TABLE IF NOT EXISTS %I PARTITION OF %I FOR VALUES FROM (%L) TO (%L)',
    v_name, p_table, v_start, v_end
  );
  EXECUTE format('REVOKE ALL ON TABLE %I FROM PUBLIC, ata_app, ata_outbox', v_name);
END;
$$;

-- Membuat partisi untuk tanggal acuan beserta cadangan periode berikutnya.
CREATE OR REPLACE FUNCTION ata_ensure_partitions(p_ref_date date)
RETURNS void
LANGUAGE plpgsql
AS $$
DECLARE
  v_table text;
  v_offset int;
BEGIN
  -- 1) Buku besar bulanan: bulan acuan + 1 bulan ke depan.
  FOREACH v_table IN ARRAY ARRAY[
    'sale', 'sale_line', 'payment', 'payment_event', 'stock_movement', 'chain_checkpoint'
  ]
  LOOP
    FOR v_offset IN 0..1 LOOP
      PERFORM ata_create_monthly_partition(
        v_table,
        (date_trunc('month', p_ref_date)::date + make_interval(months => v_offset))::date
      );
    END LOOP;
  END LOOP;

  -- 2) command_log mingguan: minggu acuan + 1 minggu ke depan.
  FOR v_offset IN 0..1 LOOP
    PERFORM ata_create_weekly_partition(
      'command_log',
      (p_ref_date + (v_offset * 7))::date
    );
  END LOOP;

  -- 3) outbox harian: hari acuan + 2 hari ke depan.
  FOR v_offset IN 0..2 LOOP
    PERFORM ata_create_daily_partition(
      'outbox',
      (p_ref_date + v_offset)::date
    );
  END LOOP;
END;
$$;

-- Pastikan peran aplikasi dan outbox tidak bisa memanggil fungsi pembuat partisi.
REVOKE ALL ON FUNCTION ata_create_monthly_partition(text, date) FROM PUBLIC, ata_app, ata_outbox;
REVOKE ALL ON FUNCTION ata_create_weekly_partition(text, date) FROM PUBLIC, ata_app, ata_outbox;
REVOKE ALL ON FUNCTION ata_create_daily_partition(text, date) FROM PUBLIC, ata_app, ata_outbox;
REVOKE ALL ON FUNCTION ata_ensure_partitions(date) FROM PUBLIC, ata_app, ata_outbox;

-- Buat partisi awal berdasarkan tanggal UTC saat migrasi dijalankan.
SELECT ata_ensure_partitions((now() AT TIME ZONE 'UTC')::date);
