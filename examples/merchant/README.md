# Sample merchant integration

This directory contains a minimal merchant client and signed-webhook consumer for the FluxPay sandbox.

## Run the full sample journey

Start the local sandbox first (`make dev-all` in the repository root), then run the sample client with the seeded full-scope API key:

```sh
source /tmp/fluxpay-local/credentials.env
API_BASE=http://127.0.0.1:8080 API_KEY="$API_KEY" node examples/merchant/shop.mjs
```

The client creates a payment intent, confirms the hosted checkout with `CARD_TEST`, waits for the worker to capture it, requests a partial refund, waits for automatic settlement from the verified provider report, requests a payout of the available balance, and prints the final balance buckets. It requires Node 18+ (built-in `fetch`) and exits non-zero with an explicit error if the API, worker or mock PSP is not running.

## Run the webhook consumer

The consumer uses only the Python 3 standard library. Start it on a loopback port and add that origin to `WEBHOOK_ALLOWED_ORIGINS` for FluxPay and to the webhook endpoint configuration:

```sh
export FLUXPAY_WEBHOOK_SECRET='whsec_from_endpoint_creation_or_rotation'
export PORT=9090
python3 examples/merchant/webhook_consumer.py
```

The consumer:

- verifies `FluxPay-Signature: v1=<hex HMAC-SHA256(secret, timestamp + "." + raw_body)>` with a constant-time comparison;
- rejects timestamps outside the 300 second tolerance;
- checks that `FluxPay-Event-Id` matches the body event ID;
- records each event ID in SQLite with a primary key before acknowledging `2xx`, so retries and manual replays are deduplicated.

The `make dev-all` launcher creates an endpoint at `http://127.0.0.1:9090/webhook`, writes its one-time secret to `/tmp/fluxpay-local/webhook_secret.txt`, and starts this consumer with the matching secret.

All data is fake and local. No real card, bank, or production provider credentials are used. See `docs/DEMO.md` for the full browser + API walkthrough.


## Node.js webhook consumer and CLI

- `node examples/merchant/webhook_consumer.mjs` listens on `POST /webhook` (default `127.0.0.1:9090`), verifies `FluxPay-Signature` over `timestamp + "." + raw_body` with 300 s tolerance, deduplicates `FluxPay-Event-Id`, and responds `200`. Requires `FLUXPAY_WEBHOOK_SECRET`.
- `node examples/merchant/fluxpay-cli.mjs --help` provides a small dependency-free CLI for `create`, `status`, `confirm`, `refund`, `capture`, `cancel`, and `payout` using `API_BASE` and `API_KEY`. Example: `API_BASE=http://127.0.0.1:8088 API_KEY=... node examples/merchant/fluxpay-cli.mjs create --amount 150000 --order-ref cli-order-1`.
