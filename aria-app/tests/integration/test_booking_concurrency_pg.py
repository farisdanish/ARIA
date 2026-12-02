"""PostgreSQL-backed concurrency tests verifying advisory lock double-booking protection."""
from __future__ import annotations

import os
import threading
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta

import pytest

from config import TestingConfig
from website.app import create_app
from website.models.base import db
from website.models.room import RoomList
from website.models.user import Student
from website.services.auth_service import AuthService
from website.services.booking_service import BookingService

TEST_DATABASE_URL = os.environ.get('TEST_DATABASE_URL')

pytestmark = [
    pytest.mark.postgres,
    pytest.mark.skipif(
        not TEST_DATABASE_URL,
        reason='TEST_DATABASE_URL not set; PostgreSQL required for advisory lock verification',
    ),
]


@pytest.fixture
def pg_app(monkeypatch):
    """Create a Flask app bound to the real PostgreSQL test database."""
    monkeypatch.setattr(TestingConfig, 'SQLALCHEMY_DATABASE_URI', TEST_DATABASE_URL)
    monkeypatch.setattr(
        TestingConfig,
        'SQLALCHEMY_ENGINE_OPTIONS',
        {'pool_size': 5, 'max_overflow': 2},
    )
    app = create_app('testing')

    with app.app_context():
        assert db.engine.dialect.name == 'postgresql', (
            f'Expected postgresql dialect, got {db.engine.dialect.name}'
        )
        db.drop_all()
        db.create_all()
        yield app
        db.session.remove()
        db.drop_all()
        db.engine.dispose()


def _seed_room_and_students() -> int:
    room = RoomList(RoomName='PG Concurrency Room', RoomType='Normal Room', RoomStatus='Available')
    s1 = Student(
        StudID='pg_stud_1',
        StudPassword=AuthService.hash_password('pass1234').decode('utf-8'),
        StudName='PG Student One',
        StudEmail='pg1@example.com',
        StudContactNum='0123456789',
        AccountStatus='Approved',
    )
    s2 = Student(
        StudID='pg_stud_2',
        StudPassword=AuthService.hash_password('pass1234').decode('utf-8'),
        StudName='PG Student Two',
        StudEmail='pg2@example.com',
        StudContactNum='0123456780',
        AccountStatus='Approved',
    )
    db.session.add_all([room, s1, s2])
    db.session.commit()
    return room.RoomID


def test_concurrent_room_bookings_allow_only_one_winner(pg_app):
    """Two simultaneous room booking requests for the same room/slot cannot double-book."""
    with pg_app.app_context():
        room_id = _seed_room_and_students()

    start = datetime.utcnow() + timedelta(hours=1)
    end = start + timedelta(hours=1)
    barrier = threading.Barrier(2)

    def attempt(stud_id: str) -> int | None:
        with pg_app.app_context():
            barrier.wait(timeout=10)
            try:
                booking = BookingService.create_room_booking(
                    room_id=room_id,
                    stud_id=stud_id,
                    start=start,
                    end=end,
                    purpose='Concurrent room test',
                )
                return booking.RBookID if booking else None
            finally:
                db.session.remove()

    with ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(attempt, ['pg_stud_1', 'pg_stud_2']))

    winners = [r for r in results if r is not None]
    assert len(winners) == 1
    assert results.count(None) == 1


def test_concurrent_room_and_event_booking_allow_only_one_winner(pg_app):
    """Simultaneous room and event booking requests for the same room/slot cannot double-book."""
    with pg_app.app_context():
        room_id = _seed_room_and_students()

    start = datetime.utcnow() + timedelta(hours=3)
    end = start + timedelta(hours=1)
    barrier = threading.Barrier(2)

    def attempt_room() -> tuple[str, int | None]:
        with pg_app.app_context():
            barrier.wait(timeout=10)
            try:
                booking = BookingService.create_room_booking(
                    room_id=room_id,
                    stud_id='pg_stud_1',
                    start=start,
                    end=end,
                    purpose='Concurrent room vs event',
                )
                return ('room', booking.RBookID if booking else None)
            finally:
                db.session.remove()

    def attempt_event() -> tuple[str, int | None]:
        with pg_app.app_context():
            barrier.wait(timeout=10)
            try:
                booking = BookingService.create_event_booking(
                    room_id=room_id,
                    stud_id='pg_stud_2',
                    start=start,
                    end=end,
                    purpose='Concurrent event vs room',
                )
                return ('event', booking.EBookID if booking else None)
            finally:
                db.session.remove()

    with ThreadPoolExecutor(max_workers=2) as pool:
        f_room = pool.submit(attempt_room)
        f_event = pool.submit(attempt_event)
        results = [f_room.result(), f_event.result()]

    winners = [bid for _, bid in results if bid is not None]
    assert len(winners) == 1
