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
