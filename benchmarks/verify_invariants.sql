-- Release invariant checks. Every query must return 0 violations (or 0 rows).
WITH checks AS (
    SELECT 'unbalanced_journals' AS check_name, count(*)::bigint AS violations
    FROM (
        SELECT j.id
        FROM journals j
        JOIN ledger_entries e ON e.journal_id = j.id
        GROUP BY j.id
        HAVING COALESCE(SUM(e.amount) FILTER (WHERE e.direction = 'DEBIT'), 0)
            <> COALESCE(SUM(e.amount) FILTER (WHERE e.direction = 'CREDIT'), 0)
            OR count(*) = 0
    ) broken
    UNION ALL
    SELECT 'multiple_captured_attempts_per_intent', count(*)::bigint
    FROM (
        SELECT payment_intent_id
        FROM payment_attempts WHERE status = 'CAPTURED'
        GROUP BY payment_intent_id HAVING count(*) > 1
    ) broken
    UNION ALL
    SELECT 'duplicate_capture_journal_per_attempt', count(*)::bigint
    FROM (
        SELECT source_id FROM journals
        WHERE source_type = 'PAYMENT_ATTEMPT' AND posting_kind = 'CAPTURE'
        GROUP BY source_id HAVING count(*) > 1
    ) broken
    UNION ALL
    SELECT 'negative_balance_projection', count(*)::bigint
    FROM balance_projection WHERE balance < 0
    UNION ALL
    SELECT 'allocation_bounds_violation', count(*)::bigint
    FROM capture_allocations WHERE pending_reserved + refunded_before_settlement > gross_amount
    UNION ALL
    SELECT 'refund_over_capture', count(*)::bigint
    FROM (
        SELECT r.capture_allocation_id
        FROM refunds r
        WHERE r.status IN ('REQUESTED', 'PROCESSING', 'SUCCEEDED')
        GROUP BY r.capture_allocation_id
        HAVING SUM(r.amount) > (
            SELECT gross_amount FROM capture_allocations ca WHERE ca.id = r.capture_allocation_id
        )
    ) broken
    UNION ALL
    SELECT 'multiple_active_settlement_items', count(*)::bigint
    FROM (
        SELECT capture_id FROM settlement_items WHERE NOT released
        GROUP BY capture_id HAVING count(*) > 1
    ) broken
    UNION ALL
    SELECT 'settlement_equation_violation', count(*)::bigint
    FROM settlements WHERE net_amount <> eligible_amount - fee_amount OR fee_amount > eligible_amount
    UNION ALL
    SELECT 'ledger_projection_drift', count(*)::bigint
    FROM (
        SELECT a.id
        FROM ledger_accounts a
        LEFT JOIN balance_projection bp ON bp.account_id = a.id
        LEFT JOIN ledger_entries e ON e.account_id = a.id
        GROUP BY a.id, a.account_type, bp.balance
        HAVING COALESCE(bp.balance, 0) <> COALESCE(SUM(CASE
            WHEN (a.account_type IN ('PSP_CLEARING', 'SANDBOX_CASH') AND e.direction = 'DEBIT')
              OR (a.account_type NOT IN ('PSP_CLEARING', 'SANDBOX_CASH') AND e.direction = 'CREDIT')
            THEN e.amount ELSE -e.amount END), 0)
    ) broken
)
SELECT check_name, violations FROM checks ORDER BY check_name;
