# ARIA Authenticated HTTP Device API Contract

> **Source of Truth**: `aria-app/website/routes/api/routes.py`, `aria-app/website/utils/security.py`, `aria-app/client/api_client.py`  
> **Transport Policy**: Raspberry Pi clients communicate with the backend over this authenticated HTTP API (`Authorization: Bearer <DEVICE_API_TOKEN>`). Direct Pi-to-Valkey access is not part of the target contract.

---

## 1. Authentication & Authorization Guards

| Guard | Mechanism | Failure Status |
| :--- | :--- | :--- |
| `@device_api_required` | `Authorization: Bearer <token>` compared against `DEVICE_API_TOKEN` using `hmac.compare_digest` | `401 Unauthorized` |
| `@admin_api_required` | Authenticated browser session with `is_Admin() == True` | `401` (unauthenticated) / `403` (non-admin) |
| `@session_or_device_required` | Valid authenticated browser session **or** valid `Bearer <DEVICE_API_TOKEN>` | `401 Unauthorized` |

---

## 2. Device & Kiosk Endpoints (`/api` Prefix)

| Endpoint | Method | Auth | Request / Response Contract |
| :--- | :--- | :--- | :--- |
| `/api/roomlist` | `GET` | Device Bearer | `200`: JSON array of `{ RoomID, RoomName, roomIMG, RoomInfo, RoomType, RoomStatus }` |
| `/api/rbooklists` | `GET` | Device Bearer | `200`: JSON array of `{ RBookID, RoomID, StudID, StaffID, Start, End, Purpose, RBookStatus }` |
| `/api/accesslogs` | `POST` | Device Bearer | Body: `{ RoomID (int, req), Status (int 0\|1, req), StudID?, StaffID?, Timestamp? }` → `201`: created `RoomAccessLog` (`400` missing field, `500` error) |
| `/api/faces` | `GET` | Device Bearer | `200`: binary attachment `registered-faces-db.npz` (`404` if missing) |
| `/api/facesembeds` | `GET` | Device Bearer | `200`: binary attachment `registered-faces-db-embeddings.npz` (`404` if missing) |
| `/api/recognize_frame` | `POST` | Session or Device Bearer | Body: `{ "image": "data:image/...;base64,<payload>" }` → `200`: `{ status: "success"\|"searching", identity, confidence, access: "granted"\|"denied" }` (`400` invalid payload) |

---

## 3. Admin-Only REST Endpoints (`/api` Prefix)

| Endpoint | Method | Auth | Notes |
| :--- | :--- | :--- | :--- |
| `/api/studentlist`, `/api/students/<StudID>` | `GET` | Admin Session | Returns student profile fields (`StudPassword` excluded) |
| `/api/stafflist`, `/api/staff/<StaffID>` | `GET` | Admin Session | Returns staff profile fields (`StaffPassword` excluded) |
| `/api/RoomBookings/<RBookID>` | `GET` | Admin Session | Returns single `RoomBooking` (`404` if missing) |
| `/api/accesslogs` | `GET` | Admin Session | Lists all `RoomAccessLog` rows |

---

## 4. Target Phase 3 Additions (Planned, Not Yet Active)

- `GET /health/live`: Unauthenticated process liveness (`200 OK`, no DB/Valkey I/O).
- `GET /health/ready`: Readiness probe checking PostgreSQL `SELECT 1` and Valkey `PING` (`200 OK` / `503 Service Unavailable`).
- Idempotency key support on `POST /api/accesslogs` and async decoupling of notification email delivery from the HTTP request path.
