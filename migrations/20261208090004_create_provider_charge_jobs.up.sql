CREATE TABLE provider_operations (
    id TEXT PRIMARY KEY,
    attempt_id TEXT NOT NULL UNIQUE REFERENCES payment_attempts(id),
    provider_id TEXT NOT NULL,
    provider_origin TEXT NOT NULL,
    routing_version BIGINT NOT NULL CHECK (routing_version > 0),
    routing_reason TEXT NOT NULL,
    request JSONB NOT NULL,
    status TEXT NOT NULL DEFAULT 'PENDING' CHECK (status IN ('PENDING', 'UNKNOWN', 'SUCCEEDED')),
    provider_ref TEXT,
    provider_version INTEGER,
    CHECK ((status = 'SUCCEEDED') = (provider_ref IS NOT NULL AND provider_version IS NOT NULL)),
    UNIQUE (provider_id, provider_ref)
);

CREATE TABLE provider_jobs (
    operation_id TEXT PRIMARY KEY REFERENCES provider_operations(id),
    state TEXT NOT NULL DEFAULT 'READY' CHECK (state IN ('READY', 'LEASED', 'DONE', 'DEAD')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 5),
    available_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    lease_token TEXT,
    lease_until TIMESTAMPTZ,
    CHECK (
        (state = 'LEASED' AND lease_token IS NOT NULL AND lease_until IS NOT NULL)
        OR (state <> 'LEASED' AND lease_token IS NULL AND lease_until IS NULL)
    )
);

CREATE INDEX provider_jobs_ready_idx ON provider_jobs (available_at, operation_id) WHERE state = 'READY';
CREATE INDEX provider_jobs_leased_idx ON provider_jobs (lease_until, operation_id) WHERE state = 'LEASED';
