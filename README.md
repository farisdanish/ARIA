# ARIA (Automated Room Identification & Access)

ARIA is a university room booking and smart access control platform. It pairs a **Rust/Axum web backend (`aria-rust/`)** and **Python ML face-recognition sidecar (`python-services/`)** with **Valkey/Redis pub/sub + Streams**, a **Tailwind CSS + Alpine.js + HTMX** frontend, and **Raspberry Pi edge clients (`RaspPiScript/`, `aria-app/client/`)**, while retaining `aria-app/` for Alembic schema migrations and legacy Flask parity.

---

## Architecture Overview

```text
Browser (Tailwind CSS + Alpine.js + HTMX + FullCalendar)
          │ HTTPS / Session Cookie
          ▼
┌────────────────────────────────────────────────────────┐
│  aria-rust (Axum 0.8 + MiniJinja SSR + SQLx + Tokio)   │
│  ├─ Web SSR & HTMX routes (Public, Student, Staff,     │
│  │  Admin, /demo)                                      │
│  ├─ Device REST API (Bearer DEVICE_API_TOKEN)          │
│  ├─ Valkey Streams workers (PEL recovery, completion)  │
│  └─ Prometheus /metrics & optional OTLP tracing        │
└───────────┬──────────────────────────┬─────────────────┘
            │ Loopback HTTP (Bearer)   │ SQLx / Valkey
            ▼                          ▼
┌────────────────────────┐  ┌────────────────────────────┐
│ python-services/       │  │ PostgreSQL + Valkey/Redis  │
│ OpenCV + FaceNet ML    │  │ (Alembic migrations in     │
└────────────────────────┘  │  aria-app/migrations/)     │
                            └────────────────────────────┘
```

### Core Capabilities
- **Role-Based Portals**: Student, Staff, and Admin dashboards with session auth, CSRF protection, and role guards.
- **Conflict-Free Bookings**: Room and event hall reservations with PostgreSQL advisory locking to prevent double-booking.
- **Biometric & QR Check-In**: FaceNet 160×160 embeddings via `python-services/` and single-use, owner-bound QR check-in tokens.
- **Public Face Demo (`/demo`)**: Live browser face enrollment, verification, and audit logging.
- **Edge Hardware Sync**: Bearer-authenticated device API and Valkey/Redis pub/sub (`watch_room`, `face_matched`, `token_validated`) for Raspberry Pi clients or the local simulator.
- **Background Workers**: Valkey Streams consumer group with PEL recovery, automated booking completion, and graceful drain.

---

## Repository Layout

| Path | Purpose |
| :--- | :--- |
| `aria-rust/` | Primary Rust/Axum backend (`src/`, `templates/`, `static/`, `tests/`, `Cargo.toml`) |
| `python-services/` | Loopback ML sidecar for OpenCV + FaceNet face recognition |
| `aria-app/` | Flask app (legacy fallback), Alembic migrations (`migrations/`), edge client (`client/`), and pytest/Playwright suites (`tests/`) |
| `RaspPiScript/` | Raspberry Pi hardware scripts |
| `pi-simulator/` | Containerized edge-client simulator and test images |
| `deploy/` | Production systemd units, Caddyfile, and cutover configs |
| `supabase/` | Optional Row Level Security (RLS) hardening SQL |
| `docs/feature-map.md` | Seeded test accounts, route map, and browser walkthrough |

---

## Quick Start

### 1. Rust Backend (`aria-rust/`)
Copy `aria-rust/.env.example` to `aria-rust/.env`, configure `DATABASE_URL`, `VALKEY_URL`, `DEVICE_API_TOKEN`, and `ML_SERVICE_URL`, then run:

```bash
cd aria-rust
cargo run --locked
# Serves on http://127.0.0.1:8001 (GET /health/ready)
```

### 2. Database Migrations & Seed (`aria-app/`)
Schema migrations are owned exclusively by Alembic under `aria-app/migrations/`:

```bash
cd aria-app
FLASK_SKIP_BACKGROUND_THREADS=1 flask db upgrade
FLASK_SKIP_BACKGROUND_THREADS=1 python seed.py
```

### 3. Docker Compose (Local Full Stack)
```bash
docker compose up --build
```

### 4. Tailwind CSS Rebuild
```bash
./aria-app/bin/tailwindcss -c tailwind.config.js \
  -i aria-app/website/static/css/src/tailwind-input.css \
  -o aria-app/website/static/css/tailwind.css --minify
```

---

## Testing & Verification

```bash
# Python lint (Ruff), security (Bandit), and unit/integration tests
make check

# Playwright E2E browser smoke tests
make test-e2e

# Rust backend tests
cd aria-rust && cargo test --locked
```

---

## Deployment

- **App Server**: Single-writer `aria-rust` release binary (`cargo build --release --locked`) managed by systemd (`deploy/`).
- **Reverse Proxy**: Caddy with automatic HTTPS, CSP headers, and static asset caching.
- **CI/CD**: `.github/workflows/ci-cd.yml` and `.github/workflows/deploy.yml` run Alembic migrations, Rust/Python test suites, and rolling deploys.
- **Key Env Vars**: `APP_HOST`, `APP_PORT`, `DATABASE_URL`, `VALKEY_URL`, `DEVICE_API_TOKEN`, `ML_SERVICE_URL`, `SKIP_BACKGROUND_WORKERS`, `RUST_LOG` (see `aria-rust/.env.example`).

---

## Recent Changelog

### Backend
- Migrated primary web backend to Rust/Axum (`aria-rust/`) with MiniJinja SSR, HTMX mutation handlers, and `tojson` support.
- Added Valkey Streams background workers with PEL recovery, automated booking completion, and graceful drain.
- Disabled SQLx prepared statement caching for Supabase transaction pooler compatibility.
- Added internal bearer-token auth for the ML face-recognition service and hardened observability metrics (auth + 404 cardinality caps).
- Standardized CI/CD with Alembic migrations before tests, `--locked` Cargo release builds, and single-writer systemd deploys.

### Frontend
- Fixed dashboard and admin FullCalendar mounting by removing `hx-boost` on auth forms, making calendar init `readyState`-safe, and escaping event data with `|string|tojson`.
- Upgraded shared and booking modals to native `<dialog>` elements (`showModal()`, `::backdrop`, Escape/light-dismiss) with preserved HTMX swap targets.
- Standardized student, staff, and admin tables with sticky `<thead>`, `tabular-nums`, responsive scroll regions, single-line status/type pills, and explicit `aria-label` + visible row action labels.
- Enhanced face enrollment UX with a 3-step progress indicator, live lighting/alignment guidance pills, and a camera error/retry banner with photo-upload fallback.
- Refined public shell typography (`Plus Jakarta Sans` + `Inter`), auth autofill attributes, stat card layout, and added SHA-384 SRI hashes to external CDN assets.

---

## License

See [LICENSE](LICENSE) for details.
