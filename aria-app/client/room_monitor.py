"""
Room booking monitor and access control logic.
"""
import logging
from datetime import datetime

logger = logging.getLogger(__name__)


class RoomMonitor:
    """Monitor room bookings and manage access."""
    
    def __init__(self, api_client, room_id: int):
        """
        Initialize room monitor.
        
        Args:
            api_client: APIClient instance
            room_id: Room ID to monitor
        """
        self.api_client = api_client
        self.room_id = room_id
        self.current_booking: dict | None = None
    
    def get_current_booking(self, bookings: list[dict]) -> dict | None:
        """
        Get current active booking for the room.
        
        Args:
            bookings: List of all bookings
            
        Returns:
            Current booking dict or None
        """
        now = datetime.now().strftime("%Y-%m-%dT%H:%M:%S")
        
        for booking in bookings:
            if booking.get('RoomID') != self.room_id:
                continue
            
            start = booking.get('Start')
            end = booking.get('End')
            
            if start and end and start <= now < end:
                # Check if booking is active
                status = booking.get('RBookStatus', '')
                if status in ['Upcoming', 'Ongoing']:
                    return booking
        
        return None
    
    def get_expected_user(self, booking: dict) -> str | None:
        """
        Get expected user ID from booking.
        
        Returns:
            User ID (StudID or StaffID) or None
        """
        stud_id = booking.get('StudID')
        staff_id = booking.get('StaffID')
        return stud_id or staff_id
    
    def refresh_data(self) -> dict:
        """
        Refresh data from API.
        
        Returns:
            Dictionary with bookings and rooms
        """
        logger.info("Refreshing data from API...")
        
        data = {
            'bookings': self.api_client.get_room_bookings(),
            'rooms': self.api_client.get_rooms()
        }
        
        logger.info(f"Data refreshed: {len(data['bookings'])} bookings")
        
        return data
