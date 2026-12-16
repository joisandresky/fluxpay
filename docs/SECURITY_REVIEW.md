# Security review (M11-48)

This review covers the sandbox V1 threat model. FluxPay is not a regulated production service and makes no production security/PKI/compliance claim.

| Control | Implementation / evidence | Residual note |
|---|---|---|
| Password storage | Argon2id via `password_hashing`; responses/logs never include password or hash; `api_keys.rs`/`users` tests | Sandbox uses local credentials |
| Session credentials | Random opaque token, SHA-256 hash stored in `sessions`, HttpOnly `SameSite=Lax` cookie with 24h expiry, `Secure` when `APP_ENV=production`; logout revokes and clears | Web proxy widens cookie Path to `/` for server auth guards; cookie remains HttpOnly/SameSite |
| API keys | Random token shown once, prefix + SHA-256 hash stored, scoped per merchant, revocation checked on each request; `api_keys.rs` tests | Scope list fixed and validated; no keys in logs |
| CSRF | Trusted `Origin` required for cookie-authenticated mutations (login/logout, merchants, keys, refunds/payouts, webhook settings) and for operator form action; `dashboard_auth.rs` covers absent/evil origins | Bearer API key requests are not browser-cookie sessions and do not require Origin |
| Tenant isolation | Every merchant query includes `merchant_id`; session membership validated server-side per request; cross-merchant reads/writes return 404/403; `payments.rs`, `dashboard_auth.rs`, `ledger_refunds.rs`, Playwright viewer checks | Operator routes are separate and cannot impersonate/override money state |
| Role enforcement | Viewer read-only server-side suppressions (`OWNER_MEMBERSHIP_REQUIRED` for keys/webhooks/refunds/payouts/settings, dashboard payment creation, routing updates and payment capture/cancel); UI hides controls but server rejects direct attempts; owner session mutations require trusted `Origin`; Bearer `payments:write` capture/cancel/create unchanged | Owner can manage viewer membership; owner membership protected |
| Routing configuration | Per-merchant rules only reference env-configured provider IDs; server origins/tokens never exposed; optimistic version conflict 409; audit event records actor/version/rules; globally disabled providers cannot be enabled by merchant | In-flight provider operations keep recorded route/version |
| Operator separation | Separate operator credentials; `OPERATOR_TOKEN` (legacy actor `operator`, admin) and optional `OPERATOR_TOKENS=actor:role:token,...` per-user admin/viewer tokens with constant-time digest comparison; mutating operator routes require admin (`403 OPERATOR_FORBIDDEN` for viewers); audit records the actual actor; browser console validates server-side and stores token only in AES-256-GCM encrypted HttpOnly cookie; `/ops-api` injects bearer server-side | Tokens remain env-managed sandbox credentials |
| Provider callbacks | Per-provider HMAC-SHA256 over raw bytes + timestamp tolerance 300s, constant-time verification, durable inbox before 2xx, duplicate/conflict handling; `provider_callbacks.rs`, `events.rs` | Secrets in routing env names, not API responses |
| Webhook test delivery | Owner-only `POST /webhook-endpoints/{id}/test` inserts signed `webhook.test` outbox/delivery/job atomically, uses same allowlist/retry/HMAC delivery path, audits `webhook.test_sent` | Cannot target disabled/deleted endpoints |
| Webhook SSRF | Exact origin allowlist (`WEBHOOK_ALLOWED_ORIGINS`), no userinfo/fragment, HTTP(S) only, redirects disabled, 5s timeout, response bounded; delivery worker re-validates endpoint enabled/allowlist and resolves host once, rejects blocked/unroutable/link-local/metadata addresses, validates all resolved IPs, pins the resolved socket address for the HTTP request (DNS rebinding protection), with `WEBHOOK_ALLOW_PRIVATE_ADDRESSES=false` for production blocking private/loopback targets; `webhook_security.rs` unit tests | Sandbox default allows private/loopback for local demo receiver; deployment hardening should set false + egress policy |
| Secret storage | Webhook signing secrets and payment replay responses encrypted at rest with AES-256-GCM using `IDEMPOTENCY_ENCRYPTION_KEY`; `IDEMPOTENCY_ENCRYPTION_KEY_PREVIOUS` supports comma-separated old keys for decrypt-only rotation (new writes use current key); one-time reveal at create/rotate; no secret list fields | Old encrypted records must be re-encrypted/expired before retiring previous keys |
| Ledger integrity | Deferred journal balance trigger, immutable journals/entries trigger, projection row locks/nonnegative checks, audit append-only trigger; invariant SQL and tests | Controlled posting path + trigger; direct SQL superuser always possible |
| Input/body limits | API router body limit 256 KiB, provider callback body max 64 KiB, request timeout 10s, bounded JSON validation; `ApiConfig` validates URLs/origins/tokens | SQLx parameterized queries throughout |
| Rate limiting | Optional per-process fixed-window middleware (`API_RATE_LIMIT_PER_MINUTE`) plus optional PostgreSQL-backed distributed fixed-window limiter (`API_RATE_LIMIT_DISTRIBUTED_PER_MINUTE`) shared by all API instances using `rate_limit_windows` table, keyed by hashed auth token or forwarded IP, returns `429 RATE_LIMITED` with `Retry-After: 60`; database failure falls back to local limiter when configured | DB limiter adds one upsert per request when enabled; edge limiter still recommended for production |
| CSV export injection | Cells beginning with `=`, `+`, `-`, `@`, tab/CR are prefixed with `'` and quoted; `escape_csv_cell` unit/integration coverage; tenant scoping | Formula-safe for common spreadsheet consumers |
| Logging/secrets | Structured tracing logs IDs/outcomes/durations, never Authorization/Cookie/provider secrets; request spans include method/route/request ID; telemetry docs | Avoid enabling debug SQLx bindings in production; dotenvy `.env` is gitignored |
| Payment correctness | Idempotency keys, order uniqueness, active attempt uniqueness, capture uniqueness, lease fencing, unknown outcome blocks retry; multi-instance test and fault matrix | See `benchmarks/FAULT_MATRIX.md` for remaining release gaps |

## Verified security scenarios

- Rust integration: invalid/missing/revoked API keys, insufficient scopes, viewer mutation denial, cross-merchant reads/writes 404, CSRF origin denial, invalid HMAC/timestamp/body, duplicate/conflicting provider inbox events, concurrent idempotency and refund/payout reservations, ledger immutability, CSV escaping, operator auth and audit append-only.
- Playwright UI: viewer read-only screens, owner CSRF forms, one-time secret dialogs, operator token not present in `localStorage`/`sessionStorage`/`document.cookie`, webhook allowlist error, accessibility axe scans.
- Manual local fault checks: provider `DECLINE`, `LOST_RESPONSE`, `OUTAGE` recovery/replay; callback/manual operator flows.

## Open production caveats

- This is a sandbox; do not use real card data, bank credentials, or production secrets.
- API rate limiting is optional; distributed mode uses PostgreSQL while local in-memory mode remains per-process. Production should still use an edge limiter.
- Operator tokens are env-managed per-user credentials (`OPERATOR_TOKENS`) with admin/viewer roles; production would add SSO/approval policy and token lifecycle management.
- Webhook allowlist is exact-origin; production SSRF protection requires DNS rebinding defense and egress network policy.
- TLS termination/reverse proxy certificates are deployment concerns outside local V1.
