-- Double-entry ledger, capture allocations, refunds, settlements, payouts and generalized provider operations.

ALTER TABLE idempotency_records
    ADD COLUMN response_status INTEGER,
    ADD COLUMN response_json JSONB;

CREATE TABLE ledger_accounts (
    id TEXT PRIMARY KEY,
    owner_type TEXT NOT NULL CHECK (owner_type IN ('PLATFORM', 'PROVIDER', 'MERCHANT')),
    owner_id TEXT NOT NULL,
    currency TEXT NOT NULL CHECK (currency = 'IDR'),
    account_type TEXT NOT NULL CHECK (account_type IN (
        'PSP_CLEARING', 'SANDBOX_CASH', 'FEE_REVENUE',
        'MERCHANT_PENDING', 'MERCHANT_AVAILABLE',
        'MERCHANT_REFUND_RESERVED', 'MERCHANT_PAYOUT_RESERVED'
    )),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (owner_type, owner_id, currency, account_type)
);

CREATE TABLE journals (
    id TEXT PRIMARY KEY,
    source_type TEXT NOT NULL,
    source_id TEXT NOT NULL,
    posting_kind TEXT NOT NULL,
    currency TEXT NOT NULL CHECK (currency = 'IDR'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (source_type, source_id, posting_kind)
);

CREATE TABLE ledger_entries (
    id TEXT PRIMARY KEY,
    journal_id TEXT NOT NULL REFERENCES journals(id),
    account_id TEXT NOT NULL REFERENCES ledger_accounts(id),
    direction TEXT NOT NULL CHECK (direction IN ('DEBIT', 'CREDIT')),
    amount BIGINT NOT NULL CHECK (amount > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX ledger_entries_journal_idx ON ledger_entries (journal_id);
CREATE INDEX ledger_entries_account_idx ON ledger_entries (account_id, created_at DESC, id DESC);

CREATE TABLE balance_projection (
    account_id TEXT PRIMARY KEY REFERENCES ledger_accounts(id),
    balance BIGINT NOT NULL DEFAULT 0 CHECK (balance >= 0),
    version BIGINT NOT NULL DEFAULT 0 CHECK (version >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE FUNCTION check_journal_balanced() RETURNS trigger AS $$
DECLARE
    debit_total NUMERIC;
    credit_total NUMERIC;
    entry_count INTEGER;
    currency_count INTEGER;
    has_null_amount BOOLEAN;
BEGIN
    SELECT
        COALESCE(SUM(e.amount) FILTER (WHERE e.direction = 'DEBIT'), 0),
        COALESCE(SUM(e.amount) FILTER (WHERE e.direction = 'CREDIT'), 0),
        COUNT(*),
        COUNT(DISTINCT a.currency),
        COALESCE(BOOL_OR(a.currency <> NEW.currency), false)
    INTO debit_total, credit_total, entry_count, currency_count, has_null_amount
    FROM ledger_entries e
    JOIN ledger_accounts a ON a.id = e.account_id
    WHERE e.journal_id = NEW.id;

    IF entry_count = 0 OR debit_total <> credit_total OR currency_count > 1 OR has_null_amount THEN
        RAISE EXCEPTION 'journal % is not balanced or has mixed currency', NEW.id;
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE CONSTRAINT TRIGGER journals_balanced
    AFTER INSERT ON journals
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION check_journal_balanced();

CREATE FUNCTION forbid_ledger_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'ledger journals and entries are immutable';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER journals_immutable
    BEFORE UPDATE OR DELETE ON journals
    FOR EACH ROW EXECUTE FUNCTION forbid_ledger_mutation();

CREATE TRIGGER ledger_entries_immutable
    BEFORE UPDATE OR DELETE ON ledger_entries
    FOR EACH ROW EXECUTE FUNCTION forbid_ledger_mutation();

CREATE TABLE settlements (
    id TEXT PRIMARY KEY,
    merchant_id TEXT NOT NULL REFERENCES merchants(id),
    provider_id TEXT NOT NULL,
    currency TEXT NOT NULL CHECK (currency = 'IDR'),
    eligible_amount BIGINT NOT NULL CHECK (eligible_amount > 0),
    fee_bps INTEGER NOT NULL CHECK (fee_bps BETWEEN 0 AND 1000),
    fee_amount BIGINT NOT NULL CHECK (fee_amount >= 0),
    net_amount BIGINT NOT NULL CHECK (net_amount >= 0),
    status TEXT NOT NULL DEFAULT 'REQUESTED'
        CHECK (status IN ('REQUESTED', 'PROCESSING', 'SUCCEEDED', 'FAILED')),
    provider_operation_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (fee_amount <= eligible_amount),
    CHECK (net_amount = eligible_amount - fee_amount)
);

CREATE INDEX settlements_merchant_idx ON settlements (merchant_id, created_at DESC, id DESC);

CREATE TABLE capture_allocations (
    id TEXT PRIMARY KEY,
    payment_intent_id TEXT NOT NULL UNIQUE REFERENCES payment_intents(id),
    merchant_id TEXT NOT NULL REFERENCES merchants(id),
    provider_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL UNIQUE REFERENCES payment_attempts(id),
    gross_amount BIGINT NOT NULL CHECK (gross_amount > 0),
    pending_reserved BIGINT NOT NULL DEFAULT 0 CHECK (pending_reserved >= 0),
    refunded_before_settlement BIGINT NOT NULL DEFAULT 0 CHECK (refunded_before_settlement >= 0),
    settled_amount BIGINT NOT NULL DEFAULT 0 CHECK (settled_amount >= 0),
    fee_amount BIGINT NOT NULL DEFAULT 0 CHECK (fee_amount >= 0),
    net_amount BIGINT NOT NULL DEFAULT 0 CHECK (net_amount >= 0),
    settlement_state TEXT NOT NULL DEFAULT 'PENDING'
        CHECK (settlement_state IN ('PENDING', 'SETTLEMENT_REQUESTED', 'SETTLED')),
    settlement_id TEXT REFERENCES settlements(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (pending_reserved + refunded_before_settlement <= gross_amount)
);

CREATE INDEX capture_allocations_merchant_idx ON capture_allocations (merchant_id, created_at DESC, id DESC);
CREATE INDEX capture_allocations_settlement_idx ON capture_allocations (settlement_state, created_at, id);

CREATE TABLE refunds (
    id TEXT PRIMARY KEY,
    payment_intent_id TEXT NOT NULL REFERENCES payment_intents(id),
    merchant_id TEXT NOT NULL REFERENCES merchants(id),
    amount BIGINT NOT NULL CHECK (amount BETWEEN 1 AND 1000000000),
    currency TEXT NOT NULL DEFAULT 'IDR' CHECK (currency = 'IDR'),
    reason TEXT,
    status TEXT NOT NULL DEFAULT 'REQUESTED'
        CHECK (status IN ('REQUESTED', 'PROCESSING', 'SUCCEEDED', 'FAILED')),
    funding_bucket TEXT NOT NULL CHECK (funding_bucket IN ('PRE_SETTLEMENT', 'POST_SETTLEMENT')),
    capture_allocation_id TEXT NOT NULL REFERENCES capture_allocations(id),
    provider_operation_id TEXT,
    idempotency_key TEXT NOT NULL CHECK (char_length(idempotency_key) BETWEEN 1 AND 255),
    request_fingerprint BYTEA NOT NULL CHECK (octet_length(request_fingerprint) = 32),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (merchant_id, idempotency_key)
);

CREATE INDEX refunds_payment_idx ON refunds (payment_intent_id, created_at DESC, id DESC);
CREATE INDEX refunds_status_idx ON refunds (status);

CREATE TABLE payouts (
    id TEXT PRIMARY KEY,
    merchant_id TEXT NOT NULL REFERENCES merchants(id),
    amount BIGINT NOT NULL CHECK (amount BETWEEN 1 AND 1000000000),
    currency TEXT NOT NULL DEFAULT 'IDR' CHECK (currency = 'IDR'),
    status TEXT NOT NULL DEFAULT 'REQUESTED'
        CHECK (status IN ('REQUESTED', 'PROCESSING', 'SUCCEEDED', 'FAILED')),
    provider_operation_id TEXT,
    idempotency_key TEXT NOT NULL CHECK (char_length(idempotency_key) BETWEEN 1 AND 255),
    request_fingerprint BYTEA NOT NULL CHECK (octet_length(request_fingerprint) = 32),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (merchant_id, idempotency_key)
);

CREATE INDEX payouts_merchant_idx ON payouts (merchant_id, created_at DESC, id DESC);

CREATE TABLE settlement_items (
    id TEXT PRIMARY KEY,
    settlement_id TEXT NOT NULL REFERENCES settlements(id),
    capture_id TEXT NOT NULL REFERENCES capture_allocations(id),
    gross_amount BIGINT NOT NULL CHECK (gross_amount > 0),
    refunded_before_settlement BIGINT NOT NULL CHECK (refunded_before_settlement >= 0),
    eligible_amount BIGINT NOT NULL CHECK (eligible_amount > 0),
    fee_amount BIGINT NOT NULL CHECK (fee_amount >= 0),
    net_amount BIGINT NOT NULL CHECK (net_amount >= 0),
    released BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (settlement_id, capture_id),
    CHECK (eligible_amount = gross_amount - refunded_before_settlement)
);

CREATE UNIQUE INDEX settlement_items_one_active_capture
    ON settlement_items (capture_id) WHERE NOT released;

ALTER TABLE provider_operations
    ALTER COLUMN attempt_id DROP NOT NULL,
    ADD COLUMN refund_id TEXT REFERENCES refunds(id),
    ADD COLUMN settlement_id TEXT REFERENCES settlements(id),
    ADD COLUMN payout_id TEXT REFERENCES payouts(id),
    ADD COLUMN next_check_at TIMESTAMPTZ NOT NULL DEFAULT now();

ALTER TABLE provider_operations
    DROP CONSTRAINT provider_operations_status_check,
    DROP CONSTRAINT provider_operations_check;

ALTER TABLE provider_operations
    ADD CHECK (status IN ('PENDING', 'UNKNOWN', 'SUCCEEDED', 'FAILED', 'DECLINED')),
    ADD CHECK ((status IN ('SUCCEEDED', 'FAILED', 'DECLINED')) =
               (provider_ref IS NOT NULL AND provider_version IS NOT NULL)),
    ADD CHECK (num_nonnulls(attempt_id, refund_id, settlement_id, payout_id) = 1);

CREATE UNIQUE INDEX provider_operations_one_refund
    ON provider_operations (refund_id) WHERE refund_id IS NOT NULL;
CREATE UNIQUE INDEX provider_operations_one_settlement
    ON provider_operations (settlement_id) WHERE settlement_id IS NOT NULL;
CREATE UNIQUE INDEX provider_operations_one_payout
    ON provider_operations (payout_id) WHERE payout_id IS NOT NULL;
CREATE INDEX provider_operations_unresolved_idx
    ON provider_operations (next_check_at, id) WHERE status IN ('PENDING', 'UNKNOWN');

ALTER TABLE refunds
    ADD CONSTRAINT refunds_provider_operation_fkey
    FOREIGN KEY (provider_operation_id) REFERENCES provider_operations(id);
ALTER TABLE payouts
    ADD CONSTRAINT payouts_provider_operation_fkey
    FOREIGN KEY (provider_operation_id) REFERENCES provider_operations(id);
ALTER TABLE settlements
    ADD CONSTRAINT settlements_provider_operation_fkey
    FOREIGN KEY (provider_operation_id) REFERENCES provider_operations(id);
