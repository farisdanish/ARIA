"""Playwright E2E configuration and fixtures targeting aria-rust directly."""
from __future__ import annotations

import os
import socket
import subprocess
import time
from pathlib import Path

import pytest

REPO_ROOT = Path(__file__).resolve().parents[2]
RUST_DIR = REPO_ROOT / "aria-rust"


def _get_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def _resolve_rust_binary(name: str) -> Path:
    env_key = f"E2E_{name.upper().replace('-', '_')}_BIN"
    if env_val := os.environ.get(env_key):
        return Path(env_val)
    candidates = [
        RUST_DIR / "target" / profile / name
        for profile in ("debug", "release")
        if (RUST_DIR / "target" / profile / name).is_file()
    ]
    if candidates:
        return max(candidates, key=lambda p: p.stat().st_mtime)
    subprocess.run(
        ["cargo", "build", "--locked", "--bin", name],
        cwd=RUST_DIR,
        check=True,
    )
    return RUST_DIR / "target" / "debug" / name


@pytest.fixture(scope="session")
def live_server():
    """Start live aria-rust server against PostgreSQL + Valkey for Playwright E2E."""
    database_url = os.environ.get("TEST_DATABASE_URL") or os.environ.get("DATABASE_URL")
    valkey_url = os.environ.get("VALKEY_URL", "redis://127.0.0.1:6379/0")
    if not database_url:
        pytest.skip("TEST_DATABASE_URL / DATABASE_URL not set for aria-rust E2E tests")

    migrate_bin = _resolve_rust_binary("migrate")
    rust_bin = _resolve_rust_binary("aria-rust")

    base_env = {
        **os.environ,
        "DATABASE_URL": database_url,
        "VALKEY_URL": valkey_url,
        "TZ": os.environ.get("TZ", "Asia/Kuala_Lumpur"),
    }
    subprocess.run([str(migrate_bin)], cwd=RUST_DIR, env=base_env, check=True)

    port = _get_free_port()
    rust_env = {
        **base_env,
        "APP_HOST": "127.0.0.1",
        "APP_PORT": str(port),
        "STATIC_DIR": str(RUST_DIR / "static"),
        "TEMPLATES_DIR": str(RUST_DIR / "templates"),
        "COOKIE_SECURE": "false",
        "RATE_LIMIT_ENABLED": "false",
        "SKIP_BACKGROUND_WORKERS": "1",
    }

    proc = subprocess.Popen(
        [str(rust_bin)],
        cwd=RUST_DIR,
        env=rust_env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    deadline = time.time() + 15.0
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                break
        except OSError:
            time.sleep(0.1)
    else:
        proc.terminate()
        raise RuntimeError(f"aria-rust failed to listen on 127.0.0.1:{port} within 15s")

    yield {"base_url": f"http://127.0.0.1:{port}", "port": port}

    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()
