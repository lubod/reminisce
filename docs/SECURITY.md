# Security

This document summarises the security posture of Reminisce and the hardening that has
been applied. It covers authentication/authorization, transport security, and the
operational defaults you should not undo.

## Threat model (summary)

- The web/API layer assumes an attacker who may be an **unauthenticated network peer**
  or a **low-privilege logged-in user** (e.g. a malicious `viewer`/`user`), including
  attempts to escalate via the short-lived media token.
- Distributed encrypted P2P backup (`np2p` / `np2pd`) was extracted into a standalone
  project (`np2p-backup`).
- An attacker with the **master secret** (`api_secret_key`) can forge the system, so it
  must be protected (see [deployment.md](deployment.md)).

## Web / API authentication

- Sessions use an **httpOnly, Secure, SameSite=Lax cookie**. JWTs are kept **out of
  localStorage** and are never placed in URLs.
- Two parallel auth paths exist but now share one rule set:
  - `Claims` extractor (cookie/session) and `authenticate_request` (Bearer / cookie)
    both re-read the **role from the database on every request** (5s cache) rather than
    trusting the JWT's baked-in role.
  - **Token scopes are enforced everywhere.** The short-lived 24h `image_token`
    (`media_read` scope) is only accepted for raw media byte-serving
    (`get_image`, `get_video`); every other endpoint (delete/star/restore/import/
    labels/persons/admin) returns **403** for it.
- The `?token=` query-parameter auth path has been **removed** (dead legacy that leaked
  JWTs into logs/referrers).
- HTTP request tracing logs **path only** (no query string), so parameters never reach
  logs/OTLP.
- **Rate limiting** buckets by the real client IP: proxy headers (`X-Forwarded-For`,
  `X-Real-IP`) are only trusted when the direct peer is loopback/private, and the
  proxy-appended (last) XFF entry is used — a client cannot rotate its IP header to
  bypass the login brute-force limit.
- Server-side directory import is **admin-only** and its filesystem walk never follows
  symlinks (containment cannot be escaped).

## Transport (nginx)

- TLS 1.2/1.3, AEAD-only ciphers, HSTS + security headers on the HTTPS front.
- Credential-bearing paths (`/api/auth/user-login-form`, `/api/auth/user-login`,
  `/api/auth/setup`) are **307-redirected to HTTPS** on the HTTP listener, so raw
  passwords never POST in cleartext. Media/health stay available on HTTP for LAN/
  Android tooling. **Deployments exposing the API to the public Internet must enforce
  HTTPS end-to-end.**

## Operations / deployment defaults

- `install.sh` generates a **random 64-hex `api_secret_key`** at install time
  and no longer ships a default admin password. There is **no pre-seeded admin** — the
  first user creates it via the setup screen.
- **Migrations fail fast.** A failed versioned migration is never recorded as applied
  and the server exits instead of starting on an inconsistent schema.
- **Observability is in-app and admin-gated.** Live metrics, rolling time-series charts,
  alerts, and error logs are served via the in-app `/system` dashboard (legacy external
  Grafana/Prometheus/Alloy/Loki configs are archived under `observability/legacy/`).
- Dev DB/AI ports bind to loopback (tests/backend still reach them via localhost).
- The deploy pipeline runs a **secret scan** over tracked files (JWTs, private keys,
  `AKIA*`, placeholder secrets) and refuses to ship if any are found.

## Known gaps / follow-ups

- **Android TLS**: `usesCleartextTraffic="false"` is enforced globally outside loopback
  dev hosts (`localhost`, `10.0.2.2`, `127.0.0.1`), and private LAN/Tailscale self-signed
  HTTPS servers use Trust-On-First-Use (TOFU) SHA-256 certificate pinning
  (`TofuCertificatePinManager`).
- Docker images are not digest-pinned.

## Reporting

Self-hosted project — no formal channel. Please open an issue with affected version and
reproducer.


## Hardening log — 2026-08-23 review batch

Applied across the codebase; details in git history (`289ef95..5bddeb4`):

- **Authorization**: P2P restore scoped to the owning user (was a cross-user read by hash); object-level checks now mirror `thumbnail.rs`.
- **Session/token**: `?token=` query-param auth removed; `/metrics` requires admin; Swagger UI compiled out of release builds.
- **CORS**: same-origin via Host match (+ explicit `cors_allowed_origins`); wildcard reflection removed for this cookie-authenticated API.
- **Rate limiting**: forwarded-client headers trusted only from loopback or `rate_limit_trusted_proxies`; login bucket tightened; per-account failure lockout (8 fails / 15 min).
- **Uploads**: 64 KB metadata-field cap; 200 MB image / 20 GB video stream caps (413 + cleanup); extension allow-list **plus** magic-byte sniffing before a file enters the store; non-media served inert.
- **Streaming uploads**: temp files are flushed + fsynced before handoff (fixes an intermittent empty-read race for any fast reader of a fresh upload).
- **P2P**: mesh admission allow-list (see p2p-backup.md); Argon2id key-envelope v1 and optional hardened identity KDF; message-length caps, QUIC transport limits, connection/stream semaphores, relay timeouts, durable shard writes (fsync), panic-supervised stream handlers, reconnect backoff.
- **Integrity**: shard rebalancing verifies blake3 before re-upload so corruption can't be laundered into the canonical catalog.

## Hardening log — full-codebase review pass

Second sweep (every file line-reviewed across backend, np2p, coordinator,
client, Android, AI service):

- **Admin gates**: four P2P status endpoints (discovered-peers, connection
  info, backup verify, backup status) now require the admin role — they
  exposed mesh topology and pairing material to any authenticated user.
- **/metrics**: kept at any-authenticated-user by decision at the time of that
  review (note: the external Prometheus/Grafana stack was subsequently phased
  out in favor of the in-app `/system` dashboard, and the `coordinator` crate
  was later removed in favor of Tailscale-only discovery).
- **Rebalance mutual exclusion**: CAS gate on REBALANCE_ACTIVE — API-triggered
  sweeps can no longer overlap the periodic worker and race on shard rows.
- **Audit orphan-sweep grace period**: shards uploaded in the last 15 minutes
  are never treated as orphans (upload ACK can precede the DB commit).
- **Replication worker**: failure paths now record p2p_last_attempt_at
  (head-of-line starvation fixed); under-replication threshold lowered to
  data_shards so a single node flap no longer re-shards entire libraries.
- **np2p streams**: per-message read deadlines (a silent peer can no longer
  pin semaphore permits); StoreShardStreamInit rejects shards larger than the
  retrievable protocol cap instead of stranding unretrievable bytes.
- **Alerts**: windowed counter deltas replace lifetime totals (no more
  permanently-firing alerts after historical incidents); unified DB-backup
  alert id; status/severity coherence.
- **Uploads**: multipart stream errors surface as failures (truncated bodies
  are no longer ingested); batch endpoint enforces aggregate caps with
  per-item error reporting; RAII temp-file guard covers every error path;
  videos now get the same inline-content defense as images.
- **Observability honesty**: per-query INFO logging demoted to DEBUG; 12
  never-produced metrics deleted, APPLICATION_ERRORS_TOTAL wired to real
  error sites, 9 gauges added to startup force-init; collector skips absent
  families instead of plotting zeros.
- **Secrets & hygiene**: pg_dump/pg_restore credentials moved off argv into
  env; restored dumps written 0600 and cleaned on failure; SQL migration
  runner strips block comments and wraps files in transactions; query builder
  validates its table at construction; lockout store prunes expired usernames
  globally; Nominatim client shared + limit clamped; coordinator fingerprints
  attacker-controlled node ids in logs.
