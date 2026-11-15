"""Face recognition models."""
from sqlalchemy import Column, ForeignKey, Integer, String, Text

from .base import db


class RegisteredFace(db.Model):
    """Registered face model."""
    __tablename__ = 'registeredfaces'

    FaceID = Column(Integer, primary_key=True, autoincrement=True)
    FaceIMG = Column(Text, nullable=False)  # Paths to face images
    EmbeddingsJSON = Column(Text, nullable=True)
    StudID = Column(String(50), ForeignKey('student.StudID'), nullable=True)
    StaffID = Column(String(50), ForeignKey('staff.StaffID'), nullable=True)
    GuestID = Column(String(50), ForeignKey('guest_user.GuestID'), nullable=True)

    def __repr__(self):
        user_id = self.StudID or self.StaffID or self.GuestID
        return f'<RegisteredFace {self.FaceID}: {user_id}>'
