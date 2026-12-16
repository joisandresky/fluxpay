DROP TABLE IF EXISTS faults;
DROP INDEX IF EXISTS operation_events_pending_idx;

ALTER TABLE operation_events
    DROP COLUMN IF EXISTS duplicate_count,
    DROP COLUMN IF EXISTS last_error,
    DROP COLUMN IF EXISTS next_attempt_at,
    DROP COLUMN IF EXISTS attempts,
    DROP COLUMN IF EXISTS delivered_at;

ALTER TABLE operations
    DROP CONSTRAINT IF EXISTS operations_related_ref_fkey,
    DROP CONSTRAINT IF EXISTS operations_refund_reference_check,
    DROP CONSTRAINT IF EXISTS operations_authorization_check,
    DROP CONSTRAINT IF EXISTS operations_status_version_check,
    DROP CONSTRAINT IF EXISTS operations_kind_check,
    DROP CONSTRAINT IF EXISTS operations_async_method_check,
    DROP CONSTRAINT IF EXISTS operations_method_check,
    DROP CONSTRAINT IF EXISTS operations_version_check,
    DROP CONSTRAINT IF EXISTS operations_status_check,
    DROP CONSTRAINT IF EXISTS operations_amount_check,
    DROP COLUMN IF EXISTS related_ref;

DO $$
DECLARE c record;
BEGIN
    FOR c IN
        SELECT conname FROM pg_constraint
        WHERE conrelid = 'operations'::regclass AND contype = 'c'
    LOOP
        EXECUTE format('ALTER TABLE operations DROP CONSTRAINT %I', c.conname);
    END LOOP;
END $$;

ALTER TABLE operations
    ADD CONSTRAINT operations_amount_check CHECK (amount BETWEEN 1 AND 1000000000),
    ADD CONSTRAINT operations_status_check CHECK (status IN ('PENDING', 'SUCCEEDED')),
    ADD CONSTRAINT operations_version_check CHECK (version BETWEEN 1 AND 2),
    ADD CONSTRAINT operations_method_check CHECK (method IN ('CARD_TEST', 'VA_TEST', 'QR_TEST')),
    ADD CONSTRAINT operations_async_method_check CHECK (method = 'CARD_TEST' OR kind = 'CHARGE'),
    ADD CONSTRAINT operations_status_version_check CHECK (
        (status, version) IN (('PENDING', 1), ('SUCCEEDED', 1), ('SUCCEEDED', 2))
    );
