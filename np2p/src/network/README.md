# P2P Network Layer (`np2p/src/network/`)

## Purpose
Manages QUIC transport connections, peer discovery on local networks and Tailscale overlays, message framing, and bi-directional stream multiplexing.

## Framing & Wire Protocol
- **Message Framing**: `[4-byte Big-Endian Length Header] + [Bincode-serialized Payload]`.
- **Payload Cap**: Max message payload size is capped at 128 MiB (`MAX_MESSAGE_LEN`) to prevent memory exhaustion from malformed streams while fitting single-frame shard responses.
- **Transport**: Quinn (QUIC over UDP). TLS certificates are dynamically derived from node Ed25519 identity keys.
- **Shard lifecycle**: `StoreShard*` (upload), `RetrieveShard*` (download), and `DeleteShard*` (retention pruning). New `Message` variants MUST be appended at the end of the enum — bincode encodes the variant index, so inserting/reordering breaks wire compatibility with existing peers. Variants `7..=19` are kept as hidden `Reserved*` placeholders after removing the coordinator/tunnel/channel layers.
- **Pinned objects**: `StorePinnedObject` / `GetPinnedObject` provide a name-addressed, overwritable store for small critical metadata (e.g. the DB-backup restore manifest), token-authed over `blake3(name)`. This lets the restore map live on the mesh and survive a home-server disk loss.

## Discovery & Routing Topology
```
Local LAN ────▶ UDP Broadcast (:5066) ───▶ Signed Announcement ─▶ Direct QUIC Mesh
Tailscale VPN ─▶ UDP Unicast Write-In ──┘   (+ signed advertise_ip)  (100.64.0.0/10 / LAN)
```

1. **LAN Broadcast & Unicast Write-In (`discovery.rs`)**: Storage nodes broadcast signed UDP packets on port 5066 every 10 seconds, and optionally send signed unicast ("write-in") packets to `--announce-addr` targets (such as a home server over Tailscale, where broadcasts do not traverse `tailscale0`). Unicast announcements carry a signed `advertise_ip` (auto-detected via routing socket when omitted) so Docker bridge NAT on the receiving host cannot mask the sender's real overlay IP. `PeerRegistry` prefers LAN (tier 2) over Tailscale (tier 1) and public IPs (tier 0), while `upsert_override` lets CLI restore tools explicitly force a Tailscale IP.
2. **Direct Connection**: All shard and metadata traffic connects directly to the target node IP via QUIC (`P2PService::send_message`).

## Key Files
- [protocol.rs](file:///Users/ldr/work/reminisce/np2p/src/network/protocol.rs): Message definitions and enum payloads.
- [transport.rs](file:///Users/ldr/work/reminisce/np2p/src/network/transport.rs): Quinn QUIC endpoint creation and TLS configuration.
- [discovery.rs](file:///Users/ldr/work/reminisce/np2p/src/network/discovery.rs): UDP LAN broadcast and Tailscale unicast write-in discovery.
- [peer_registry.rs](file:///Users/ldr/work/reminisce/np2p/src/network/peer_registry.rs): Tiered peer address book with admission allow-list and explicit CLI overrides (`upsert_override`).

## Invariants & Gotchas
- **Streaming Shard Upload Hash Check**: When receiving streaming shard uploads, nodes compute BLAKE3 hashes incrementally on incoming bytes and write to `.tmp` files. Shards are finalized and renamed ONLY if the calculated BLAKE3 hash matches the expected shard ID.
