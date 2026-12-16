# FluxPay testing guide

## Test layers

| Layer | Command | Covers |
|---|---|---|
| Rust unit + integration | `DATABASE_URL=postgres://postgres:@localhost:5432/fluxpay cargo test --locked --workspace` | Auth/merchant/keys, payments/attempts, checkout, inbox/outbox/webhooks, ledger/refunds, settlements/payouts, reconciliation/operator, metrics/telemetry, mock PSP financial/faults/callbacks, multi-instance leases/idempotency |
| Web static/unit | `cd web && npm run check && npm run test:unit -- --run` | Type/Svelte checks, formatters, API error parsing |
| Web E2E + accessibility | `cd web && npx playwright test` | Owner journey, settings/webhooks/team/routing/api-reference, viewer read-only, operator console + token isolation, responsive mobile shell, axe scans on primary pages, screenshots (deterministic mock API fixture on :18080 + preview :4173) |
| Real-stack browser E2E | With fresh Compose running: `make test-real` (`cd web && npx playwright test -c playwright.real.config.ts`) | Full browser journey: dashboard payment creation → hosted checkout CARD_TEST → automatic settlement → post-settlement refund → payout; owner pages/API-reference; viewer read-only; operator console/token isolation through real HTTP `http://localhost:5173`; no webServer/mock fixture |
| Performance/load | `k6 run benchmarks/k6/create-payment.js` (see `benchmarks/RESULTS.md`) | Durable create-intent TPS/latency, queue lag, duplicate replay workload |
| Invariants | `psql "$DATABASE_URL" -f benchmarks/verify_invariants.sql` | Balanced journals, no duplicate capture/settlement/refund overspend, nonnegative projections |
| Backup/restore | `scripts/backup-restore.sh backup <dir>` and restore procedure | Local dump/restore verified on host PostgreSQL 15.1 and in Compose fault matrix (all 3 DBs, SHA-256 manifest, temp restore count comparison; see `docs/BACKUP.md`) |
| Compose fault matrix | `make fault-matrix` (requires running Compose stack) | Automated worker/PSP/API/PostgreSQL restart recovery, `LOST_RESPONSE`, `DECLINE` retry, 3-DB backup/restore drill, invariants |
| Performance gap profiles | `k6` GET/workflow scripts + `node benchmarks/inbox-lag.mjs` | GET-only p99, steady inbox apply lag, 25/50-VU completed workflow saturation; results in `benchmarks/RESULTS.md` |

Rust integration tests create isolated temporary databases (`#[sqlx::test]`) and exercise real PostgreSQL constraints/transactions. The local role needs `CREATEDB`; the repository `create_postgres` credentials used for local tests are documented in `README.md`/`.env.example`.

## Manual and fixture scope

- Playwright E2E uses a deterministic mock API fixture (`web/tests/mock-api.mjs`) by default so UI tests run without orchestrating Rust processes; the optional `playwright.real.config.ts` suite runs against a live Compose stack. Rust integration tests, Compose flows and `examples/merchant/shop.mjs` cover the real API/worker/PSP path (checkout, refund, ledger, settlement, payout, fault scenarios).
- Compose evidence: fresh build/seed, Caddy multi-instance k6 profiles, GET-only/inbox/workflow saturation profiles, manual capture/cancel HTTP flow, automated `scripts/fault-matrix.sh` (stop/start + restart + LOST_RESPONSE + DECLINE + 3-DB backup/restore + invariants) and full real-stack browser E2E are recorded in `benchmarks/RESULTS.md`, `benchmarks/PROFILING.md`, `benchmarks/FAULT_MATRIX.md`, `docs/BACKUP.md`, and `docs/REQUIREMENTS_AUDIT.md`. Residual gaps are listed there.
- CI workflow `.github/workflows/ci.yml` runs format, clippy, SQLx offline compile check, OpenAPI validation, Rust tests/build, web check/unit/build and Playwright E2E with a PostgreSQL 17 service; remote GitHub Actions runs were observed successful for the v1.1.0 release and main commits.


## Priority 3 hardening checks

- Distributed rate limiter: `apps/api/tests/distributed_rate_limit.rs` (postgres fixed-window shared key) + migration `20261220090000_create_rate_limit_windows`.
- Operator RBAC: `apps/api/tests/operator_rbac.rs` (viewer read allowed, viewer mutation `403 OPERATOR_FORBIDDEN`, admin reaches handler, unknown token 401).
- Master-key rotation: unit tests in `secret_cipher.rs` and `payment_replay.rs` (old key decrypts via previous key ring; new ciphertext requires new key).
- Webhook SSRF/DNS pinning: unit tests in `webhook_security.rs` + existing webhook delivery tests (localhost receiver allowed under sandbox default) and Compose delivery check.
- OpenTelemetry: unit tests in `fluxpay-telemetry` for traceparent parsing and OTLP JSON payload; optional endpoint verified manually with a local OTLP/HTTP receiver; response carries `traceparent` and logs include `trace_id`.
- Backup automation: `scripts/backup-restore.sh verify <dir>` checks SHA-256 manifest and `pg_restore --list`; Compose `--profile backup` service; backup now self-verifies before completion.
