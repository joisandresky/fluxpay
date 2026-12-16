# syntax=docker/dockerfile:1

FROM rust:1.98.1-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY apps ./apps
COPY migrations ./migrations
COPY .sqlx ./.sqlx
ENV SQLX_OFFLINE=true
RUN cargo build --locked --release -p fluxpay-api --bins \
    && cargo build --locked --release -p fluxpay-mock-psp

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=builder /app/target/release/fluxpay-api /usr/local/bin/fluxpay-api
COPY --from=builder /app/target/release/provider-worker /usr/local/bin/provider-worker
COPY --from=builder /app/target/release/fluxpay-mock-psp /usr/local/bin/fluxpay-mock-psp
COPY migrations ./migrations
ENV APP_ENV=local APP_HOST=0.0.0.0 APP_PORT=8080 LOG_FORMAT=json
EXPOSE 8080 9091
CMD ["/usr/local/bin/fluxpay-api"]
