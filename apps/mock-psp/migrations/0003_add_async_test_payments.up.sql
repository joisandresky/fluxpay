ALTER TABLE operations
    DROP CONSTRAINT operations_status_check,
    DROP CONSTRAINT operations_version_check,
    ADD COLUMN method TEXT NOT NULL DEFAULT 'CARD_TEST'
        CHECK (method IN ('CARD_TEST', 'VA_TEST', 'QR_TEST')),
    ADD CHECK (method = 'CARD_TEST' OR kind = 'CHARGE'),
    ADD CHECK ((status, version) IN (('PENDING', 1), ('SUCCEEDED', 1), ('SUCCEEDED', 2)));
