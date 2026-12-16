#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
STATE_DIR="${FLUXPAY_DEV_STATE:-/tmp/fluxpay-local}"
LOG_DIR="$STATE_DIR/logs"
mkdir -p "$LOG_DIR"

cd "$ROOT"
if [ -f .env ]; then
  set -a
  # shellcheck disable=SC1091
  source .env
  set +a
fi

: "${DATABASE_URL:=postgres://postgres:@localhost:5432/fluxpay}"
: "${IDEMPOTENCY_ENCRYPTION_KEY:=MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=}"
: "${APP_ENV:=local}"
: "${LOG_FORMAT:=pretty}"

API_PORT=8080
WEB_PORT=5173
PSP_A_PORT=8081
PSP_B_PORT=8082
WEBHOOK_PORT=9090

# Deterministic local sandbox tokens (safe to print; not production secrets).
export OPERATOR_TOKEN="${OPERATOR_TOKEN:-fluxpay-local-operator-token-0123456789abcdef}"
export PSP_A_SERVICE_TOKEN="${PSP_A_SERVICE_TOKEN:-psp-a-service-token-local-0123456789abcdef}"
export PSP_A_OPERATOR_TOKEN="${PSP_A_OPERATOR_TOKEN:-psp-a-operator-token-local-0123456789abcdef}"
export PSP_A_WEBHOOK_SECRET="${PSP_A_WEBHOOK_SECRET:-psp-a-webhook-secret-local-0123456789abcdef}"
export PSP_B_SERVICE_TOKEN="${PSP_B_SERVICE_TOKEN:-psp-b-service-token-local-0123456789abcdef}"
export PSP_B_OPERATOR_TOKEN="${PSP_B_OPERATOR_TOKEN:-psp-b-operator-token-local-0123456789abcdef}"
export PSP_B_WEBHOOK_SECRET="${PSP_B_WEBHOOK_SECRET:-psp-b-webhook-secret-local-0123456789abcdef}"

# Derive local PSP databases on the same host as DATABASE_URL.
ADMIN_URL=$(python3 - <<'PY' "$DATABASE_URL"
import sys, urllib.parse
url = urllib.parse.urlsplit(sys.argv[1])
base = url._replace(path='/postgres', query='', fragment='').geturl()
print(base)
PY
)
PSP_A_DB_URL_DERIVED=$(python3 - <<'PY' "$DATABASE_URL"
import sys, urllib.parse
url = urllib.parse.urlsplit(sys.argv[1])
print(url._replace(path='/fluxpay_psp', query='', fragment='').geturl())
PY
)
PSP_B_DB_URL_DERIVED=$(python3 - <<'PY' "$DATABASE_URL"
import sys, urllib.parse
url = urllib.parse.urlsplit(sys.argv[1])
print(url._replace(path='/fluxpay_psp_b', query='', fragment='').geturl())
PY
)

PSP_A_DB_URL="${PSP_DATABASE_URL:-$PSP_A_DB_URL_DERIVED}"
PSP_B_DB_URL="${PSP_B_DATABASE_URL:-$PSP_B_DB_URL_DERIVED}"

echo "[fluxpay] Checking PostgreSQL at ${ADMIN_URL}..."
if ! psql "$ADMIN_URL" -tAc 'SELECT 1' >/dev/null 2>&1; then
  echo "PostgreSQL is not reachable at $ADMIN_URL. Start your host PostgreSQL or update DATABASE_URL in .env." >&2
  exit 1
fi
for db in fluxpay_psp fluxpay_psp_b; do
  if ! psql "$ADMIN_URL" -tAc "SELECT 1 FROM pg_database WHERE datname='$db'" | grep -q 1; then
    echo "[fluxpay] Creating database $db..."
    psql "$ADMIN_URL" -c "CREATE DATABASE $db" >/dev/null
  fi
done

for port in "$API_PORT" "$WEB_PORT" "$PSP_A_PORT" "$PSP_B_PORT" "$WEBHOOK_PORT"; do
  if lsof -iTCP:"$port" -sTCP:LISTEN -t >/dev/null 2>&1; then
    echo "Port $port is already in use. Stop the process on that port first." >&2
    exit 1
  fi
done

echo "[fluxpay] Applying FluxPay database migrations..."
sqlx migrate run --source "$ROOT/migrations" --database-url "$DATABASE_URL" >/dev/null

echo "[fluxpay] Building API, worker and mock PSP binaries..."
cargo build --locked --quiet -p fluxpay-api --bins
cargo build --locked --quiet -p fluxpay-mock-psp

if [ ! -d "$ROOT/web/node_modules" ]; then
  echo "[fluxpay] Installing web dependencies..."
  (cd "$ROOT/web" && npm install)
fi

export APP_ENV APP_PORT="$API_PORT" LOG_FORMAT DATABASE_URL IDEMPOTENCY_ENCRYPTION_KEY
export CHECKOUT_BASE_URL="http://localhost:$WEB_PORT"
export CORS_ALLOWED_ORIGINS="http://localhost:$WEB_PORT,http://127.0.0.1:$WEB_PORT"
export WEBHOOK_ALLOWED_ORIGINS="http://127.0.0.1:$WEBHOOK_PORT,http://localhost:$WEBHOOK_PORT"
export PAYMENT_FEE_BPS="${PAYMENT_FEE_BPS:-200}"
export PSP_SERVICE_TOKEN="$PSP_A_SERVICE_TOKEN"
export PSP_B_SERVICE_TOKEN="$PSP_B_SERVICE_TOKEN"
export PSP_A_WEBHOOK_SECRET PSP_B_WEBHOOK_SECRET PSP_A_OPERATOR_TOKEN PSP_B_OPERATOR_TOKEN
export PSP_ROUTING_JSON=$(cat <<JSON
{"version":1,"providers":[
 {"id":"psp-a","base_url":"http://127.0.0.1:$PSP_A_PORT","enabled":true,"priority":10,
  "capabilities":[{"method":"CARD_TEST","capture_mode":"AUTOMATIC"},{"method":"CARD_TEST","capture_mode":"MANUAL"},{"method":"VA_TEST","capture_mode":"AUTOMATIC"},{"method":"QR_TEST","capture_mode":"AUTOMATIC"}],
  "token_env":"PSP_SERVICE_TOKEN","webhook_secret_env":"PSP_A_WEBHOOK_SECRET","operator_token_env":"PSP_A_OPERATOR_TOKEN"},
 {"id":"psp-b","base_url":"http://127.0.0.1:$PSP_B_PORT","enabled":true,"priority":20,
  "capabilities":[{"method":"CARD_TEST","capture_mode":"AUTOMATIC"},{"method":"CARD_TEST","capture_mode":"MANUAL"},{"method":"VA_TEST","capture_mode":"AUTOMATIC"},{"method":"QR_TEST","capture_mode":"AUTOMATIC"}],
  "token_env":"PSP_B_SERVICE_TOKEN","webhook_secret_env":"PSP_B_WEBHOOK_SECRET","operator_token_env":"PSP_B_OPERATOR_TOKEN"}]}
JSON
)

PIDS=()
cleanup() {
  trap - INT TERM EXIT
  echo
  echo "[fluxpay] Stopping local sandbox processes..."
  for pid in "${PIDS[@]:-}"; do
    if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
      kill "$pid" 2>/dev/null || true
    fi
  done
  wait 2>/dev/null || true
}
trap cleanup INT TERM EXIT

start_proc() {
  local name="$1"; shift
  echo "[fluxpay] Starting $name (logs: $LOG_DIR/$name.log)"
  "$@" > "$LOG_DIR/$name.log" 2>&1 &
  PIDS+=("$!")
}

wait_http() {
  local name="$1" url="$2" expected="${3:-200}"
  for _ in $(seq 1 80); do
    local code
    code=$(curl -s -o /dev/null -w '%{http_code}' "$url" || true)
    if [ "$code" = "$expected" ] || { [ "$expected" = "2xx" ] && [ "${code:0:1}" = "2" ]; }; then
      echo "[fluxpay] $name is ready"
      return 0
    fi
    sleep 0.25
  done
  echo "[fluxpay] $name did not become ready at $url (last HTTP $code). See $LOG_DIR." >&2
  return 1
}

# Mock PSP A
start_proc psp-a env \
  PSP_PORT="$PSP_A_PORT" PSP_DATABASE_URL="$PSP_A_DB_URL" PSP_SERVICE_TOKEN="$PSP_A_SERVICE_TOKEN" \
  PSP_OPERATOR_TOKEN="$PSP_A_OPERATOR_TOKEN" PSP_PROVIDER_ID="psp-a" \
  PSP_CALLBACK_URL="http://127.0.0.1:$API_PORT/api/v1/provider-webhooks/psp-a" \
  PSP_CALLBACK_SECRET="$PSP_A_WEBHOOK_SECRET" \
  "$ROOT/target/debug/fluxpay-mock-psp"

# Mock PSP B
start_proc psp-b env \
  PSP_PORT="$PSP_B_PORT" PSP_DATABASE_URL="$PSP_B_DB_URL" PSP_SERVICE_TOKEN="$PSP_B_SERVICE_TOKEN" \
  PSP_OPERATOR_TOKEN="$PSP_B_OPERATOR_TOKEN" PSP_PROVIDER_ID="psp-b" \
  PSP_CALLBACK_URL="http://127.0.0.1:$API_PORT/api/v1/provider-webhooks/psp-b" \
  PSP_CALLBACK_SECRET="$PSP_B_WEBHOOK_SECRET" \
  "$ROOT/target/debug/fluxpay-mock-psp"

# FluxPay API
start_proc api "$ROOT/target/debug/fluxpay-api"
wait_http api "http://127.0.0.1:$API_PORT/health" 200

# Seed demo accounts, merchant, API key, webhook endpoint and a demo payment
echo "[fluxpay] Seeding local demo accounts and credentials..."
OPERATOR_TOKEN="$OPERATOR_TOKEN" OUT_DIR="$STATE_DIR" API_BASE="http://127.0.0.1:$API_PORT" \
  node "$ROOT/scripts/seed-demo.mjs" > "$STATE_DIR/seed.log"
cat "$STATE_DIR/seed.log"

WEBHOOK_SECRET=$(cat "$STATE_DIR/webhook_secret.txt")
# Sample merchant webhook consumer
start_proc webhook-consumer env \
  FLUXPAY_WEBHOOK_SECRET="$WEBHOOK_SECRET" PORT="$WEBHOOK_PORT" WEBHOOK_DB="$STATE_DIR/webhook_events.sqlite3" \
  python3 "$ROOT/examples/merchant/webhook_consumer.py"
wait_http webhook-consumer "http://127.0.0.1:$WEBHOOK_PORT/" 501

# Durable worker (provider operations + outbox + webhook delivery + reconciliation + settlements)
start_proc worker env \
  WORKER_METRICS_PORT="${WORKER_METRICS_PORT:-9091}" WORKER_CONCURRENCY="${WORKER_CONCURRENCY:-4}" WORKER_DURABLE_BATCH="${WORKER_DURABLE_BATCH:-50}" \
  "$ROOT/target/debug/provider-worker" run

# SvelteKit web dashboard
start_proc web bash -c "cd '$ROOT/web' && exec env API_BASE_URL='http://127.0.0.1:$API_PORT' WEB_SESSION_SECRET='fluxpay-local-web-session-secret-0123456789' APP_ENV='$APP_ENV' node node_modules/vite/bin/vite.js dev --host 0.0.0.0 --port '$WEB_PORT' --strictPort"
wait_http web "http://127.0.0.1:$WEB_PORT/login" 200

echo
echo "================================================================"
echo " FluxPay local sandbox is running"
echo "================================================================"
echo " Web dashboard : http://localhost:$WEB_PORT/login"
echo " Operator UI   : http://localhost:$WEB_PORT/ops/login"
echo " API           : http://127.0.0.1:$API_PORT"
echo " Mock PSP A/B  : http://127.0.0.1:$PSP_A_PORT / http://127.0.0.1:$PSP_B_PORT"
echo " Webhook sink  : http://127.0.0.1:$WEBHOOK_PORT/webhook"
echo " Metrics       : http://127.0.0.1:$API_PORT/metrics · http://127.0.0.1:${WORKER_METRICS_PORT:-9091}/metrics"
echo
cat "$STATE_DIR/credentials.env"
echo
echo "Credentials saved at: $STATE_DIR/credentials.env"
echo "Logs at            : $LOG_DIR"
echo "Demo checkout URL  : $(grep '^DEMO_CHECKOUT_URL=' "$STATE_DIR/credentials.env" | cut -d= -f2-)"
echo
echo "Original checkout flow: open the demo checkout URL, choose Test card, then the worker confirms capture."
echo "Press Ctrl+C to stop all processes."
wait
