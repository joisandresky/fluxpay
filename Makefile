.PHONY: dev dev-all new-lib new-bin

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
