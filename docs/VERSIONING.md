# Versioning and releases

FluxPay uses annotated Git tags in the form `vMAJOR.MINOR.PATCH` and aligns crate versions (`apps/*`, `crates/*`), `web/package.json` and the tag at release commits.

- `v1.0.0` (`ae6f743`, 2026-12-16): complete M01–M11 sandbox V1 release.
- `v1.1.0` (2026-12-16): post-release owner-approved dashboard payment creation enhancement and version alignment.
- `v1.2.0` (2026-12-16): Priority 1–3 bundle — performance/crash/CI gap closure, merchant routing management, dashboard manual actions, webhook test events, CSV exports, CLI/Node consumer, distributed rate limiter, webhook DNS-pinning/egress policy, master-key rotation, per-user operator RBAC, OpenTelemetry OTLP export and verified backup automation.

## Rules

- Do not move or rewrite published tags; create a new tag for post-release changes.
- Run local verification before tagging: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `SQLX_OFFLINE=true cargo check --offline --workspace`, web `check`/unit/build/Playwright, and the real-stack Compose smoke when touching the stack.
- Tag approval is recorded in `agent/DECISIONS.md` and `agent/PROGRESS.md` (private outside Git).
- Release notes live in `CHANGELOG.md`; performance/fault evidence lives in `benchmarks/RESULTS.md` and `benchmarks/FAULT_MATRIX.md`.
