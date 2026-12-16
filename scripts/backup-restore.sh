#!/usr/bin/env bash
# Backup and restore FluxPay and mock PSP PostgreSQL databases.
# Usage:
#   scripts/backup-restore.sh backup [dir]
#   scripts/backup-restore.sh restore <dir> --yes
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
_override_database_url="${DATABASE_URL-}"
_override_psp_database_url="${PSP_DATABASE_URL-}"
_override_psp_b_database_url="${PSP_B_DATABASE_URL-}"
if [ -f .env ]; then
  set -a
  # shellcheck disable=SC1091
  source .env
  set +a
fi
# Caller-provided URLs win over the local .env file.
[ -n "$_override_database_url" ] && export DATABASE_URL="$_override_database_url"
[ -n "$_override_psp_database_url" ] && export PSP_DATABASE_URL="$_override_psp_database_url"
[ -n "$_override_psp_b_database_url" ] && export PSP_B_DATABASE_URL="$_override_psp_b_database_url"

: "${DATABASE_URL:=postgres://postgres:@localhost:5432/fluxpay}"
: "${PSP_DATABASE_URL:=postgres://postgres:@localhost:5432/fluxpay_psp}"
: "${PSP_B_DATABASE_URL:=postgres://postgres:@localhost:5432/fluxpay_psp_b}"

command="${1:-}"
case "$command" in
  backup)
    dir="${2:-backups/$(date +%Y%m%d-%H%M%S)}"
    mkdir -p "$dir"
    echo "[backup] dumping fluxpay -> $dir/fluxpay.dump"
    pg_dump --format=custom --no-owner --file="$dir/fluxpay.dump" "$DATABASE_URL"
    echo "[backup] dumping fluxpay_psp -> $dir/fluxpay_psp.dump"
    pg_dump --format=custom --no-owner --file="$dir/fluxpay_psp.dump" "$PSP_DATABASE_URL"
    echo "[backup] dumping fluxpay_psp_b -> $dir/fluxpay_psp_b.dump"
    pg_dump --format=custom --no-owner --file="$dir/fluxpay_psp_b.dump" "$PSP_B_DATABASE_URL"
    {
      echo "created_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
      echo "fluxpay=$(sha256sum "$dir/fluxpay.dump" 2>/dev/null | cut -d' ' -f1 || shasum -a 256 "$dir/fluxpay.dump" | cut -d' ' -f1)"
      echo "fluxpay_psp=$(sha256sum "$dir/fluxpay_psp.dump" 2>/dev/null | cut -d' ' -f1 || shasum -a 256 "$dir/fluxpay_psp.dump" | cut -d' ' -f1)"
      echo "fluxpay_psp_b=$(sha256sum "$dir/fluxpay_psp_b.dump" 2>/dev/null | cut -d' ' -f1 || shasum -a 256 "$dir/fluxpay_psp_b.dump" | cut -d' ' -f1)"
    } > "$dir/manifest.txt"
    echo "[backup] complete: $dir (manifest: $dir/manifest.txt)"
    ;;
  restore)
    dir="${2:-}"
    confirm="${3:-}"
    if [ -z "$dir" ] || [ "$confirm" != "--yes" ]; then
      echo "usage: scripts/backup-restore.sh restore <dir> --yes" >&2
      echo "Stop API/worker first; restore replaces database objects in the configured targets." >&2
      exit 1
    fi
    for name in fluxpay fluxpay_psp fluxpay_psp_b; do
      [ -f "$dir/$name.dump" ] || { echo "missing $dir/$name.dump" >&2; exit 1; }
    done
    restore_one() {
      local url="$1" file="$2"
      # Filter newer-client SET transaction_timeout so dumps restored into PostgreSQL 15+ work.
      pg_restore --clean --if-exists --no-owner --no-privileges --file=- "$file" \
        | sed '/^SET transaction_timeout = /d' \
        | psql "$url" --set ON_ERROR_STOP=1 --quiet
    }
    echo "[restore] restoring fluxpay (--clean --if-exists --no-owner)"
    restore_one "$DATABASE_URL" "$dir/fluxpay.dump"
    echo "[restore] restoring fluxpay_psp"
    restore_one "$PSP_DATABASE_URL" "$dir/fluxpay_psp.dump"
    echo "[restore] restoring fluxpay_psp_b"
    restore_one "$PSP_B_DATABASE_URL" "$dir/fluxpay_psp_b.dump"
    echo "[restore] complete. Start API/worker and verify GET /health and reconciliation before enabling traffic."
    ;;
  *)
    echo "usage: scripts/backup-restore.sh backup [dir] | restore <dir> --yes" >&2
    exit 1
    ;;
esac
