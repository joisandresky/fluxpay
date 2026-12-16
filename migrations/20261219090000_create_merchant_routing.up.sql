CREATE TABLE merchant_routing_configs (
    merchant_id TEXT PRIMARY KEY REFERENCES merchants (id) ON DELETE CASCADE,
    version INTEGER NOT NULL CHECK (version > 0),
    updated_by TEXT REFERENCES users (id),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE merchant_routing_rules (
    merchant_id TEXT NOT NULL REFERENCES merchant_routing_configs (merchant_id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL,
    enabled BOOLEAN NOT NULL,
    priority INTEGER NOT NULL CHECK (priority BETWEEN 0 AND 1000000),
    PRIMARY KEY (merchant_id, provider_id)
);
