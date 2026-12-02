SHELL := /bin/bash
PYTHON := cd aria-app && ./venv/bin/python

.PHONY: check test test-e2e lint security

check: lint security test

lint:
	cd aria-app && ./venv/bin/ruff check .

security:
	cd aria-app && ./venv/bin/bandit -r website/ client/ -ll

test:
	cd aria-app && FLASK_SKIP_BACKGROUND_THREADS=1 ./venv/bin/pytest tests/ --ignore=tests/e2e -m "not e2e" -v

test-e2e:
	cd aria-app && TESTING=true FLASK_SKIP_BACKGROUND_THREADS=1 ./venv/bin/pytest tests/e2e/ -v
