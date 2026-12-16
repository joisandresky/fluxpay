-- Durable event transport: provider inbox, transactional outbox, jobs, webhooks, audit and reconciliation cases.

CREATE TABLE inbox_events (
    id TEXT PRIMARY KEY,
    provider_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    payload_hash BYTEA NOT NULL CHECK (octet_length(payload_hash) = 32),
    raw_payload BYTEA NOT NULL,
    status TEXT NOT NULL DEFAULT 'RECEIVED'
        CHECK (status IN ('RECEIVED', 'APPLIED', 'IGNORED', 'QUARANTINED')),
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    processed_at TIMESTAMPTZ,
    UNIQUE (provider_id, event_id)
);

CREATE TABLE inbox_conflicts (
    id TEXT PRIMARY KEY,
    provider_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    payload_hash BYTEA NOT NULL CHECK (octet_length(payload_hash) = 32),
    raw_payload BYTEA NOT NULL,
    original_hash BYTEA NOT NULL CHECK (octet_length(original_hash) = 32),
    reason TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (provider_id, event_id, payload_hash)
);

CREATE TABLE outbox_events (
    id TEXT PRIMARY KEY,
    merchant_id TEXT NOT NULL REFERENCES merchants(id),
    aggregate_type TEXT NOT NULL,
    aggregate_id TEXT NOT NULL,
    aggregate_version INTEGER NOT NULL CHECK (aggregate_version >= 1),
    event_type TEXT NOT NULL,
    schema_version INTEGER NOT NULL DEFAULT 1 CHECK (schema_version >= 1),
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    published_at TIMESTAMPTZ,
    UNIQUE (aggregate_id, aggregate_version, event_type)
);

CREATE INDEX outbox_events_unpublished_idx
    ON outbox_events (created_at, id) WHERE published_at IS NULL;

CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    logical_id TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'READY'
        CHECK (state IN ('READY', 'LEASED', 'RETRY_WAIT', 'DONE', 'DEAD')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    available_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    lease_token TEXT,
    lease_until TIMESTAMPTZ,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (
        (state = 'LEASED' AND lease_token IS NOT NULL AND lease_until IS NOT NULL)
        OR (state <> 'LEASED' AND lease_token IS NULL AND lease_until IS NULL)
    ),
    UNIQUE (kind, logical_id)
);

CREATE INDEX jobs_ready_idx
    ON jobs (kind, available_at, id) WHERE state IN ('READY', 'RETRY_WAIT');
CREATE INDEX jobs_leased_idx
    ON jobs (lease_until, id) WHERE state = 'LEASED';

CREATE TABLE webhook_endpoints (
    id TEXT PRIMARY KEY,
    merchant_id TEXT NOT NULL REFERENCES merchants(id),
    url TEXT NOT NULL,
    secret_ciphertext BYTEA NOT NULL,
    event_types TEXT[] NOT NULL CHECK (cardinality(event_types) > 0),
    enabled BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ,
    deleted_at TIMESTAMPTZ
);

CREATE INDEX webhook_endpoints_merchant_idx ON webhook_endpoints (merchant_id);

CREATE TABLE webhook_deliveries (
    id TEXT PRIMARY KEY,
    endpoint_id TEXT NOT NULL REFERENCES webhook_endpoints(id),
    merchant_id TEXT NOT NULL REFERENCES merchants(id),
    event_id TEXT NOT NULL REFERENCES outbox_events(id),
    event_type TEXT NOT NULL,
    payload JSONB NOT NULL,
    status TEXT NOT NULL DEFAULT 'PENDING'
        CHECK (status IN ('PENDING', 'SUCCEEDED', 'FAILED', 'DEAD')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_status_code INTEGER,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    delivered_at TIMESTAMPTZ,
    UNIQUE (endpoint_id, event_id)
);

CREATE INDEX webhook_deliveries_merchant_idx ON webhook_deliveries (merchant_id, created_at DESC, id DESC);

CREATE TABLE webhook_delivery_attempts (
    id TEXT PRIMARY KEY,
    delivery_id TEXT NOT NULL REFERENCES webhook_deliveries(id),
    attempt_no INTEGER NOT NULL CHECK (attempt_no >= 1),
    outcome TEXT NOT NULL,
    status_code INTEGER,
    error TEXT,
    duration_ms INTEGER,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX webhook_delivery_attempts_delivery_idx
    ON webhook_delivery_attempts (delivery_id, attempt_no);

CREATE TABLE reconciliation_cases (
    id TEXT PRIMARY KEY,
    case_key TEXT NOT NULL UNIQUE,
    case_type TEXT NOT NULL,
    severity TEXT NOT NULL DEFAULT 'MEDIUM' CHECK (severity IN ('LOW', 'MEDIUM', 'HIGH')),
    provider_id TEXT,
    merchant_id TEXT,
    entity_type TEXT,
    entity_id TEXT,
    status TEXT NOT NULL DEFAULT 'OPEN'
        CHECK (status IN ('OPEN', 'INVESTIGATING', 'RESOLVED')),
    evidence JSONB NOT NULL DEFAULT '{}'::jsonb,
    resolution_reason TEXT,
    resolved_by TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_checked_at TIMESTAMPTZ,
    resolved_at TIMESTAMPTZ
);

CREATE INDEX reconciliation_cases_status_idx ON reconciliation_cases (status, created_at DESC, id DESC);

CREATE TABLE audit_events (
    id TEXT PRIMARY KEY,
    actor_type TEXT NOT NULL CHECK (actor_type IN ('OPERATOR', 'MERCHANT', 'SYSTEM')),
    actor_id TEXT,
    action TEXT NOT NULL,
    resource_type TEXT,
    resource_id TEXT,
    reason TEXT,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX audit_events_created_idx ON audit_events (created_at DESC, id DESC);

CREATE FUNCTION forbid_audit_mutation() RETURNS trigger AS $$
BEGIN
    RAISE EXCEPTION 'audit_events are append-only';
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER audit_events_immutable
    BEFORE UPDATE OR DELETE ON audit_events
    FOR EACH ROW EXECUTE FUNCTION forbid_audit_mutation();
