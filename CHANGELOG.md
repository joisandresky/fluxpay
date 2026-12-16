# Changelog

All notable FluxPay sandbox releases are recorded here. Versions follow the release tags in Git; FluxPay is a sandbox and makes no production-service compatibility guarantee.

## [Unreleased]

### Added
- Performance gap profiles: `benchmarks/k6/get-payment.js`, `benchmarks/inbox-lag.mjs`, 25/50-VU workflow runs and recorded results in `benchmarks/RESULTS.md`.
- Automated Compose fault matrix (`scripts/fault-matrix.sh`, `make fault-matrix`): worker stop/start, PSP/API/PostgreSQL restart, LOST_RESPONSE, DECLINE retry, 3-DB backup/restore drill and invariants.
- Real-stack Playwright E2E now covers dashboard creation, hosted checkout CARD_TEST, automatic settlement, post-settlement refund and payout in the browser.
- CI OpenAPI validation (`scripts/validate-openapi.py`), SQLx offline compile check, Makefile test/backup/restore targets.

### Added (Priority 2 product enhancements)
- Per-merchant routing management: `PUT /api/v1/routing`, merchant routing versioning/audit tables (`20261219090000`), integration into checkout/payment/payout selection, owner editable routing UI with viewer read-only.
- Dashboard manual payment actions: capture authorization / cancel authorization / cancel unpaid payment with confirmation dialogs, 202 pending polling and dual-auth owner session CSRF support for capture/cancel endpoints.
- Webhook developer tooling: owner-only `POST /api/v1/webhook-endpoints/{id}/test` signed `webhook.test` delivery + UI **Send test**, Node.js sample consumer `examples/merchant/webhook_consumer.mjs`.
- CSV exports for payments, refunds, settlements and payouts (`.../export` endpoints + dashboard buttons), formula-safe and tenant-scoped.
- Dependency-free CLI `examples/merchant/fluxpay-cli.mjs`.

### Fixed
- Worker adaptive polling: 5 ms active/recent poll window cuts steady inbox apply p99 from 118.76 ms to 16.58 ms and reduces confirmation latency.
- Worker metrics refresh queried missing `provider_operations.created_at`; added migration `20261218090000_add_provider_operation_created_at` and regression test.
- `scripts/backup-restore.sh` now preserves caller-provided database URLs over `.env` for Compose drills.
- OpenAPI version aligned to 1.1.0.

## [1.1.0] — 2026-12-16

### Added
- Dashboard payment creation: owner-only **New payment** dialog on `/payments` with order reference, whole-rupiah amount, AUTOMATIC/MANUAL capture mode, optional description, inline validation, stable idempotency key per payload, and a server-confirmed 201 success view with copyable/openable hosted checkout URL.
- `POST /api/v1/payments` accepts merchant owner session cookie + `merchant_id` query + trusted `Origin` CSRF in addition to existing Bearer `payments:write` API keys; viewer writes rejected, non-members 404, CSRF denial 403, and transaction-time authorisation checks.
- Dashboard viewer read-only notice on Payments and updated mock API/E2E coverage, including real-stack Compose browser creation.

### Changed
- Aligned Rust crate and web package versions to `1.1.0` with release tagging policy in `docs/VERSIONING.md`.
- Updated OpenAPI, API documentation, demo guide, security review, requirements audit and Bruno collection for dual-auth payment creation.

## [1.0.0] — 2026-12-16

First complete sandbox V1 release (M01–M11): durable payment lifecycle, hosted checkout, two mock PSPs with separate databases, provider callbacks/inbox, transactional outbox and signed merchant webhooks, double-entry ledger and projections, refunds, fee-aware settlement, payouts, reconciliation/operator console, SvelteKit merchant + operator dashboards, observability, multi-instance PostgreSQL processing, full Compose stack, backup/restore, OpenAPI, examples, CI workflow, docs/screenshots and requirements audit.
