# FluxPay testing guide

## Test layers

| Layer | Command | Covers |
|---|---|---|
| Rust unit + integration | `DATABASE_URL=postgres://postgres:@localhost:5432/fluxpay cargo test --locked --workspace` | Auth/merchant/keys, payments/attempts, checkout, inbox/outbox/webhooks, ledger/refunds, settlements/payouts, reconciliation/operator, metrics/telemetry, mock PSP financial/faults/callbacks, multi-instance leases/idempotency |
| Web static/unit | `cd web && npm run check && npm run test:unit -- --run` | Type/Svelte checks, formatters, API error parsing |
| Web E2E + accessibility | `cd web && npx playwright test` | Owner journey, settings/webhooks/team/routing/api-reference, viewer read-only, operator console + token isolation, responsive mobile shell, axe scans on primary pages, screenshots (deterministic mock API fixture on :18080 + preview :4173) |
| Real-stack browser smoke | With Compose running: `cd web && npx playwright test -c playwright.real.config.ts` | Seeded owner pages/API-reference, viewer read-only, operator login (real HTTP through `http://localhost:5173`); no webServer/mock fixture |
| Performance/load | `k6 run benchmarks/k6/create-payment.js` (see `benchmarks/RESULTS.md`) | Durable create-intent TPS/latency, queue lag, duplicate replay workload |
| Invariants | `psql "$DATABASE_URL" -f benchmarks/verify_invariants.sql` | Balanced journals, no duplicate capture/settlement/refund overspend, nonnegative projections |
| Backup/restore | `scripts/backup-restore.sh backup <dir>` and restore procedure | Local dump/restore verified on host PostgreSQL 15.1 (see `docs/BACKUP.md`) |

Rust integration tests create isolated temporary databases (`#[sqlx::test]`) and exercise real PostgreSQL constraints/transactions. The local role needs `CREATEDB`; the repository `create_postgres` credentials used for local tests are documented in `README.md`/`.env.example`.

## Manual and fixture scope

- Playwright E2E uses a deterministic mock API fixture (`web/tests/mock-api.mjs`) by default so UI tests run without orchestrating Rust processes; the optional `playwright.real.config.ts` suite runs against a live Compose stack. Rust integration tests, Compose flows and `examples/merchant/shop.mjs` cover the real API/worker/PSP path (checkout, refund, ledger, settlement, payout, fault scenarios).
- Compose evidence: fresh build/seed, Caddy multi-instance k6 profiles, manual capture/cancel HTTP flow, process/container stop/restart persistence, DB restart and backup/restore are recorded in `benchmarks/RESULTS.md`, `benchmarks/FAULT_MATRIX.md`, `docs/BACKUP.md`, and `docs/REQUIREMENTS_AUDIT.md`. Remaining non-correctness gaps are listed there.
- CI workflow `.github/workflows/ci.yml` runs format, clippy, Rust tests/build, web check/unit/build and Playwright E2E with a PostgreSQL 17 service (remote execution pending push; all commands run locally).
