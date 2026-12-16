DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM operations WHERE method <> 'CARD_TEST') THEN
        RAISE EXCEPTION 'cannot revert while asynchronous test payments exist';
    END IF;
END
$$;
ALTER TABLE operations
    DROP COLUMN method,
    ADD CONSTRAINT operations_status_check CHECK (status = 'SUCCEEDED'),
    ADD CONSTRAINT operations_version_check CHECK (version = 1);
