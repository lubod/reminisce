use serde::{Serialize, Deserialize};
use crate::crypto::ShardToken;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub enum Message {
    /// Initial handshake to identify peers and negotiate versions.
    Handshake { node_id: [u8; 32], version: String },
    HandshakeAck { node_id: [u8; 32] },

    /// Request to store an encrypted shard.
    StoreShardRequest { shard_hash: [u8; 32], data: Vec<u8>, token: ShardToken },
    /// `available_space_bytes` is the node's remaining storage after this write; it lets
    /// the home server surface per-peer disk health without running node_exporter on
    /// storage nodes (Raspberry Pi).
    StoreShardResponse { shard_hash: [u8; 32], success: bool, available_space_bytes: u64 },

    /// Request to retrieve an encrypted shard.
    RetrieveShardRequest { shard_hash: [u8; 32], token: ShardToken },
    RetrieveShardResponse { shard_hash: [u8; 32], data: Option<Vec<u8>> },

    /// Periodic heartbeat to maintain NAT mappings and report status.
    Heartbeat { available_space_bytes: u64 },

    // Variants 7..=19 were formerly coordinator/relay/tunnel/channel messages.
    // Keep these placeholders in-place to preserve bincode wire indices (Error = 20,
    // StoreShardStreamAck = 22, etc.) for existing running np2pd Raspberry Pi nodes.
    #[doc(hidden)]
    Reserved07,
    #[doc(hidden)]
    Reserved08,
    #[doc(hidden)]
    Reserved09,
    #[doc(hidden)]
    Reserved10,
    #[doc(hidden)]
    Reserved11,
    #[doc(hidden)]
    Reserved12,
    #[doc(hidden)]
    Reserved13,
    #[doc(hidden)]
    Reserved14,
    #[doc(hidden)]
    Reserved15,
    #[doc(hidden)]
    Reserved16,
    #[doc(hidden)]
    Reserved17,
    #[doc(hidden)]
    Reserved18,
    #[doc(hidden)]
    Reserved19,

    /// Generic error message.
    Error { code: u16, message: String },

    /// Streaming shard upload for large files: one stream per shard, followed by
    /// StoreShardChunk messages (≤ 32 MB each), terminated by StoreShardStreamFinal.
    /// The token is created over blake3(file_hash || shard_index) and is verified by
    /// the storage node before any chunk is accepted (mirrors StoreShardRequest auth).
    StoreShardStreamInit {
        file_hash: [u8; 32],
        shard_index: u8,
        total_shard_bytes: u64,
        segment_count: u32,
        token: ShardToken,
    },
    StoreShardStreamAck { ready: bool },
    StoreShardChunk { data: Vec<u8> },
    StoreShardStreamFinal { shard_hash: [u8; 32] },
    StoreShardStreamResponse { success: bool, available_space_bytes: u64 },

    /// Request to delete a shard (e.g. retention pruning of old DB snapshots).
    /// Appended last to preserve bincode wire indices of all earlier variants.
    DeleteShardRequest { shard_hash: [u8; 32], token: ShardToken },
    DeleteShardResponse { shard_hash: [u8; 32], success: bool },

    /// Name-addressed, overwritable object store for small critical metadata
    /// (e.g. the DB-backup restore manifest) so it survives a home-server disk loss.
    /// Token is created over blake3(name). Appended last for wire compatibility.
    StorePinnedObject { name: String, data: Vec<u8>, token: ShardToken },
    StorePinnedResponse { success: bool },
    GetPinnedObject { name: String, token: ShardToken },
    PinnedObjectResponse { data: Option<Vec<u8>> },

    /// Request to list stored shard hashes on the node (optionally scoped by 2-hex prefix).
    ListShardsRequest { prefix: Option<String>, token: ShardToken },
    ListShardsResponse { prefix: Option<String>, shards: Vec<[u8; 32]>, available_space_bytes: u64 },

    /// Stream an encrypted shard in chunks (supports shards of arbitrary size > 128 MB frame cap).
    RetrieveShardStreamInit { shard_hash: [u8; 32], token: ShardToken },
    RetrieveShardStreamAck { found: bool, total_bytes: u64 },
    RetrieveShardChunk { data: Vec<u8> },
    RetrieveShardStreamFinal { shard_hash: [u8; 32] },

    /// Verify shard integrity on disk via streaming challenge hash (`blake3(challenge || bytes)`).
    VerifyShardRequest { shard_hash: [u8; 32], challenge: [u8; 32], token: ShardToken },
    VerifyShardResponse { shard_hash: [u8; 32], proof_hash: Option<[u8; 32]> },

    /// Delete a pinned object from the storage node (e.g., superseded DB backup manifests).
    DeletePinnedObject { name: String, token: ShardToken },
    DeletePinnedResponse { success: bool },
}

/// Hard cap on the size of a single framed protocol message.
///
/// A peer that declares a larger frame is treated as malicious/corrupt and the
/// connection message is rejected BEFORE any buffer of the declared size is
/// allocated (prevents memory-exhaustion via a forged length prefix).
///
/// NOTE: this must stay >= ~90 MiB, not a small control-plane-only value: the
/// wire legitimately carries bulk payloads in single frames —
///   * `StoreShardChunk` messages up to 16 MiB (src/p2p_upload.rs CHUNK_MSG_SIZE,
///     which is documented as "kept safely under the protocol receive cap"),
///   * `RetrieveShardResponse` payloads for the largest single shard
///     (~85 MB for a 256 MB file split into 3 data shards) plus bincode overhead.
///
/// Peers are identity-authenticated, so this is a trust-boundary limit.
pub const MAX_MESSAGE_LEN: u32 = 128 * 1024 * 1024;

pub struct Protocol;

impl Protocol {
    pub async fn send(send: &mut quinn::SendStream, msg: &Message) -> crate::error::Result<()> {
        let bytes = bincode::serialize(msg)?;
        // Never silently truncate or send an unframeable message: reject anything
        // the receiver would refuse under MAX_MESSAGE_LEN before touching the wire.
        let len = u32::try_from(bytes.len())
            .map_err(|_| crate::error::Np2pError::Protocol(format!(
                "Message too large to frame ({} bytes)", bytes.len()
            )))?;
        if len > MAX_MESSAGE_LEN {
            return Err(crate::error::Np2pError::Network(format!(
                "Refusing to send {}-byte message: exceeds MAX_MESSAGE_LEN ({} bytes)",
                len, MAX_MESSAGE_LEN
            )));
        }

        send.write_all(&len.to_be_bytes()).await?;
        send.write_all(&bytes).await?;
        Ok(())
    }

    pub async fn receive(recv: &mut quinn::RecvStream) -> crate::error::Result<Message> {
        let mut len_buf = [0u8; 4];
        recv.read_exact(&mut len_buf).await?;
        let len = u32::from_be_bytes(len_buf) as usize;

        // Reject oversized frames BEFORE allocating the buffer of the declared
        // size: a forged length prefix must not be able to force a huge allocation.
        if len > MAX_MESSAGE_LEN as usize {
            return Err(crate::error::Np2pError::Network(format!(
                "Peer declared {}-byte message, exceeding MAX_MESSAGE_LEN ({} bytes) — rejecting without allocating",
                len, MAX_MESSAGE_LEN
            )));
        }

        let mut buf = vec![0u8; len];
        recv.read_exact(&mut buf).await?;

        let msg: Message = bincode::deserialize(&buf).map_err(|e| {
            // Distinguish unknown enum variant (version mismatch) from genuine corruption.
            if e.to_string().contains("expected a variant index") {
                crate::error::Np2pError::UnknownMessage(e.to_string())
            } else {
                crate::error::Np2pError::Serialization(e)
            }
        })?;
        Ok(msg)
    }
}
