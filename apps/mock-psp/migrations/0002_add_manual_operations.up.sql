ALTER TABLE operations
    ADD COLUMN kind TEXT NOT NULL DEFAULT 'CHARGE'
        CHECK (kind IN ('CHARGE', 'AUTHORIZE', 'CAPTURE', 'VOID')),
    ADD COLUMN authorization_ref TEXT REFERENCES operations(provider_ref),
    ADD CHECK ((kind IN ('CAPTURE', 'VOID')) = (authorization_ref IS NOT NULL)),
    ADD UNIQUE (authorization_ref);
