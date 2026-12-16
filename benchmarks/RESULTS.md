# FluxPay performance baseline — M10-42

Date: 2026-12-16 (local sandbox, single host)

## Environment

| Item | Value |
|---|---|
| Host | Darwin 27.2.0 arm64, Apple M1 Pro, 16 GiB RAM |
| Storage | Local SSD, host PostgreSQL 15.1 (aarch64-apple-darwin, default fsync/WAL settings, no tuning) |
| Rust | rustc 1.96.0 / cargo 1.96.0 |
| Database | `postgres://postgres:@localhost:5432/fluxpay`, SQLx pool max 8, min 5 |
| API | 1 process (`fluxpay-api`), `APP_ENV=local`, `LOG_FORMAT=json`, body limit 256 KiB, request timeout 10 s |
| Worker | 1 process (`provider-worker run`), `WORKER_CONCURRENCY=4` provider jobs, `WORKER_DURABLE_BATCH=50` (borderline before/after notes below) |
| Mock PSP | 2 loopback processes (psp-a :8081, psp-b :8082), independent PostgreSQL databases |
| Webhook receiver | `examples/merchant/webhook_consumer.py` on :9090, SQLite dedup |
| Load generator | k6 v0.57.0 (darwin/arm64), closed constant-VU model, same host |
| Workload | `POST /api/v1/payments` with unique `order_ref` + unique `Idempotency-Key`, `amount=150000`, `IDR`, `AUTOMATIC`; every request commits intent + checkout session + idempotency claim + `payment.created` outbox. Worker outbox/webhooks run asynchronously during load. |

Raw summaries are in `benchmarks/results/k6-*.json`; worker/API snapshots in `benchmarks/results/*-metrics-*.txt`.

## Create-payment baseline results

Pre-change run (bounded provider concurrency, unbounded durable loop test iteration; before the queue-claim rewrite):

| Profile | Requests | Achieved TPS | p50 | p95 | p99 | max | Errors |
|---|---:|---:|---:|---:|---:|---:|---:|
| 10 VUs · 20 s | 40,954 | 2,047.27 | 4.67 ms | 5.94 ms | 8.06 ms | 128.40 ms | 0% |
| 25 VUs · 20 s | 41,378 | 2,068.08 | 11.41 ms | 15.91 ms | 22.16 ms | 83.60 ms | 0% |

After adding bounded durable batch (`WORKER_DURABLE_BATCH=50`), same host/workload:

| Profile | Requests | Achieved TPS | p50 | p95 | p99 | max | Errors |
|---|---:|---:|---:|---:|---:|---:|---:|
| 10 VUs · 15 s | 31,982 | 2,131.68 | 4.48 ms | 5.66 ms | 7.96 ms | 57.29 ms | 0% |
| 25 VUs · 15 s | 30,987 | 2,063.46 | 11.62 ms | 15.12 ms | 19.94 ms | 33.15 ms | 0% |

After profiling fixes (migration `20261217090000` queue claim index + two-branch claim query + bounded outbox fan-out batch of 500 per maintenance tick):

| Profile | Requests | Achieved TPS | p50 | p95 | p99 | max | Errors |
|---|---:|---:|---:|---:|---:|---:|---:|
| 10 VUs · 10 s | 20,462 | 2,045.27 | 4.63 ms | 6.16 ms | 10.35 ms | 38.31 ms | 0% |

Duplicate idempotency workload (`ORDER_REF`/`Idempotency-Key` fixed, 20 VUs · 10 s):

| Requests | Achieved TPS | p50 | p95 | p99 | max | Checks |
|---:|---:|---:|---:|---:|---:|---:|
| 29,763 | 2,974.81 | 6.53 ms | 7.77 ms | 9.13 ms | 17.35 ms | 59,526/59,526 passed (two checks per request) |

## Queue lag and saturation observations

The load generator submits the durable create path faster than one worker drains asynchronous fan-out/delivery work. This is intentional saturation evidence, not a create-intent failure:

- Before queue-claim rewrite (snapshot ~2 s after 25 VUs · 15 s run): durable queue `READY = 62,919`, `oldest_age = 33.80 s`; worker had completed `367` durable jobs. Root cause measured in `benchmarks/PROFILING.md`: `claim_durable` sorted the whole due queue on every claim (`271 ms` EXPLAIN ANALYZE under 62k rows).
- After claim rewrite + bounded fan-out (snapshot 5 s after 10 VUs · 10 s run): durable queue `READY = 950`, `oldest_age = 10.52 s`; worker completed `1,370` durable jobs. Remaining backlog is expected when create rate (~2,045 req/s) exceeds a single worker's bounded fan-out/delivery rate; multiple workers share the queue via `FOR UPDATE SKIP LOCKED` (M10-44).
- Per-worker RSS snapshot during the 25 VUs · 15 s run: API max RSS ≈23.9 MB (sampled ps max ~280.7% multi-core CPU), worker max RSS ≈17.7 MB (~3.3% CPU). Numbers are rough `ps` samples on a shared laptop, not isolated benchmarks.
- Storage after the first 10 VUs/25 VUs baseline (82,341 intents, 82,348 outbox rows, 1,447 deliveries, 36,229 jobs): ~232 MB database size without vacuum; after test-data cleanup + `VACUUM FULL`, idle database was ~9 MB.
- Worker latency/outbox processing is asynchronous from create-intent commits; these results do not measure completed payment workflow throughput, PSP latency or checkout confirmation throughput. Those are separate profiles for M11/next baseline.

## Invariants under load

`benchmarks/verify_invariants.sql` ran against the loaded database after both baseline runs and reported **0 violations** for all checks:

- unbalanced journals: 0
- multiple captured attempts per intent: 0
- duplicate capture journal per attempt: 0
- negative balance projection: 0
- allocation bounds violation: 0
- refund over captured amount: 0
- multiple active settlement items per capture: 0
- settlement equation violation: 0
- ledger projection drift: 0

## Reproduction

```sh
make dev-all
source /tmp/fluxpay-local/credentials.env
k6 run --summary-export=benchmarks/results/k6-create-10vu-20s.json \
  -e BASE_URL=http://127.0.0.1:8080 -e API_KEY="$API_KEY" -e VUS=10 -e DURATION=20s \
  benchmarks/k6/create-payment.js
psql "$DATABASE_URL" -f benchmarks/verify_invariants.sql
curl -s http://127.0.0.1:9091/metrics | grep -E 'fluxpay_queue|fluxpay_jobs|fluxpay_outbox'
```

## Target comparison

PRD PERF-01 targets are experiments, not guarantees. On this local profile, the create-intent p99 target (`<=25 ms`) was met for all measured runs (7.96–22.16 ms p99) and the 1,000 durable creates/s stress target was exceeded ~2× on one API/one worker (2,045–2,132 TPS observed). This is a closed-loop localhost measurement on a single laptop; it is not a production claim. Queue lag, full workflow throughput and multi-instance proxy throughput remain explicitly bounded/measured gaps to revisit after M10-44/45 and during M11.

## M11 Compose multi-instance proxy and payment workflow profiles (2026-12-16)

Environment addition: Docker Compose stack on the same Apple M1 Pro / 16 GiB host — PostgreSQL 17 containers, 2 API containers, 2 worker containers, 2 mock PSP containers with separate PostgreSQL databases, Caddy proxy (`http://127.0.0.1:8088` round-robin to API 1/2), seeded tenant, webhook consumer and SvelteKit web. k6 v0.57.0 runs on the host through Caddy. Raw summaries: `benchmarks/results/k6-compose-proxy-10vu-20s.json` and `benchmarks/results/k6-compose-workflow-5vu-15s.json`.

### Create-intent through Caddy to two API instances (10 VUs · 20 s)

| Requests | Achieved TPS | p50 | p90 | p95 | p99 | max | Errors | Checks |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 26,628 | 1,331.03 | 6.86 ms | 10.79 ms | 12.32 ms | 17.01 ms | 60.01 ms | 0% | 26,628/26,628 |

All 9 invariant checks in `benchmarks/verify_invariants.sql` reported 0 violations against the Compose database after this run. The lower TPS vs. the single-process host baseline (2,045 TPS) reflects Docker Desktop container networking plus two API/worker containers sharing the same laptop and the Caddy hop; it still exceeds the 1,000 creates/s target.

### Completed payment workflow (5 VUs · 15 s closed-loop, create → checkout confirm CARD_TEST → poll SUCCEEDED)

| Completed workflows | Workflow TPS | Create→SUCCEEDED p50 | p90 | p95 | p99 | max | Failed | HTTP checks |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 36 | 2.15 | 2.15 s | 5.28 s | 5.44 s | 6.61 s | 7.23 s | 0% | 108/108 |

`fluxpay_confirm_to_succeeded_ms` p50 2.14 s, p95 5.43 s, p99 6.60 s; 807 HTTP requests, 0 failed. This is a closed-loop 5-VU run where each virtual user waits for provider confirmation before starting the next payment, so throughput is concurrency-limited (roughly 5 / 2.3 s), not the completion ceiling. It reports completed-payment throughput and confirm-to-ledger latency honestly; a high-VU saturation profile for completed workflows was not run.

## Updated target comparison

- Durable create-intent TPS: **met** (1,331 TPS through Compose/Caddy with 2 APIs; up to ~2,068 TPS single-host). Target 1,000/s.
- Create-intent p99 ≤25 ms: **met** on local measurements (8.06–22.16 ms single-host; 17.01 ms Compose proxy).
- Primary GET p99 ≤25 ms and inbox-commit→event-application p99 ≤50 ms: **not separately benchmarked**; workflow GET/poll aggregate p99 is 39.2 ms across create/confirm/poll HTTP requests and is not a substitute. Documented gap.
- Completed payment workflow throughput: reported at 2.15 workflows/s for 5 closed-loop VUs (confirm-to-succeeded p99 6.6 s); saturation ceiling not measured. Documented gap.
- Queue lag, CPU/RAM and storage: recorded in the M10 section and `benchmarks/PROFILING.md`; multi-worker queue sharing is covered by tests and Compose runs.


## P1 gap-closure measurements (2026-12-16, post-v1.1.0)

This section closes the previously unmeasured GET-only, inbox-apply and high-VU workflow profiles. Environment: same Docker Compose stack (2 API, 2 worker, Caddy proxy, 2 mock PSPs, PostgreSQL 17 containers) on the Apple M1 Pro / 16 GiB host; k6 v0.57.0 and Node benchmark run on the host.

### Primary GET `/api/v1/payments/{id}` through Caddy (20 VUs · 15 s)

| Requests | Achieved req/s | p50 | p90 | p95 | p99 | max | Errors | Target |
|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 32,257 | 2,149.64 | 8.42 ms | 14.02 ms | 16.53 ms | **24.43 ms** | 85.20 ms | 0% | p99 ≤25 ms met (narrow margin) |

Raw: `benchmarks/results/k6-compose-get-20vu-15s.json`. Script: `benchmarks/k6/get-payment.js`.

### Provider inbox received→applied lag

Worker loop previously slept a fixed 100 ms even while work was arriving, so a 10 events/s smoke run measured p50 42.86 ms, p95 95.36 ms, p99 118.76 ms (max 124.61 ms) with 20/20 applied (`benchmarks/results/inbox-lag-before-10rps.json`). The worker now uses 5 ms polling while work is active/recent (1 s grace) and falls back to 100 ms when idle. Post-fix steady run (`benchmarks/inbox-lag.mjs`, `RATE=50 DURATION=20`, 1,000 signed psp-a callbacks):

| Accepted | Applied | Quarantined | Actual rate/s | p50 | p95 | p99 | max | Target |
|---:|---:|---:|---:|---:|---:|---:|---:|---|
| 1,000 | 1,000 | 0 | 49.86 | 5.26 ms | 11.11 ms | **16.58 ms** | 26.38 ms | p99 ≤50 ms met |

Raw: `benchmarks/results/inbox-lag-50rps-20s.json`. Post-fix 10/s smoke measured p99 25.07 ms.

### Completed payment workflow saturation (create → checkout confirm CARD_TEST → poll SUCCEEDED)

| Profile | Completed workflows | Workflow/s | Confirm→SUCCEEDED p99 | Workflow p99 | Failed | HTTP checks |
|---|---:|---:|---:|---:|---:|---:|
| 25 VUs · 20 s | 900 | 43.47 | 1.49 s | 1.50 s | 0% | 2,700/2,700 (7,262 HTTP, 0 failed) |
| 50 VUs · 20 s | 515 | 23.20 | 4.12 s | 4.13 s | 0% | 1,545/1,545 (10,910 HTTP, 0 failed) |

Raw: `benchmarks/results/k6-compose-workflow-25vu-20s.json` and `k6-compose-workflow-50vu-20s.json`. Throughput dropped from 43.5/s at 25 VUs to 23.2/s at 50 VUs while HTTP p99 rose from 23.3 ms to 84.4 ms, showing contention/saturation under the closed-loop workload; 25 VUs was the better operating point on this host. All 9 invariant checks reported 0 violations after these runs.

### Updated gap status

- Primary GET p99 ≤25 ms: **measured and met** (24.43 ms through Caddy).
- Inbox commit→event apply p99 ≤50 ms: **measured and met** (16.58 ms at 50 events/s steady).
- Completed payment workflow: **measured** at 43.47/s (25 VUs) and saturation degradation at 50 VUs (23.20/s); no high-VU SLA was targeted in PRD, but the ceiling behavior is now documented.
- Metrics refresh bug found during this work: `refresh_metrics` queried missing `provider_operations.created_at` (logged warning every 500 ms); fixed by migration `20261218090000_add_provider_operation_created_at` and regression test `worker_metrics.rs`.
