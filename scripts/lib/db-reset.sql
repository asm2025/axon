DO $axon_reset$
DECLARE
    schema_name text;
BEGIN
    IF current_database() <> 'axon' THEN
        RAISE EXCEPTION 'refusing to reset database %', current_database();
    END IF;
    FOR schema_name IN
        SELECT nspname
        FROM pg_catalog.pg_namespace
        WHERE nspname <> 'information_schema'
          AND left(nspname, 3) <> 'pg_'
    LOOP
        EXECUTE format('DROP SCHEMA IF EXISTS %I CASCADE', schema_name);
    END LOOP;
    CREATE SCHEMA public AUTHORIZATION pg_database_owner;
    GRANT USAGE ON SCHEMA public TO PUBLIC;
    REVOKE CREATE ON SCHEMA public FROM PUBLIC;
END
$axon_reset$;
