# ARIA Cutover & Rollback Runbook (`ogumucodes-prod`)

Operational procedure for switching `aria.farisantoni.com` from Flask (`aria.service` on `127.0.0.1:8000`) to Laravel Rust (`aria-rust.service` on `127.0.0.1:8001`) + isolated Python ML (`aria-face-ml.service` on `127.0.0.1:8002`) under the Single-Writer Ownership Policy.

---

## 1. Pre-Flight Provisioning (One-Time on `ogumucodes-prod`)

1. **Install Rust toolchain** (for deploy user `ubuntu`, native `aarch64`):
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
   source "$HOME/.cargo/env"
   rustc --version && cargo --version
   ```

2. **Provision Python ML virtual environment**:
   ```bash
   cd /home/aria/ARIA/python-services/face-recognition
   python3 -m venv .venv
   .venv/bin/pip install --upgrade pip
   .venv/bin/pip install -r requirements.txt
   ```

3. **Configure environment secrets**:
   Generate strong tokens (`openssl rand -hex 32`) and append the missing keys to `/etc/aria/.env`:
   ```ini
   ML_SERVICE_URL=http://127.0.0.1:8002
   ML_INTERNAL_TOKEN=<shared-ml-token>
   METRICS_TOKEN=<prometheus-metrics-token>
   COOKIE_SECURE=true
   RATE_LIMIT_ENABLED=true
   FLASK_UPSTREAM_URL=
   ```
   Create `/etc/aria/aria-face-ml.env` (`chmod 640`, `root:aria`):
   ```ini
   ML_INTERNAL_TOKEN=<same-shared-ml-token>
   FACE_DB_PATH=/home/aria/ARIA/aria-app/instance/registered-faces-db.npz
   FACE_EMBEDDINGS_PATH=/home/aria/ARIA/aria-app/instance/registered-faces-db-embeddings.npz
   FACES_DIR=/home/aria/ARIA/aria-rust/static/MalaysianFacesDB
   ```

4. **Apply additive Alembic migration** (backward-compatible with Flask):
   ```bash
   cd /home/aria/ARIA/aria-app
   set -a && sudo cat /etc/aria/.env | grep -E '^[A-Za-z_]' > /dev/null && set +a
   FLASK_SKIP_BACKGROUND_THREADS=1 AUTO_CREATE_DB=false ./venv/bin/flask db upgrade
   ```

5. **Build & install `aria-rust` and sync systemd units**:
   ```bash
   cd /home/aria/ARIA/aria-rust
   cargo build --release
   sudo install -m 0755 target/release/aria-rust /usr/local/bin/aria-rust
   sudo cp /home/aria/ARIA/deploy/systemd/aria-rust.service /etc/systemd/system/aria-rust.service
   sudo cp /home/aria/ARIA/deploy/systemd/aria-face-ml.service /etc/systemd/system/aria-face-ml.service
   sudo systemctl daemon-reload
   ```

---

## 2. Staging Verification (Loopback `:8001` & `:8002` Before Cutover)

Start `aria-face-ml` and verify health before switching Caddy:
```bash
sudo systemctl enable --now aria-face-ml
curl -sf http://127.0.0.1:8002/health/live
```

Before starting `aria-rust` against the production database, ensure Flask is quiesced (single-writer rule) or run chaos checks against a staging database:
- Verify `curl -sf http://127.0.0.1:8001/health/live` and `curl -sf http://127.0.0.1:8001/health/ready` return `200`.
- Verify Valkey restart recovery (`sudo systemctl restart valkey-server`) and graceful `SIGTERM` drain (`sudo systemctl restart aria-rust`).
- Verify Pi `APIClient` HTTP check-in and duplicate `POST /api/device/access-events` idempotency.

---

## 3. Atomic Single-Writer Cutover

1. **Back up multi-tenant Caddyfile** (hosts `aria`, `monitoring`, `basbuddy`, `resume-gen`):
   ```bash
   sudo cp /etc/caddy/Caddyfile /etc/caddy/Caddyfile.bak.$(date +%Y%m%d%H%M%S)
   ```

2. **Quiesce Flask (`aria.service`)**:
   ```bash
   sudo systemctl stop aria
   sudo systemctl disable aria
   ```

3. **Start and enable `aria-rust.service` + `aria-face-ml.service`**:
   ```bash
   sudo systemctl enable --now aria-face-ml aria-rust
   curl -sf http://127.0.0.1:8001/health/ready
   ```

4. **Surgically update ONLY the `aria.farisantoni.com` block in `/etc/caddy/Caddyfile`**:
   - Change `root * /home/aria/ARIA/aria-app/website` → `root * /home/aria/ARIA/aria-rust`
   - Change `reverse_proxy 127.0.0.1:8000` → `reverse_proxy 127.0.0.1:8001`
   - Add log rotation (`roll_size 10mb`, `roll_keep 5`) to `/var/log/caddy/aria.log`

5. **Validate and reload Caddy**:
   ```bash
   sudo caddy validate --config /etc/caddy/Caddyfile
   sudo systemctl reload caddy
   ```

6. **Verify live production**:
   ```bash
   aria-health
   curl -sf https://aria.farisantoni.com/health/ready
   ```

---

## 4. Instant Rollback (< 30 Seconds)

If any `5xx` spike, booking lock error, or Pi check-in failure occurs during burn-in:

```bash
# 1. Restore previous Caddyfile (points aria.farisantoni.com back to 127.0.0.1:8000)
sudo cp /etc/caddy/Caddyfile.bak.<timestamp> /etc/caddy/Caddyfile
sudo caddy validate --config /etc/caddy/Caddyfile
sudo systemctl reload caddy

# 2. Stop Rust writer and re-enable Flask writer
sudo systemctl stop aria-rust
sudo systemctl disable aria-rust
sudo systemctl enable --now aria

# 3. Verify Flask is healthy
aria-health
```

---

## 5. Prometheus Scrape Configuration

Add the following job to `/etc/prometheus/prometheus.yml` (store `METRICS_TOKEN` in `/etc/prometheus/aria_metrics_token` with `chmod 640 root:prometheus`) and run `sudo systemctl reload prometheus`:

```yaml
  - job_name: aria-rust
    metrics_path: /metrics
    authorization:
      type: Bearer
      credentials_file: /etc/prometheus/aria_metrics_token
    static_configs:
      - targets: ['127.0.0.1:8001']
```

---

## 6. Post-Burn-In Flask Retirement (Production VM Cleanup)

Once the Rust-only commit is deployed to `ogumucodes-prod` (which runs `/usr/local/bin/aria-migrate` and stops/disables `aria.service`), complete the one-time VM cleanup:

```bash
# 1. Move runtime face-recognition .npz files from legacy aria-app/instance to aria-rust/data
sudo mkdir -p /home/aria/ARIA/aria-rust/data
sudo cp -a /home/aria/ARIA/aria-app/instance/*.npz /home/aria/ARIA/aria-rust/data/ 2>/dev/null || true
sudo chown -R aria:aria /home/aria/ARIA/aria-rust/data

# 2. Update /etc/aria/aria-face-ml.env (and /etc/aria/.env if set) to point at /home/aria/ARIA/aria-rust/data/*.npz
#    FACE_DB_PATH=/home/aria/ARIA/aria-rust/data/registered-faces-db.npz
#    FACE_EMBEDDINGS_PATH=/home/aria/ARIA/aria-rust/data/registered-faces-db-embeddings.npz
sudo systemctl restart aria-face-ml aria-rust

# 3. Remove legacy Flask systemd unit and untracked legacy venv/instance directory
sudo systemctl stop aria || true
sudo systemctl disable aria || true
sudo rm -f /etc/systemd/system/aria.service
sudo systemctl daemon-reload
sudo rm -rf /home/aria/ARIA/aria-app

# 4. Verify production health
aria-health
curl -sf https://aria.farisantoni.com/health/ready
```
