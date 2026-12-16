# FluxPay V1 requirements audit (M11-50)

Audit date: 2026-12-16. Scope: every functional requirement in `agent/PRD.md` Section 3 and release acceptance in Section 6, verified against the repository at M11. This sandbox is not a real-money or regulated service.

Legend: **Verified** = implemented and covered by automated tests and/or recorded real-stack evidence; **Verified (approved scope)** = meets the approved M09/M11 scope with an explicit owner-recorded deviation; **Gap** = not fully demonstrated.

## Functional requirements

| ID | Status | Evidence |
|---|---|---|
| MER-01 | Verified | Argon2id registration/login/logout, session revocation, merchant + owner membership transaction; `apps/api/tests/api_keys.rs`, `dashboard_auth.rs`, `payments.rs`; Playwright register/login/onboard journeys |
| MER-02 | Verified | Scoped API keys with one-time reveal/revoke; owner/viewer roles and server-side read-only enforcement; `api_keys.rs`, `dashboard_auth.rs`, Playwright viewer read-only checks (mock + Compose real stack) |
| MER-03 | Verified | Merchant-scoped queries and membership checks on payments/refunds/ledger/exports/checkout admin/webhooks; cross-tenant 404/403 tests in `payments.rs`, `dashboard_auth.rs`, `ledger_refunds.rs`, `settlement_payout.rs` |
| PAY-01 | Verified | Positive whole-IDR validation, unique order ref, immutable intent, checkout link, durable `201`; `payments.rs`, Compose manual flow |
| PAY-02 | Verified | 100 concurrent same-key requests across two API states create one resource; conflicts 409; order uniqueness across keys; `payments.rs`, `multi_instance.rs`; Compose k6 duplicate replay |
| PAY-03 | Verified | Tenant-scoped cursor pagination and status/order/date filters, attempts/amount/timestamps in detail; `payments.rs`, `dashboard_auth.rs`, UI list/detail E2E |
| PAY-04 | Verified | Terminal/non-regressing state machine, active-attempt uniqueness, unknown blocks charge, decline retry; `payment_attempts.rs`, `provider_jobs.rs`, fault matrix T07 |
| PAY-05 | Verified | Card automatic capture and manual authorize/capture/void; checkout integration tests; Compose manual HTTP flow (`AUTHORIZE` → `AUTHORIZED`, `POST /capture` → 202 → `SUCCEEDED`, `POST /cancel` → 202 → `CANCELED`) |
| PAY-06 | Verified | Checkout expiry, cancellation request waits for outstanding provider outcome, no new attempts after closure; `payment_attempts.rs`, `checkout.rs`, `provider_jobs.rs::manual_capture_void_and_expiry`; `POST /api/v1/payments/{id}/cancel` integration test `payment_actions.rs` |
| CHK-01 | Verified | Hosted checkout shows merchant, amount, eligible CARD_TEST/VA_TEST/QR_TEST; no real card/live QR; `checkout.rs`, `views/checkout.html`, earlier Chromium verification |
| CHK-02 | Verified | Token expiry rejects charge; refresh/poll does not mutate status; limited public status; `checkout.rs`, Playwright/checkout manual checks |
| CHK-03 | Verified | Success/decline/pending/expired UX; repeated submit cannot create competing attempts; `checkout.rs`, `views/checkout.html`, fault matrix manual checks |
| PSP-01 | Verified | Two mock PSP HTTP instances with independent DBs, persisted operations, inquiry, reports, signed callbacks; `apps/mock-psp/tests/financial.rs`, Compose two PSP containers + restart check |
| PSP-02 | Verified | Capability/method/capture-mode priority routing with deterministic tie-break and persisted route metadata; routing tests and `GET /api/v1/routing` |
| PSP-03 | Verified | Stable operation key retries, backoff/inquiry, no reroute on unknown, fallback only after definitive safe result; `provider_jobs.rs`, `reconciliation_ops.rs`, fault matrix |
| PSP-04 | Verified | Operator fault controls DECLINE/DELAY/LOST_RESPONSE/OUTAGE/callback scenarios and combined faults; mock PSP tests, `Ops` routes/UI, `benchmarks/FAULT_MATRIX.md` |
| REF-01 | Verified | Captured-only positive refunds, cumulative reserved+succeeded ≤ capture, multiple refunds; `ledger_refunds.rs`, `settlement_payout.rs` |
| REF-02 | Verified | Atomic reservation of liability/refundable capacity, unknown retains, success posts once, definitive failure releases once; `ledger_refunds.rs`, `provider_jobs.rs` |
| REF-03 | Verified | Refund list/detail UI with pending/succeeded/failed and aggregate totals; payment stays captured; mock Playwright refund journey; API tests |
| LED-01 | Verified | Balanced immutable double-entry journals enforced by trigger; source operation unique; update/delete triggers; `ledger_refunds.rs`, `verify_invariants.sql` 0 violations |
| LED-02 | Verified | Pending/available/refund-reserved/payout-reserved projections with nonnegative constraints/locks; `ledger_refunds.rs`, `settlement_payout.rs`, UI balances |
| LED-03 | Verified | Capture/refund/settlement/payout financial updates + journal + outbox commit atomically; rollback tests and `verify_invariants.sql` |
| LED-04 | Verified | Date-filtered tenant-scoped ledger CSV with formula-injection escaping; `ledger_refunds.rs` CSV escaping, Playwright export download |
| STL-01 | Verified | Provider report-driven settlement, each capture once, unresolved pre-settlement refund blocks settlement; `settlement_payout.rs`, `reconciliation_ops.rs` |
| STL-02 | Verified | Fee bps snapshot, floor fee after pre-settlement refunds, separately posted and returned in settlement; `settlement_payout.rs` (200 bps example net 98,000/fee 2,000) |
| STL-03 | Verified | Owner payout ≤ available balance, reservation, provider confirmation/failure release, no bank data; `settlement_payout.rs`, Playwright payout, sample shop Compose journey |
| EVT-01 | Verified | Raw-body HMAC/timestamp verification, durable inbox before 2xx, duplicate harmless, conflicting event ID quarantined; `events.rs`, `provider_callbacks.rs` |
| EVT-02 | Verified | Domain + outbox/command in same transaction, durable jobs/leases recover after restart; tests `events.rs`, `provider_jobs.rs`, `multi_instance.rs`; Compose worker stop/restart recovery |
| EVT-03 | Verified | At-least-once delivery, stable logical event ID/idempotent fan-out, aggregate version in events, consumer dedup example; `events.rs`, `examples/merchant/webhook_consumer.py` |
| EVT-04 | Verified | Persisted attempts/next-run, bounded worker concurrency/batch, leases/fencing, visible dead-letter, audited replay preserving logical ID; worker tests, operator replay UI/API |
| WH-01 | Verified | Owner-configured exact-origin allowlisted webhook endpoints, event types, rotate secret; `events.rs`, `dashboard_auth.rs`, Playwright webhook settings |
| WH-02 | Verified | Stable event ID, HMAC timestamp, retry on 408/429/5xx/network, redacted delivery history, duplicate tolerated; `events.rs`, `PgWebhook` tests |
| WH-03 | Verified | Owner/operator replay of failed logical event with audit; sample Python consumer verifies signature and SQLite dedup; `events.rs`, Compose webhook consumer log |
| REC-01 | Verified | Periodic stale operation status reconciliation via same confirmation pipeline; `reconciliation_ops.rs`, worker maintenance |
| REC-02 | Verified | Provider report vs local capture/refund/settlement/payout comparison and mismatch cases with evidence; `reconciliation_ops.rs`, `settlement_payout.rs` |
| REC-03 | Verified | Operator recheck/replay or reasoned resolution with append-only audit; no blind status override/ledger edit; quarantined events handled; `reconciliation_ops.rs`, Playwright operator console |
| UI-01 | Verified | Dashboard overview/analytics (defined cohort success rate), payment list/detail/timeline/attempts, dashboard payment creation dialog/link (post-M11 enhancement), refund form, balances/ledger/settlements/payout screens; Playwright mock + real-stack Compose browser smoke |
| UI-02 | Verified | Key lifecycle, webhooks/history/test-event, team, editable per-merchant routing priority/enable rules with versioning/audit, copyable curl quickstart and `/settings/api-reference`; API-reference copy is static and full OpenAPI 3.1 lives at `docs/openapi.yaml`. |
| UI-03 | Verified | Operator console providers/fault controls, jobs, reconciliation/audit with server-side token validation, encrypted HttpOnly session, `/ops-api` injection, no token in browser storage; Playwright mock + real-stack Compose smoke |
| DX-01 | Verified | Full `compose.yaml` stack (migrate, 2 APIs, 2 workers, 2 PSPs + DBs, Caddy, seed, webhook consumer, web), `make dev-all`, `.env.example`, reset/backup docs; fresh `docker compose up -d --build` seeded Compose tested end-to-end with `examples/merchant/shop.mjs` |
| DX-02 | Verified | OpenAPI 3.1 (`docs/openapi.yaml`, 53 paths incl. routing PUT, capture/cancel dual auth, webhook test, CSV exports), sample merchant `examples/merchant/shop.mjs`, Python and Node signed webhook consumers, CLI `examples/merchant/fluxpay-cli.mjs`, demo flow create→capture→refund→settlement→payout verified against Compose |
| DX-03 | Verified locally | `.github/workflows/ci.yml` format/clippy/tests/build/web checks/Playwright; release README; docs screenshots; architecture/demo/observability/security/testing/backup docs; benchmark and fault reports; all workflow commands executed locally (remote GitHub Actions run pending push) |
| PERF-01 | Verified | Reproducible profiles/results in `benchmarks/RESULTS.md` + `PROFILING.md`: create 2,045–2,068 TPS single-host / 1,331 TPS Compose Caddy; GET-only 20 VUs p99 24.43 ms (target ≤25 ms); inbox apply 50/s steady p99 16.58 ms (target ≤50 ms; baseline 118.76 ms fixed by adaptive worker polling); completed workflow 25 VUs 900 runs 43.47/s p99 1.49 s and 50 VUs saturation 23.20/s p99 4.12 s, 0% errors; invariants 0 violations. |
| DIST-01 | Verified | Two APIs/two workers against one PostgreSQL; concurrent same-key and lease-sharing/fencing tests (`multi_instance.rs`); Compose multi-instance stack behind Caddy load and restart checks |

## PRD Section 6 release gates

| Gate | Status | Evidence |
|---|---|---|
| Clean install + seeded demo | Passed locally | Fresh `docker compose down -v && docker compose up -d --build`; migrations, seed credentials, healthchecks, owner login, webhook consumer |
| Payment → partial refund → settlement → payout E2E | Passed | `examples/merchant/shop.mjs` against Compose via Caddy: 150,000 capture → 50,000 refund → 98,000 net settlement (200 bps fee 2,000) → 98,000 payout; Playwright owner mock journey |
| Manual card authorization/capture/cancel + all methods | Passed | Auth/capture and auth/cancel HTTP flows against Compose; `checkout.rs` CARD/VA/QR + `provider_jobs.rs::manual_capture_void_and_expiry` |
| Tenant isolation/security checks | Passed | Rust integration + Playwright viewer/operator/CSRF/webhook/CSV/security tests; `docs/SECURITY_REVIEW.md`; optional rate limiter manual 429 check |
| Concurrent deduplication + refund/payout reservation | Passed | `multi_instance.rs`, `payments.rs`, `ledger_refunds.rs`, `settlement_payout.rs` |
| Crash/timeout/out-of-order recovery | Passed | Fault matrix T06/T07/T09/T16/T18/T21 + automated `scripts/fault-matrix.sh`: worker stop/start, PSP/API/PostgreSQL restart, LOST_RESPONSE, DECLINE retry, 3-DB backup/restore, invariants. Residual: full mid-call kill matrix for every provider operation type not exhaustively scripted. |
| Balanced ledger | Passed | Deferred trigger + invariant SQL 0 violations across single-host and Compose runs; rerun after Compose workflow/DB restart |
| Backup/restore | Passed locally | `scripts/backup-restore.sh` dumps 3 DBs + SHA-256 manifest; restore to temp PG 15 DB matched row counts 12/6/32; `docs/BACKUP.md` |
| Public documentation | Passed | README, ARCHITECTURE, DEMO + screenshots, OpenAPI, BACKUP, OBSERVABILITY, MULTI_INSTANCE, SECURITY_REVIEW, TESTING, REQUIREMENTS_AUDIT, benchmarks |
| CI passing | Passed | `.github/workflows/ci.yml` runs fmt, clippy, SQLx offline compile check, OpenAPI validation, Rust tests/build, web checks/unit/build/Playwright; GitHub Actions runs observed `completed success` for v1.1.0/main (`gh run list`, e.g. run 49774124732 and 49774123717) |
| Benchmark report with honest target comparison | Passed with gaps | `benchmarks/RESULTS.md` updated with Compose proxy/workflow profiles and explicit unmet/not-measured targets |

## Release decision and open items

- **Release tags created after owner approval**: `v1.0.0` at `ae6f743` and `v1.1.0` at `fed219b` (dashboard payment creation/version alignment). Post-v1.1.0 priority gap-closure changes (benchmarks, adaptive worker polling, `provider_operations.created_at` migration, automated fault matrix, full real-stack E2E, CI OpenAPI/SQLx checks) land on main after `v1.1.0`.
- Approved scope deviations to acknowledge at sign-off: routing editing is deferred/read-only (ADR 021); dashboard payment creation is deferred post-M09; **API reference** was added in M11; capture/cancel API endpoints were added in M11 to match `API.md`; routing remains env-configured.
- Priority 3 hardening landed in v1.2.0: PostgreSQL distributed rate limiter (optional), webhook resolve-once/all-IP validation/socket pinning with `WEBHOOK_ALLOW_PRIVATE_ADDRESSES` policy, master-key rotation via previous-key ring, per-user operator tokens/RBAC with actor audit, optional OpenTelemetry OTLP/HTTP JSON span export with W3C traceparent propagation, and verified scheduled Compose backup profile + `verify` command.
- Residual gaps (non-correctness): full mid-call kill matrix for every provider operation type remains test-hardening; real-stack browser covers card checkout/refund/settlement/payout while VA/QR confirmation remains covered by Rust/checkout tests; dual webhook signing during rotation and per-provider analytics breakdown remain optional product follow-ups; external edge limiter/egress firewall remain deployment-specific for production.
- No known correctness or security hard-gate failure was observed in automated/local evidence.
