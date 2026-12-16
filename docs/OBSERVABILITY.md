# FluxPay observability

## Metrics endpoints

- API: `GET http://127.0.0.1:8080/metrics` (Prometheus text exposition)
- Worker: `GET http://127.0.0.1:9091/metrics` when `WORKER_METRICS_PORT=9091` (set `WORKER_METRICS_PORT=0` to disable; each worker instance needs a unique port, e.g. 9091/9092)

All labels are bounded: route templates, HTTP method/status, provider id, operation kind, outcome, queue name/state, posting kind. Merchant IDs, payment IDs and API keys are never metric labels.

## Metric families

| Metric | Labels | Meaning |
|---|---|---|
| `fluxpay_http_requests_total` | method, route, status | API requests by matched route template and status |
| `fluxpay_http_request_duration_seconds` | method, route | API request latency histogram |
| `fluxpay_provider_requests_total` | provider, kind, outcome | PSP calls by provider, operation type and outcome (`success`, `pending`, `declined`, transport/invalid errors) |
| `fluxpay_provider_request_duration_seconds` | provider, kind | PSP call latency histogram |
| `fluxpay_jobs_claimed_total` | queue (`provider`/`durable`) | Leased jobs |
| `fluxpay_jobs_finished_total` | queue, outcome (`done`/`retry`/`dead`) | Finished jobs |
| `fluxpay_queue_depth` | queue, state | Current queue rows per state |
| `fluxpay_queue_oldest_age_seconds` | queue | Age of the oldest due job |
| `fluxpay_inbox_apply_lag_seconds` | — | Provider inbox received-to-apply lag histogram |
| `fluxpay_webhook_delivery_lag_seconds` | — | Merchant event creation-to-delivery lag histogram for successful deliveries |
| `fluxpay_reconciliation_unresolved_operations` | status (`PENDING`/`UNKNOWN`) | Unresolved provider operations |
| `fluxpay_reconciliation_unresolved_age_seconds` | status | Age of oldest unresolved provider operation |
| `fluxpay_journal_failures_total` | posting_kind | Failed/rejected ledger posting attempts |

## Correlation

- API responses include `X-Request-Id`; the structured HTTP span includes method, route template and request ID.
- Worker logs include `operation_id`, `provider_id`, `kind`, `inquiry`, `outcome` and `duration_ms` for provider calls; durable job logs include `job_id`, `kind`, `logical_id`, `attempts`, `fenced` and `duration_ms`.
- Durable correlation keys remain the operation ID (provider calls) and event/job logical ID (outbox/inbox/webhooks); no request header values are logged.

## Prometheus and Grafana

`deploy/prometheus/prometheus.yml` scrapes API (`8080`, multi-instance `8180`/`8181`) and workers (`9091`/`9092`) via `host.docker.internal`. `deploy/grafana/fluxpay-dashboard.json` ships panels for request rate, p95 latency, queue depth/oldest age, provider outcomes, unresolved reconciliation and journal failures.

With `make dev-all` the API metrics are at `http://127.0.0.1:8080/metrics` and the worker at `http://127.0.0.1:9091/metrics`. For Prometheus locally:

```sh
docker compose --profile observability up -d prometheus
# Prometheus UI: http://127.0.0.1:9090
```

Import `deploy/grafana/fluxpay-dashboard.json` into Grafana with a Prometheus datasource named/UID `prometheus` (or use the optional compose `grafana` service).


## OpenTelemetry trace export (Priority 3)

Set `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` (full endpoint) or `OTEL_EXPORTER_OTLP_ENDPOINT` (base URL; `/v1/traces` is appended) to enable the optional OTLP/HTTP JSON exporter. With no endpoint configured, export is disabled and only Prometheus metrics/structured logs are emitted. `OTEL_SERVICE_NAME` overrides the service name (`fluxpay-api` for API, `fluxpay-worker` for the worker).

- HTTP requests create/continue a W3C `traceparent` (`00-<trace_id>-<span_id>-01`) if supplied by a caller; the response returns `traceparent` and `X-Request-Id`. Structured HTTP logs include `trace_id`, and one server span (`METHOD route`) is exported with method/route/status attributes.
- Durable jobs (`APPLY_INBOX_EVENT`, `OUTBOX_FANOUT`, `WEBHOOK_DELIVERY`) export a `durable <kind>` span with job kind/logical ID/outcome and duration.
- Exporter network failures are best-effort and never block request/job processing (2 s timeout, fire-and-forget).
- Compose forwards `OTEL_EXPORTER_OTLP_ENDPOINT` to API/worker and maps `host.docker.internal` so a host collector can receive spans.
