# FluxPay profiling notes — M10-43

Environment: host PostgreSQL 15.1, 2026-12-16, schema with M10 benchmark load rows (about 63k–82k payment intents and queued jobs before cleanup).

## Hot queries (EXPLAIN ANALYZE, actual observed)

| Query | Before | Finding | Action |
|---|---|---|---|
| Payment list (merchant, `created_at DESC, id DESC LIMIT 25`) | `Index Scan using payment_intents_merchant_created_id_idx`, 0.053 ms execution, 25/25 rows | Existing composite index already supports tenant listing and pagination | None |
| Payment idempotency lookup (`merchant_id, operation, key`) | `Index Scan using idempotency_records_merchant_id_operation_key_key`, 0.034 ms | Unique index supports claim/replay path | None |
| Ledger history per merchant | `ledger_accounts` unique index → `ledger_entries_account_idx` → `journals_pkey`, 0.129 ms | Indexed adequately for merchant-scoped entries | None |
| Provider job claim | Seq Scan on `provider_jobs` (3 rows in profiled DB), 0.024 ms | Tiny queue in profiled snapshot; partial ready/leased indexes exist for scale | Keep; observed plan acceptable for small table |
| Durable job claim | **271.26 ms** under 62,920 due `READY` rows: `Bitmap Heap Scan` + `Sort` + `LockRows`; existing `jobs_ready_idx` starts with `kind`, so the unfiltered claim could not preserve `(available_at, id)` order | Queue claim sorted the entire backlog on every poll; worker throughput collapsed to ~12 jobs/s in the pre-fix snapshot | Added migration `20261217090000_add_job_claim_index` (`jobs_claim_ready_idx (available_at, id) WHERE state IN ('READY','RETRY_WAIT')`), rewrote claim as two small index-ordered `FOR UPDATE SKIP LOCKED` branches (expired lease, ready/retry), taking the first. After: `jobs_leased_idx` / `jobs_claim_ready_idx`, **0.317 ms**, no sort |
| Outbox unpublished dispatch | `Index Only Scan` on `outbox_events_unpublished_idx` for 100 rows took 29.1 ms with 82,662 heap fetches (pre-vacuum) | Dispatch previously inserted jobs for **all** unpublished rows per maintenance tick, repeatedly re-scanning the backlog; table bloat/visibility map also hurt | Bounded `enqueue_outbox_jobs` to `LIMIT 500` ordered by `created_at, id`; after benchmark cleanup `VACUUM FULL ANALYZE` restored compact visibility |

## Bounded queues and concurrency changes

- Provider calls are bounded per worker process by `WORKER_CONCURRENCY` (default 4, clamp 1–32); work is claimed from PostgreSQL with per-row leases and finished with lease fencing.
- Durable event processing per worker process is bounded to `WORKER_DURABLE_BATCH` (default 50, clamp 1–500) jobs per loop iteration, so outbox/report/maintenance/queue-metric refresh and new fan-out jobs are not starved by an infinite drain loop.
- Outbox fan-out creates at most 500 jobs per maintenance tick; the durable queue remains PostgreSQL-ordered with `available_at, id` index.
- These bounds intentionally trade single-process drain rate for fairness and observability; horizontal scaling uses multiple worker processes sharing the same queue (`FOR UPDATE SKIP LOCKED`), verified by `apps/api/tests/multi_instance.rs`.
- API keeps a bounded PostgreSQL pool (max 8, min 5), 256 KiB body limit and 10 s request timeout; no unbounded in-memory queues or caches are used.

## Limitations

- Profiling was done on a local laptop against a host PostgreSQL instance, not a production-sized machine or tuned filesystem.
- The create-payment benchmark does not profile checkout confirmation/PSP latency; those are separate paths covered by integration tests and scheduled workload profiles.
- After the profiling fixes, only a short 10 VUs/10 s create run was re-executed (2,045 TPS, p99 10.35 ms, durable queue `READY=950`); a full second 25 VUs saturation run and multi-instance proxy benchmark remain for M11.


## P1 follow-up — worker idle polling and inbox apply lag (2026-12-16)

The inbox apply lag histogram (`fluxpay_inbox_apply_lag_seconds`) exposed an idle-poll latency floor: the worker main loop unconditionally slept 100 ms after each pass, so steady low-rate callbacks waited up to ~100 ms before `APPLY_INBOX_EVENT` was claimed. Baseline 10 events/s smoke measured p99 118.76 ms despite nearly empty queues. The loop now tracks whether provider/durable work ran or tasks are active and polls every 5 ms during a 1 s activity window, reverting to 100 ms after sitting idle. Keeping the worker active also reduced confirm→SUCCEEDED latency on the 25-VU workflow run to p99 1.49 s (900 completions in 20 s). No schema/transaction semantics changed; the migration `20261218090000` only added `provider_operations.created_at` used by the existing unresolved-age metric.
