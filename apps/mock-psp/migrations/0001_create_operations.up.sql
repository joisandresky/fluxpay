CREATE TABLE operations (
    operation_id TEXT PRIMARY KEY,
    merchant_ref TEXT NOT NULL,
    amount BIGINT NOT NULL CHECK (amount BETWEEN 1 AND 1000000000),
    provider_ref TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL DEFAULT 'SUCCEEDED' CHECK (status = 'SUCCEEDED'),
    version INTEGER NOT NULL DEFAULT 1 CHECK (version = 1),
    request_fingerprint BYTEA NOT NULL CHECK (octet_length(request_fingerprint) = 32),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE operation_events (
    operation_id TEXT PRIMARY KEY REFERENCES operations (operation_id),
    event_id TEXT NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
