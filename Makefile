# Atajos reproducibles. `make check` es lo que corre CI.
.PHONY: check build test fmt lint doc clean docker-test

check: fmt lint test

build:
	cargo build --locked --all-targets

test:
	cargo test --locked --all-targets

fmt:
	cargo fmt --all -- --check

lint:
	cargo clippy --locked --all-targets -- -D warnings

doc:
	cargo doc --no-deps --document-private-items

# Requiere un demonio de contenedores. NO forma parte de `make check`.
docker-test:
	cargo test --locked --features docker-tests

clean:
	cargo clean
