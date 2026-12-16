ALTER TABLE provider_operations
    ADD COLUMN created_at TIMESTAMPTZ NOT NULL DEFAULT now();

UPDATE provider_operations AS op
SET created_at = COALESCE(
    (SELECT a.created_at FROM payment_attempts AS a WHERE a.id = op.attempt_id),
    (SELECT r.created_at FROM refunds AS r WHERE r.id = op.refund_id),
    (SELECT s.created_at FROM settlements AS s WHERE s.id = op.settlement_id),
    (SELECT p.created_at FROM payouts AS p WHERE p.id = op.payout_id),
    op.created_at
);
