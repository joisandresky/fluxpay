ALTER TABLE provider_operations DROP CONSTRAINT provider_operations_attempt_id_key;

CREATE UNIQUE INDEX provider_operations_one_kind
    ON provider_operations (attempt_id, (request->>'type'));

CREATE UNIQUE INDEX provider_operations_one_unresolved
    ON provider_operations (attempt_id) WHERE status IN ('PENDING', 'UNKNOWN');
