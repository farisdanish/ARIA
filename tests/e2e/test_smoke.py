"""Playwright E2E Smoke Tests for ARIA Laravel Rust (aria-rust)."""
from __future__ import annotations

import pytest
from playwright.sync_api import Page, expect


def _track_page_errors(page: Page) -> list[str]:
    errors: list[str] = []
    page.on("pageerror", lambda exc: errors.append(str(exc)))
    return errors


@pytest.mark.e2e
def test_public_home_renders_without_js_errors(live_server, page: Page):
    """Public home renders Stitch Tailwind UI without JS console errors."""
    errors = _track_page_errors(page)
    resp = page.goto(live_server["base_url"] + "/")
    assert resp is not None and resp.status == 200

    expect(page.locator("h1")).to_be_visible()
    expect(page.get_by_role("heading", name="Live Room Status")).to_be_visible()
    expect(page.get_by_role("heading", name="Campus Announcements")).to_be_visible()
    assert len(errors) == 0, f"Unexpected JS errors: {errors}"


@pytest.mark.e2e
def test_login_page_renders_auth_form(live_server, page: Page):
    """Login page renders Stitch auth form and CSRF token without JS errors."""
    errors = _track_page_errors(page)
    resp = page.goto(live_server["base_url"] + "/login")
    assert resp is not None and resp.status == 200

    expect(page.get_by_role("heading", name="Sign in to ARIA")).to_be_visible()
    expect(page.locator("input[name='userID']")).to_be_visible()
    expect(page.locator("input[name='userPassword']")).to_be_visible()
    expect(page.locator("input[name='csrf_token']")).to_have_count(1)
    assert len(errors) == 0, f"Unexpected JS errors: {errors}"


@pytest.mark.e2e
def test_register_select_and_demo_pages_render(live_server, page: Page):
    """Registration selector and Face ID demo pages render cleanly."""
    errors = _track_page_errors(page)
    for path in ("/RegisterSelect", "/demo"):
        resp = page.goto(live_server["base_url"] + path)
        assert resp is not None and resp.status == 200, f"{path} returned {resp and resp.status}"
    assert len(errors) == 0, f"Unexpected JS errors: {errors}"


@pytest.mark.e2e
def test_protected_routes_redirect_unauthenticated_users(live_server, page: Page):
    """Protected student, staff, and admin portals redirect guests to /login."""
    for path in ("/homeStud", "/homeStaff", "/homeAdmin", "/MyBookings"):
        page.goto(live_server["base_url"] + path)
        expect(page).to_have_url(live_server["base_url"] + "/login")
