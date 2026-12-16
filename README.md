# FluxPay

FluxPay is a self-hosted sandbox payment orchestration and simulated accounting platform built with Rust, PostgreSQL, SvelteKit and mock PSPs. It implements dashboard payment creation and manual capture/cancel, per-merchant routing management, hosted checkout, durable provider processing and callbacks, refunds, double-entry ledger and balances, fee-aware settlements, payouts, signed merchant webhooks, reconciliation/operator tooling, observability, and a multi-instance-safe deployment. FluxPay is a sandbox for learning and testing flows; it is not a production payment processor and must not be used with real card/bank data.

## Quick start

```sh
# Option A: host PostgreSQL + local processes (seeded sandbox)
make dev-all

# Option B: complete Compose stack (2 API instances, 2 workers, proxy, web, PSPs, seed, webhook consumer)
docker compose up -d --build
```

After the Compose stack starts, credentials/secrets are written to `.fluxpay-compose/credentials.env`; the dashboard is at http://localhost:5173, the Caddy multi-instance API proxy at http://localhost:8088, and the seeded webhook consumer receives events at http://localhost:9090/webhook. `docker compose down` keeps data volumes; `docker compose down -v` resets the stack. Optional metrics dashboards: `docker compose --profile observability up -d` (Prometheus http://localhost:9090, Grafana http://localhost:3001).

## Documentation

- [Architecture overview](docs/ARCHITECTURE.md)
- [OpenAPI 3.1 contract](docs/openapi.yaml)
- [Demo guide and screenshots](docs/DEMO.md) and [changelog](CHANGELOG.md)
- [Backup and restore](docs/BACKUP.md)
- [Observability / OpenTelemetry](docs/OBSERVABILITY.md) and [multi-instance deployment](docs/MULTI_INSTANCE.md)
- [Security review](docs/SECURITY_REVIEW.md), [testing guide](docs/TESTING.md), [requirements audit](docs/REQUIREMENTS_AUDIT.md) and [versioning](docs/VERSIONING.md)
- [Performance results](benchmarks/RESULTS.md), [profiling](benchmarks/PROFILING.md) and [fault matrix](benchmarks/FAULT_MATRIX.md)
- Sample merchant integration under [`examples/merchant/`](examples/merchant/README.md)

## One-command local sandbox

With the host PostgreSQL from `.env` running, start the complete sandbox (migrations, mock PSP A/B, API, worker, sample webhook consumer, seeded accounts/merchant/API key/webhook endpoint/demo payment, and the SvelteKit dashboard):

```sh
make dev-all
```

The command prints the dashboard URL, operator console URL, demo credentials, API key, webhook secret and a demo checkout URL. Credentials are also saved at `/tmp/fluxpay-local/credentials.env` and logs at `/tmp/fluxpay-local/logs`. Press `Ctrl+C` to stop every process. See `web/README.md` for web-only development.

## Run locally

Install Rust, Docker Compose, and the SQLx CLI. From the repository root, start PostgreSQL:

```sh
docker compose up -d --wait postgres
```

If you don't already have an `.env`, copy the example:

```sh
cp .env.example .env
```

Generate a key with `openssl rand -base64 32` and set `IDEMPOTENCY_ENCRYPTION_KEY` in `.env`. Keep the same key across restarts so payment retries can replay the original checkout link.

Apply the migrations before building. SQLx checks queries against the database at compile time.

```sh
sqlx migrate run
cargo run --locked -p fluxpay-api
```

The API listens on `127.0.0.1:8080` by default. Set `APP_HOST` / `APP_PORT` to change the bind address or `CORS_ALLOWED_ORIGINS` to allow browser requests from specific origins, separated by commas. `API_RATE_LIMIT_PER_MINUTE` optionally enables a per-process fixed-window limiter (default disabled).

```sh
curl http://127.0.0.1:8080/health

curl -X POST http://127.0.0.1:8080/api/v1/auth/register \
  -H 'Content-Type: application/json' \
  -d '{"email":"owner@example.test","password":"local-test-password"}'
```

Registration returns `201 Created` with the account ID, email, and creation timestamp. Registering the same email again returns `409 Conflict`.

Run the API tests with `cargo test --locked -p fluxpay-api`. The API key integration test creates a temporary PostgreSQL database, so use the local Compose credentials or a local role with `CREATEDB`.

`docker compose down` stops PostgreSQL and keeps the data volume.

## Run the mock PSP

The simulator uses its own PostgreSQL instance and accepts test charges on loopback.
Copy the `PSP_*` settings from `.env.example` into `.env` and set
`PSP_SERVICE_TOKEN` with the output of `openssl rand -hex 32`.

```sh
docker compose up -d --wait psp-postgres
cargo run --locked -p fluxpay-mock-psp
```

The simulator migrates `PSP_DATABASE_URL` at startup. Export the same
`PSP_SERVICE_TOKEN` in your request shell.

```sh
curl -X POST http://127.0.0.1:8081/operations \
  -H "Authorization: Bearer ${PSP_SERVICE_TOKEN}" \
  -H 'Content-Type: application/json' \
  -d '{"operation_id":"order-123-charge","type":"CHARGE","merchant_ref":"shop-a","amount":150000,"currency":"IDR","method":"CARD_TEST"}'

curl http://127.0.0.1:8081/operations/order-123-charge \
  -H "Authorization: Bearer ${PSP_SERVICE_TOKEN}"
```

The first valid charge returns `201` with `SUCCEEDED`, a provider reference,
and version `1`. The same request returns `200` with the original result.
Reusing the ID with a different valid payload returns `409`. Lookup of an
unknown ID returns `404`, which means the operation is absent at lookup time.

Run simulator tests with `cargo test --locked -p fluxpay-mock-psp` using
`DATABASE_URL` pointed at a local PostgreSQL role with `CREATEDB`.

### Run a second PSP

Start the second database with `docker compose up -d --wait psp-postgres-b`.
In a second terminal, load or export the `PSP_B_*` settings from `.env`
and generate a separate token for PSP B. Run the same binary with those settings:

```sh
PSP_PORT="$PSP_B_PORT" \
PSP_DATABASE_URL="$PSP_B_DATABASE_URL" \
PSP_SERVICE_TOKEN="$PSP_B_SERVICE_TOKEN" \
PSP_OPERATOR_TOKEN="$PSP_B_OPERATOR_TOKEN" \
cargo run --locked -p fluxpay-mock-psp
```

Each provider has its own database, port, and service token. For local routing,
copy the `PSP_ROUTING_JSON` example into `.env` and uncomment it. Startup
validates each enabled provider's HTTP(S) origin, capability list, and token
reference. For a matching method and capture mode, the lowest numeric priority
wins and ties are resolved by provider ID. Increment the configuration version
when editing routing rules. FluxPay records the matching rule when it enqueues
a provider operation.

### Run the provider worker

With the mock PSP running and `PSP_ROUTING_JSON` configured, apply the FluxPay
migrations and run the worker:

```sh
sqlx migrate run
cargo run --locked -p fluxpay-api --bin provider-worker -- run
```

For local testing, create an automatic payment intent through the existing
payment API, set `MERCHANT_ID` and `INTENT_ID` in your shell, then enqueue the charge:

```sh
cargo run --locked -p fluxpay-api --bin provider-worker -- enqueue "$MERCHANT_ID" "$INTENT_ID"
```

The enqueue command is for trusted sandbox operators. It prints the operation
ID after committing the attempt, selected PSP, and job. If the worker cannot
verify the charge result, its next lease looks up that ID at the original PSP.
An ambiguous lookup, including a `404`, keeps the payment `PROCESSING` and
schedules another lookup with a delay capped at 32 seconds.

For manual capture, create the intent with `capture_mode: MANUAL` and enable
the `CARD_TEST` + `MANUAL` capability on the simulator in `PSP_ROUTING_JSON`.
The same `enqueue` command starts authorization. After the intent reaches
`AUTHORIZED`, use one of these operator commands:

```sh
cargo run --locked -p fluxpay-api --bin provider-worker -- capture "$MERCHANT_ID" "$INTENT_ID"
cargo run --locked -p fluxpay-api --bin provider-worker -- void "$MERCHANT_ID" "$INTENT_ID"
cargo run --locked -p fluxpay-api --bin provider-worker -- expire "$MERCHANT_ID" "$INTENT_ID"
```

Capture uses the full authorized amount. Void requests cancellation and
releases a live authorization. Expiry can be requested after the intent's
deadline. If the provider's result is still unknown, the worker continues
inquiry before completing the closure.

## Try hosted checkout

Start the API, a mock PSP, and the provider worker. Set `CHECKOUT_BASE_URL`
to the API's address, locally `http://127.0.0.1:8080`. Open the
`checkout_url` returned when you create a payment. The page offers the
sandbox methods enabled by routing for the intent's capture mode.

Test cards are processed automatically by the worker. For a test VA or QR,
copy the sandbox reference from the page and confirm it at the PSP that
received the operation. Set and export a separate `PSP_OPERATOR_TOKEN` for
that PSP before starting it.

```sh
curl --fail -X POST "http://127.0.0.1:8081/admin/operations/${REFERENCE}/confirm" \
  -H "Authorization: Bearer ${PSP_OPERATOR_TOKEN}"
```

The page polls FluxPay for the outcome. The QR encodes a sandbox reference and
can be read with a general QR scanner. It is not a payment code for a banking app.

## Durable events, webhooks, ledger and refunds

Set the additional values from `.env.example`: `WEBHOOK_ALLOWED_ORIGINS` (exact
origins permitted as merchant webhook destinations), `OPERATOR_TOKEN` (separate
operator console credential), `PAYMENT_FEE_BPS` (0-1000, snapshotted on new
intents), and per-provider `webhook_secret_env` / `operator_token_env` entries in
`PSP_ROUTING_JSON`. To receive signed provider callbacks, also set
`PSP_CALLBACK_URL`, `PSP_CALLBACK_SECRET` and `PSP_PROVIDER_ID` on the mock PSP.

The provider worker now runs durable event and financial maintenance as well:

```sh
cargo run --locked -p fluxpay-api --bin provider-worker -- run
```

Each loop iteration claims provider operations, applies provider inbox events,
fans out the transactional outbox, delivers signed merchant webhooks with retry
and dead-letter state, scans unresolved provider operations for status
reconciliation, reconciles provider reports, and schedules eligible settlements.
All financial postings update the immutable double-entry journal and balance
projections atomically with the business state and outbox event.

Useful operator commands:

```sh
# One deterministic maintenance cycle, including report reconciliation
cargo run --locked -p fluxpay-api --bin provider-worker -- maintenance

# Idempotent backfill of capture allocations/journals for pre-ledger captures
cargo run --locked -p fluxpay-api --bin provider-worker -- backfill-captures
```

### Ledger, refunds, settlements, payouts and webhooks

Merchant API keys need the matching scope (`payments:read/write`,
`refunds:read/write`, `balances:read`, `payouts:read/write`,
`webhooks:manage`). Financial POSTs require `Idempotency-Key`.

```sh
# Balances and ledger history/export
curl http://127.0.0.1:8080/api/v1/balances -H "Authorization: Bearer ${FLUXPAY_API_KEY}"
curl http://127.0.0.1:8080/api/v1/ledger -H "Authorization: Bearer ${FLUXPAY_API_KEY}"
curl http://127.0.0.1:8080/api/v1/ledger/export -H "Authorization: Bearer ${FLUXPAY_API_KEY}"

# Refund (202 Accepted; provider confirmation happens in the worker)
curl -X POST "http://127.0.0.1:8080/api/v1/payments/${PAYMENT_ID}/refunds" \
  -H "Authorization: Bearer ${FLUXPAY_API_KEY}" \
  -H 'Idempotency-Key: refund-1' \
  -H 'Content-Type: application/json' \
  -d '{"amount":50000,"reason":"requested_by_customer"}'

# Settlements, payouts, webhook configuration and delivery history
curl http://127.0.0.1:8080/api/v1/settlements -H "Authorization: Bearer ${FLUXPAY_API_KEY}"
curl -X POST http://127.0.0.1:8080/api/v1/payouts \
  -H "Authorization: Bearer ${FLUXPAY_API_KEY}" \
  -H 'Idempotency-Key: payout-1' \
  -H 'Content-Type: application/json' \
  -d '{"amount":98000}'
curl -X POST http://127.0.0.1:8080/api/v1/webhook-endpoints \
  -H "Authorization: Bearer ${FLUXPAY_API_KEY}" \
  -H 'Content-Type: application/json' \
  -d '{"url":"http://127.0.0.1:9090/webhook","event_types":["payment.succeeded","refund.succeeded"]}'
curl http://127.0.0.1:8080/api/v1/webhook-deliveries -H "Authorization: Bearer ${FLUXPAY_API_KEY}"
```

Provider callbacks are accepted at `POST /api/v1/provider-webhooks/{provider}`.
The API verifies the raw-body HMAC-SHA256 signature and timestamp, persists the
unique provider event before returning 2xx, ignores identical duplicates, and
quarantines a conflicting payload for the same event ID. The worker applies the
verified result through the same confirmation pipeline used by inquiry and
reconciliation. Orchestrator-style webhooks are optional in the local sandbox;
they are required when a provider is configured for callbacks only.

Operator routes live under `/api/v1/ops` and require
`Authorization: Bearer ${OPERATOR_TOKEN}`: providers, provider fault controls,
job replay, reconciliation case recheck/resolve, and append-only audit history.
Operator resolution records evidence and reasons only; it never overrides money
state or edits the ledger.

See `examples/merchant/README.md` for the sample signed webhook consumer with
SQLite deduplication.


## Web dashboard (M09)

A SvelteKit + TypeScript dashboard lives in `web/`. It uses shadcn-svelte components with the Hallmark custom **Fresh Neobrutalism** theme (mint paper, forest ink, electric mint primary, clementine accent). The dashboard covers auth/onboarding, overview analytics, payments list/detail/timeline, refunds, balances, ledger with CSV export, settlements, payouts, API keys, team, webhooks/delivery history/replay, read-only routing, and the operator console (`/ops/*`).

```sh
cd web
npm install
npm run dev -- --host 127.0.0.1 --port 5173
```

Default proxy target is `API_BASE_URL=http://127.0.0.1:8080`. Set `CORS_ALLOWED_ORIGINS=http://localhost:5173,http://127.0.0.1:5173` on the Rust API so session mutations pass Origin/CSRF checks through the same-origin web proxy. Set `WEB_SESSION_SECRET` for operator session cookie encryption. Merchant routes use the API session cookie plus a server-validated active merchant context; owner mutations and webhook/team settings are server-enforced, viewers are read-only. Operator routes require the separate operator token validated server-side and stored in an encrypted HttpOnly cookie; operator API calls are proxied with the token injected server-side.

Payment creation remains through the scoped merchant API key or sample shop; dashboard payment creation is deferred post-M09. See `web/README.md` for routes, scripts, tests and architecture details.

Run frontend checks and tests:

```sh
cd web
npm run check
npm run test:unit -- --run
npm run test:e2e
```


## Observability, performance and multi-instance (M10)

- API metrics: `GET http://127.0.0.1:8080/metrics` (Prometheus text format). Worker metrics: `GET http://127.0.0.1:9091/metrics` (`WORKER_METRICS_PORT`, `0` disables; unique port per worker instance). `make dev-all` prints both URLs.
- Metric labels are bounded (route templates, method/status, provider/kind/outcome, queue/state, posting kind) and never include merchant/payment IDs or secrets. See `docs/OBSERVABILITY.md` for metric families and correlation fields.
- Prometheus/Grafana configs live in `deploy/prometheus/` and `deploy/grafana/`; `docker compose --profile observability up -d prometheus grafana` runs them (Prometheus `:9090`, Grafana `:3001` with local admin credentials documented in Compose).
- Worker bounds: `WORKER_CONCURRENCY` (provider calls, default 4), `WORKER_DURABLE_BATCH` (durable jobs per loop, default 50), `WORKER_METRICS_PORT`. Durable queue claim has an indexed two-branch lease/ready query (`migrations/20261217090000_add_job_claim_index.up.sql`) and outbox fan-out is bounded per maintenance tick.
- Load baseline, invariants, profiling and fault coverage: `benchmarks/RESULTS.md`, `benchmarks/PROFILING.md`, `benchmarks/FAULT_MATRIX.md`, k6 scripts under `benchmarks/k6/`, and `benchmarks/verify_invariants.sql`.
- Multi-instance: `docs/MULTI_INSTANCE.md` and `apps/api/tests/multi_instance.rs` cover two API instances with shared PostgreSQL/idempotency and two worker instances sharing leases/fencing. `docker compose --profile multi up -d proxy` runs the loopback Caddy proxy (`:8088`) for two local API instances on `8180`/`8181`.
