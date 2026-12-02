# ARIA Frozen Database Schema Contract

> **Source of Truth**: `aria-app/website/models/` + `aria-app/migrations/versions/` (`6ebe711cac35`, `a1b2c3d4e5f6`, `b2c3d4e5f6a7`)  
> **Migration Rule**: Preserve all table names, PostgreSQL `ENUM` types, and PascalCase/mixed-case column names verbatim during the Laravel Rust migration.

---

## 1. PostgreSQL Enum Types

| Enum Name | Values | Used By |
| :--- | :--- | :--- |
| `account_status` | `'Pending'`, `'Approved'`, `'Rejected'` | `student.AccountStatus`, `staff.AccountStatus` |
| `room_status` | `'Available'`, `'Occupied'`, `'Maintenance'` | `roomlist.RoomStatus` |
| `booking_status` | `'Upcoming'`, `'Ongoing'`, `'Completed'`, `'Cancelled'` | `roombookings.RBookStatus`, `eventbookings.EbookStatus` |
| `guest_user_status` | `'pending'`, `'enrolling'`, `'ready'`, `'expired'` | `guest_user.Status` |

---

## 2. Tables & Columns (13 Application Tables)

### `admin`
- `AdminID` `VARCHAR(50)` PK
- `AdminPassword` `VARCHAR(255)` NOT NULL (bcrypt hash)
- `AdminName` `VARCHAR(255)` NOT NULL
- `AdminEmail` `VARCHAR(255)` NOT NULL
- `AdminContactNum` `VARCHAR(20)` NOT NULL

### `student`
- `StudID` `VARCHAR(50)` PK
- `StudPassword` `VARCHAR(255)` NOT NULL (bcrypt hash)
- `StudName` `VARCHAR(255)` NOT NULL
- `StudEmail` `VARCHAR(255)` NOT NULL
- `StudContactNum` `VARCHAR(20)` NOT NULL
- `AccountStatus` `account_status` NOT NULL DEFAULT `'Pending'`

### `staff`
- `StaffID` `VARCHAR(50)` PK
- `StaffPassword` `VARCHAR(255)` NOT NULL (bcrypt hash)
- `StaffName` `VARCHAR(255)` NOT NULL
- `StaffEmail` `VARCHAR(255)` NOT NULL
- `StaffContactNum` `VARCHAR(20)` NOT NULL
- `AccountStatus` `account_status` NOT NULL DEFAULT `'Pending'`

### `guest_user`
- `GuestID` `VARCHAR(50)` PK
- `TokenHash` `VARCHAR(64)` NOT NULL
- `CreatedAt` `TIMESTAMP` NOT NULL
- `ExpiresAt` `TIMESTAMP` NOT NULL
- `Status` `guest_user_status` NOT NULL DEFAULT `'pending'`
- `LastRecognizedAt` `TIMESTAMP` NULL
- `LastRecognitionResult` `BOOLEAN` NULL
- `LastRecognitionConfidence` `DOUBLE PRECISION` NULL

### `roomlist`
- `RoomID` `SERIAL` PK
- `AdminID` `VARCHAR(50)` NULL FK → `admin.AdminID`
- `RoomName` `VARCHAR(255)` NOT NULL UNIQUE
- `roomIMG` `VARCHAR(500)` NULL
- `RoomInfo` `TEXT` NULL
- `RoomType` `VARCHAR(100)` NULL
- `RoomStatus` `room_status` NOT NULL DEFAULT `'Available'`

### `roombookings`
- `RBookID` `SERIAL` PK
- `RoomID` `INTEGER` NOT NULL FK → `roomlist.RoomID`
- `StudID` `VARCHAR(50)` NULL FK → `student.StudID`
- `StaffID` `VARCHAR(50)` NULL FK → `staff.StaffID`
- `Start` `TIMESTAMP` NOT NULL
- `End` `TIMESTAMP` NOT NULL
- `Purpose` `TEXT` NOT NULL
- `RBookStatus` `booking_status` NOT NULL DEFAULT `'Upcoming'`
- `CheckInMethod` `VARCHAR(50)` NOT NULL DEFAULT `'QR'`
- `qr_token_hash` `VARCHAR(128)` NULL
- `qr_token_issued_at` `TIMESTAMP` NULL
- `qr_token_redeemed_at` `TIMESTAMP` NULL

### `eventbookings`
- `EBookID` `SERIAL` PK
- `RoomID` `INTEGER` NOT NULL FK → `roomlist.RoomID`
- `StudID` `VARCHAR(50)` NULL FK → `student.StudID`
- `StaffID` `VARCHAR(50)` NULL FK → `staff.StaffID`
- `Start` `TIMESTAMP` NOT NULL
- `End` `TIMESTAMP` NOT NULL
- `Purpose` `TEXT` NOT NULL
- `AddDetail` `TEXT` NULL
- `EbookStatus` `booking_status` NOT NULL DEFAULT `'Upcoming'`
- `CheckInMethod` `VARCHAR(50)` NOT NULL DEFAULT `'QR'`
- `qr_token_hash` `VARCHAR(128)` NULL
- `qr_token_issued_at` `TIMESTAMP` NULL
- `qr_token_redeemed_at` `TIMESTAMP` NULL

### `roomaccesslog`
- `rmaID` `SERIAL` PK
- `RoomID` `INTEGER` NOT NULL FK → `roomlist.RoomID`
- `StudID` `VARCHAR(50)` NULL FK → `student.StudID`
- `StaffID` `VARCHAR(50)` NULL FK → `staff.StaffID`
- `Status` `INTEGER` NOT NULL (`0` = denied, `1` = granted)
- `Timestamp` `TIMESTAMP` NOT NULL

### `registeredfaces`
- `FaceID` `SERIAL` PK
- `FaceIMG` `TEXT` NOT NULL
- `EmbeddingsJSON` `TEXT` NULL
- `StudID` `VARCHAR(50)` NULL FK → `student.StudID`
- `StaffID` `VARCHAR(50)` NULL FK → `staff.StaffID`
- `GuestID` `VARCHAR(50)` NULL FK → `guest_user.GuestID`

### `announcement`
- `AnnounceID` `SERIAL` PK
- `AdminID` `VARCHAR(50)` NOT NULL FK → `admin.AdminID`
- `PostDate` `TIMESTAMP` NOT NULL
- `Title` `VARCHAR(255)` NOT NULL
- `Content` `TEXT` NOT NULL

### `feedback`
- `FeedbackID` `SERIAL` PK
- `StudID` `VARCHAR(50)` NULL FK → `student.StudID`
- `StaffID` `VARCHAR(50)` NULL FK → `staff.StaffID`
- `Subject` `VARCHAR(255)` NOT NULL
- `Content` `TEXT` NOT NULL
- `PostDate` `TIMESTAMP` NOT NULL

### `report`
- `ReportID` `SERIAL` PK
- `ReportTitle` `VARCHAR(255)` NULL
- `RoomID` `INTEGER` NULL FK → `roomlist.RoomID`
- `totalNumBookings` `INTEGER` NULL DEFAULT `0`
- `totalHoursBooked` `DOUBLE PRECISION` NULL DEFAULT `0.0`
- `MonthYear` `DATE` NULL
- `StudID` `VARCHAR(50)` NULL FK → `student.StudID`
- `StaffID` `VARCHAR(50)` NULL FK → `staff.StaffID`
- `Subject` `VARCHAR(255)` NULL
- `Content` `TEXT` NULL
- `PostDate` `TIMESTAMP` NULL

### `demo_visit_log`
- `id` `SERIAL` PK
- `Timestamp` `TIMESTAMP` NOT NULL
- `GuestID` `VARCHAR(50)` NOT NULL
- `Action` `VARCHAR(50)` NOT NULL
- `Message` `VARCHAR(255)` NOT NULL
- `IPAddress` `VARCHAR(45)` NULL

---

## 3. PostgreSQL Advisory Lock Convention

Before creating or updating a booking for `room_id`, the transaction MUST acquire:

```sql
SELECT pg_advisory_xact_lock(:room_id);
```

- Key namespace: integer `RoomID` (`bigint` cast).
- Scope: transaction-scoped (`xact`), automatically released on `COMMIT` or `ROLLBACK`.
- Guarded invariant: prevents simultaneous transactions from passing the `roombookings` + `eventbookings` overlap check for the same room.
