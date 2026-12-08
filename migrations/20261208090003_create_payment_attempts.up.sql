ALTER TABLE payment_intents
    ADD COLUMN closure_requested TEXT CHECK (closure_requested IN ('CANCELED', 'EXPIRED'));

CREATE TABLE payment_attempts (
    id TEXT PRIMARY KEY,
    payment_intent_id TEXT NOT NULL REFERENCES payment_intents (id),
    status TEXT NOT NULL CHECK (status IN (
        'CREATED', 'SUBMITTED', 'UNKNOWN', 'AUTHORIZED', 'CAPTURED', 'DECLINED', 'VOIDED'
    )),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX payment_attempts_intent_created_idx
    ON payment_attempts (payment_intent_id, created_at);

CREATE UNIQUE INDEX payment_attempts_one_active_idx
    ON payment_attempts (payment_intent_id)
    WHERE status IN ('CREATED', 'SUBMITTED', 'UNKNOWN', 'AUTHORIZED');

CREATE UNIQUE INDEX payment_attempts_one_captured_idx
    ON payment_attempts (payment_intent_id)
    WHERE status = 'CAPTURED';
