ALTER TABLE settlements DROP CONSTRAINT IF EXISTS settlements_provider_operation_fkey;
ALTER TABLE payouts DROP CONSTRAINT IF EXISTS payouts_provider_operation_fkey;
ALTER TABLE refunds DROP CONSTRAINT IF EXISTS refunds_provider_operation_fkey;

DROP INDEX IF EXISTS provider_operations_unresolved_idx;
DROP INDEX IF EXISTS provider_operations_one_payout;
DROP INDEX IF EXISTS provider_operations_one_settlement;
DROP INDEX IF EXISTS provider_operations_one_refund;

ALTER TABLE provider_operations DROP CONSTRAINT IF EXISTS provider_operations_num_nonnulls_check;
ALTER TABLE provider_operations DROP CONSTRAINT IF EXISTS provider_operations_check1;
ALTER TABLE provider_operations DROP CONSTRAINT IF EXISTS provider_operations_check;
ALTER TABLE provider_operations DROP CONSTRAINT IF EXISTS provider_operations_status_check;

ALTER TABLE provider_operations
    DROP COLUMN IF EXISTS next_check_at,
    DROP COLUMN IF EXISTS payout_id,
    DROP COLUMN IF EXISTS settlement_id,
    DROP COLUMN IF EXISTS refund_id;

-- Restore the previous constraints only when no generalized rows exist.
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM provider_operations WHERE attempt_id IS NULL) THEN
        ALTER TABLE provider_operations ALTER COLUMN attempt_id SET NOT NULL;
        ALTER TABLE provider_operations
            ADD CONSTRAINT provider_operations_status_check
            CHECK (status IN ('PENDING', 'UNKNOWN', 'SUCCEEDED'));
        ALTER TABLE provider_operations
            ADD CONSTRAINT provider_operations_check
            CHECK ((status = 'SUCCEEDED') = (provider_ref IS NOT NULL AND provider_version IS NOT NULL));
    END IF;
END $$;

DROP TABLE IF EXISTS settlement_items;
DROP TABLE IF EXISTS payouts;
DROP TABLE IF EXISTS refunds;
DROP TABLE IF EXISTS capture_allocations;
DROP TABLE IF EXISTS settlements;

DROP TRIGGER IF EXISTS ledger_entries_immutable ON ledger_entries;
DROP TRIGGER IF EXISTS journals_immutable ON journals;
DROP TRIGGER IF EXISTS journals_balanced ON journals;
DROP FUNCTION IF EXISTS forbid_ledger_mutation();
DROP FUNCTION IF EXISTS check_journal_balanced();
DROP TABLE IF EXISTS balance_projection;
DROP TABLE IF EXISTS ledger_entries;
DROP TABLE IF EXISTS journals;
DROP TABLE IF EXISTS ledger_accounts;

ALTER TABLE idempotency_records
    DROP COLUMN IF EXISTS response_json,
    DROP COLUMN IF EXISTS response_status;
