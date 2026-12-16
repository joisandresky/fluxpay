# Sample merchant integration

This directory contains a minimal signed-webhook consumer used by the FluxPay sandbox demo.

## Run the webhook consumer

The consumer uses only the Python 3 standard library. Start it on a loopback port and add that origin to both `WEBHOOK_ALLOWED_ORIGINS` for FluxPay and the webhook endpoint configuration:

```sh
export FLUXPAY_WEBHOOK_SECRET='whsec_from_endpoint_creation_or_rotation'
export PORT=9090
python3 examples/merchant/webhook_consumer.py
```

Then create a webhook endpoint through the merchant API:

```sh
curl -X POST http://127.0.0.1:8080/api/v1/webhook-endpoints \
  -H "Authorization: Bearer ${FLUXPAY_API_KEY}" \
  -H 'Content-Type: application/json' \
  -d '{"url":"http://127.0.0.1:9090/webhook","event_types":["payment.succeeded","refund.succeeded"]}'
```

The response includes the signing secret once. Store it in `FLUXPAY_WEBHOOK_SECRET` and restart the consumer.

The consumer:

- verifies `FluxPay-Signature: v1=<hex HMAC-SHA256(secret, timestamp + "." + raw_body)>` with a constant-time comparison;
- rejects timestamps outside the 300 second tolerance;
- checks that `FluxPay-Event-Id` matches the body event ID;
- records each event ID in SQLite with a primary key before acknowledging with `2xx`, so retries and manual replays are deduplicated.

All data is fake and local. No real card, bank, or production provider credentials are used.
