CREATE TABLE payment_intents (
    id TEXT PRIMARY KEY,
    merchant_id TEXT NOT NULL REFERENCES merchants(id),
    order_ref TEXT NOT NULL CHECK (btrim(order_ref) <> ''),
    amount BIGINT NOT NULL CHECK (amount BETWEEN 1 AND 1000000000),
    currency TEXT NOT NULL CHECK (currency = 'IDR'),
    capture_mode TEXT NOT NULL CHECK (capture_mode IN ('AUTOMATIC', 'MANUAL')),
    description TEXT,
    status TEXT NOT NULL CHECK (status IN ('REQUIRES_PAYMENT', 'PROCESSING', 'AUTHORIZED', 'SUCCEEDED', 'CANCELED', 'EXPIRED')),
    version INTEGER NOT NULL CHECK (version >= 1),
    fee_bps INTEGER NOT NULL DEFAULT 0 CHECK (fee_bps BETWEEN 0 AND 1000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT payment_intents_merchant_order_key UNIQUE (merchant_id, order_ref)
);

CREATE TABLE checkout_sessions (
    id TEXT PRIMARY KEY,
    payment_intent_id TEXT NOT NULL REFERENCES payment_intents(id),
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
