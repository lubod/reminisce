# Actix HTTP Services (`src/services/`)

## Purpose
HTTP API handlers grouped by feature domain. All REST endpoints exposed by Reminisce are defined in this directory.

## Handler & Route Conventions
- **Uniform Handler Pattern**: Handlers are standard Actix-web async functions annotated with HTTP method macros (e.g. `#[get("/path")]`) and `#[utoipa::path(...)]` for OpenAPI documentation.
- **DTOs & OpenAPI**: Request/response DTO structs derive `serde::Serialize`/`Deserialize` and `utoipa::ToSchema`.
- **Authentication**:
  - Declarative: Add `claims: Claims` parameter to handler signature (`Claims` implements `FromRequest`).
  - Imperative: Use `auth_utils::authenticate_request(&req, &config)` for custom stream/websocket/query-param token checks.
  - Admin Check: Handlers needing admin privileges check `claims.role != "admin"` inline (returning 403 Forbidden if not admin).
- **Route Registration**: New service modules must be registered in `lib.rs` under `HttpServer::new(...)` app configuration and added to the `ApiDoc` struct in `lib.rs` for Swagger UI generation.

## Service Inventory (27 Modules)

| Module | Role |
|--------|------|
| [ai_settings.rs](ai_settings.rs) | Manage AI processing configuration and model parameters |
| [auth.rs](auth.rs) | User authentication, login, and revocable refresh-token rotation/logout |
| [duplicates.rs](duplicates.rs) | Duplicate media listing, review, and resolution |
| [embedding.rs](embedding.rs) | Semantic vector search endpoints (per-branch KNN over images + videos; obtains query vectors via gRPC) |
| [existence_check.rs](existence_check.rs) | Check existing hashes before upload to skip duplicates |
| [face_detection.rs](face_detection.rs) | Face detection client lib (gRPC `DetectFaces`) — bounding boxes + 512-dim embeddings |
| [geocoding.rs](geocoding.rs) | Reverse geocoding lookup and location data |
| [geodb_stats.rs](geodb_stats.rs) | Offline reverse-geocoding DB status and stats |
| [health.rs](health.rs) | Health check & readiness probes (`/health`, `/ready`) |
| [import_dir.rs](import_dir.rs) | Server-side directory bulk import triggered via API |
| [ingest.rs](ingest.rs) | Media ingestion pipeline status and triggering |
| [label.rs](label.rs) | Tagging, custom labels, and media categorization |
| [maintenance.rs](maintenance.rs) | Maintenance backfill helpers (repair original pixel dimensions) |
| [map.rs](map.rs) | Paginated geotagged media points for map clustering (`/map/media`) |
| [media.rs](media.rs) | Core media gallery CRUD, pagination, streaming, deletion |
| [observability.rs](observability.rs) | In-app observability API: logs, alerts, errors, and AI GPU status (`/admin/gpu`) |
| [p2p_restore.rs](p2p_restore.rs) | Trigger p2p node network restore for missing media |
| [p2p_status.rs](p2p_status.rs) | P2P network topology, node status, shard stats, Android QR connection info (`local_ip`, `tailscale_url`) |
| [person.rs](person.rs) | Person profile management, face clustering & naming |
| [pool_stats.rs](pool_stats.rs) | DB connection pool metrics and active pool telemetry |
| [quality.rs](quality.rs) | Media quality score assessment queries |
| [stats.rs](stats.rs) | Dashboard system overview statistics and media counts |
| [system_stats.rs](system_stats.rs) | System hardware, storage usage, and host diagnostic metrics |
| [text_search.rs](text_search.rs) | Full-text and metadata search queries |
| [thumbnail.rs](thumbnail.rs) | Image thumbnail and video preview generation/delivery |
| [upload.rs](upload.rs) | Direct media file upload handler (multipart forms) |
| [user_management.rs](user_management.rs) | Admin user creation, role assignment, user listing |

## Invariants & Gotchas
- **Multi-Tenancy Enforced**: Every query filtering media or user assets MUST restrict results by `user_id` from `Claims` unless explicitly executing an admin cross-tenant inspection endpoint.
- **OpenAPI Schema Updates**: Any changes to request/response DTO structures or route signatures MUST be updated in the `#[utoipa::path(...)]` attribute to keep Swagger UI in sync.
- **Media path safety**: `upload.rs` metadata handlers (`/upload/image/metadata`, `/upload/video/metadata`) reject hashes that aren't 64 lowercase hex and unsafe file extensions. Serving handlers must resolve files through `media_utils::safe_resolve_content_path` (canonicalize + prefix check) — never interpolate raw user input into filesystem paths.
- **Auth-Note**: `user-login`/`setup`/`/auth/me` set an `HttpOnly` session cookie (`access_token`); `Claims` accepts header, cookie, or `?token=` so native clients keep working. The web client now relies on the cookie only (no localStorage/query-param tokens).
