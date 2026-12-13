-- Secondary indexes for ARIA booking conflict checks, dashboards, calendar queries, and scheduler sweeps.

CREATE INDEX IF NOT EXISTS idx_roombookings_room_window
    ON roombookings ("RoomID", "Start", "End");

CREATE INDEX IF NOT EXISTS idx_roombookings_stud_id
    ON roombookings ("StudID")
    WHERE "StudID" IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_roombookings_staff_id
    ON roombookings ("StaffID")
    WHERE "StaffID" IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_roombookings_status_end
    ON roombookings ("RBookStatus", "End");

CREATE INDEX IF NOT EXISTS idx_eventbookings_room_window
    ON eventbookings ("RoomID", "Start", "End");

CREATE INDEX IF NOT EXISTS idx_eventbookings_stud_id
    ON eventbookings ("StudID")
    WHERE "StudID" IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_eventbookings_staff_id
    ON eventbookings ("StaffID")
    WHERE "StaffID" IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_eventbookings_status_end
    ON eventbookings ("EbookStatus", "End");

CREATE INDEX IF NOT EXISTS idx_roomaccesslog_room_ts
    ON roomaccesslog ("RoomID", "Timestamp" DESC);

CREATE INDEX IF NOT EXISTS idx_registeredfaces_stud_id
    ON registeredfaces ("StudID")
    WHERE "StudID" IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_registeredfaces_staff_id
    ON registeredfaces ("StaffID")
    WHERE "StaffID" IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_announcement_post_date
    ON announcement ("PostDate" DESC);
