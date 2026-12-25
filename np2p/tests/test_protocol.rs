/// Unit tests for the np2p wire protocol (bincode serialization / framing).
/// These tests do not require a live QUIC connection — they verify that every
/// Message variant survives a round-trip through bincode and that the length
/// prefix framing never produces corrupt frames.
use np2p::network::protocol::Message;
use np2p::crypto::ShardToken;

fn roundtrip(msg: &Message) -> Message {
    let bytes = bincode::serialize(msg).expect("serialize");
    bincode::deserialize::<Message>(&bytes).expect("deserialize")
}

// ---------------------------------------------------------------------------
// Round-trip tests for every Message variant
// ---------------------------------------------------------------------------

#[test]
fn rt_handshake() {
    let msg = Message::Handshake { node_id: [0xABu8; 32], version: "0.1.0".into() };
    let rt = roundtrip(&msg);
    if let Message::Handshake { node_id, version } = rt {
        assert_eq!(node_id, [0xABu8; 32]);
        assert_eq!(version, "0.1.0");
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_handshake_ack() {
    let msg = Message::HandshakeAck { node_id: [0x11u8; 32] };
    let rt = roundtrip(&msg);
    if let Message::HandshakeAck { node_id } = rt {
        assert_eq!(node_id, [0x11u8; 32]);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_store_shard_request() {
    let payload = vec![1u8, 2, 3, 4, 5];
    let hash = [0x22u8; 32];
    let token = ShardToken {
        owner_node_id: [0u8; 32],
        timestamp: 0,
        signature: vec![],
    };
    let msg = Message::StoreShardRequest { shard_hash: hash, data: payload.clone(), token: token.clone() };
    let rt = roundtrip(&msg);
    if let Message::StoreShardRequest { shard_hash, data, token: t } = rt {
        assert_eq!(shard_hash, hash);
        assert_eq!(data, payload);
        assert_eq!(t.owner_node_id, token.owner_node_id);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_store_shard_response_success() {
    let msg = Message::StoreShardResponse { shard_hash: [0xFFu8; 32], success: true, available_space_bytes: 1024 };
    let rt = roundtrip(&msg);
    if let Message::StoreShardResponse { success, available_space_bytes, .. } = rt {
        assert!(success);
        assert_eq!(available_space_bytes, 1024);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_retrieve_shard_request() {
    let token = ShardToken {
        owner_node_id: [0u8; 32],
        timestamp: 0,
        signature: vec![],
    };
    let msg = Message::RetrieveShardRequest { shard_hash: [0x33u8; 32], token: token.clone() };
    let rt = roundtrip(&msg);
    if let Message::RetrieveShardRequest { shard_hash, token: t } = rt {
        assert_eq!(shard_hash, [0x33u8; 32]);
        assert_eq!(t.owner_node_id, token.owner_node_id);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_retrieve_shard_response_with_data() {
    let data = vec![9u8; 256];
    let msg = Message::RetrieveShardResponse { shard_hash: [0x44u8; 32], data: Some(data.clone()) };
    let rt = roundtrip(&msg);
    if let Message::RetrieveShardResponse { data: Some(d), .. } = rt {
        assert_eq!(d, data);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_retrieve_shard_response_none() {
    let msg = Message::RetrieveShardResponse { shard_hash: [0x55u8; 32], data: None };
    let rt = roundtrip(&msg);
    if let Message::RetrieveShardResponse { data, .. } = rt {
        assert!(data.is_none());
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_heartbeat() {
    let msg = Message::Heartbeat { available_space_bytes: 123_456_789 };
    let rt = roundtrip(&msg);
    if let Message::Heartbeat { available_space_bytes } = rt {
        assert_eq!(available_space_bytes, 123_456_789);
    } else { panic!("wrong variant"); }
}

#[test]
fn wire_indices_remain_stable_after_coordinator_removal() {
    let err_bytes = bincode::serialize(&Message::Error {
        code: 404,
        message: String::new(),
    })
    .unwrap();
    assert_eq!(&err_bytes[0..4], &20u32.to_le_bytes());

    let ack_bytes = bincode::serialize(&Message::StoreShardStreamAck { ready: true }).unwrap();
    assert_eq!(&ack_bytes[0..4], &22u32.to_le_bytes());
}

#[test]
fn rt_error_message() {
    let msg = Message::Error { code: 404, message: "not found".into() };
    let rt = roundtrip(&msg);
    if let Message::Error { code, message } = rt {
        assert_eq!(code, 404);
        assert_eq!(message, "not found");
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_store_shard_stream_init() {
    let hash = [0xBBu8; 32];
    let token = ShardToken {
        owner_node_id: [0xCCu8; 32],
        timestamp: 1_700_000_000,
        signature: vec![1, 2, 3],
    };
    let msg = Message::StoreShardStreamInit {
        file_hash: hash,
        shard_index: 3,
        total_shard_bytes: 1_000_000,
        segment_count: 2,
        token,
    };
    let rt = roundtrip(&msg);
    if let Message::StoreShardStreamInit { file_hash, shard_index, total_shard_bytes, segment_count, token } = rt {
        assert_eq!(file_hash, hash);
        assert_eq!(shard_index, 3);
        assert_eq!(total_shard_bytes, 1_000_000);
        assert_eq!(segment_count, 2);
        assert_eq!(token.owner_node_id, [0xCCu8; 32]);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_store_shard_stream_ack() {
    let msg = Message::StoreShardStreamAck { ready: true };
    let rt = roundtrip(&msg);
    if let Message::StoreShardStreamAck { ready } = rt {
        assert!(ready);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_store_shard_chunk() {
    let data = vec![0xCCu8; 64 * 1024];
    let msg = Message::StoreShardChunk { data: data.clone() };
    let rt = roundtrip(&msg);
    if let Message::StoreShardChunk { data: d } = rt {
        assert_eq!(d.len(), 64 * 1024);
        assert_eq!(d, data);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_store_shard_stream_final() {
    let hash = [0xDDu8; 32];
    let msg = Message::StoreShardStreamFinal { shard_hash: hash };
    let rt = roundtrip(&msg);
    if let Message::StoreShardStreamFinal { shard_hash } = rt {
        assert_eq!(shard_hash, hash);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_store_shard_stream_response() {
    let msg = Message::StoreShardStreamResponse { success: false, available_space_bytes: 512 };
    let rt = roundtrip(&msg);
    if let Message::StoreShardStreamResponse { success, available_space_bytes } = rt {
        assert!(!success);
        assert_eq!(available_space_bytes, 512);
    } else { panic!("wrong variant"); }
}

// ---------------------------------------------------------------------------
// Framing: length-prefix encoding
// ---------------------------------------------------------------------------

#[test]
fn framing_length_prefix_matches_payload() {
    let msg = Message::Heartbeat { available_space_bytes: 42 };
    let payload = bincode::serialize(&msg).unwrap();
    let len = payload.len() as u32;
    let framed: Vec<u8> = len.to_be_bytes().iter().chain(payload.iter()).cloned().collect();

    let recovered_len = u32::from_be_bytes(framed[0..4].try_into().unwrap()) as usize;
    assert_eq!(recovered_len, payload.len());

    let recovered: Message = bincode::deserialize(&framed[4..4 + recovered_len]).unwrap();
    if let Message::Heartbeat { available_space_bytes } = recovered {
        assert_eq!(available_space_bytes, 42);
    } else { panic!("wrong variant after frame decode"); }
}

#[test]
fn corrupt_bytes_produce_deserialization_error() {
    let garbage = vec![0xFFu8; 32];
    let result = bincode::deserialize::<Message>(&garbage);
    assert!(result.is_err(), "random bytes should fail to deserialize as Message");
}

#[test]
fn empty_payload_produces_deserialization_error() {
    let result = bincode::deserialize::<Message>(&[]);
    assert!(result.is_err());
}

#[test]
fn rt_list_shards_request() {
    let identity = np2p::crypto::NodeIdentity::generate();
    let token = identity.create_shard_token(np2p::crypto::ShardOp::List, &[0u8; 32]);
    let msg = Message::ListShardsRequest { prefix: Some("ab".to_string()), token: token.clone() };
    let rt = roundtrip(&msg);
    if let Message::ListShardsRequest { prefix, token: rt_token } = rt {
        assert_eq!(prefix, Some("ab".to_string()));
        assert_eq!(rt_token.owner_node_id, token.owner_node_id);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_list_shards_response() {
    let msg = Message::ListShardsResponse {
        prefix: Some("ab".to_string()),
        shards: vec![[1u8; 32], [2u8; 32]],
        available_space_bytes: 1024 * 1024 * 100,
    };
    let rt = roundtrip(&msg);
    if let Message::ListShardsResponse { prefix, shards, available_space_bytes } = rt {
        assert_eq!(prefix, Some("ab".to_string()));
        assert_eq!(shards.len(), 2);
        assert_eq!(available_space_bytes, 1024 * 1024 * 100);
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_verify_shard_request_and_response() {
    let identity = np2p::crypto::NodeIdentity::generate();
    let shard_hash = [0x77u8; 32];
    let challenge = [0x88u8; 32];
    let token = identity.create_shard_token(np2p::crypto::ShardOp::Verify, &shard_hash);
    let req = Message::VerifyShardRequest { shard_hash, challenge, token: token.clone() };
    let rt = roundtrip(&req);
    if let Message::VerifyShardRequest { shard_hash: h, challenge: c, token: t } = rt {
        assert_eq!(h, shard_hash);
        assert_eq!(c, challenge);
        assert_eq!(t.owner_node_id, token.owner_node_id);
    } else { panic!("wrong variant"); }

    let resp = Message::VerifyShardResponse { shard_hash, proof_hash: Some([0x99u8; 32]) };
    let rt_resp = roundtrip(&resp);
    if let Message::VerifyShardResponse { shard_hash: h, proof_hash } = rt_resp {
        assert_eq!(h, shard_hash);
        assert_eq!(proof_hash, Some([0x99u8; 32]));
    } else { panic!("wrong variant"); }
}

#[test]
fn rt_delete_pinned_object_and_response() {
    let identity = np2p::crypto::NodeIdentity::generate();
    let name = "manifest:old".to_string();
    let name_hash: [u8; 32] = blake3::hash(name.as_bytes()).into();
    let token = identity.create_shard_token(np2p::crypto::ShardOp::Delete, &name_hash);
    let req = Message::DeletePinnedObject { name: name.clone(), token: token.clone() };
    let rt = roundtrip(&req);
    if let Message::DeletePinnedObject { name: n, token: t } = rt {
        assert_eq!(n, name);
        assert_eq!(t.owner_node_id, token.owner_node_id);
    } else { panic!("wrong variant"); }

    let resp = Message::DeletePinnedResponse { success: true };
    let rt_resp = roundtrip(&resp);
    if let Message::DeletePinnedResponse { success } = rt_resp {
        assert!(success);
    } else { panic!("wrong variant"); }
}
