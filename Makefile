.PHONY: all fmt clippy test build e2e

all: fmt clippy test build e2e

fmt:
	cargo +nightly fmt --all
	cargo +nightly fmt --manifest-path examples/kmdf-driver/Cargo.toml
	cargo +nightly fmt --manifest-path examples/umdf-driver/Cargo.toml
	cargo +nightly fmt --manifest-path examples/test-app/Cargo.toml
	cargo +nightly fmt --manifest-path crates/wpp/tests/fixtures/test-app/Cargo.toml

clippy:
	cargo +nightly clippy --locked --workspace --all-targets -- -D warnings
	cargo +nightly clippy --locked --workspace --all-targets --features ifr -- -D warnings
	cargo +nightly clippy --locked --workspace --all-targets --features kernel_mode -- -D warnings
	cargo +nightly clippy --locked --workspace --all-targets --all-features -- -D warnings
	cargo +nightly clippy --locked --manifest-path examples/kmdf-driver/Cargo.toml --all-targets --all-features -- -D warnings
	cargo +nightly clippy --locked --manifest-path examples/umdf-driver/Cargo.toml --all-targets --all-features -- -D warnings
	cargo +nightly clippy --locked --manifest-path examples/test-app/Cargo.toml --all-targets --all-features -- -D warnings
	cargo +nightly clippy --locked --manifest-path crates/wpp/tests/fixtures/test-app/Cargo.toml --all-targets --all-features -- -D warnings

test:
	cargo test --locked
	cargo test --locked --features ifr
	cargo test --locked --features kernel_mode
	cargo test --locked --all-features

build:
	cd examples/test-app && cargo +nightly build --locked
	cd examples/kmdf-driver && cargo +nightly build --locked
	cd examples/umdf-driver && cargo +nightly build --locked

e2e: export WPP_E2E_TOOLCHAIN = nightly
e2e: export WPP_E2E_KEEP_ARTIFACTS = 1
e2e:
	cargo test --locked -p wpp --test e2e -- --ignored --nocapture