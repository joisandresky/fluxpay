# FluxPay sandbox demo

This walkthrough covers the complete sandbox journey from merchant onboarding to payout, webhooks, fault recovery and the operator console. All money and provider responses are simulated.

## 1. Start the local stack

Fastest (host binaries + host PostgreSQL):

```sh
make dev-all
```

This runs migrations, mock PSP A/B, API, worker, sample webhook consumer, seed accounts/merchant/API key/webhook endpoint/demo payment, and the SvelteKit dashboard. Credentials are printed and saved at `/tmp/fluxpay-local/credentials.env`. Press `Ctrl+C` to stop.

Container stack (fresh clone):

```sh
docker compose up -d --build
# Web: http://localhost:5173/login
# API proxy: http://localhost:8088
```

In the container stack the seed job creates the same local accounts, merchant, API key, webhook endpoint and demo checkout link; inspect the seed logs with `docker compose logs seed`.

## 2. Merchant dashboard journey

1. Open `http://localhost:5173/login`, sign in as `owner@fluxpay.test` / `fluxpay-demo-password`.
2. The dashboard shows analytics (7/30/90/custom range), recent payments, and the active merchant selector (`Demo Shop · owner`).
3. Open the seeded demo checkout URL from the startup output or credentials file; choose **Test card**. The worker charges mock PSP A and captures the payment.
4. In **Payments**, open the payment detail: attempts, timeline, refund totals and settlement summary are shown. As owner, request a refund (partial or remaining refundable amount); `202` is shown as pending and polling updates until the worker confirms.
5. **Balances** shows pending, available, refund-reserved and payout-reserved buckets derived from the immutable ledger; **Ledger** shows postings and exports a formula-safe CSV.
6. **Settlements** appears automatically after the worker reconciles the verified provider report (fee snapshot at intent creation, net = eligible − fee).
7. In **Payouts**, request an amount up to the available balance; insufficient amounts show inline validation, pending payouts keep reservations and update by polling.
8. **Settings** covers API key lifecycle with one-time token reveal, team viewers, webhook endpoint creation/secret rotation/delivery history/replay and read-only routing.
9. Invite the seeded viewer (`viewer@fluxpay.test` / `fluxpay-demo-password`) and sign in as them: financial pages are read-only and owner-only settings return an explicit permission error.

## 3. Sample merchant API journey

Run the sample merchant client against a running stack:

```sh
source /tmp/fluxpay-local/credentials.env
API_BASE=http://127.0.0.1:8080 API_KEY="$API_KEY" node examples/merchant/shop.mjs
```

It creates a 150,000 IDR intent, confirms hosted checkout with `CARD_TEST`, waits for capture, refunds 50,000, waits for automatic settlement, pays out the available balance and prints final balance buckets. The API contract is in [`openapi.yaml`](openapi.yaml); signed webhook verification and SQLite dedup are demonstrated by `examples/merchant/webhook_consumer.py`.

## 4. Provider faults and recovery

Use the operator console (`http://localhost:5173/ops/login`, token from startup output / `OPERATOR_TOKEN`) or `POST /api/v1/ops/providers/psp-a/faults` before checkout confirmation:

```sh
curl -X POST http://127.0.0.1:8080/api/v1/ops/providers/psp-a/faults \
  -H "Authorization: Bearer $OPERATOR_TOKEN" -H 'Content-Type: application/json' \
  -d '{"scenario":"DECLINE","count":1}'
```

- `DECLINE`: payment returns to `REQUIRES_PAYMENT`, last attempt `DECLINED`, no capture/journal.
- `LOST_RESPONSE`: mock PSP commits the charge then drops the response; worker inquiry at the same operation ID recovers `SUCCEEDED` exactly once (job attempts=2, one PSP operation, one capture journal).
- `OUTAGE`: request fails before provider effect; payment stays `PROCESSING/UNKNOWN`, worker only inquires by stable ID. Use **Ops → Jobs → Provider jobs → Replay** on the operation to re-send the same operation ID safely after the fault is consumed.
- `MISSING_CALLBACK`: callback suppressed while HTTP response still applies; payment succeeds.
- `DUPLICATE_CALLBACK`: callback sent twice; unique inbox event ID dedupes and only one capture posts.

Webhook receiver retry/dead/replay evidence is visible under **Settings → Webhooks → Deliveries**; operator jobs, reconciliation evidence/recheck/resolve and append-only audit are under `/ops/providers`, `/ops/jobs`, `/ops/reconciliation`, `/ops/audit`.

## 5. Verification and evidence

- Rust integration tests: `DATABASE_URL=... cargo test --workspace` (real PostgreSQL test databases).
- Web checks: `cd web && npm run check && npm run test:unit -- --run && npm run test:e2e`.
- Performance baseline and invariants: `benchmarks/RESULTS.md`, `benchmarks/PROFILING.md`, `benchmarks/verify_invariants.sql`.
- Fault/crash coverage matrix: `benchmarks/FAULT_MATRIX.md`.
- Backup/restore procedure: `docs/BACKUP.md`; release readiness audit: `docs/REQUIREMENTS_AUDIT.md`.


## Screenshots

Captured from the deterministic Playwright fixture (`web/tests/screenshots.spec.ts`, `docs/screenshots/`). Refresh with `cd web && npx playwright test tests/screenshots.spec.ts`.

| Screen | Preview |
|---|---|
| Dashboard | ![Dashboard](screenshots/01-dashboard.png) |
| Payments | ![Payments](screenshots/02-payments.png) |
| Payment detail | ![Payment detail](screenshots/03-payment-detail.png) |
| Balances | ![Balances](screenshots/04-balances.png) |
| Webhooks settings | ![Webhooks](screenshots/05-webhooks.png) |
| Operator console login | ![Operator console](screenshots/06-ops-login.png) |


## Manual card authorization, capture and cancel (API)

With the Compose stack running and `.fluxpay-compose/credentials.env` sourced:

```sh
API=http://127.0.0.1:8088
# Create a MANUAL intent, confirm CARD_TEST in hosted checkout via API, wait for AUTHORIZED, then:
curl -X POST "$API/api/v1/payments/$PAYMENT_ID/capture" -H "Authorization: Bearer $API_KEY"
# or cancel an authorized intent:
curl -X POST "$API/api/v1/payments/$PAYMENT_ID/cancel" -H "Authorization: Bearer $API_KEY"
```

Both return `202` with an `operation_id` when a provider action is required; poll `GET /api/v1/payments/{id}` for provider-confirmed `SUCCEEDED` / `CANCELED`. Canceling an unpaid `REQUIRES_PAYMENT` intent returns `200` immediately.

## Real-stack browser smoke

```sh
# Compose stack running
cd web && npx playwright test -c playwright.real.config.ts
```

This runs the seeded owner/viewer/operator smoke against `http://localhost:5173` (no mock fixture).

## Create a payment from the dashboard (post-M11 enhancement)

1. Sign in as the seeded owner (`owner@fluxpay.test`) and open **Payments**.
2. Click **New payment**, enter a unique order reference and amount (IDR), choose **Automatic** or **Manual** capture, and optionally add a description.
3. The dialog validates fields inline, submits with a stable `Idempotency-Key`, and shows the server-returned 201 result with a copyable checkout URL and **Open checkout** link (no optimistic success).
4. Reopen the list to see the new intent; **View payment** opens the timeline/detail. Viewers see a read-only notice and no create button; the API also rejects viewer writes with `403 OWNER_MEMBERSHIP_REQUIRED`.


## Priority 2 product enhancements

- **Routing management**: as owner open **Settings → Routing**, change provider priority/enabled overrides, save (`PUT /api/v1/routing` with version), and confirm the version increment/audit; viewers remain read-only.
- **Manual capture/cancel**: create a `MANUAL` payment from the dashboard, confirm `CARD_TEST` at hosted checkout until `AUTHORIZED`, then use **Capture authorization** or **Cancel authorization** on payment detail (confirmation dialogs, `202` pending polling, no optimistic success).
- **Webhook test event**: under **Settings → Webhooks → Endpoints**, click **Send test** on an enabled endpoint; a signed `webhook.test` delivery is queued and visible under Deliveries with attempts/status.
- **CSV exports**: Payments, Refunds, Settlements and Payouts pages expose **Export CSV**; endpoints are formula-safe and tenant-scoped.
- **CLI / Node consumer**: see `examples/merchant/README.md` for `fluxpay-cli.mjs` and `webhook_consumer.mjs`.
