-- The original schema cannot represent manual operations.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM operations WHERE kind <> 'CHARGE') THEN
        RAISE EXCEPTION 'cannot revert while manual operations exist';
    END IF;
END
$$;
ALTER TABLE operations DROP COLUMN authorization_ref, DROP COLUMN kind;
