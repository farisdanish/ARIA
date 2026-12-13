SHELL := /bin/bash

.PHONY: check lint test test-e2e migrate css

check: lint test

lint:
	cd aria-rust && cargo fmt --check && cargo clippy --all-targets -- -D warnings

test:
	cd aria-rust && cargo test --locked -- --test-threads=1

migrate:
	cd aria-rust && cargo run --locked --bin migrate

css:
	./bin/tailwindcss -c tailwind.config.js -i aria-rust/static/css/src/tailwind-input.css -o aria-rust/static/css/tailwind.css --minify

test-e2e:
	pytest tests/e2e/ -v
