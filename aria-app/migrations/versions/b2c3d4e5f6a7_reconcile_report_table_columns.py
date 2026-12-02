"""reconcile report table columns

Revision ID: b2c3d4e5f6a7
Revises: a1b2c3d4e5f6
Create Date: 2026-12-02 19:48:00.000000

"""
from alembic import op
import sqlalchemy as sa

# revision identifiers, used by Alembic.
revision = 'b2c3d4e5f6a7'
down_revision = 'a1b2c3d4e5f6'
branch_labels = None
depends_on = None


def upgrade():
    conn = op.get_bind()
    inspector = sa.inspect(conn)
    existing_cols = {c['name'] for c in inspector.get_columns('report')}
    existing_fk_cols = {
        tuple(fk.get('constrained_columns') or [])
        for fk in inspector.get_foreign_keys('report')
    }

    with op.batch_alter_table('report') as batch_op:
        if 'ReportTitle' not in existing_cols:
            batch_op.add_column(sa.Column('ReportTitle', sa.String(length=255), nullable=True))
        if 'RoomID' not in existing_cols:
            batch_op.add_column(sa.Column('RoomID', sa.Integer(), nullable=True))
        if ('RoomID',) not in existing_fk_cols:
            batch_op.create_foreign_key(
                'fk_report_room_id',
                'roomlist',
                ['RoomID'],
                ['RoomID'],
            )
        if 'totalNumBookings' not in existing_cols:
            batch_op.add_column(
                sa.Column('totalNumBookings', sa.Integer(), server_default='0', nullable=True)
            )
        if 'totalHoursBooked' not in existing_cols:
            batch_op.add_column(
                sa.Column('totalHoursBooked', sa.Float(), server_default='0.0', nullable=True)
            )
        if 'MonthYear' not in existing_cols:
            batch_op.add_column(sa.Column('MonthYear', sa.Date(), nullable=True))

        batch_op.alter_column(
            'Subject',
            existing_type=sa.String(length=255),
            nullable=True,
        )
        batch_op.alter_column(
            'Content',
            existing_type=sa.Text(),
            nullable=True,
        )
        batch_op.alter_column(
            'PostDate',
            existing_type=sa.DateTime(),
            nullable=True,
        )


def downgrade():
    conn = op.get_bind()
    inspector = sa.inspect(conn)
    existing_cols = {c['name'] for c in inspector.get_columns('report')}
    existing_fks = {fk['name'] for fk in inspector.get_foreign_keys('report') if fk.get('name')}

    with op.batch_alter_table('report') as batch_op:
        batch_op.alter_column(
            'PostDate',
            existing_type=sa.DateTime(),
            nullable=False,
        )
        batch_op.alter_column(
            'Content',
            existing_type=sa.Text(),
            nullable=False,
        )
        batch_op.alter_column(
            'Subject',
            existing_type=sa.String(length=255),
            nullable=False,
        )
        if 'fk_report_room_id' in existing_fks:
            batch_op.drop_constraint('fk_report_room_id', type_='foreignkey')
        if 'MonthYear' in existing_cols:
            batch_op.drop_column('MonthYear')
        if 'totalHoursBooked' in existing_cols:
            batch_op.drop_column('totalHoursBooked')
        if 'totalNumBookings' in existing_cols:
            batch_op.drop_column('totalNumBookings')
        if 'RoomID' in existing_cols:
            batch_op.drop_column('RoomID')
        if 'ReportTitle' in existing_cols:
            batch_op.drop_column('ReportTitle')
