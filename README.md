# FluxPay

FluxPay is a self-hosted payment orchestration sandbox built with Rust and PostgreSQL. The API currently supports account registration. Payment flows are still in development.

## Run locally

Install Rust, PostgreSQL, and the SQLx CLI. Create an empty local PostgreSQL database named `fluxpay` and set its connection URL in `.env` at the repository root.

```dotenv
DATABASE_URL=postgres://fluxpay:local_password@127.0.0.1:5432/fluxpay
```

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

Run the API tests against the migrated local schema with `cargo test --locked -p fluxpay-api`.
