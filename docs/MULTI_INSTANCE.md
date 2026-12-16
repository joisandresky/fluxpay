# Running multiple API and worker instances

`apps/api/tests/multi_instance.rs` verifies the shared-database multi-instance behavior:

- 100 concurrent same-key create-payment requests split across two independent API states/pools produce one intent, one checkout session and one idempotency record; conflicting payload/order return 409.
- Two provider queue instances compete for leases (`FOR UPDATE SKIP LOCKED`); only one claims the operation.
- Two durable job workers claim distinct jobs; an expired lease is reclaimed with a new token and the stale worker's late finish is fenced off.

## Local two API / two worker setup

Run PostgreSQL and both mock PSPs first (for example `make dev-all`, or start the services you need from `.env`), then start two API and two worker processes sharing `DATABASE_URL`:

```sh
# Two API instances (distinct connections/pools, same authoritative database)
APP_PORT=8180 ./target/debug/fluxpay-api &
APP_PORT=8181 ./target/debug/fluxpay-api &

# Two workers (distinct durable/provider queues; different metrics ports)
WORKER_METRICS_PORT=9091 WORKER_CONCURRENCY=4 WORKER_DURABLE_BATCH=50 ./target/debug/provider-worker run &
WORKER_METRICS_PORT=9092 WORKER_CONCURRENCY=4 WORKER_DURABLE_BATCH=50 ./target/debug/provider-worker run &
```

Start the loopback Caddy proxy (`compose.yaml` profile `multi`; it listens on `127.0.0.1:8088` and round-robins to host ports 8180/8181 with `/health` checks):

```sh
docker compose --profile multi up -d proxy
# API through proxy: http://127.0.0.1:8088
```

Point the web dev server at the proxy when testing multiple API instances:

```sh
cd web
API_BASE_URL=http://127.0.0.1:8088 WEB_SESSION_SECRET=local-secret npm run dev -- --host 127.0.0.1 --port 5173
```

Each API process exposes `GET /metrics` on its own port; each worker exposes `GET /metrics` on its `WORKER_METRICS_PORT`. `deploy/prometheus/prometheus.yml` includes scrape targets for API `8080/8180/8181` and workers `9091/9092` via `host.docker.internal`.

## Guarantees in the multi-instance model

- Authoritative state is PostgreSQL; no in-process mutex is used for distributed correctness.
- Idempotency claims, order uniqueness, active-attempt indexes, capture uniqueness and ledger journal uniqueness are database constraints/transactions.
- Provider/durable jobs use leases and fencing; an expired lease is recoverable, and a stale worker cannot finalize newer work.
- Two API instances never share an in-memory cache of financial state; reads use the primary database.
