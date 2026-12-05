#!/usr/bin/env python3
"""
ARIA Pi Simulator - Pure Authenticated HTTP Device API Client.
Mimics a Raspberry Pi by polling room bookings and door status over HTTP
and submitting idempotent access events without any direct Redis/Valkey dependency.
"""
from __future__ import annotations

import logging
import time
from datetime import datetime

import cv2

from client.api_client import APIClient
from client.config import ClientConfig
from client.face_recognition import FaceRecognizer
from client.hardware import DoorController
from client.room_monitor import RoomMonitor

logger = logging.getLogger("PiSimulator")


class PiSimulator:
    """HTTP-only Raspberry Pi edge simulator."""

    def __init__(self, room_id: int = 1) -> None:
        self.room_id = room_id
        self.api_client = APIClient()
        self.face_recognizer = FaceRecognizer()
        self.door_controller = DoorController()
        self.monitor = RoomMonitor(self.api_client, room_id=room_id)
        self._unlocked_bookings: set[int] = set()

    def setup(self) -> bool:
        """Initialize components and download face models over HTTP."""
        logging.basicConfig(
            level=logging.INFO,
            format="%(asctime)s - %(name)s - %(levelname)s - %(message)s",
        )
        logger.info("Starting ARIA Pi Simulator (pure HTTP mode) for room %s...", self.room_id)

        faces_db = ClientConfig.FACES_DB_FILE
        embeddings = ClientConfig.FACES_EMBEDDINGS_FILE

        if not faces_db.exists() or not embeddings.exists():
            logger.info("Downloading models from server over HTTP...")
            self.api_client.get_face_database(str(faces_db))
            self.api_client.get_face_embeddings(str(embeddings))

        if not self.face_recognizer.load_model():
            logger.warning("Face recognition model unavailable; door-status polling remains active.")

        logger.info("Simulator setup complete.")
        return True

    def poll_once(self) -> bool:
        """Run one pure-HTTP poll cycle: check QR door-status unlock, then active booking face match."""
        door_status = self.api_client.get_door_status(self.room_id)
        if door_status and door_status.get("unlock"):
            booking_id = door_status.get("booking_id")
            if booking_id not in self._unlocked_bookings:
                logger.info(
                    "HTTP door-status unlock granted for room %s (reason=%s, booking=%s).",
                    self.room_id,
                    door_status.get("reason"),
                    booking_id,
                )
                self.door_controller.unlock()
                if booking_id is not None:
                    self._unlocked_bookings.add(int(booking_id))
                return True

        bookings = self.api_client.get_room_bookings()
        current_booking = self.monitor.get_current_booking(bookings)
        if not current_booking:
            return False

        booking_id = int(current_booking["RBookID"])
        if booking_id in self._unlocked_bookings:
            return False

        expected_user = self.monitor.get_expected_user(current_booking)
        if not expected_user:
            return False

        test_dir = ClientConfig.TEST_IMAGES_PATH
        if not test_dir.exists():
            return False

        for img_path in sorted(test_dir.glob("*.jpg")):
            frame = cv2.imread(str(img_path))
            if frame is None:
                continue

            face, _, _, _, _ = self.face_recognizer.get_face(frame)
            if face is None:
                continue

            identity, _confidence = self.face_recognizer.recognize_face(face, expected_user)
            if identity == expected_user:
                event_id = f"sim-{self.room_id}-{booking_id}-{expected_user}"
                stud_id = current_booking.get("StudID")
                staff_id = current_booking.get("StaffID")
                ok = self.api_client.post_access_event(
                    event_id=event_id,
                    room_id=self.room_id,
                    stud_id=stud_id,
                    staff_id=staff_id,
                    status=1,
                    timestamp=datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
                )
                if ok:
                    logger.info("HTTP match logged for %s in room %s; unlocking door.", expected_user, self.room_id)
                    self.door_controller.unlock()
                    self._unlocked_bookings.add(booking_id)
                    return True
        return False

    def run(self) -> None:
        if not self.setup():
            return
        try:
            while True:
                self.poll_once()
                time.sleep(ClientConfig.BOOKING_CHECK_INTERVAL)
        except KeyboardInterrupt:
            logger.info("Shutting down simulator...")


if __name__ == "__main__":
    PiSimulator().run()
