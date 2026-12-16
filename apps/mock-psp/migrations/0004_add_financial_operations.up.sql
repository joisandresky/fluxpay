-- Extend the simulator with refund/settlement/payout operations, signed callback delivery state and fault controls.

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
    ADD COLUMN related_ref TEXT,
    ADD CONSTRAINT operations_amount_check CHECK (amount BETWEEN 1 AND 1000000000),
    ADD CONSTRAINT operations_status_check CHECK (status IN ('PENDING', 'SUCCEEDED', 'FAILED', 'DECLINED')),
    ADD CONSTRAINT operations_version_check CHECK (version BETWEEN 1 AND 2),
    ADD CONSTRAINT operations_method_check CHECK (method IN ('CARD_TEST', 'VA_TEST', 'QR_TEST')),
    ADD CONSTRAINT operations_async_method_check CHECK (method = 'CARD_TEST' OR kind = 'CHARGE'),
    ADD CONSTRAINT operations_kind_check CHECK (kind IN ('CHARGE', 'AUTHORIZE', 'CAPTURE', 'VOID', 'REFUND', 'SETTLE', 'PAYOUT')),
    ADD CONSTRAINT operations_status_version_check CHECK (
        (status, version) IN (('PENDING', 1), ('SUCCEEDED', 1), ('SUCCEEDED', 2), ('FAILED', 1), ('DECLINED', 1))
    ),
    ADD CONSTRAINT operations_authorization_check CHECK ((kind IN ('CAPTURE', 'VOID')) = (authorization_ref IS NOT NULL)),
    ADD CONSTRAINT operations_refund_reference_check CHECK ((kind = 'REFUND') = (related_ref IS NOT NULL)),
    ADD CONSTRAINT operations_related_ref_fkey FOREIGN KEY (related_ref) REFERENCES operations(provider_ref);

ALTER TABLE operation_events
    ADD COLUMN delivered_at TIMESTAMPTZ,
    ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    ADD COLUMN next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    ADD COLUMN last_error TEXT,
    ADD COLUMN duplicate_count INTEGER NOT NULL DEFAULT 0 CHECK (duplicate_count >= 0);

CREATE INDEX operation_events_pending_idx
    ON operation_events (next_attempt_at, operation_id) WHERE delivered_at IS NULL;

CREATE TABLE faults (
    id TEXT PRIMARY KEY,
    scenario TEXT NOT NULL CHECK (scenario IN (
        'OUTAGE', 'LOST_RESPONSE', 'DECLINE', 'FAIL_OPERATION',
        'MISSING_CALLBACK', 'DUPLICATE_CALLBACK', 'DELAY'
    )),
    operation_id TEXT,
    remaining INTEGER NOT NULL DEFAULT 1 CHECK (remaining > 0),
    delay_ms INTEGER CHECK (delay_ms IS NULL OR delay_ms BETWEEN 0 AND 60000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX faults_pending_idx ON faults (created_at, id);
