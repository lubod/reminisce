use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::{info, warn, error};
use tracing_subscriber::EnvFilter;
use clap::Parser;
use np2p::crypto::NodeIdentity;
use np2p::network::{P2PService, ConnectionHandler};
use np2p::network::discovery;
use np2p::storage::DiskStorage;

#[derive(Parser, Debug)]
#[command(author, version, about = "np2p storage node daemon", long_about = None)]
struct Args {
    /// Address to listen on for P2P (QUIC) connections
    #[arg(short, long, default_value = "0.0.0.0:5050")]
    listen: SocketAddr,

    /// Directory to store shards and identity
    #[arg(short, long, default_value = "/data")]
    data_dir: PathBuf,

    /// Secret key in hex (optional, generates new if missing)
    #[arg(short, long)]
    secret_key: Option<String>,

    /// UDP port to broadcast discovery announcements on (LAN discovery)
    #[arg(long, default_value_t = discovery::DEFAULT_DISCOVERY_PORT)]
    discovery_port: u16,

    /// Direct unicast discovery target(s) to "write-in" to (e.g. home server Tailscale IP 100.x.y.z or 100.x.y.z:5066).
    /// Can be specified multiple times or comma-separated. Also reads NP2P_ANNOUNCE_ADDR.
    #[arg(long = "announce-addr", value_delimiter = ',')]
    announce_addrs: Vec<String>,

    /// Optional IP address to advertise in discovery announcements (auto-detected per target if omitted).
    /// Also reads NP2P_ADVERTISE_IP.
    #[arg(long)]
    advertise_ip: Option<std::net::IpAddr>,

    /// Authorized home server Node ID (hex format) allowed to store/retrieve shards.
    #[arg(long)]
    authorized_node_id: Option<String>,

    /// Explicitly allow running WITHOUT a pinned owner (insecure: any node with a
    /// self-signed recent token may store/retrieve/delete shards). Default is to
    /// FAIL CLOSED at startup unless --authorized-node-id is provided.
    #[arg(long)]
    allow_unpinned: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = rustls::crypto::ring::default_provider().install_default();

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive(tracing::Level::INFO.into()))
        .init();

    let args = Args::parse();

    if !args.data_dir.exists() {
        std::fs::create_dir_all(&args.data_dir)?;
    }

    let identity_path = args.data_dir.join("node.key");
    let identity = if let Some(key_hex) = args.secret_key {
        let bytes = hex::decode(key_hex)?;
        NodeIdentity::from_secret_bytes(&bytes)?
    } else if identity_path.exists() {
        info!("Loading identity from {:?}", identity_path);
        let bytes = std::fs::read(&identity_path)?;
        NodeIdentity::from_secret_bytes(&bytes)?
    } else {
        info!("Generating new identity...");
        let id = NodeIdentity::generate();
        std::fs::write(&identity_path, id.signing_key.to_bytes())?;
        info!("Identity saved to {:?}", identity_path);
        id
    };

    let node_id_hex = hex::encode(identity.node_id());
    info!("Node ID: {}", node_id_hex);
    std::fs::write(args.data_dir.join("node_id.txt"), &node_id_hex)?;

    let authorized_owner_id = args.authorized_node_id.as_ref().map(|s| {
        let mut key = [0u8; 32];
        hex::decode_to_slice(s, &mut key).expect("Invalid authorized_node_id hex format");
        key
    });

    if authorized_owner_id.is_none() && !args.allow_unpinned {
        error!(
            "FAIL CLOSED: refusing to start an unpinned storage node. Pass --authorized-node-id \
             <home-server-node-id> to restrict access, or --allow-unpinned to explicitly opt into \
             accepting self-signed store/retrieve/delete requests from any node."
        );
        anyhow::bail!("storage node requires --authorized-node-id or --allow-unpinned");
    }
    if authorized_owner_id.is_none() {
        warn!("⚠️  --allow-unpinned set: this storage node will accept shard store/retrieve/delete requests from ANY node that presents a self-signed token. Pin the owner with --authorized-node-id <home-server-node-id> to restrict access.");
    }

    let storage_path = args.data_dir.join("shards");
    let storage = DiskStorage::new(storage_path).await?;

    let service = P2PService::new(args.listen, identity.clone()).await?;
    let quic_port = service.node().local_addr()?.port();
    info!("np2p daemon listening on {}", service.node().local_addr()?);

    // LAN broadcast + optional direct unicast ("write-in") announcements (e.g. over Tailscale)
    let mut announce_addrs = args.announce_addrs.clone();
    if announce_addrs.is_empty() {
        if let Ok(env_targets) = std::env::var("NP2P_ANNOUNCE_ADDR") {
            announce_addrs.extend(
                env_targets
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty()),
            );
        }
    }
    let advertise_ip = args.advertise_ip.or_else(|| {
        std::env::var("NP2P_ADVERTISE_IP")
            .ok()
            .and_then(|s| s.trim().parse().ok())
    });

    discovery::start_broadcaster_with_targets(
        Arc::new(identity.clone()),
        quic_port,
        args.discovery_port,
        announce_addrs.clone(),
        advertise_ip,
    );
    if announce_addrs.is_empty() {
        info!("LAN broadcast discovery only on port {}", args.discovery_port);
    } else {
        info!(
            "LAN broadcast on port {} + unicast write-in (e.g. Tailscale) to {:?} (advertise_ip={:?})",
            args.discovery_port, announce_addrs, advertise_ip
        );
    }

    let service = Arc::new(service);
    let identity_arc = Arc::new(identity);

    // Bound concurrently-handled inbound connections. Per-STREAM concurrency is
    // additionally bounded globally by ConnectionHandler::inbound_stream_semaphore(),
    // so neither connections nor streams can pile up without limit under load or attack.
    const MAX_CONCURRENT_CONNECTIONS: usize = 64;
    let conn_sem = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_CONNECTIONS));

    loop {
        if let Some(incoming) = service.node().accept().await {
            let storage_clone = storage.clone();
            let identity_clone = identity_arc.clone();
            let allowed_owner = authorized_owner_id;
            let permit = match conn_sem.clone().acquire_owned().await {
                Ok(permit) => permit,
                Err(_) => {
                    warn!("Connection semaphore closed — dropping incoming connection");
                    continue;
                }
            };
            tokio::spawn(async move {
                // Released when this connection's handler task ends.
                let _permit = permit;
                match incoming.await {
                    Ok(conn) => {
                        let handler = ConnectionHandler::new(conn, storage_clone, identity_clone)
                            .with_allowed_owner(allowed_owner);
                        handler.run().await;
                    }
                    Err(e) => warn!("Incoming connection failed: {}", e),
                }
            });
        }
    }
}
