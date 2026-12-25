//! Top-level P2P service: QUIC transport, peer registry, and message dispatch.
//!
//! P2PService owns the Node (QUIC listener/dialer), the PeerRegistry (in-memory
//! address book), and the node identity (Ed25519 keypair). All higher-level
//! operations (store shard, retrieve shard, announce) go through this facade.

use std::net::SocketAddr;
use std::sync::Arc;
use crate::error::Result;
use crate::crypto::NodeIdentity;
use crate::network::transport::Node;
use crate::network::peer_registry::PeerRegistry;
use crate::network::protocol::Message;
use tokio::time::Duration;
use tracing::{info, error};

pub struct P2PService {
    node: Node,
    identity: Arc<NodeIdentity>,
    pub registry: PeerRegistry,
}

impl P2PService {
    pub async fn new(listen_addr: SocketAddr, identity: NodeIdentity) -> Result<Self> {
        Self::with_registry(listen_addr, identity, PeerRegistry::new()).await
    }

    /// Service whose peer registry only admits the listed node IDs (mesh
    /// admission control). An empty list means open admission.
    pub async fn with_allowed_nodes(
        listen_addr: SocketAddr,
        identity: NodeIdentity,
        allowed_nodes: Vec<String>,
    ) -> Result<Self> {
        let registry = if allowed_nodes.is_empty() {
            PeerRegistry::new()
        } else {
            PeerRegistry::with_allow_list(allowed_nodes)
        };
        Self::with_registry(listen_addr, identity, registry).await
    }

    pub async fn with_registry(
        listen_addr: SocketAddr,
        identity: NodeIdentity,
        registry: PeerRegistry,
    ) -> Result<Self> {
        let std_socket = std::net::UdpSocket::bind(listen_addr)?;
        std_socket.set_nonblocking(true)?;
        let node = Node::from_socket(std_socket, identity.clone())?;

        // Bound registry growth: evict entries not seen for an hour. Peers
        // reappear via the next LAN broadcast or Tailscale unicast announcement.
        let sweeper = registry.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(600));
            loop {
                interval.tick().await;
                sweeper.remove_stale(3600);
            }
        });

        Ok(Self {
            node,
            identity: Arc::new(identity),
            registry,
        })
    }

    /// Connect directly to a known socket address.
    ///
    /// The peer's Node ID is resolved from the registry by address and bound to the
    /// QUIC connection. If the address is not a registered peer, the connection is
    /// refused (identity cannot be verified).
    pub async fn connect_to_addr(&self, addr: SocketAddr) -> Result<quinn::Connection> {
        let node_id = self.registry.find_by_addr(addr).ok_or_else(|| {
            crate::error::Np2pError::Network(format!(
                "Cannot verify peer identity: {} not in registry",
                addr
            ))
        })?;
        info!("[P2P] Connecting to {} as node {}", addr, node_id);
        let res = tokio::time::timeout(Duration::from_secs(10), self.node.connect(addr, &node_id)).await;
        match res {
            Ok(Ok(conn)) => {
                info!("[P2P] Connected to {} ({})", addr, node_id);
                Ok(conn)
            }
            Ok(Err(e)) => {
                error!("[P2P] Connection to {} failed: {}", addr, e);
                Err(e)
            }
            Err(_) => {
                error!("[P2P] Connection to {} timed out", addr);
                Err(crate::error::Np2pError::Network(format!("Timeout connecting to {}", addr)))
            }
        }
    }

    /// Connect to a peer by node_id, looking up its address in the registry.
    pub async fn connect_to_peer(&self, node_id: &str) -> Result<quinn::Connection> {
        let peer = self.registry.get(node_id).ok_or_else(|| {
            crate::error::Np2pError::Network(format!("Peer not in registry: {}", node_id))
        })?;
        info!("[P2P] Connecting to peer {} at {}", node_id, peer.addr);
        let res = tokio::time::timeout(Duration::from_secs(10), self.node.connect(peer.addr, node_id)).await;
        match res {
            Ok(Ok(conn)) => {
                info!("[P2P] Connected to peer {} at {}", node_id, peer.addr);
                Ok(conn)
            }
            Ok(Err(e)) => {
                error!("[P2P] Connection to peer {} failed: {}", node_id, e);
                Err(e)
            }
            Err(_) => {
                error!("[P2P] Connection to peer {} timed out", node_id);
                Err(crate::error::Np2pError::Network(format!("Timeout connecting to peer {}", node_id)))
            }
        }
    }

    /// Send a single request Message and receive a response directly over QUIC
    /// (LAN or Tailscale).
    pub async fn send_message(
        &self,
        node_id: &str,
        message: &Message,
    ) -> Result<Message> {
        let peer = self.registry.get(node_id).ok_or_else(|| {
            crate::error::Np2pError::Network(format!("Peer {} not in registry", node_id))
        })?;
        self.try_direct(peer.addr, message).await
    }

    async fn try_direct(&self, addr: SocketAddr, message: &Message) -> Result<Message> {
        use crate::network::protocol::Protocol;
        let conn = self.connect_to_addr(addr).await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        Protocol::send(&mut send, message).await?;
        let _ = send.finish();
        Protocol::receive(&mut recv).await
    }

    pub fn node(&self) -> &Node {
        &self.node
    }

    pub fn identity(&self) -> Arc<NodeIdentity> {
        self.identity.clone()
    }
}
