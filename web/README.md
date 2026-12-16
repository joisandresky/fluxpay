# FluxPay Web

SvelteKit + TypeScript dashboard for the FluxPay sandbox. UI components come from shadcn-svelte (source installed under `src/lib/components/ui`), styled with the Hallmark custom theme **Fresh Neobrutalism** (mint paper, forest ink, electric mint primary, clementine accent, hard ink borders and offset shadows).

## Run locally

```sh
cd web
npm install
npm run dev -- --host 127.0.0.1 --port 5173
```

Default local URLs:

- Web: `http://localhost:5173`
- Rust API: `http://127.0.0.1:8080` (default `API_BASE_URL`)
- Mock PSP: `http://127.0.0.1:8081` and `http://127.0.0.1:8082`

Set `CORS_ALLOWED_ORIGINS=http://localhost:5173,http://127.0.0.1:5173` on the Rust API so forwarded browser `Origin` headers pass CSRF checks for session mutations. The web server proxies `/api/v1/*` to `API_BASE_URL` same-origin, forwards cookies/Origin/Idempotency-Key, and rewrites the session cookie `Path` to `/` so SvelteKit server loads can guard authenticated routes. `/checkout/[token]` proxies the canonical Axum hosted checkout page.

Environment variables are declared in `src/env.ts` and read from the process at runtime:

| Variable | Default | Purpose |
|---|---|---|
| `API_BASE_URL` | `http://127.0.0.1:8080` | Rust API target for the server proxy |
| `WEB_SESSION_SECRET` | local sandbox fallback | Encrypts the HttpOnly operator session cookie with AES-256-GCM |
| `APP_ENV` | `local` | `production` enables Secure cookies |

## Routes

- Auth/onboarding: `/login`, `/register`, `/onboarding`
- Merchant: `/dashboard`, `/payments`, `/payments/[id]`, `/refunds`, `/balances`, `/ledger`, `/settlements`, `/payouts`
- Settings: `/settings/api-keys`, `/settings/webhooks`, `/settings/team`, `/settings/routing`
- Operator console: `/ops/login`, `/ops/providers`, `/ops/jobs`, `/ops/reconciliation`, `/ops/audit`
- Checkout proxy: `/checkout/[token]`

Merchant routes require the API session cookie and an active merchant membership (`fp_merchant` cookie, validated server-side on every API request). Owner membership is required for refunds, payouts, API keys, webhooks and team mutations; viewers are read-only. Operator routes require the separate operator token, validated server-side against `GET /api/v1/ops/providers`, then stored only in an encrypted HttpOnly cookie. Operator API calls go through `/ops-api/*` which injects the bearer token server-side; the token never enters client storage or JavaScript bundles.

Payment intent creation remains an API-key/sample-merchant integration responsibility; the dashboard displays payments, refunds, balances, ledger, settlements, payouts, settings and analytics. Dashboard payment creation is deferred post-M09.

## Scripts

```sh
npm run check       # svelte-check + sync
npm run build       # production build (adapter-node)
npm run test:unit -- --run
npm run test:e2e    # installs browsers if needed, runs Playwright
npm run dev         # Vite dev server
npm run preview     # preview production build
```

Playwright E2E starts a deterministic mock API fixture (`tests/mock-api.mjs`) on `127.0.0.1:18080` and the built web preview on `127.0.0.1:4173` with `API_BASE_URL` and `WEB_SESSION_SECRET` from `playwright.config.ts`. Tests cover owner journey (checkout-captured payment, refund, balances, ledger/export, settlement, payout), settings/webhooks/team/viewer read-only enforcement, operator console and token isolation, responsive mobile shell, and axe accessibility scans on primary pages.
