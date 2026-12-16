.PHONY: dev dev-all new-lib new-bin test test-web test-real fault-matrix backup verify restore

dev:
	@cargo watch -q -c -x "run -p fluxpay-api"

new-lib:
	@printf "Enter library name: "; \
	read -r name; \
	if [ -z "$$name" ]; then \
		echo "Error: Library name cannot be empty"; \
		exit 1; \
	fi; \
	cargo new --lib --vcs none --name "fluxpay-$$name" "crates/$$name"

new-bin:
	@printf "Enter binary name: "; \
	read -r name; \
	if [ -z "$$name" ]; then \
		echo "Error: Binary name cannot be empty"; \
		exit 1; \
	fi; \
	cargo new --bin --vcs none --name "fluxpay-$$name" "apps/$$name"

dev-all:
	@./scripts/dev-up.sh

fault-matrix:
	@./scripts/fault-matrix.sh

test:
	cargo fmt --all -- --check
	cargo clippy --locked --workspace --all-targets
	SQLX_OFFLINE=true cargo check --offline --locked --workspace
	python3 scripts/validate-openapi.py
	cargo test --offline --locked --workspace

test-web:
	cd web && npm run check && npm run test:unit -- --run && npm run build && npx playwright test

test-real:
	cd web && npx playwright test -c playwright.real.config.ts

backup:
	@./scripts/backup-restore.sh backup backups/$(shell date +%Y%m%d-%H%M%S)

verify:
	@test -n "$(DIR)" || (echo "Usage: make verify DIR=backups/<timestamp>" >&2; exit 1)
	@./scripts/backup-restore.sh verify "$(DIR)"

restore:
	@test -n "$(DIR)" || (echo "Usage: make restore DIR=backups/<timestamp>" >&2; exit 1)
	@./scripts/backup-restore.sh restore "$(DIR)" --yes
