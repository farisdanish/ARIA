"""Fixtures for side-by-side Flask vs Rust 1:1 contract parity tests."""
from __future__ import annotations

import os

import pytest
import requests

FLASK_URL = os.environ.get("PARITY_FLASK_URL", "").rstrip("/")
RUST_URL = os.environ.get("PARITY_RUST_URL", "").rstrip("/")
DEVICE_TOKEN = os.environ.get("PARITY_DEVICE_TOKEN", "parity-device-secret")


@pytest.fixture(scope="session")
def parity_urls() -> dict[str, str]:
    """Return base URLs for Flask and Rust parity targets."""
    if not FLASK_URL or not RUST_URL:
        pytest.skip("PARITY_FLASK_URL and PARITY_RUST_URL must be set to run side-by-side parity tests")
    return {"flask": FLASK_URL, "rust": RUST_URL}


@pytest.fixture(scope="session")
def device_headers() -> dict[str, str]:
    """Device Bearer auth headers shared by Flask and Rust."""
    return {"Authorization": f"Bearer {DEVICE_TOKEN}"}


@pytest.fixture(scope="session")
def flask_admin_session(parity_urls: dict[str, str]) -> requests.Session:
    """Authenticated Flask admin browser session."""
    sess = requests.Session()
    # Fetch login page first to extract CSRF token if enabled
    login_page = sess.get(f"{parity_urls['flask']}/login", timeout=5)
    assert login_page.status_code == 200
    csrf_token = ""
    for line in login_page.text.splitlines():
        if 'name="csrf_token"' in line and 'value="' in line:
            csrf_token = line.split('value="', 1)[1].split('"', 1)[0]
            break
    data = {"userID": "admin1", "userPassword": "admin123"}
    if csrf_token:
        data["csrf_token"] = csrf_token
    resp = sess.post(f"{parity_urls['flask']}/login", data=data, allow_redirects=True, timeout=5)
    assert resp.status_code == 200
    return sess


@pytest.fixture(scope="session")
def rust_tokens(parity_urls: dict[str, str]) -> dict[str, str]:
    """Valkey bearer session tokens for admin1, stud1, and staff1 on Rust."""
    tokens: dict[str, str] = {}
    for role, uid, pwd in [
        ("admin", "admin1", "admin123"),
        ("student", "stud1", "stud123"),
        ("staff", "staff1", "staff123"),
    ]:
        resp = requests.post(
            f"{parity_urls['rust']}/api/auth/login",
            json={"user_id": uid, "password": pwd},
            timeout=5,
        )
        assert resp.status_code == 200, f"Rust login failed for {uid}: {resp.status_code} {resp.text}"
        tokens[role] = resp.json()["token"]
    return tokens
