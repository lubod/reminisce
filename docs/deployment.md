# Deployment

## Prerequisites

- Docker + Docker Compose (for containerised deployment)
- PostgreSQL 15+ with `pgvector` and `postgis` extensions
- TLS certificate (self-signed is fine; `actix-web` with `rustls`)

## Docker Compose Files

| File | Use |
|------|-----|
| `docker-compose.yml` | Production: API, AI service, Postgres, nginx |
| `docker/docker-compose-dev.yml` | Development with hot-reload and exposed debug ports |
| `docker/docker-compose-build.yml` | Build images locally (used before pushing to registry) |

Start everything:
```bash
docker compose up -d
```

## First-Run Setup

On a fresh database there are no users — `install.sh` generates a random
`api_secret_key` and does **not** pre-seed an admin account. Open the web UI and the
first visitor creates the admin via the setup screen.

If you must script it, the API still accepts an explicit first-admin creation:

```bash
curl -X POST http://localhost:8080/api/auth/setup \
  -H 'Content-Type: application/json' \
  -d '{"username": "admin", "password": "<random>"}'
```

This endpoint returns `403` once any user exists, so it's safe to call idempotently.

## Configuration (`config.yaml` and `.env`)

Copy `.env.example` to `.env` (set `POSTGRES_PASSWORD` and `API_SECRET_KEY`) and copy `config-fullstack.yaml.example` to `config.yaml`. Required fields:

### Secret management (`api_secret_key`)

`api_secret_key` is the **master secret** for JWT signing. Treat it accordingly:

- `install.sh` generates a **random 64-hex value** automatically; you don't need to invent one.
- **Prefer env injection** over the file: set `API_SECRET_KEY` in the environment (it takes precedence over `config.yaml`, so the secret never touches disk).
- If it must live in `config.yaml`, lock the file down: `chmod 600 config.yaml`. The server **warns at startup** if the file is readable by group/others.
- Rotate it with care: rotating invalidates existing JWTs.

| Key | Required | Description |
|-----|----------|-------------|
| `api_secret_key` | Yes | JWT signing key — `openssl rand -base64 32` (or set `API_SECRET_KEY` env var) |
| `database_url` | Yes | `postgres://user:pass@host:5432/reminisce` |
| `geotagging_database_url` | Yes | Separate PostGIS DB with offline geo data |
| `images_dir` | Yes | Absolute path where uploaded images are stored |
| `videos_dir` | Yes | Absolute path where uploaded videos are stored |
| `ai_grpc_url` | Yes | AI service gRPC URL for all inference (default `http://localhost:50051`; use `http://ai-server:50051` when the backend runs inside the compose network). Legacy `embedding_service_url`/`face_service_url` were removed. |
| `port` | No | HTTP listen port (default `8080`) |
| `tailscale_url` | No | Optional Tailscale URL or IP/hostname (e.g. `https://100.x.y.z:28443` or `https://server.tail123.ts.net:28443`) included in the Android setup QR code (`TAILSCALE_URL` / `TAILSCALE_IP` env fallback) |
| `cors_allowed_origins` | No | Extra CORS origins beyond same-origin. Empty = same-origin only (the SPA behind nginx never needs more) |
| `rate_limit_trusted_proxies` | No | Peer IPs whose `X-Real-IP`/`X-Forwarded-For` may override the rate-limit key (your nginx host). Loopback is always trusted; RFC1918 is **not** implicitly trusted |
| `db_pool_max_size` / `db_pool_min_size` | No | Per-pool connection budget (defaults 50/10; three pools exist — keep total under Postgres `max_connections`). Note: deadpool grows lazily to max; min is informational |
| `otlp_endpoint` | No | OpenTelemetry OTLP gRPC endpoint for distributed tracing |
| `environment` | No | Label for tracing spans (`production`, `dev`) |

### Backups

Distributed encrypted P2P backup has been extracted into the standalone `np2p-backup` project. Alternatively, use external `pg_dump` and filesystem backup tools to back up your PostgreSQL database and media directories.

### Upload limits and media validation

- Multipart metadata fields are capped at **64 KB** each.
- File streams are capped at **200 MB per image** and **20 GB per video** (HTTP 413 + temp cleanup on overflow).
- Batch uploads: max **50 files / 1 GB aggregate** per request (HTTP 413 with partial results summary).
- Ingest validates both the file extension (per-kind allow-list) **and magic bytes**, so HTML/SVG/text cannot enter the store under a media name; non-media extensions are served as inert `attachment/octet-stream`.

### Schema migrations

Idempotent SQL lives in `scripts/migrations/*.sql`. Apply to **both** databases after deploying a release that mentions one:

```bash
docker exec -i reminisce-postgres   psql -U postgres -d reminisce_db   < scripts/migrations/<file>.sql
docker exec -i reminisce-geotagging psql -U postgres -d geotagging_db -f /tmp/geo.sql   # geo-only statements
```

## TLS / HTTPS

The server uses `rustls`. Put TLS termination in nginx (see `nginx/` at the repo root) rather than configuring rustls directly. The included nginx config handles:
- HTTPS on port `28443` in `docker-compose.yml` (`28444` in `docker/docker-compose-dev.yml`, self-signed cert for LAN/Tailscale use)
- WebSocket proxying for live updates
- Static file serving for the React client
- On the HTTP listener, credential-bearing paths (`user-login-form`, `user-login`,
  `setup`) are **307-redirected to HTTPS** so passwords never traverse cleartext.

Session cookies are `Secure`, so an HTTP-only login can never establish a session —
**use HTTPS (or a VPN like Tailscale) to protect the media traffic itself.**

## Tailscale Deployment (Remote Web & Android Access)

When your home server and Android phone are on the same Tailscale tailnet, remote access happens directly over WireGuard:

### 1. Home Reminisce Server
The home server exposes HTTPS via nginx on port `28443`.
1. Add your server's Tailscale URL (or Tailscale IP / MagicDNS name) to `config.yaml` (or set `TAILSCALE_URL` / `TAILSCALE_IP` in the container environment) so it appears in the Web UI's **Android App Setup** QR code:
   ```yaml
   tailscale_url: "https://<home-server-tailscale-ip>:28443"
   # Or with MagicDNS:
   # tailscale_url: "https://<host>.tailnet-xxxx.ts.net:28443"
   ```
2. Make sure your firewall permits incoming TCP port `28443` (HTTPS) on the `tailscale0` interface.

### 2. Android App
1. Install Tailscale on your Android device and sign into the same tailnet.
2. Open the Reminisce Web UI on desktop → **Dashboard → Android App Setup** and scan the QR code from the Reminisce Android app's Login screen (choose the **Tailscale (VPN)** URL when prompted), or enter `https://<home-server-tailscale-ip>:28443` / `https://<host>.ts.net:28443` manually.
3. The Android app recognizes both `100.64.0.0/10`, Tailscale IPv6 ULA (`fd7a:...`), and `*.ts.net` MagicDNS hostnames so the server's self-signed HTTPS certificate works out of the box.

## Observability

Observability is built directly into the admin **in-app `/system` dashboard** (live system metrics, rolling 1D/30D/90D PostgreSQL time-series charts, health alerts, and deduplicated error logs).

| Component | Endpoint | Format |
|-----------|----------|--------|
| Reminisce API | `GET /metrics` | Prometheus text |
| AI service | `GET /metrics` | Prometheus text |
| Traces | → `otlp_endpoint` | OTLP gRPC (optional, bring your own backend) |

Legacy external Grafana/Prometheus/Loki/Alloy configurations are archived in `observability/legacy/`.

Key metrics: `user_registrations_total`, `user_logins_total`, `user_login_failures_total`, `api_http_requests_total`, `api_http_request_duration_seconds`.

## Build and Push

```bash
# Build AMD64 image for home server
docker buildx build --platform linux/amd64 -t yourregistry/reminisce:latest .
```
