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
