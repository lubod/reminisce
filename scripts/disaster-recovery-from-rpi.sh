#!/usr/bin/env bash
# Reminisce — Disaster Recovery from Raspberry Pi P2P Backups (Tailscale-only)
#
# Recovers the PostgreSQL database and/or media files from your Raspberry Pi
# np2pd storage nodes after a full home-server disk loss, using ONLY:
#   - API_SECRET_KEY (with p2p_deterministic_identity: true, kdf: argon2id)
#   - Docker (on a laptop or replacement server connected to your Tailscale tailnet)
#   - Reachable Raspberry Pi storage node(s) (node_id=tailscale_ip:port)
#
# Store your personal filled-in copy in a password manager / encrypted USB drive.
# NEVER commit a real API_SECRET_KEY to git and NEVER store it on the RPi.

set -euo pipefail
umask 077

# ─── Configuration (override via environment variables or edit a private copy) ──
API_SECRET_KEY="${API_SECRET_KEY:-PASTE_YOUR_API_SECRET_KEY_HERE}"
P2P_IDENTITY_KDF="${P2P_IDENTITY_KDF:-argon2id}"
TAILSCALE_URL="${TAILSCALE_URL:-https://100.64.0.5:28443}"
POSTGRES_PASSWORD="${POSTGRES_PASSWORD:-CHANGE_ME_NEW_DB_PASSWORD}"
REMINISCE_IMAGE="${REMINISCE_IMAGE:-lubod/reminisce:latest}"
POSTGRES_IMAGE="${POSTGRES_IMAGE:-lubod/reminisce-postgres:latest}"
DOCKER_PLATFORM="${DOCKER_PLATFORM:-linux/amd64}"
RESTORE_DIR="${RESTORE_DIR:-./reminisce-restored}"

# Format: "<64-hex-node-id>=<tailscale-ip>:<port>"
# You can also override with comma-separated RPI_NODES_CSV="id1=ip:port,id2=ip:port".
RPI_NODES=(
  # "23497ef6652e1fac108767baf2132b4075fcccc7af9e23ee023d7f71fba5908f=100.64.0.6:5050"
  # "6c2b0702429df82d259f7035789358202c801342724926c3315dba7e277e6107=100.64.0.6:5051"
  # "6098509028d20be059994a932cd517ed81df3a769a2fc77ea548c53fe1a15454=100.64.0.6:5052"
)

if [[ -n "${RPI_NODES_CSV:-}" ]]; then
  IFS=',' read -r -a RPI_NODES <<< "$RPI_NODES_CSV"
fi

# ─── CLI Arguments ─────────────────────────────────────────────────────────────
MODE="full"
TARGET_DB_URL=""
PG_CONTAINER="reminisce-recovery-postgres"
PG_NETWORK="reminisce-recovery-net"

usage() {
  cat <<'EOF'
Usage: disaster-recovery-from-rpi.sh [MODE] [OPTIONS]

Modes (pick one, default: --full):
  --full                 Restore DB snapshot + all missing media into RESTORE_DIR
  --db-only              Restore DB snapshot only
  --verify-only          Non-destructive test: fetch manifest + DB dump over Tailscale,
                         verify with `pg_restore --list`, then delete the temp dump
  --node-id              Print the derived 64-hex deterministic Node ID and exit

Options:
  --restore-dir <path>   Output directory (default: ./reminisce-restored)
  --target-db-url <url>  Existing PostgreSQL URL (default: starts a fresh container)
  -h, --help             Show this help

Environment variables:
  API_SECRET_KEY         Master recovery secret (required; never commit to git)
  P2P_IDENTITY_KDF       "argon2id" (default) or "legacy"
  TAILSCALE_URL          Server Tailscale URL saved into restored config.yaml
  POSTGRES_PASSWORD      Password for the newly started recovery Postgres container
  RPI_NODES_CSV          Comma-separated "<node_id>=<ip>:<port>" overrides
  REMINISCE_IMAGE        Default: lubod/reminisce:latest
  POSTGRES_IMAGE         Default: lubod/reminisce-postgres:latest
  DOCKER_PLATFORM        Default: linux/amd64 (for Apple Silicon / ARM64 hosts)
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --full) MODE="full"; shift ;;
    --db-only) MODE="db-only"; shift ;;
    --verify-only) MODE="verify-only"; shift ;;
    --node-id) MODE="node-id"; shift ;;
    --restore-dir) RESTORE_DIR="$2"; shift 2 ;;
    --target-db-url) TARGET_DB_URL="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "ERROR: Unknown option: $1" >&2; usage >&2; exit 1 ;;
  esac
done

# ─── Preflight Checks ──────────────────────────────────────────────────────────
if ! command -v docker >/dev/null 2>&1; then
  echo "ERROR: docker is required but not installed." >&2
  exit 1
fi
if ! docker info >/dev/null 2>&1; then
  echo "ERROR: Docker daemon is not running." >&2
  exit 1
fi
if [[ -z "$API_SECRET_KEY" || "$API_SECRET_KEY" == PASTE_YOUR_*_HERE ]]; then
  echo "ERROR: Set API_SECRET_KEY in this script (private copy) or via environment variable." >&2
  exit 1
fi
if [[ "$MODE" != "node-id" && ${#RPI_NODES[@]} -eq 0 ]]; then
  echo "ERROR: RPI_NODES is empty. Populate RPI_NODES or set RPI_NODES_CSV." >&2
  exit 1
fi

NODE_ARGS=()
for entry in "${RPI_NODES[@]}"; do
  entry="$(echo "$entry" | xargs)"
  [[ -z "$entry" ]] && continue
  NODE_ARGS+=("--node" "$entry")
done

if [[ "$MODE" != "node-id" && ${#NODE_ARGS[@]} -eq 0 ]]; then
  echo "ERROR: No valid entries found in RPI_NODES." >&2
  exit 1
fi

# ─── Temporary Workspace & Cleanup ─────────────────────────────────────────────
TMP_WORK="$(mktemp -d "${TMPDIR:-/tmp}/reminisce-dr.XXXXXX")"
TMP_CONFIG="$TMP_WORK/config.yaml"
TMP_DUMP="$TMP_WORK/recovery.dump"
cleanup() {
  rm -rf "$TMP_WORK"
  if [[ "$MODE" == "full" || "$MODE" == "db-only" ]]; then
    if [[ -n "${RESTORE_DIR:-}" && -f "$RESTORE_DIR/recovery.dump" ]]; then
      rm -f "$RESTORE_DIR/recovery.dump"
    fi
  fi
}
trap cleanup EXIT

# Write minimal recovery config (secret passed via API_SECRET_KEY env var so it
# doesn't even touch disk during --node-id / --verify-only).
write_temp_config() {
  local target_file="$1"
  local db_url="$2"
  local images_dir="$3"
  local videos_dir="$4"
  local p2p_dir="$5"
  local include_secret="$6"

  {
    echo "database_url: \"${db_url}\""
    echo "images_dir: \"${images_dir}\""
    echo "videos_dir: \"${videos_dir}\""
    echo "p2p_data_dir: \"${p2p_dir}\""
    echo "p2p_deterministic_identity: true"
    echo "p2p_identity_kdf: \"${P2P_IDENTITY_KDF}\""
    echo "tailscale_url: \"${TAILSCALE_URL}\""
    if [[ "$include_secret" == "true" ]]; then
      echo "api_secret_key: \"${API_SECRET_KEY}\""
    fi
    echo "environment: \"production\""
  } > "$target_file"
  chmod 600 "$target_file"
}

# ─── Mode: --node-id ───────────────────────────────────────────────────────────
if [[ "$MODE" == "node-id" ]]; then
  write_temp_config "$TMP_CONFIG" "postgres://localhost:5432/reminisce_db" \
    "/app/uploaded_images" "/app/uploaded_videos" "/app/data/p2p" "false"
  chmod 644 "$TMP_CONFIG" # readable by container uid 10001; contains NO secret
  exec docker run --rm --platform "$DOCKER_PLATFORM" \
    -e API_SECRET_KEY="$API_SECRET_KEY" \
    -v "$TMP_CONFIG:/app/config.yaml:ro" \
    --entrypoint disaster_recovery \
    "$REMINISCE_IMAGE" \
    node-id --config /app/config.yaml
fi

# ─── Mode: --verify-only (non-destructive) ─────────────────────────────────────
if [[ "$MODE" == "verify-only" ]]; then
  echo "==> Verifying deterministic Node ID..."
  write_temp_config "$TMP_CONFIG" "postgres://localhost:5432/reminisce_db" \
    "/app/uploaded_images" "/app/uploaded_videos" "/app/data/p2p" "false"
  chmod 644 "$TMP_CONFIG" # contains NO secret
  docker run --rm --platform "$DOCKER_PLATFORM" \
    -e API_SECRET_KEY="$API_SECRET_KEY" \
    -v "$TMP_CONFIG:/app/config.yaml:ro" \
    --entrypoint disaster_recovery \
    "$REMINISCE_IMAGE" \
    node-id --config /app/config.yaml

  echo ""
  echo "==> Fetching encrypted manifest + DB snapshot over Tailscale (non-destructive)..."
  docker run --rm --platform "$DOCKER_PLATFORM" \
    -e API_SECRET_KEY="$API_SECRET_KEY" \
    -v "$TMP_CONFIG:/app/config.yaml:ro" \
    --entrypoint sh \
    "$REMINISCE_IMAGE" \
    -c '
      set -eu
      trap "rm -f /tmp/prod_verify.dump /tmp/prod_verify.toc" EXIT
      disaster_recovery db --config /app/config.yaml --from-mesh "$@" --out /tmp/prod_verify.dump
      echo ""
      echo "==> Validating archive TOC (pg_restore --list):"
      pg_restore --list /tmp/prod_verify.dump > /tmp/prod_verify.toc
      head -n 25 /tmp/prod_verify.toc
    ' -- "${NODE_ARGS[@]}"

  echo ""
  echo "OK: Non-destructive verification succeeded (no DB modified, temp dump removed)."
  exit 0
fi

# ─── Modes: --full / --db-only ─────────────────────────────────────────────────
RESTORE_DIR="$(mkdir -p "$RESTORE_DIR" && cd "$RESTORE_DIR" && pwd)"
mkdir -p "$RESTORE_DIR/uploaded_images" "$RESTORE_DIR/uploaded_videos" "$RESTORE_DIR/data/p2p" "$RESTORE_DIR/postgres_data"

# Ensure container user (uid/gid 10001) can write restored files.
docker run --rm --platform "$DOCKER_PLATFORM" -v "$RESTORE_DIR:/restore" --entrypoint sh "$REMINISCE_IMAGE" \
  -c 'chown -R 10001:10001 /restore/uploaded_images /restore/uploaded_videos /restore/data/p2p' >/dev/null 2>&1 || true

DOCKER_NET_ARGS=()
if [[ -z "$TARGET_DB_URL" ]]; then
  if [[ "$POSTGRES_PASSWORD" == "CHANGE_ME_NEW_DB_PASSWORD" ]]; then
    echo "ERROR: Set POSTGRES_PASSWORD (for the new recovery DB) or pass --target-db-url." >&2
    exit 1
  fi
  echo "==> Starting fresh PostgreSQL container ($PG_CONTAINER)..."
  docker network inspect "$PG_NETWORK" >/dev/null 2>&1 || docker network create "$PG_NETWORK" >/dev/null
  if docker ps -a --format '{{.Names}}' | grep -qx "$PG_CONTAINER"; then
    echo "    Container $PG_CONTAINER already exists — reusing it."
    docker start "$PG_CONTAINER" >/dev/null
  else
    docker run -d --platform "$DOCKER_PLATFORM" \
      --name "$PG_CONTAINER" \
      --network "$PG_NETWORK" \
      -e POSTGRES_DB=reminisce_db \
      -e POSTGRES_USER=postgres \
      -e POSTGRES_PASSWORD="$POSTGRES_PASSWORD" \
      -v "$RESTORE_DIR/postgres_data:/var/lib/postgresql/data" \
      "$POSTGRES_IMAGE" >/dev/null
  fi
  echo -n "    Waiting for PostgreSQL to accept connections"
  for _ in $(seq 1 45); do
    if docker exec "$PG_CONTAINER" pg_isready -U postgres -d reminisce_db >/dev/null 2>&1; then
      echo " ready."
      break
    fi
    echo -n "."
    sleep 2
  done
  TARGET_DB_URL="postgres://postgres:${POSTGRES_PASSWORD}@${PG_CONTAINER}:5432/reminisce_db"
  DOCKER_NET_ARGS=("--network" "$PG_NETWORK")
fi

# Save a ready-to-use config.yaml (mode 0600, owned by 10001:10001 if possible) in RESTORE_DIR.
write_temp_config "$RESTORE_DIR/config.yaml" "$TARGET_DB_URL" \
  "/app/uploaded_images" "/app/uploaded_videos" "/app/data/p2p" "true"
write_temp_config "$TMP_CONFIG" "$TARGET_DB_URL" \
  "/app/uploaded_images" "/app/uploaded_videos" "/app/data/p2p" "false"
chmod 644 "$TMP_CONFIG" # contains NO secret; container gets API_SECRET_KEY via env

DR_SUBCMD="full"
if [[ "$MODE" == "db-only" ]]; then
  DR_SUBCMD="db"
fi

echo "==> Running disaster_recovery ${DR_SUBCMD} --from-mesh..."
docker run --rm --platform "$DOCKER_PLATFORM" \
  "${DOCKER_NET_ARGS[@]}" \
  -e API_SECRET_KEY="$API_SECRET_KEY" \
  -v "$TMP_CONFIG:/app/config.yaml:ro" \
  -v "$RESTORE_DIR/uploaded_images:/app/uploaded_images" \
  -v "$RESTORE_DIR/uploaded_videos:/app/uploaded_videos" \
  -v "$RESTORE_DIR/data/p2p:/app/data/p2p" \
  --entrypoint disaster_recovery \
  "$REMINISCE_IMAGE" \
  "$DR_SUBCMD" \
  --config /app/config.yaml \
  --from-mesh \
  "${NODE_ARGS[@]}" \
  --out /tmp/recovery.dump \
  --pg-restore \
  --target-db-url "$TARGET_DB_URL" \
  --clean

# Print quick sanity counts if using the managed recovery container.
if docker ps --format '{{.Names}}' | grep -qx "$PG_CONTAINER"; then
  echo ""
  echo "==> Restored database counts:"
  docker exec "$PG_CONTAINER" psql -U postgres -d reminisce_db -c \
    "SELECT 'users' AS tbl, COUNT(*) FROM users
     UNION ALL SELECT 'images', COUNT(*) FROM images WHERE deleted_at IS NULL
     UNION ALL SELECT 'videos', COUNT(*) FROM videos WHERE deleted_at IS NULL;" || true
fi

echo ""
echo "OK: Recovery complete!"
echo "    Config : $RESTORE_DIR/config.yaml (contains api_secret_key, mode 600)"
echo "    Images : $RESTORE_DIR/uploaded_images"
echo "    Videos : $RESTORE_DIR/uploaded_videos"
echo "    P2P    : $RESTORE_DIR/data/p2p"
