DROP INDEX provider_operations_one_unresolved;
DROP INDEX provider_operations_one_kind;
ALTER TABLE provider_operations ADD UNIQUE (attempt_id);
