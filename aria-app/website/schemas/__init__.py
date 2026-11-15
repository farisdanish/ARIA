"""Validation schemas using Marshmallow."""
from .announcement_schema import AnnouncementCreateSchema, AnnouncementSchema
from .booking_schema import EventBookingCreateSchema, EventBookingSchema, RoomBookingCreateSchema, RoomBookingSchema
from .room_schema import RoomCreateSchema, RoomSchema, RoomUpdateSchema

__all__ = [
    'AnnouncementSchema',
    'AnnouncementCreateSchema',
    'RoomSchema',
    'RoomCreateSchema',
    'RoomUpdateSchema',
    'RoomBookingSchema',
    'RoomBookingCreateSchema',
    'EventBookingSchema',
    'EventBookingCreateSchema',
]

