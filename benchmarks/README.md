# Benchmarks and verification

- `k6/create-payment.js` — durable create-intent load (`BASE_URL`, `API_KEY`, `VUS`, `DURATION`).
- `k6/replay-idempotency.js` — duplicate same-key workload (`ORDER_REF`, `IDEMPOTENCY_KEY`).
- `verify_invariants.sql` — post-load financial/queue invariants; every check must return 0 violations.
- `RESULTS.md` — measured local baseline (environment, TPS, p50/p95/p99, queue lag, limits).
- `PROFILING.md` — EXPLAIN ANALYZE findings and bounded-queue fixes.
- `FAULT_MATRIX.md` — crash/fault/load coverage mapping and open release gaps.
- `results/` — raw k6 summary JSON and API/worker metrics snapshots from the recorded runs.
