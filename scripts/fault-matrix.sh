#!/usr/bin/env bash
# Automated crash/recovery/fault-matrix checks against a running Compose stack.
# Usage: docker compose up -d --build && scripts/fault-matrix.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

CREDENTIALS_FILE="${CREDENTIALS_FILE:-.fluxpay-compose/credentials.env}"
if [ ! -f "$CREDENTIALS_FILE" ]; then
  echo "missing $CREDENTIALS_FILE; start the Compose stack (docker compose up -d --build) first" >&2
  exit 1
fi
set -a
# shellcheck disable=SC1090
source "$CREDENTIALS_FILE"
set +a

API="${API_BASE:-http://127.0.0.1:8088}"
API_KEY="${API_KEY:?API_KEY missing from credentials file}"
OPERATOR="${OPERATOR_TOKEN:?OPERATOR_TOKEN missing from credentials file}"
DB_URL="${FAULT_MATRIX_DATABASE_URL:-postgres://fluxpay:local_password@127.0.0.1:5433/fluxpay}"
PSP_DB_URL="${FAULT_MATRIX_PSP_DATABASE_URL:-postgres://fluxpay_psp:local_psp_password@127.0.0.1:5434/fluxpay_psp}"
PSP_B_DB_URL="${FAULT_MATRIX_PSP_B_DATABASE_URL:-postgres://fluxpay_psp_b:local_psp_b_password@127.0.0.1:5435/fluxpay_psp_b}"
MAIN_ADMIN_URL="${DB_URL%/*}/postgres"
PSP_ADMIN_URL="${PSP_DB_URL%/*}/postgres"
PSP_B_ADMIN_URL="${PSP_B_DB_URL%/*}/postgres"
MAIN_RESTORE_DB="fluxpay_restore_check"
PSP_RESTORE_DB="fluxpay_psp_restore_check"
PSP_B_RESTORE_DB="fluxpay_psp_b_restore_check"
BACKUP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/fluxpay-fault-matrix.XXXXXX")"

cleanup() {
  docker compose start worker-1 worker-2 >/dev/null 2>&1 || true
  psql "$MAIN_ADMIN_URL" -q -c "DROP DATABASE IF EXISTS $MAIN_RESTORE_DB;" >/dev/null 2>&1 || true
  psql "$PSP_ADMIN_URL" -q -c "DROP DATABASE IF EXISTS $PSP_RESTORE_DB;" >/dev/null 2>&1 || true
  psql "$PSP_B_ADMIN_URL" -q -c "DROP DATABASE IF EXISTS $PSP_B_RESTORE_DB;" >/dev/null 2>&1 || true
  rm -rf "$BACKUP_DIR"
}
trap cleanup EXIT

fail() { echo "[fault-matrix] FAIL: $*" >&2; exit 1; }
pass() { echo "[fault-matrix] PASS: $*"; }
data_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)["data"][sys.argv[1]])' "$1"; }
paid_field() { python3 -c 'import json,sys; d=json.load(sys.stdin); print(d[sys.argv[1]] if isinstance(d,dict) and sys.argv[1] in d else "")' "$1"; }

wait_ready() {
  local code
  for _ in $(seq 1 60); do
    code="$(curl -s -o /dev/null -w '%{http_code}' "$API/ready" || true)"
    [ "$code" = "200" ] && return 0
    sleep 0.5
  done
  return 1
}

create_payment() {
  local order="$1" mode="${2:-AUTOMATIC}" response
  response="$(curl -fsS -X POST "$API/api/v1/payments" \
    -H "Authorization: Bearer $API_KEY" \
    -H "Idempotency-Key: $order-create" \
    -H 'Content-Type: application/json' \
    -d "{\"order_ref\":\"$order\",\"amount\":150000,\"currency\":\"IDR\",\"capture_mode\":\"$mode\"}")"
  printf '%s' "$response"
}

get_payment_field() {
  curl -fsS "$API/api/v1/payments/$1" -H "Authorization: Bearer $API_KEY" | data_field "$2"
}

get_payment_status() {
  curl -fsS "$API/api/v1/payments/$1" -H "Authorization: Bearer $API_KEY" \
    | python3 -c 'import json,sys; print(json.load(sys.stdin)["data"]["status"])'
}

wait_status() {
  local id="$1" want="$2" timeout="${3:-30}" status=""
  for _ in $(seq 1 $((timeout * 2))); do
    status="$(get_payment_status "$id" || true)"
    [ "$status" = "$want" ] && { printf '%s' "$status"; return 0; }
    sleep 0.5
  done
  printf '%s' "$status"
  return 1
}

confirm_checkout() {
  local token="$1" method="${2:-CARD_TEST}" code
  code="$(curl -sS -o /tmp/fluxpay-fault-confirm.json -w '%{http_code}' -X POST \
    "$API/api/v1/checkout/$token/confirm" \
    -H 'Content-Type: application/json' \
    -d "{\"method\":\"$method\"}")"
  [ "$code" = "202" ] || fail "checkout confirm HTTP $code: $(cat /tmp/fluxpay-fault-confirm.json)"
}

set_fault() {
  local payload="$1" code
  code="$(curl -sS -o /tmp/fluxpay-fault-config.json -w '%{http_code}' -X POST \
    "$API/api/v1/ops/providers/psp-a/faults" \
    -H "Authorization: Bearer $OPERATOR" \
    -H 'Content-Type: application/json' \
    -d "$payload")"
  [ "$code" = "201" ] || fail "configure fault HTTP $code: $(cat /tmp/fluxpay-fault-config.json)"
}

db_scalar() { psql "$1" -At -c "$2"; }

verify_restore() {
  local label="$1" source_url="$2" admin_url="$3" temp_db="$4" dump="$5" query="$6"
  psql "$admin_url" -v ON_ERROR_STOP=1 -q \
    -c "DROP DATABASE IF EXISTS $temp_db;" \
    -c "CREATE DATABASE $temp_db;" >/dev/null
  local temp_url="${admin_url%/*}/$temp_db"
  pg_restore --clean --if-exists --no-owner --no-privileges --file=- "$dump" \
    | sed '/^SET transaction_timeout = /d' \
    | psql "$temp_url" --set ON_ERROR_STOP=1 --quiet >/dev/null
  local source_count restored_count
  source_count="$(db_scalar "$source_url" "$query")"
  restored_count="$(db_scalar "$temp_url" "$query")"
  [ "$source_count" = "$restored_count" ] || fail "$label restore count mismatch ($source_count vs $restored_count)"
  psql "$admin_url" -q -c "DROP DATABASE IF EXISTS $temp_db;" >/dev/null
  pass "backup/restore $label ($source_count matched, checksum verified)"
}

wait_ready || fail "stack not ready at $API/ready"

# 1. Worker downtime: acknowledged checkout waits durably and recovers after workers restart.
ORDER="fm-worker-$(date +%s)-$$"
CREATED="$(create_payment "$ORDER")"
PID="$(printf '%s' "$CREATED" | data_field id)"
TOKEN="$(printf '%s' "$CREATED" | data_field checkout_url | sed 's#.*/##')"
docker compose stop worker-1 worker-2 >/dev/null
confirm_checkout "$TOKEN" CARD_TEST
sleep 1
STATUS="$(get_payment_status "$PID")"
[ "$STATUS" = "PROCESSING" ] || fail "expected PROCESSING while workers stopped, got $STATUS"
docker compose start worker-1 worker-2 >/dev/null
wait_status "$PID" SUCCEEDED 30 >/dev/null || fail "payment did not recover after workers restarted"
[ "$(db_scalar "$DB_URL" "SELECT count(*) FROM capture_allocations WHERE payment_intent_id = '$PID'")" = "1" ] \
  || fail "expected one capture allocation after recovery"
pass "worker stop/start recovery: PROCESSING -> SUCCEEDED with one capture (pid=$PID)"

# 2. PSP + API restart with intact PostgreSQL.
docker compose restart psp-a psp-b api-1 api-2 >/dev/null
wait_ready || fail "stack not ready after PSP/API restart"
[ "$(get_payment_status "$PID")" = "SUCCEEDED" ] || fail "payment status changed after PSP/API restart"
pass "PSP/API restart preserved durable payment SUCCEEDED"

# 3. PostgreSQL restart with intact volume.
docker compose restart postgres >/dev/null
wait_ready || fail "stack not ready after PostgreSQL restart"
[ "$(get_payment_status "$PID")" = "SUCCEEDED" ] || fail "payment status changed after PostgreSQL restart"
pass "PostgreSQL restart preserved data and /ready"

# 4. Provider response loss after commit: inquiry recovers with one provider CHARGE.
ORDER_LOST="fm-lost-$(date +%s)-$$"
LOST="$(create_payment "$ORDER_LOST")"
PID_LOST="$(printf '%s' "$LOST" | data_field id)"
TOKEN_LOST="$(printf '%s' "$LOST" | data_field checkout_url | sed 's#.*/##')"
set_fault '{"scenario":"LOST_RESPONSE","count":1}'
confirm_checkout "$TOKEN_LOST" CARD_TEST
wait_status "$PID_LOST" SUCCEEDED 30 >/dev/null || fail "LOST_RESPONSE payment did not recover to SUCCEEDED"
COUNT_CHARGE="$(db_scalar "$DB_URL" "SELECT count(*) FROM provider_operations op JOIN payment_attempts a ON a.id = op.attempt_id WHERE a.payment_intent_id = '$PID_LOST' AND op.request->>'type' = 'CHARGE'")"
[ "$COUNT_CHARGE" = "1" ] || fail "expected one provider CHARGE after LOST_RESPONSE, got $COUNT_CHARGE"
CAP_COUNT="$(db_scalar "$DB_URL" "SELECT count(*) FROM capture_allocations WHERE payment_intent_id = '$PID_LOST'")"
[ "$CAP_COUNT" = "1" ] || fail "expected one capture after LOST_RESPONSE, got $CAP_COUNT"
pass "LOST_RESPONSE recovery: SUCCEEDED with one CHARGE and one capture"

# 5. Decline allows a confirmed-safe retry on the same intent.
ORDER_DECLINE="fm-decline-$(date +%s)-$$"
DECLINED="$(create_payment "$ORDER_DECLINE")"
PID_DECLINE="$(printf '%s' "$DECLINED" | data_field id)"
TOKEN_DECLINE="$(printf '%s' "$DECLINED" | data_field checkout_url | sed 's#.*/##')"
set_fault '{"scenario":"DECLINE","count":1}'
confirm_checkout "$TOKEN_DECLINE" CARD_TEST
wait_status "$PID_DECLINE" REQUIRES_PAYMENT 30 >/dev/null || fail "DECLINE did not return to REQUIRES_PAYMENT"
DECLINED_ATTEMPTS="$(db_scalar "$DB_URL" "SELECT count(*) FROM payment_attempts WHERE payment_intent_id = '$PID_DECLINE' AND status = 'DECLINED'")"
[ "$DECLINED_ATTEMPTS" = "1" ] || fail "expected one DECLINED attempt"
confirm_checkout "$TOKEN_DECLINE" CARD_TEST
wait_status "$PID_DECLINE" SUCCEEDED 30 >/dev/null || fail "retry after DECLINE did not reach SUCCEEDED"
CAPS="$(db_scalar "$DB_URL" "SELECT count(*) FROM capture_allocations WHERE payment_intent_id = '$PID_DECLINE'")"
[ "$CAPS" = "1" ] || fail "expected one capture after decline retry, got $CAPS"
pass "DECLINE retry: DECLINED -> REQUIRES_PAYMENT -> retry SUCCEEDED with one capture"

# 6. Quiesce workers, backup all three databases, verify SHA-256 manifest, restore into temporary DBs and compare counts.
docker compose stop worker-1 worker-2 >/dev/null
sleep 1
DATABASE_URL="$DB_URL" PSP_DATABASE_URL="$PSP_DB_URL" PSP_B_DATABASE_URL="$PSP_B_DB_URL" \
  scripts/backup-restore.sh backup "$BACKUP_DIR" >/dev/null
for db in fluxpay fluxpay_psp fluxpay_psp_b; do
  expected="$(grep "^${db}=" "$BACKUP_DIR/manifest.txt" | cut -d= -f2-)"
  [ -n "$expected" ] || fail "manifest missing $db checksum"
  actual="$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$BACKUP_DIR/$db.dump")"
  [ "$expected" = "$actual" ] || fail "checksum mismatch for $db"
done
verify_restore "fluxpay" "$DB_URL" "$MAIN_ADMIN_URL" "$MAIN_RESTORE_DB" "$BACKUP_DIR/fluxpay.dump" \
  "SELECT (SELECT count(*) FROM payment_intents) || ':' || (SELECT count(*) FROM users) || ':' || (SELECT count(*) FROM ledger_entries) || ':' || (SELECT count(*) FROM provider_operations)"
verify_restore "fluxpay_psp" "$PSP_DB_URL" "$PSP_ADMIN_URL" "$PSP_RESTORE_DB" "$BACKUP_DIR/fluxpay_psp.dump" \
  "SELECT count(*) FROM operations"
verify_restore "fluxpay_psp_b" "$PSP_B_DB_URL" "$PSP_B_ADMIN_URL" "$PSP_B_RESTORE_DB" "$BACKUP_DIR/fluxpay_psp_b.dump" \
  "SELECT count(*) FROM operations"
docker compose start worker-1 worker-2 >/dev/null
sleep 1

# 7. Invariants across all automated mutations.
INV="$(psql "$DB_URL" -At -f benchmarks/verify_invariants.sql)"
if printf '%s\n' "$INV" | grep -Eq '\|[[:space:]]*[1-9]'; then
  printf '%s\n' "$INV" >&2
  fail "ledger invariant violation detected"
fi
pass "ledger invariants: 0 violations across 9 checks"

echo "[fault-matrix] all automated checks passed"
