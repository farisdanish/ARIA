"""Add roomaccesslog.event_id and device_tokens table.

Revision ID: c3d4e5f6a7b8
Revises: b2c3d4e5f6a7
Create Date: 2026-12-05 13:40:00.000000
"""

from alembic import op
import sqlalchemy as sa


# revision identifiers, used by Alembic.
revision = "c3d4e5f6a7b8"
down_revision = "b2c3d4e5f6a7"
branch_labels = None
depends_on = None


def upgrade():
    op.add_column(
        "roomaccesslog",
        sa.Column("event_id", sa.String(length=128), nullable=True),
    )
    op.create_unique_constraint(
        "uq_roomaccesslog_event_id",
        "roomaccesslog",
        ["event_id"],
    )

    op.create_table(
        "device_tokens",
        sa.Column("id", sa.Integer(), primary_key=True, autoincrement=True),
        sa.Column(
            "room_id",
            sa.Integer(),
            sa.ForeignKey("roomlist.RoomID", ondelete="CASCADE"),
            nullable=False,
        ),
        sa.Column("token_hash", sa.String(length=64), nullable=False, unique=True),
        sa.Column(
            "label",
            sa.String(length=120),
            nullable=False,
            server_default="",
        ),
        sa.Column("revoked_at", sa.DateTime(), nullable=True),
        sa.Column(
            "created_at",
            sa.DateTime(),
            nullable=False,
            server_default=sa.text("CURRENT_TIMESTAMP"),
        ),
    )


def downgrade():
    op.drop_table("device_tokens")
    op.drop_constraint("uq_roomaccesslog_event_id", "roomaccesslog", type_="unique")
    op.drop_column("roomaccesslog", "event_id")
