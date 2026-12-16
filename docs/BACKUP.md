# Backup and restore

FluxPay stores authoritative financial state in PostgreSQL (`fluxpay`) and each mock PSP has an independent durable PostgreSQL database (`fluxpay_psp`, `fluxpay_psp_b`). Back up all three together; restoring only one side can make provider reports/operations disagree with local records.

## Script

```sh
# Stop API/worker first for a consistent restore (backup can run live with WAL-consistent pg_dump)
scripts/backup-restore.sh backup backups/2026-12-16
# Verify manifest checksums and dump archives without restoring:
scripts/backup-restore.sh verify backups/2026-12-16
# Inspect manifest/checksums:
cat backups/2026-12-16/manifest.txt

# Restore (destructive: --clean --if-exists replaces objects in the configured targets; requires --yes)
scripts/backup-restore.sh restore backups/2026-12-16 --yes
```

Targets come from `.env` (`DATABASE_URL`, `PSP_DATABASE_URL`, `PSP_B_DATABASE_URL`). The script filters `SET transaction_timeout` when restoring a newer-client `pg_restore` dump into PostgreSQL 15, which is required for the host PostgreSQL 15.1 setup.

For the Compose stack, the same URLs can be overridden on the command line (caller-provided URLs take precedence over `.env`), for example:

```sh
DATABASE_URL=postgres://fluxpay:local_password@127.0.0.1:5433/fluxpay \
PSP_DATABASE_URL=postgres://fluxpay_psp:local_psp_password@127.0.0.1:5434/fluxpay_psp \
PSP_B_DATABASE_URL=postgres://fluxpay_psp_b:local_psp_b_password@127.0.0.1:5435/fluxpay_psp_b \
scripts/backup-restore.sh backup backups/compose-2026-12-16
```

## Verified local exercise (2026-12-16)

- Ran `scripts/backup-restore.sh backup /tmp/fluxpay-backup-test` against host PostgreSQL 15.1; produced three custom-format dumps plus SHA-256 `manifest.txt` (`fluxpay.dump` ~113 KiB, both PSP dumps ~11–12 KiB).
- Created a temporary database `fluxpay_restore_check`, restored `fluxpay.dump` with the client-version filter, and confirmed matching row counts in `payment_intents`, `users` and `ledger_entries` (12 / 6 / 32) between source and restored database.
- Dropped the temporary database and removed the temporary backup directory after verification.

## Restore procedure and recovery checks

1. Stop API and worker processes (avoid financial writes/callback ACKs during restore). Mock PSPs may stay stopped or be restored together.
2. Back up the current databases before restoring if they contain data worth keeping.
3. Run `scripts/backup-restore.sh restore <dir> --yes`.
4. Start API and worker. Run `cargo run --locked -p fluxpay-api --bin provider-worker -- maintenance` or wait for worker reconciliation to compare provider reports and ledger projections; review `/api/v1/ops/reconciliation` for any restored mismatch cases.
5. Verify `GET /health`, `GET /api/v1/balances`, and `benchmarks/verify_invariants.sql` before enabling traffic.

Docker named volumes (`postgres_data`, `psp_postgres_data`, `psp_postgres_b_data`) persist data across `docker compose down`; `docker compose down -v` deletes them. Backups are local sandbox artifacts and are ignored by Git (`backups/`).


## Automated Compose backup profile

The `backup` Compose profile runs `postgres:17` with the scripts mounted read-only against the PostgreSQL services and writes timestamped dumps to host `./backups/`:

```sh
docker compose --profile backup run --rm backup
scripts/backup-restore.sh verify backups/<timestamp>
```

`backup` now verifies every `pg_dump` archive with `pg_restore --list` and validates SHA-256 checksums before declaring success. `scripts/backup-restore.sh verify <dir>` performs the same integrity check on existing backups; destructive restore remains explicit (`restore <dir> --yes`). Schedule the profile run from host cron/CI for automation; restore drills are exercised by `make fault-matrix` (temporary databases + row-count comparison for all three databases).
