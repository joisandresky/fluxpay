# Changelog

All notable FluxPay sandbox releases are recorded here. Versions follow the release tags in Git; FluxPay is a sandbox and makes no production-service compatibility guarantee.

## [1.2.0] — 2026-12-16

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

### Added (Priority 3 hardening)
- Optional PostgreSQL-backed distributed rate limiter (`API_RATE_LIMIT_DISTRIBUTED_PER_MINUTE`, migration `20261220090000_create_rate_limit_windows`).
- Webhook egress hardening: resolve-once + all-IP validation + socket pinning (DNS rebinding defense), metadata/link-local blocking, `WEBHOOK_ALLOW_PRIVATE_ADDRESSES` policy, permanent failure for blocked targets.
- Master-key rotation via `IDEMPOTENCY_ENCRYPTION_KEY_PREVIOUS` for webhook secrets and idempotent replay ciphertexts (decrypt old, encrypt new).
- Per-user operator tokens/RBAC (`OPERATOR_TOKENS=actor:role:token`, admin/viewer, actor-attributed audit, 403 `OPERATOR_FORBIDDEN`).
- Optional OpenTelemetry OTLP/HTTP JSON trace exporter + W3C `traceparent` propagation and durable job spans.
- Backup archive verification (`scripts/backup-restore.sh verify`), automatic dump integrity checks, Compose `backup` profile and `make verify`.

### Fixed
- Worker adaptive polling: 5 ms active/recent poll window cuts steady inbox apply p99 from 118.76 ms to 16.58 ms and reduces confirmation latency.
- Worker metrics refresh queried missing `provider_operations.created_at`; added migration `20261218090000_add_provider_operation_created_at` and regression test.
- `scripts/backup-restore.sh` now preserves caller-provided database URLs over `.env` for Compose drills.
- OpenAPI version aligned to 1.1.0.

### Summary
This release bundles Priority 1 (performance/fault/CI gap closure), Priority 2 (merchant routing management, dashboard capture/cancel, webhook test events, CSV exports, CLI/Node consumer) and Priority 3 (distributed rate limiting, webhook DNS-pinning/egress policy, master-key rotation, per-user operator RBAC, OpenTelemetry OTLP export, verified automated backups).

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
