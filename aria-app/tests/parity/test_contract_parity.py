"""Side-by-side 1:1 contract, RBAC, invariant, and observability parity tests (Flask vs Rust)."""
from __future__ import annotations

import hashlib
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta, timezone

import pytest
import requests

pytestmark = pytest.mark.parity

MYT = timezone(timedelta(hours=8))


def _myt_now() -> datetime:
    return datetime.now(MYT).replace(tzinfo=None)


class TestDeviceAndAdminRestParity:
    """Verify exact status codes, PascalCase JSON keys, and auth guards across Flask and Rust."""

    def test_roomlist_contract_parity(self, parity_urls, device_headers):
        # Unauthenticated -> 401 on both
        assert requests.get(f"{parity_urls['flask']}/api/roomlist", timeout=5).status_code == 401
        assert requests.get(f"{parity_urls['rust']}/api/roomlist", timeout=5).status_code == 401

        f_resp = requests.get(f"{parity_urls['flask']}/api/roomlist", headers=device_headers, timeout=5)
        r_resp = requests.get(f"{parity_urls['rust']}/api/roomlist", headers=device_headers, timeout=5)
        assert f_resp.status_code == 200
        assert r_resp.status_code == 200

        f_rooms = f_resp.json()
        r_rooms = r_resp.json()
        assert len(f_rooms) == len(r_rooms) >= 4
        expected_keys = {"RoomID", "RoomName", "roomIMG", "RoomInfo", "RoomType", "RoomStatus"}
        assert set(f_rooms[0].keys()) == expected_keys
        assert set(r_rooms[0].keys()) == expected_keys
        assert {r["RoomName"] for r in f_rooms} == {r["RoomName"] for r in r_rooms}

    def test_rbooklists_and_single_booking_parity(
        self, parity_urls, device_headers, flask_admin_session, rust_tokens
    ):
        f_resp = requests.get(f"{parity_urls['flask']}/api/rbooklists", headers=device_headers, timeout=5)
        r_resp = requests.get(f"{parity_urls['rust']}/api/rbooklists", headers=device_headers, timeout=5)
        assert f_resp.status_code == 200
        assert r_resp.status_code == 200

        f_books = f_resp.json()
        r_books = r_resp.json()
        assert len(f_books) >= 1 and len(r_books) >= 1
        expected_keys = {"RBookID", "RoomID", "StudID", "StaffID", "Start", "End", "Purpose", "RBookStatus"}
        assert set(f_books[0].keys()) == expected_keys
        assert set(r_books[0].keys()) == expected_keys

        # Single booking admin endpoint
        f_id = f_books[0]["RBookID"]
        r_id = r_books[0]["RBookID"]
        f_one = flask_admin_session.get(f"{parity_urls['flask']}/api/RoomBookings/{f_id}", timeout=5)
        r_one = requests.get(
            f"{parity_urls['rust']}/api/RoomBookings/{r_id}",
            headers={"Authorization": f"Bearer {rust_tokens['admin']}"},
            timeout=5,
        )
        assert f_one.status_code == 200
        assert r_one.status_code == 200
        assert set(f_one.json().keys()) == expected_keys
        assert set(r_one.json().keys()) == expected_keys

        # Missing booking: Rust returns clean 404; Flask's `except Exception` wraps ns.abort(404) into 500
        f_missing = flask_admin_session.get(
            f"{parity_urls['flask']}/api/RoomBookings/999999", timeout=5
        )
        assert f_missing.status_code in (404, 500)
        assert (
            requests.get(
                f"{parity_urls['rust']}/api/RoomBookings/999999",
                headers={"Authorization": f"Bearer {rust_tokens['admin']}"},
                timeout=5,
            ).status_code
            == 404
        )

    def test_admin_student_and_staff_endpoints_parity(
        self, parity_urls, device_headers, flask_admin_session, rust_tokens
    ):
        # Device token rejected (401) on admin endpoints on both backends
        for path in ("/api/studentlist", "/api/students/stud1", "/api/stafflist", "/api/staff/staff1"):
            assert requests.get(f"{parity_urls['flask']}{path}", headers=device_headers, timeout=5).status_code == 401
            assert requests.get(f"{parity_urls['rust']}{path}", headers=device_headers, timeout=5).status_code == 401

        # Student token rejected (403) on Rust admin endpoints
        stud_headers = {"Authorization": f"Bearer {rust_tokens['student']}"}
        stud_resp = requests.get(
            f"{parity_urls['rust']}/api/studentlist", headers=stud_headers, timeout=5
        )
        assert stud_resp.status_code == 403

        admin_headers = {"Authorization": f"Bearer {rust_tokens['admin']}"}
        f_studs = flask_admin_session.get(f"{parity_urls['flask']}/api/studentlist", timeout=5)
        r_studs = requests.get(f"{parity_urls['rust']}/api/studentlist", headers=admin_headers, timeout=5)
        assert f_studs.status_code == 200 and r_studs.status_code == 200
        stud_keys = {"StudID", "StudName", "StudEmail", "StudContactNum", "AccountStatus"}
        assert set(f_studs.json()[0].keys()) == stud_keys
        assert set(r_studs.json()[0].keys()) == stud_keys

        f_staff = flask_admin_session.get(f"{parity_urls['flask']}/api/staff/staff1", timeout=5)
        r_staff = requests.get(f"{parity_urls['rust']}/api/staff/staff1", headers=admin_headers, timeout=5)
        assert f_staff.status_code == 200 and r_staff.status_code == 200
        staff_keys = {"StaffID", "StaffName", "StaffEmail", "StaffContactNum", "AccountStatus"}
        assert set(f_staff.json().keys()) == staff_keys
        assert set(r_staff.json().keys()) == staff_keys
        assert f_staff.json()["StaffID"] == r_staff.json()["StaffID"] == "staff1"

    def test_accesslogs_post_get_and_idempotency_parity(
        self, parity_urls, device_headers, flask_admin_session, rust_tokens
    ):
        rooms = requests.get(f"{parity_urls['rust']}/api/roomlist", headers=device_headers, timeout=5).json()
        room_id = rooms[0]["RoomID"]
        ts = _myt_now().strftime("%Y-%m-%d %H:%M:%S")
        payload = {"RoomID": room_id, "StudID": "stud1", "Status": 1, "Timestamp": ts}

        f_post = requests.post(
            f"{parity_urls['flask']}/api/accesslogs", headers=device_headers, json=payload, timeout=5
        )
        r_post = requests.post(
            f"{parity_urls['rust']}/api/accesslogs",
            headers={**device_headers, "Idempotency-Key": f"parity-log-{ts}"},
            json=payload,
            timeout=5,
        )
        assert f_post.status_code == 201
        assert r_post.status_code == 201
        expected_keys = {"rmaID", "RoomID", "StudID", "StaffID", "Status", "Timestamp"}
        assert set(f_post.json().keys()) == expected_keys
        assert set(r_post.json().keys()) == expected_keys
        assert f_post.json()["RoomID"] == r_post.json()["RoomID"] == room_id
        assert f_post.json()["Status"] == r_post.json()["Status"] == 1

        # Replay with same Idempotency-Key on Rust returns 200 duplicate without inserting a second row
        r_dup = requests.post(
            f"{parity_urls['rust']}/api/accesslogs",
            headers={**device_headers, "Idempotency-Key": f"parity-log-{ts}"},
            json=payload,
            timeout=5,
        )
        assert r_dup.status_code == 200
        assert r_dup.json()["status"] == "duplicate"

        # GET /api/accesslogs admin list
        f_list = flask_admin_session.get(f"{parity_urls['flask']}/api/accesslogs", timeout=5)
        r_list = requests.get(
            f"{parity_urls['rust']}/api/accesslogs",
            headers={"Authorization": f"Bearer {rust_tokens['admin']}"},
            timeout=5,
        )
        assert f_list.status_code == 200 and r_list.status_code == 200
        assert set(f_list.json()[0].keys()) == expected_keys
        assert set(r_list.json()[0].keys()) == expected_keys

    def test_faces_binary_assets_parity(self, parity_urls, device_headers):
        for path in ("/api/faces", "/api/facesembeds"):
            f_resp = requests.get(f"{parity_urls['flask']}{path}", headers=device_headers, timeout=5)
            r_resp = requests.get(f"{parity_urls['rust']}{path}", headers=device_headers, timeout=5)
            assert f_resp.status_code == r_resp.status_code
            if f_resp.status_code == 200:
                assert hashlib.sha256(f_resp.content).hexdigest() == hashlib.sha256(r_resp.content).hexdigest()


class TestRustDomainInvariantsAndObservability:
    """Verify booking locks, QR lifecycle, UTC+8 timestamps, security headers, and health/metrics."""

    def test_auth_pending_rejected_and_rbac(self, parity_urls):
        # Pending student blocked (403)
        resp = requests.post(
            f"{parity_urls['rust']}/api/auth/login",
            json={"user_id": "stud_pending", "password": "stud123"},
            timeout=5,
        )
        assert resp.status_code == 403

        # Wrong password -> 401
        bad = requests.post(
            f"{parity_urls['rust']}/api/auth/login",
            json={"user_id": "stud1", "password": "wrong-password"},
            timeout=5,
        )
        assert bad.status_code == 401

    def test_booking_duration_advisory_lock_race_and_qr_lifecycle(
        self, parity_urls, device_headers, rust_tokens
    ):
        stud_headers = {"Authorization": f"Bearer {rust_tokens['student']}"}
        rooms = requests.get(f"{parity_urls['rust']}/api/rooms", timeout=5).json()
        room_id = rooms[0]["room_id"]

        # Duration > 2h rejected (422)
        start = _myt_now() + timedelta(days=5, hours=1)
        too_long = requests.post(
            f"{parity_urls['rust']}/api/bookings",
            headers=stud_headers,
            json={
                "room_id": room_id,
                "start": start.strftime("%Y-%m-%dT%H:%M:%S"),
                "end": (start + timedelta(hours=2, seconds=1)).strftime("%Y-%m-%dT%H:%M:%S"),
                "purpose": "Too long",
            },
            timeout=5,
        )
        assert too_long.status_code == 422

        # 8-way simultaneous booking race -> exactly 1 created, 7 conflicts
        race_start = _myt_now() + timedelta(days=6, hours=2)
        race_end = race_start + timedelta(hours=1)
        body = {
            "room_id": room_id,
            "start": race_start.strftime("%Y-%m-%dT%H:%M:%S"),
            "end": race_end.strftime("%Y-%m-%dT%H:%M:%S"),
            "purpose": "Parity concurrency race",
        }

        def attempt(_i: int) -> int:
            return requests.post(
                f"{parity_urls['rust']}/api/bookings",
                headers=stud_headers,
                json=body,
                timeout=10,
            ).status_code

        with ThreadPoolExecutor(max_workers=8) as pool:
            statuses = list(pool.map(attempt, range(8)))
        assert statuses.count(201) == 1, f"Expected 1 winner, got {statuses}"
        assert statuses.count(409) == 7, f"Expected 7 conflicts, got {statuses}"

        # QR check-in lifecycle inside UTC+8 window
        qr_start = _myt_now() + timedelta(minutes=5)
        qr_end = qr_start + timedelta(hours=1)
        created = requests.post(
            f"{parity_urls['rust']}/api/bookings",
            headers=stud_headers,
            json={
                "room_id": room_id,
                "start": qr_start.strftime("%Y-%m-%dT%H:%M:%S"),
                "end": qr_end.strftime("%Y-%m-%dT%H:%M:%S"),
                "purpose": "QR parity test",
            },
            timeout=5,
        )
        assert created.status_code == 201
        rbook_id = created.json()["rbook_id"]

        issued = requests.post(
            f"{parity_urls['rust']}/api/qr/issue",
            headers=stud_headers,
            json={"booking_id": rbook_id, "booking_type": "room"},
            timeout=5,
        )
        assert issued.status_code == 200
        token = issued.json()["token"]

        # Wrong owner rejected (403)
        staff_headers = {"Authorization": f"Bearer {rust_tokens['staff']}"}
        wrong_owner = requests.post(
            f"{parity_urls['rust']}/api/qr/redeem",
            headers=staff_headers,
            json={"booking_id": rbook_id, "booking_type": "room", "token": token},
            timeout=5,
        )
        assert wrong_owner.status_code == 403

        # Valid redemption succeeds (200 Ongoing) and replay conflicts (409)
        redeemed = requests.post(
            f"{parity_urls['rust']}/api/qr/redeem",
            headers=stud_headers,
            json={"booking_id": rbook_id, "booking_type": "room", "token": token},
            timeout=5,
        )
        assert redeemed.status_code == 200
        assert redeemed.json()["status"] == "Ongoing"

        replay = requests.post(
            f"{parity_urls['rust']}/api/qr/redeem",
            headers=stud_headers,
            json={"booking_id": rbook_id, "booking_type": "room", "token": token},
            timeout=5,
        )
        assert replay.status_code == 409

    def test_security_headers_health_and_metrics(self, parity_urls):
        live = requests.get(f"{parity_urls['rust']}/health/live", timeout=5)
        assert live.status_code == 200
        assert live.headers.get("X-Content-Type-Options") == "nosniff"
        assert live.headers.get("X-Frame-Options") == "SAMEORIGIN"
        assert live.headers.get("Referrer-Policy") == "strict-origin-when-cross-origin"

        ready = requests.get(f"{parity_urls['rust']}/health/ready", timeout=5)
        assert ready.status_code == 200
        assert ready.json() == {"status": "ready", "postgres": "ok", "valkey": "ok"}

        metrics = requests.get(f"{parity_urls['rust']}/metrics", timeout=5)
        assert metrics.status_code == 200
        assert "http_requests_total" in metrics.text
