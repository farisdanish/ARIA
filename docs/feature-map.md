# ARIA Feature Map

## Seeded Test Accounts (`aria-app/seed.py`)

| Role | ID (`userID`) | Password (`userPassword`) | Email | Status | Landing Route |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Admin** | `admin1` | `admin123` | `admin@aria.com` | Active | `/homeAdmin` |
| **Student** | `stud1` | `stud123` | `john@student.com` | `Approved` | `/homeStud` |
| **Staff** | `staff1` | `staff123` | `jane@staff.com` | `Approved` | `/homeStaff` |

Seeded rooms: `Meeting Room A`, `Lab 101` (`Normal Room`), `Grand Hall`, `Seminar Hall B` (`Event Room`).

### Live Browser Walkthrough (for Agents)
- **Base URL**: `https://aria.farisantoni.com` (production) or `http://127.0.0.1:8001` (local `aria-rust`).
- **Health check**: `GET /health/ready` → `{"status":"ready","postgres":"ok","valkey":"ok"}`.
- **Public pages (no login)**: `/` (landing), `/demo` (interactive demo), `/login`, `/RegisterSelect`, `/studRegister`, `/staffRegister`.
- **Sign in**: Navigate to `/login`, fill `userID` and `userPassword` from the table above, and submit. Sign out via the UI logout button (`POST /logout` with CSRF token).
- **Student flow (`stud1`)**: `/homeStud` → `/MyBookings` (create/update/cancel room booking, view QR check-in) → `/profile` → `/feedback`.
- **Staff flow (`staff1`)**: `/homeStaff` → `/MyBookings` (room & event bookings) → `/profile`.
- **Admin flow (`admin1`)**: `/homeAdmin` → `/ManageRooms` → `/ManageRBookings` → `/ManageEBookings` → `/ManageAnnouncements` → `/ManageFaces` → `/ViewRoomAccessLog` → `/ManageReport` → `/ViewFeedback` → `/ManageDemoLogs`.

---

## Route & `.aria.html` Template Map

### Public & Authentication (`ui_group="public"`)
| Route | Methods | Handler | Templates (Legacy / ARIA) |
| :--- | :--- | :--- | :--- |
| `/` | `GET` | `website/routes/home.py` (`/` also in `views.py`) | `home.html` / `home.aria.html` |
| `/login` | `GET, POST` | `website/routes/auth.py` | `login.html` / `login.aria.html` (`auth_base*.html`) |
| `/logout` | `GET` | `website/routes/auth.py` | Redirects after session clear |
| `/RegisterSelect`, `/studRegister`, `/staffRegister` | `GET, POST` | `website/routes/auth.py` | `registerSelect*.html`, `register*.html`, `registerStaff*.html` |
| `/api/auth/check-id` | `GET` | `website/routes/auth.py` | JSON availability check |
| `/demo`, `/demo/*` | `GET, POST` | `website/routes/demo.py` | `demo.html` / `demo.aria.html` |

### Student & Staff Dashboards / Bookings (`ui_group="dashboards"`)
| Route | Methods | Handler | Templates (Legacy / ARIA) |
| :--- | :--- | :--- | :--- |
| `/homeStud` | `GET` | `website/routes/home.py` | `homeStud.html` / `homeStud.aria.html` |
| `/homeStaff` | `GET` | `website/routes/home.py` | `homeStaff.html` / `homeStaff.aria.html` |
| `/MyBookings` | `GET, POST` | `website/routes/bookings.py` | `studBookings*.html` / `staffBookings*.html` |
| `/AddRBook`, `/AddEBook`, `/updateRBook/`, `/updateEBook/`, `/cancel-booking/<booking_type>/<booking_id>`, `/filter-bookings` | `GET, POST` | `website/routes/bookings.py` | Uses `partials/_booking_modals*.html`, `_room_bookings_table*.html`, `_event_bookings_table*.html` |
| `/checkin/qr` | `GET, POST` | `website/routes/bookings.py` | `checkin_qr.html` / `checkin_qr.aria.html` |
| `/rooms/discovery` | `GET` | `website/routes/rooms.py` | `partials/_room_discovery_list*.html` |
| `/announcements/feed`, `/announcements/view/<announce_id>` | `GET` | `website/routes/announcements.py` | `partials/_announcement_list*.html` |
| `/profile`, `/settings`, `/feedback` | `GET, POST` | `website/routes/home.py` | `profile*.html`, `Feedback*.html` |
| `/api/ui/pulse`, `/toast-partial` | `GET` | `website/routes/home.py` | UI polling & toast partial (`partials/_toast.html`) |

### Admin Management & Biometrics (`ui_group="admin"`)
| Route | Methods | Handler | Templates (Legacy / ARIA) |
| :--- | :--- | :--- | :--- |
| `/homeAdmin` | `GET` | `website/routes/home.py` | `homeAdmin.html` / `homeAdmin.aria.html` |
| `/ManageRooms`, `/updateRoom/`, `/deleteRoom/<room_id>/` | `GET, POST` | `website/routes/rooms.py` | `manageRoom.html` / `manageRoom.aria.html` |
| `/ManageRBookings`, `/adminAddRBook`, `/deleteRBook/<booking_id>/` | `GET, POST` | `website/routes/bookings.py` | `manageRBooking*.html`, `adminAddRBook*.html` |
| `/ManageEBookings`, `/adminAddEBook`, `/deleteEBook/<booking_id>/` | `GET, POST` | `website/routes/bookings.py` | `manageEBooking*.html`, `adminAddEBook*.html` |
| `/ManageAnnouncements`, `/updateAnnounce/`, `/delete-announcement` | `GET, POST` | `website/routes/announcements.py` | `manageAnnounce.html` / `manageAnnounce.aria.html` |
| `/register_face`, `/register_face_upload`, `/train_data`, `/ManageFaces`, `/face_samples/<sample_path>`, `/face_recog`, `/process_scanner_frame` | `GET, POST` | `website/routes/face.py` | `faceRegister*.html`, `manageFaces*.html` |
| `/ViewRoomAccessLog`, `/deleteRAccessLog/<rma_id>/`, `/ManageReport`, `/deleteReport/<report_id>`, `/getReport`, `/ViewFeedback` | `GET, POST` | `website/routes/home.py` | `AccessLogView*.html`, `ManageReport*.html`, `ViewFeedback*.html` |
| `/ManageDemoLogs`, `/deleteDemoLog/<log_id>/`, `/clearDemoLogs` | `GET, POST` | `website/routes/demo.py` | `ManageDemoLogs.html` / `ManageDemoLogs.aria.html` |

### Device & Internal REST API (`website/routes/api/routes.py`, `/api` namespace)
- `GET /api/studentlist`, `GET /api/students/<StudID>`, `GET /api/stafflist`, `GET /api/staff/<StaffID>`
- `GET /api/roomlist`, `GET /api/rbooklists`, `GET /api/RoomBookings/<RBookID>`
- `GET/POST /api/accesslogs`, `GET /api/faces`, `GET /api/facesembeds`, `POST /api/recognize_frame`
