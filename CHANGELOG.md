# Changelog

All notable FluxPay sandbox releases are recorded here. Versions follow the release tags in Git; FluxPay is a sandbox and makes no production-service compatibility guarantee.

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
