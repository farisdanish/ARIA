"""Contract tests for QR check-in lifecycle and authenticated HTTP Device API."""
from __future__ import annotations

from datetime import datetime, timedelta

from website.models.base import db
from website.models.room import EventBooking, RoomBooking
from website.services.qr_service import QRService


def _create_room_booking(room_id: int, stud_id: str, start: datetime, end: datetime) -> RoomBooking:
    booking = RoomBooking(
        RoomID=room_id,
        StudID=stud_id,
        Start=start,
        End=end,
        Purpose='QR contract test',
        RBookStatus='Upcoming',
        CheckInMethod='QR',
    )
    db.session.add(booking)
    db.session.commit()
    return booking


def _create_event_booking(room_id: int, stud_id: str, start: datetime, end: datetime) -> EventBooking:
    booking = EventBooking(
        RoomID=room_id,
        StudID=stud_id,
        Start=start,
        End=end,
        Purpose='Event QR contract test',
        EbookStatus='Upcoming',
        CheckInMethod='QR',
    )
    db.session.add(booking)
    db.session.commit()
    return booking


class TestQRCheckinContracts:
    """Verify QR early-window, expiry, owner-binding, and one-time redemption rules."""

    def test_early_checkin_outside_window_rejected(self, app, make_student, make_room):
        make_student('stud_qr1')
        room = make_room('QR Room 1')
        start = datetime.utcnow() + timedelta(minutes=30)
        booking = _create_room_booking(room.RoomID, 'stud_qr1', start, start + timedelta(hours=1))
        token = QRService.attach_token_to_room_booking(booking)

        ok, msg, res = QRService.validate_room_checkin(
            token, booking.RBookID, expected_user_id='stud_qr1'
        )
        assert ok is False
        assert '10 minutes' in msg
        assert res is None

    def test_expired_booking_window_rejected(self, app, make_student, make_room):
        make_student('stud_qr2')
        room = make_room('QR Room 2')
        start = datetime.utcnow() - timedelta(hours=2)
        end = datetime.utcnow() - timedelta(minutes=10)
        booking = _create_room_booking(room.RoomID, 'stud_qr2', start, end)
        token = QRService.attach_token_to_room_booking(booking)

        ok, msg, res = QRService.validate_room_checkin(
            token, booking.RBookID, expected_user_id='stud_qr2'
        )
        assert ok is False
        assert 'expired' in msg.lower()
        assert res is None

    def test_wrong_owner_and_double_redemption_rejected(self, app, make_student, make_room):
        make_student('stud_owner')
        make_student('stud_other')
        room = make_room('QR Room 3')
        start = datetime.utcnow() + timedelta(minutes=5)
        booking = _create_room_booking(room.RoomID, 'stud_owner', start, start + timedelta(hours=1))
        token = QRService.attach_token_to_room_booking(booking)

        ok_other, _, _ = QRService.validate_room_checkin(
            token, booking.RBookID, expected_user_id='stud_other'
        )
        assert ok_other is False

        ok_first, _, redeemed = QRService.validate_room_checkin(
            token, booking.RBookID, expected_user_id='stud_owner'
        )
        assert ok_first is True
        assert redeemed is not None
        assert redeemed.RBookStatus == 'Ongoing'
        assert redeemed.qr_token_redeemed_at is not None

        ok_second, msg_second, _ = QRService.validate_room_checkin(
            token, booking.RBookID, expected_user_id='stud_owner'
        )
        assert ok_second is False
        assert 'already been used' in msg_second.lower()

    def test_event_booking_qr_checkin_contract(self, app, make_student, make_room):
        make_student('stud_ev1')
        room = make_room('QR Event Room')
        start = datetime.utcnow() + timedelta(minutes=5)
        booking = _create_event_booking(room.RoomID, 'stud_ev1', start, start + timedelta(hours=1))
        token = QRService.attach_token_to_event_booking(booking)

        ok, _, redeemed = QRService.validate_event_checkin(
            token, booking.EBookID, expected_user_id='stud_ev1'
        )
        assert ok is True
        assert redeemed is not None
        assert redeemed.EbookStatus == 'Ongoing'


class TestDeviceAPIContracts:
    """Verify Device API Bearer auth and access log payload contracts."""

    def test_device_endpoints_require_valid_bearer_token(self, client):
        bad_headers = {'Authorization': 'Bearer invalid-token'}

        for path in ('/api/roomlist', '/api/rbooklists'):
            assert client.get(path).status_code == 401
            assert client.get(path, headers=bad_headers).status_code == 401

        assert client.post('/api/accesslogs', json={'RoomID': 1, 'Status': 1}).status_code == 401
        assert (
            client.post('/api/accesslogs', json={'RoomID': 1, 'Status': 1}, headers=bad_headers).status_code
            == 401
        )

    def test_post_accesslogs_with_valid_device_token_returns_201(
        self, client, auth_headers, make_student, make_room
    ):
        make_student('stud_dev1')
        room = make_room('Device Room 1')

        resp = client.post(
            '/api/accesslogs',
            headers=auth_headers,
            json={
                'RoomID': room.RoomID,
                'StudID': 'stud_dev1',
                'Status': 1,
            },
        )
        assert resp.status_code == 201
        body = resp.get_json()
        assert body['RoomID'] == room.RoomID
        assert body['StudID'] == 'stud_dev1'
        assert body['Status'] == 1
