# np2p Design Document

> **Status:** Updated to reflect the current Tailscale-only QUIC implementation (the original pre-implementation draft envisioned UDP hole punching, a Noise handshake, and a relay/rendezvous coordinator, which have all been superseded or removed).

## 1. Objective
Build a lightweight, secure, self-hosted Peer-to-Peer (P2P) storage networking library for distributed, resilient media and database backup using erasure coding across user-owned storage nodes (`np2pd`).

## 2. Core Design

### Connectivity & Discovery
- **Direct QUIC Transport:** Connections run over QUIC/TLS 1.3 (`quinn` + `rustls`) directly between peers on the same LAN or across a Tailscale WireGuard tailnet (`100.64.0.0/10` / `*.ts.net`).
- **LAN Discovery:** Storage nodes broadcast Ed25519-signed UDP announcements on port `5066` every 10s.
- **Tailscale Unicast Write-In:** Over Tailscale (which does not forward LAN broadcasts), nodes pass `--announce-addr <home-tailscale-ip>:5066` to send signed unicast discovery packets carrying their local `advertise_ip`.
- **No Coordinator / Relay:** There is no central rendezvous server or relay fallback.

### Security
- **Identity:** Ed25519 public keys serve as 64-hex Node IDs, bound directly into self-signed TLS 1.3 certificates verified via strict `subjectPublicKeyInfo` extraction.
- **Deterministic Recovery Option:** With `p2p_deterministic_identity: true` and `p2p_identity_kdf: "argon2id"`, the server identity is derived from `api_secret_key` via Argon2id.
- **Admission Control & Fail-Closed Nodes:** The home server restricts storage peers via `p2p_allowed_node_ids`. Storage nodes (`np2pd`) fail closed and require `--authorized-node-id <home-server-id>` (or explicit `--allow-unpinned`).
- **Operation-Bound Shard Tokens:** Every store/retrieve/delete request carries an Ed25519-signed token over `op_tag || shard_hash || timestamp` (±5 minute replay window).

### Distributed Storage (The Backup System)
- **Erasure Coding (EC):** 3/5 Reed-Solomon scheme (`DATA_SHARDS = 3`, `PARITY_SHARDS = 2`, `TOTAL_SHARDS = 5`). Any 3 shards reconstruct the original file.
- **Encryption-at-Rest:** Files are encrypted with ChaCha20-Poly1305 using a per-file 32-byte key (wrapped in Argon2id key envelope `v1`) and deterministic nonce `BLAKE3(key || context || content_hash)[0..12]` before sharding.
- **Segmented Large Files:** Files >256 MB are encrypted and erasure-coded per segment.
- **Content Addressing & Placement:** BLAKE3 hashes identify files and shards; rendezvous hashing (`BLAKE3(file_hash || node_id)`) assigns shard placement deterministically.
- **Health Auditing:** Periodic audit worker verifies shard integrity, repairs degraded files, and sweeps unreferenced shards.

## 3. Components
1. **Home Server (`reminisce`):** Orchestrates replication, auditing, rebalancing, DB snapshots, and restores.
2. **Storage Node Daemon (`np2pd`):** Lightweight content-addressed shard server running on dedicated hardware (e.g. Raspberry Pi) with a 100 MB free-space guard.
3. **Peer Registry (`PeerRegistry`):** Tracks discovered peers, prefers LAN addresses over Tailscale when both are reachable, and enforces admission control.
4. **Storage Engine (`storage/`):** Handles ChaCha20-Poly1305 encryption, Reed-Solomon encoding/decoding, and atomic disk writes.

## 4. Storage Flow
1. **Ingest:** Home Server stores the uploaded media file locally and records its BLAKE3 hash.
2. **Encrypt:** Encrypt with a per-file random key (envelope-wrapped under the Argon2id master key).
3. **Shard:** Encode encrypted payload into 5 Reed-Solomon shards (3 data + 2 parity).
4. **Distribute:** Upload shards over QUIC to top 5 rendezvous-ranked storage nodes with operation-bound store tokens.
5. **Track:** Persist shard locations in PostgreSQL (`p2p_shards`, or `db_backup_shards` for DB snapshots) and publish encrypted DB restore manifests to the mesh.
