"""Route blueprints."""
from .announcements import announcements
from .auth import auth
from .bookings import bookings
from .demo import demo_bp
from .face import facenet
from .home import home
from .rooms import rooms

__all__ = ['demo_bp', 'home', 'auth', 'facenet', 'announcements', 'rooms', 'bookings']
