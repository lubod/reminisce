//! Direct P2PService tests (LAN / Tailscale direct QUIC without a coordinator).

use std::time::Duration;
use np2p::crypto::NodeIdentity;
use np2p::network::{Message, Node, P2PService, Protocol};

#[tokio::test]
async fn p2p_service_requires_registry_for_direct_connects() {
    let service = P2PService::new("127.0.0.1:0".parse().unwrap(), NodeIdentity::generate())
        .await
        .expect("binds");

    let err = service
        .connect_to_addr("127.0.0.1:1".parse().unwrap())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not in registry"), "err: {err}");

    let err = service.connect_to_peer("deadbeef").await.unwrap_err();
    assert!(err.to_string().contains("Peer not in registry"), "err: {err}");

    let _ = service.node().local_addr().unwrap();
    let _ = service.identity().node_id().len();
}

#[tokio::test]
async fn p2p_service_sends_direct_and_errors_for_unknown_peer() {
    let server_id = NodeIdentity::generate();
    let server_hex = hex::encode(server_id.node_id());
    let server_node = Node::new("127.0.0.1:0".parse().unwrap(), server_id).unwrap();
    let server_addr = server_node.local_addr().unwrap();

    tokio::spawn(async move {
        while let Some(incoming) = server_node.accept().await {
            if let Ok(conn) = incoming.await {
                tokio::spawn(async move {
                    if let Ok((mut send, mut recv)) = conn.accept_bi().await {
                        if let Ok(Message::Handshake { node_id, .. }) = Protocol::receive(&mut recv).await {
                            let _ = Protocol::send(&mut send, &Message::HandshakeAck { node_id }).await;
                        }
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                });
            }
        }
    });

    let client = P2PService::new("127.0.0.1:0".parse().unwrap(), NodeIdentity::generate())
        .await
        .unwrap();
    client.registry.upsert(server_hex.clone(), server_addr);

    let msg = Message::Handshake {
        node_id: [6u8; 32],
        version: np2p::PROTOCOL_VERSION.into(),
    };

    // Direct path succeeds.
    let resp = client.send_message(&server_hex, &msg).await.expect("direct send");
    assert!(matches!(resp, Message::HandshakeAck { .. }));

    // Unknown peer returns error immediately (no coordinator fallback).
    let err = client.send_message("nosuchnode", &msg).await.unwrap_err();
    assert!(err.to_string().contains("not in registry"), "err: {err}");
}

#[tokio::test]
async fn p2p_service_connect_to_peer_succeeds() {
    let server_id = NodeIdentity::generate();
    let server_hex = hex::encode(server_id.node_id());
    let server_node = Node::new("127.0.0.1:0".parse().unwrap(), server_id).unwrap();
    let server_addr = server_node.local_addr().unwrap();

    tokio::spawn(async move {
        if let Some(incoming) = server_node.accept().await {
            let _ = incoming.await;
        }
    });

    let client = P2PService::new("127.0.0.1:0".parse().unwrap(), NodeIdentity::generate())
        .await
        .unwrap();
    client.registry.upsert(server_hex.clone(), server_addr);

    let conn = client.connect_to_peer(&server_hex).await.expect("connect_to_peer succeeds");
    assert_eq!(conn.remote_address(), server_addr);
}

#[tokio::test]
async fn p2p_service_with_allowed_nodes_filters_unlisted_peers() {
    let allowed_id = hex::encode(NodeIdentity::generate().node_id());
    let denied_id = hex::encode(NodeIdentity::generate().node_id());
    let service = P2PService::with_allowed_nodes(
        "127.0.0.1:0".parse().unwrap(),
        NodeIdentity::generate(),
        vec![allowed_id.clone()],
    )
    .await
    .unwrap();

    service.registry.upsert(allowed_id.clone(), "100.64.0.10:5050".parse().unwrap());
    service.registry.upsert(denied_id.clone(), "100.64.0.11:5050".parse().unwrap());

    assert!(service.registry.get(&allowed_id).is_some());
    assert!(service.registry.get(&denied_id).is_none());
}
