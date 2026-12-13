# ARIA (Automated Room Identification & Access)

ARIA is a university room booking and smart access control platform. It pairs a **Rust/Axum web backend (`aria-rust/`)** and an **isolated Python ML face-recognition sidecar (`python-services/face-recognition/`)** with **PostgreSQL (SQLx migrations)**, **Valkey/Redis pub/sub + Streams**, a **Tailwind CSS + Alpine.js + HTMX** frontend, and **Raspberry Pi edge clients (`RaspPiScript/`, `pi-simulator/client/`)**.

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
│  ├─ Device REST API (per-device / Bearer auth)         │
│  ├─ Valkey Streams workers (PEL recovery, completion)  │
│  └─ Prometheus /metrics & optional OTLP tracing        │
└───────────┬──────────────────────────┬─────────────────┘
            │ Loopback HTTP (Bearer)   │ SQLx / Valkey
            ▼                          ▼
┌────────────────────────┐  ┌────────────────────────────┐
│ python-services/       │  │ PostgreSQL + Valkey/Redis  │
│ OpenCV + FaceNet ML    │  │ (SQLx migrations in        │
└────────────────────────┘  │  aria-rust/migrations/)    │
                            └────────────────────────────┘
```

### Core Capabilities
- **Role-Based Portals**: Student, Staff, and Admin dashboards with Valkey-backed HTTP-only sessions, CSRF protection, and role guards.
- **Conflict-Free Bookings**: Room and event hall reservations with PostgreSQL advisory locking (`pg_advisory_xact_lock`) to prevent double-booking.
- **Biometric & QR Check-In**: FaceNet 160×160 embeddings via `python-services/face-recognition/` and single-use, owner-bound QR check-in tokens.
- **Public Face Demo (`/demo`)**: Live browser face enrollment, verification, and audit logging.
- **Edge Hardware Sync**: Pure-HTTP Device API (`POST /api/device/access-events`, `GET /api/device/rooms/{id}/door-status`) with one-time Valkey unlock pulses for Raspberry Pi clients or the local simulator.
- **Background Workers**: Valkey Streams consumer group with `XAUTOCLAIM` PEL recovery, automated booking completion, and graceful `SIGTERM` drain.

---

## Repository Layout

| Path | Purpose |
| :--- | :--- |
| `aria-rust/` | Primary Rust/Axum backend (`src/`, `migrations/`, `templates/`, `static/`, `tests/`, `Cargo.toml`) |
| `python-services/face-recognition/` | Isolated loopback ML sidecar for OpenCV + FaceNet face recognition |
| `pi-simulator/` | Containerized edge-client simulator (`client/`) and test images (`test_images/`) |
| `RaspPiScript/` | Raspberry Pi hardware scripts |
| `tests/e2e/` | Playwright end-to-end smoke tests targeting `aria-rust` |
| `deploy/` | Production systemd units (`deploy/systemd/`) and Caddyfile (`deploy/caddy/`) |
| `supabase/` | Optional Row Level Security (RLS) hardening SQL |
| `docs/` | Feature map, frozen schema contract, device API contract, and cutover runbook |

---

## Quick Start

### 1. Apply Database Migrations & Run Rust Backend (`aria-rust/`)
Copy `aria-rust/.env.example` to `aria-rust/.env`, configure `DATABASE_URL`, `VALKEY_URL`, `DEVICE_API_TOKEN`, and `ML_SERVICE_URL`, then run:

```bash
make migrate
cd aria-rust && cargo run --locked --bin aria-rust
# Serves on http://127.0.0.1:8001 (GET /health/ready)
```

### 2. Docker Compose (Local Full Stack)
```bash
docker compose up --build
```

### 3. Tailwind CSS Rebuild
```bash
make css
```

---

## Testing & Verification

```bash
# Rust formatting, Clippy (-D warnings), and full test suite
make check

# Playwright E2E smoke tests against aria-rust
make test-e2e

# Python ML sidecar unit tests
pytest python-services/face-recognition/tests/ -m "not ml_real" -v
```

---

## Deployment

- **App Server**: Single-writer `aria-rust` and `aria-migrate` release binaries (`cargo build --release --locked --bin aria-rust --bin migrate`) managed by systemd (`deploy/systemd/`).
- **Reverse Proxy**: Caddy (`deploy/caddy/Caddyfile`) with automatic HTTPS, HSTS, and static asset serving from `aria-rust/static/`.
- **CI/CD**: `.github/workflows/ci-cd.yml` and `.github/workflows/deploy.yml` run SQLx migrations, Rust + ML checks, Playwright E2E, and rolling SSH deploys.
- **Key Env Vars**: `APP_HOST`, `APP_PORT`, `DATABASE_URL`, `VALKEY_URL`, `DEVICE_API_TOKEN`, `ML_SERVICE_URL`, `ML_INTERNAL_TOKEN`, `METRICS_TOKEN`, `SKIP_BACKGROUND_WORKERS`, `RUST_LOG` (see `aria-rust/.env.example`).

---

## License

See [LICENSE](LICENSE) for details.
