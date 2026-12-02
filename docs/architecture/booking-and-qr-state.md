# ARIA Booking & QR Check-In State Machine Contract

> **Source of Truth**: `aria-app/config.py`, `aria-app/website/services/booking_service.py`, `aria-app/website/services/qr_service.py`

---

## 1. Booking Status Lifecycle

Enum `booking_status`: `'Upcoming' | 'Ongoing' | 'Completed' | 'Cancelled'`

- **Active statuses blocking conflicts**: `BOOKING_ACTIVE_STATUSES = ('Upcoming', 'Ongoing')`.
- **Cancelled status**: `BOOKING_CANCELLED_STATUS = 'Cancelled'` (does not block new bookings).

```mermaid
stateDiagram-v2
    [*] --> Upcoming: create_room_booking / create_event_booking
    Upcoming --> Ongoing: QR check-in or face recognition match
    Upcoming --> Cancelled: owner or admin cancellation
    Ongoing --> Completed: booking window ends / completion
    Ongoing --> Cancelled: admin cancellation
```

---

## 2. Booking Creation & Conflict Rules

1. **Duration validation**:
   - `End > Start` required for both `RoomBooking` and `EventBooking`.
   - `RoomBooking` enforces `End - Start <= 2 hours` (`validate_booking_duration(max_hours=2)`).
2. **Transaction locking**:
   - Acquire `SELECT pg_advisory_xact_lock(room_id)` inside the write transaction before checking conflicts.
3. **Cross-table overlap predicate**:
   - A slot `[Start, End]` conflicts if **either** `roombookings` or `eventbookings` has a row for the same `RoomID` with status in `('Upcoming', 'Ongoing')` matching:
     ```sql
     existing.Start <= requested_end AND existing.End >= requested_start
     ```
   - Updates exclude the booking's own `RBookID` or `EBookID`.

---

## 3. QR Check-In Contract (`QRService`)

- **Token generation**: `secrets.token_urlsafe(32)` (never stored in plaintext).
- **Persistence**: Store SHA-256 hex digest in `qr_token_hash`, timestamp in `qr_token_issued_at`, `qr_token_redeemed_at = NULL`.
- **QR payload**: `/checkin/qr?token=<token>&booking_id=<id>&type=<room|event>`.
- **Validation checks (in order)**:
  1. Booking exists (`RBookID` or `EBookID`).
  2. `secrets.compare_digest(booking.qr_token_hash, sha256(token))` is true.
  3. `qr_token_redeemed_at IS NULL` and status is not `'Completed'`.
  4. Status is not `'Cancelled'`.
  5. Owner check: when `expected_user_id` is supplied, `expected_user_id == (booking.StudID or booking.StaffID)`.
  6. Time window check: `booking.Start - 10 minutes <= now <= booking.End` (`QR_EARLY_CHECKIN_MINUTES = 10`).
- **Atomic transition on success**:
  - Set status to `'Ongoing'` and `qr_token_redeemed_at = utcnow()`.
