# FluxPay

FluxPay is a self-hosted payment orchestration sandbox built with Rust and PostgreSQL. The API supports account registration, sessions, merchant memberships, and scoped API keys. Payment flows are still in development.

## Run locally

Install Rust, Docker Compose, and the SQLx CLI. From the repository root, start PostgreSQL:

```sh
docker compose up -d --wait postgres
```

If you don't already have an `.env`, copy the example:

```sh
cp .env.example .env
```

Generate a key with `openssl rand -base64 32` and set `IDEMPOTENCY_ENCRYPTION_KEY` in `.env`. Keep the same key across restarts so payment retries can replay the original checkout link.

Apply the migrations before building. SQLx checks queries against the database at compile time.

```sh
sqlx migrate run
cargo run --locked -p fluxpay-api
```

The API listens on `127.0.0.1:8080` by default. Set `APP_PORT` to use another port or `CORS_ALLOWED_ORIGINS` to allow browser requests from specific origins, separated by commas.

```sh
curl http://127.0.0.1:8080/health

curl -X POST http://127.0.0.1:8080/api/v1/auth/register \
  -H 'Content-Type: application/json' \
  -d '{"email":"owner@example.test","password":"local-test-password"}'
```

Registration returns `201 Created` with the account ID, email, and creation timestamp. Registering the same email again returns `409 Conflict`.

Run the API tests with `cargo test --locked -p fluxpay-api`. The API key integration test creates a temporary PostgreSQL database, so use the local Compose credentials or a local role with `CREATEDB`.

`docker compose down` stops PostgreSQL and keeps the data volume.

## Run the mock PSP

The simulator uses its own PostgreSQL instance and accepts test charges on loopback.
Copy the `PSP_*` settings from `.env.example` into `.env` and set
`PSP_SERVICE_TOKEN` with the output of `openssl rand -hex 32`.

```sh
docker compose up -d --wait psp-postgres
cargo run --locked -p fluxpay-mock-psp
```

The simulator migrates `PSP_DATABASE_URL` at startup. Export the same
`PSP_SERVICE_TOKEN` in your request shell.

```sh
curl -X POST http://127.0.0.1:8081/operations \
  -H "Authorization: Bearer ${PSP_SERVICE_TOKEN}" \
  -H 'Content-Type: application/json' \
  -d '{"operation_id":"order-123-charge","type":"CHARGE","merchant_ref":"shop-a","amount":150000,"currency":"IDR","method":"CARD_TEST"}'

curl http://127.0.0.1:8081/operations/order-123-charge \
  -H "Authorization: Bearer ${PSP_SERVICE_TOKEN}"
```

The first valid charge returns `201` with `SUCCEEDED`, a provider reference,
and version `1`. The same request returns `200` with the original result.
Reusing the ID with a different valid payload returns `409`. Lookup of an
unknown ID returns `404`, which means the operation is absent at lookup time.

Run simulator tests with `cargo test --locked -p fluxpay-mock-psp` using
`DATABASE_URL` pointed at a local PostgreSQL role with `CREATEDB`.

### Run a second PSP

Start the second database with `docker compose up -d --wait psp-postgres-b`.
In a second terminal, load or export the `PSP_B_*` settings from `.env`
and generate a separate token for PSP B. Run the same binary with those settings:

```sh
PSP_PORT="$PSP_B_PORT" \
PSP_DATABASE_URL="$PSP_B_DATABASE_URL" \
PSP_SERVICE_TOKEN="$PSP_B_SERVICE_TOKEN" \
cargo run --locked -p fluxpay-mock-psp
```

Each provider has its own database, port, and service token. For local routing,
copy the `PSP_ROUTING_JSON` example into `.env` and uncomment it. Startup
validates each enabled provider's HTTP(S) origin, capability list, and token
reference. For a matching method and capture mode, the lowest numeric priority
wins and ties are resolved by provider ID. Increment the configuration version
when editing routing rules. FluxPay records the matching rule when it enqueues
a provider operation.

### Run the provider worker

With the mock PSP running and `PSP_ROUTING_JSON` configured, apply the FluxPay
migrations and run the worker:

```sh
sqlx migrate run
cargo run --locked -p fluxpay-api --bin provider-worker -- run
```

For local testing, create an automatic payment intent through the existing
payment API, set `MERCHANT_ID` and `INTENT_ID` in your shell, then enqueue the charge:

```sh
cargo run --locked -p fluxpay-api --bin provider-worker -- enqueue "$MERCHANT_ID" "$INTENT_ID"
```

The enqueue command is for trusted sandbox operators. It prints the operation
ID after committing the attempt, selected PSP, and job. If the worker cannot
verify the charge result, its next lease looks up that ID at the original PSP.
An ambiguous lookup, including a `404`, keeps the payment `PROCESSING` and
schedules another lookup with a delay capped at 32 seconds.

For manual capture, create the intent with `capture_mode: MANUAL` and enable
the `CARD_TEST` + `MANUAL` capability on the simulator in `PSP_ROUTING_JSON`.
The same `enqueue` command starts authorization. After the intent reaches
`AUTHORIZED`, use one of these operator commands:

```sh
cargo run --locked -p fluxpay-api --bin provider-worker -- capture "$MERCHANT_ID" "$INTENT_ID"
cargo run --locked -p fluxpay-api --bin provider-worker -- void "$MERCHANT_ID" "$INTENT_ID"
cargo run --locked -p fluxpay-api --bin provider-worker -- expire "$MERCHANT_ID" "$INTENT_ID"
```

Capture uses the full authorized amount. Void requests cancellation and
releases a live authorization. Expiry can be requested after the intent's
deadline. If the provider's result is still unknown, the worker continues
inquiry before completing the closure.
