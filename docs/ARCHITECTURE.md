# FluxPay architecture (public overview)

FluxPay is a self-hosted sandbox payment orchestration and simulated accounting platform. It demonstrates a durable payment lifecycle without real money, real card data, or production PSP credentials.

## Topology

```mermaid
flowchart LR
  Shop[Sample merchant / API client] --> Proxy[Reverse proxy or web same-origin proxy]
  Web[SvelteKit web dashboard] --> Proxy
  Proxy --> API1[FluxPay API]
  Proxy --> API2[FluxPay API]
  API1 --> DB[(FluxPay PostgreSQL primary)]
  API2 --> DB
  W1[Rust worker] --> DB
  W2[Rust worker] --> DB
  W1 --> PSPA[Mock PSP A]
  W2 --> PSPA
  W1 --> PSPB[Mock PSP B]
  W2 --> PSPB
  PSPA --> PA[(PSP A PostgreSQL)]
  PSPB --> PB[(PSP B PostgreSQL)]
  PSPA -->|signed callback| API1
  PSPB -->|signed callback| API1
  W1 -->|signed webhook| Receiver[Sample merchant webhook consumer]
```

- **Single authoritative database** owns financial transactions, idempotency, payments, ledger journals/projections, jobs, inbox/outbox, webhooks, reconciliation cases and audit events.
- **API** (`apps/api`) is an Axum/Tokio service with HTTP routing, authentication/CSRF extractors, DTOs and checkout rendering. Multiple API instances share PostgreSQL and use database constraints/locking (`SELECT ... FOR UPDATE SKIP LOCKED`, unique indexes, row locks); there are no in-memory distributed locks.
- **Worker** (`provider-worker`) processes durable provider jobs, provider inquiry/callbacks, transactional outbox fan-out, signed merchant webhook delivery, status/report reconciliation and automatic settlement scheduling. Multiple workers share leases with fencing.
- **Mock PSPs** (`apps/mock-psp`) are independent HTTP simulators with separate PostgreSQL stores. They persist idempotent operations, signed callback outbox, deterministic faults, and provider reports for reconciliation.
- **Web** (`web/`) is SvelteKit + TypeScript + shadcn-svelte with the Hallmark Fresh Neobrutalism theme; it proxies `/api/v1` same-origin and renders merchant/operator journeys.
- No message broker, Redis, or Kubernetes is required. PostgreSQL durable queues provide at-least-once execution with deduplication and guarded state machines; throughput/queue behavior is measured in `benchmarks/`.

## Payment lifecycle

1. Merchant creates an intent with a scoped API key and required `Idempotency-Key`; intent + hashed checkout session + encrypted replay response + `payment.created` outbox event commit atomically. No PSP call happens in this request.
2. Customer opens hosted checkout and selects a sandbox method (`CARD_TEST`, `VA_TEST`, `QR_TEST`). Confirmation creates one active attempt + durable provider operation/job before any network call and returns `202` with `PROCESSING`.
3. Worker leases the job, calls the selected provider with a stable operation ID, and passes the canonical outcome through the shared confirmation pipeline. Unknown outcomes stay unresolved and are retried by inquiry at the same operation ID; no new charge is created.
4. Confirmed full capture posts one balanced ledger journal (PSP clearing → merchant pending), creates the capture allocation, and appends `payment.succeeded` in the same transaction.
5. Refunds reserve capacity atomically (pending before settlement, available after settlement), post ledger confirm/release journals on verified outcome, and keep reservations while unknown.
6. Worker reconciles provider reports, settles eligible captures (funds → allocation + fee), and supports owner-requested payouts with reservations and provider confirmation.
7. Provider callbacks enter a verified durable inbox before 2xx; identical duplicates are ignored and conflicting event IDs are quarantined as reconciliation cases. Operator review records evidence/reason and append-only audit without mutating money state.
8. Merchant events fan out from the transactional outbox to allowlisted endpoints with HMAC signatures, bounded retries, dead-letter state, attempt history and audited replay. Owners can queue a signed `webhook.test` event from an enabled endpoint and inspect delivery attempts.
9. Merchant owners can persist per-merchant routing rules (enabled/priority overrides over env-configured providers) with optimistic versioning and append-only audit; provider origins/tokens stay server-side and in-flight operations keep their recorded route.

## Data and invariants

Key tables cover users/sessions/merchants/memberships/API keys; payment intents/attempts/checkout sessions; provider operations/jobs; capture allocations/refunds/settlements/settlement items/payouts; ledger accounts/journals/entries/balance projections; inbox/outbox/durable jobs; webhook endpoints/deliveries/attempts; reconciliation cases and append-only audit events.

Hard invariants enforced by database constraints, transactions and triggers plus tests:

- one intent per merchant order reference; idempotency key replay returns the stored response, conflicts return `409`;
- at most one active attempt and one captured attempt per intent; stable provider operation keys; only one capture/void per authorization;
- every ledger journal balances debits and credits per currency; journals/entries are immutable; merchant liability buckets never go negative; refunds never exceed captured amount; each capture settles at most once;
- webhook/PSP secrets encrypted or hashed as appropriate; tenant/role boundaries checked server-side on every request.

## Further reading

- [`../README.md`](../README.md) — local run, one-command sandbox, configuration
- [`openapi.yaml`](openapi.yaml) — HTTP contract
- [`DEMO.md`](DEMO.md) — end-to-end demo
- [`OBSERVABILITY.md`](OBSERVABILITY.md) — metrics, logs and dashboards
- [`MULTI_INSTANCE.md`](MULTI_INSTANCE.md) — two API/two worker setup and guarantees
- [`SECURITY_REVIEW.md`](SECURITY_REVIEW.md), [`BACKUP.md`](BACKUP.md), [`TESTING.md`](TESTING.md)
- [`../benchmarks/RESULTS.md`](../benchmarks/RESULTS.md), [`../benchmarks/PROFILING.md`](../benchmarks/PROFILING.md), [`../benchmarks/FAULT_MATRIX.md`](../benchmarks/FAULT_MATRIX.md)
- [`REQUIREMENTS_AUDIT.md`](REQUIREMENTS_AUDIT.md) — PRD requirement evidence and open gaps
