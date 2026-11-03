# ==============================================================================
# 🛡️ DGPL Permission Manager Runtime — Standard Makefile
# ==============================================================================

.PHONY: all build release install install-user uninstall test clean check-deps

all: release

check-deps:
	@echo "Checking build prerequisites..."
	@which cargo >/dev/null 2>&1 || (echo "Error: cargo not found. Install rustup." && exit 1)
	@which pkg-config >/dev/null 2>&1 || (echo "Warning: pkg-config not found." && exit 1)

build:
	cargo build

release:
	cargo build --release

install: release
	./install.sh

install-user: release
	./install.sh --user

uninstall:
	./install.sh --uninstall

test:
	cargo test --workspace

clean:
	cargo clean
