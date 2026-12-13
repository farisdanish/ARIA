-- ARIA PostgreSQL Baseline Schema (idempotent SQLx migration)
-- Equivalent to Alembic revisions: 6ebe711cac35, a1b2c3d4e5f6, b2c3d4e5f6a7, c3d4e5f6a7b8.
-- Safe to run on both fresh databases and existing Alembic-migrated production databases.

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'guest_user_status') THEN
        CREATE TYPE guest_user_status AS ENUM ('pending', 'enrolling', 'ready', 'expired');
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'account_status') THEN
        CREATE TYPE account_status AS ENUM ('Pending', 'Approved', 'Rejected');
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'room_status') THEN
        CREATE TYPE room_status AS ENUM ('Available', 'Occupied', 'Maintenance');
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'booking_status') THEN
        CREATE TYPE booking_status AS ENUM ('Upcoming', 'Ongoing', 'Completed', 'Cancelled');
    END IF;
END
$$;

CREATE TABLE IF NOT EXISTS admin (
    "AdminID" VARCHAR(50) NOT NULL PRIMARY KEY,
    "AdminPassword" VARCHAR(255) NOT NULL,
    "AdminName" VARCHAR(255) NOT NULL,
    "AdminEmail" VARCHAR(255) NOT NULL,
    "AdminContactNum" VARCHAR(20) NOT NULL
);

CREATE TABLE IF NOT EXISTS guest_user (
    "GuestID" VARCHAR(50) NOT NULL PRIMARY KEY,
    "TokenHash" VARCHAR(64) NOT NULL,
    "CreatedAt" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "ExpiresAt" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "Status" guest_user_status NOT NULL,
    "LastRecognizedAt" TIMESTAMP WITHOUT TIME ZONE NULL,
    "LastRecognitionResult" BOOLEAN NULL,
    "LastRecognitionConfidence" DOUBLE PRECISION NULL
);

CREATE TABLE IF NOT EXISTS staff (
    "StaffID" VARCHAR(50) NOT NULL PRIMARY KEY,
    "StaffPassword" VARCHAR(255) NOT NULL,
    "StaffName" VARCHAR(255) NOT NULL,
    "StaffEmail" VARCHAR(255) NOT NULL,
    "StaffContactNum" VARCHAR(20) NOT NULL,
    "AccountStatus" account_status NOT NULL
);

CREATE TABLE IF NOT EXISTS student (
    "StudID" VARCHAR(50) NOT NULL PRIMARY KEY,
    "StudPassword" VARCHAR(255) NOT NULL,
    "StudName" VARCHAR(255) NOT NULL,
    "StudEmail" VARCHAR(255) NOT NULL,
    "StudContactNum" VARCHAR(20) NOT NULL,
    "AccountStatus" account_status NOT NULL
);

CREATE TABLE IF NOT EXISTS announcement (
    "AnnounceID" SERIAL PRIMARY KEY,
    "AdminID" VARCHAR(50) NOT NULL REFERENCES admin("AdminID"),
    "PostDate" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "Title" VARCHAR(255) NOT NULL,
    "Content" TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS feedback (
    "FeedbackID" SERIAL PRIMARY KEY,
    "StudID" VARCHAR(50) NULL REFERENCES student("StudID"),
    "StaffID" VARCHAR(50) NULL REFERENCES staff("StaffID"),
    "Subject" VARCHAR(255) NOT NULL,
    "Content" TEXT NOT NULL,
    "PostDate" TIMESTAMP WITHOUT TIME ZONE NOT NULL
);

CREATE TABLE IF NOT EXISTS registeredfaces (
    "FaceID" SERIAL PRIMARY KEY,
    "FaceIMG" TEXT NOT NULL,
    "EmbeddingsJSON" TEXT NULL,
    "StudID" VARCHAR(50) NULL REFERENCES student("StudID"),
    "StaffID" VARCHAR(50) NULL REFERENCES staff("StaffID"),
    "GuestID" VARCHAR(50) NULL REFERENCES guest_user("GuestID")
);

CREATE TABLE IF NOT EXISTS roomlist (
    "RoomID" SERIAL PRIMARY KEY,
    "AdminID" VARCHAR(50) NULL REFERENCES admin("AdminID"),
    "RoomName" VARCHAR(255) NOT NULL UNIQUE,
    "roomIMG" VARCHAR(500) NULL,
    "RoomInfo" TEXT NULL,
    "RoomType" VARCHAR(100) NULL,
    "RoomStatus" room_status NOT NULL
);

CREATE TABLE IF NOT EXISTS report (
    "ReportID" SERIAL PRIMARY KEY,
    "StudID" VARCHAR(50) NULL REFERENCES student("StudID"),
    "StaffID" VARCHAR(50) NULL REFERENCES staff("StaffID"),
    "Subject" VARCHAR(255) NULL,
    "Content" TEXT NULL,
    "PostDate" TIMESTAMP WITHOUT TIME ZONE NULL,
    "ReportTitle" VARCHAR(255) NULL,
    "RoomID" INTEGER NULL REFERENCES roomlist("RoomID"),
    "totalNumBookings" INTEGER NULL DEFAULT 0,
    "totalHoursBooked" DOUBLE PRECISION NULL DEFAULT 0.0,
    "MonthYear" DATE NULL
);

ALTER TABLE report ADD COLUMN IF NOT EXISTS "ReportTitle" VARCHAR(255) NULL;
ALTER TABLE report ADD COLUMN IF NOT EXISTS "RoomID" INTEGER NULL;
ALTER TABLE report ADD COLUMN IF NOT EXISTS "totalNumBookings" INTEGER NULL DEFAULT 0;
ALTER TABLE report ADD COLUMN IF NOT EXISTS "totalHoursBooked" DOUBLE PRECISION NULL DEFAULT 0.0;
ALTER TABLE report ADD COLUMN IF NOT EXISTS "MonthYear" DATE NULL;
ALTER TABLE report ALTER COLUMN "Subject" DROP NOT NULL;
ALTER TABLE report ALTER COLUMN "Content" DROP NOT NULL;
ALTER TABLE report ALTER COLUMN "PostDate" DROP NOT NULL;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM information_schema.table_constraints
        WHERE table_name = 'report'
          AND constraint_type = 'FOREIGN KEY'
          AND constraint_name = 'fk_report_room_id'
    ) AND NOT EXISTS (
        SELECT 1
        FROM information_schema.key_column_usage
        WHERE table_name = 'report'
          AND column_name = 'RoomID'
    ) THEN
        ALTER TABLE report
            ADD CONSTRAINT fk_report_room_id
            FOREIGN KEY ("RoomID") REFERENCES roomlist("RoomID");
    END IF;
END
$$;

CREATE TABLE IF NOT EXISTS eventbookings (
    "EBookID" SERIAL PRIMARY KEY,
    "RoomID" INTEGER NOT NULL REFERENCES roomlist("RoomID"),
    "StudID" VARCHAR(50) NULL REFERENCES student("StudID"),
    "StaffID" VARCHAR(50) NULL REFERENCES staff("StaffID"),
    "Start" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "End" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "Purpose" TEXT NOT NULL,
    "AddDetail" TEXT NULL,
    "EbookStatus" booking_status NOT NULL,
    "CheckInMethod" VARCHAR(50) NOT NULL,
    "qr_token_hash" VARCHAR(128) NULL,
    "qr_token_issued_at" TIMESTAMP WITHOUT TIME ZONE NULL,
    "qr_token_redeemed_at" TIMESTAMP WITHOUT TIME ZONE NULL
);

CREATE TABLE IF NOT EXISTS roomaccesslog (
    "rmaID" SERIAL PRIMARY KEY,
    "RoomID" INTEGER NOT NULL REFERENCES roomlist("RoomID"),
    "StudID" VARCHAR(50) NULL REFERENCES student("StudID"),
    "StaffID" VARCHAR(50) NULL REFERENCES staff("StaffID"),
    "Status" INTEGER NOT NULL,
    "Timestamp" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "event_id" VARCHAR(128) NULL
);

ALTER TABLE roomaccesslog ADD COLUMN IF NOT EXISTS "event_id" VARCHAR(128) NULL;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'uq_roomaccesslog_event_id'
          AND conrelid = 'roomaccesslog'::regclass
    ) THEN
        ALTER TABLE roomaccesslog
            ADD CONSTRAINT uq_roomaccesslog_event_id UNIQUE ("event_id");
    END IF;
END
$$;

CREATE TABLE IF NOT EXISTS roombookings (
    "RBookID" SERIAL PRIMARY KEY,
    "RoomID" INTEGER NOT NULL REFERENCES roomlist("RoomID"),
    "StudID" VARCHAR(50) NULL REFERENCES student("StudID"),
    "StaffID" VARCHAR(50) NULL REFERENCES staff("StaffID"),
    "Start" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "End" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "Purpose" TEXT NOT NULL,
    "RBookStatus" booking_status NOT NULL,
    "CheckInMethod" VARCHAR(50) NOT NULL,
    "qr_token_hash" VARCHAR(128) NULL,
    "qr_token_issued_at" TIMESTAMP WITHOUT TIME ZONE NULL,
    "qr_token_redeemed_at" TIMESTAMP WITHOUT TIME ZONE NULL
);

CREATE TABLE IF NOT EXISTS demo_visit_log (
    "id" SERIAL PRIMARY KEY,
    "Timestamp" TIMESTAMP WITHOUT TIME ZONE NOT NULL,
    "GuestID" VARCHAR(50) NOT NULL,
    "Action" VARCHAR(50) NOT NULL,
    "Message" VARCHAR(255) NOT NULL,
    "IPAddress" VARCHAR(45) NULL
);

CREATE TABLE IF NOT EXISTS device_tokens (
    "id" SERIAL PRIMARY KEY,
    "room_id" INTEGER NOT NULL REFERENCES roomlist("RoomID") ON DELETE CASCADE,
    "token_hash" VARCHAR(64) NOT NULL UNIQUE,
    "label" VARCHAR(120) NOT NULL DEFAULT '',
    "revoked_at" TIMESTAMP WITHOUT TIME ZONE NULL,
    "created_at" TIMESTAMP WITHOUT TIME ZONE NOT NULL DEFAULT CURRENT_TIMESTAMP
);
