mod db;
mod dhcp;
mod discovery;
mod firewall;
mod kea;
mod printer;
mod rpc;
mod tls;

use std::{net::{Ipv4Addr, SocketAddr}, path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use clap::Parser;
use tokio::sync::broadcast;
use tonic::transport::{Identity, Server, ServerTlsConfig, Certificate};
use tracing::{info, warn};

use synaptex_router_proto::router_service_server::RouterServiceServer;

// ─── CLI args ─────────────────────────────────────────────────────────────────

#[derive(Debug, Parser)]
#[command(
    name    = "synaptex-router",
    version,
    about   = "Synaptex router daemon — firewall, DHCP, and device discovery",
)]
struct Args {
    /// Address to listen on for the gRPC service.
    #[arg(long, default_value = "[::]:50052", env = "SYNAPTEX_ROUTER_LISTEN")]
    listen: SocketAddr,

    /// Path to this router's TLS certificate PEM (auto-generated on first run).
    #[arg(long, default_value = "./router.crt", env = "SYNAPTEX_ROUTER_CERT")]
    cert: PathBuf,

    /// Path to this router's TLS private key PEM (auto-generated on first run).
    #[arg(long, default_value = "./router.key", env = "SYNAPTEX_ROUTER_KEY")]
    key: PathBuf,

    /// Path to synaptex-core's TLS certificate PEM (required for mTLS).
    /// Copy core's certificate here after generating it on the core host.
    #[arg(long, env = "SYNAPTEX_ROUTER_CLIENT_CA")]
    client_ca: Option<PathBuf>,

    /// Path for the sled database directory.
    #[arg(long, default_value = "./router-db", env = "SYNAPTEX_ROUTER_DB")]
    db: std::path::PathBuf,

    /// Network interface(s) to listen on for Tuya UDP broadcasts.
    /// Comma-separated, e.g. "br-iot,br-lan".  Omit to listen on all interfaces.
    #[arg(long, env = "SYNAPTEX_ROUTER_INTERFACES")]
    interfaces: Option<String>,

    /// Unix domain socket path for the Kea hook shim.
    /// Omit to disable the Kea classifier.
    #[arg(long, env = "SYNAPTEX_ROUTER_KEA_SOCKET")]
    kea_socket: Option<std::path::PathBuf>,

    /// Relay agent IP(s) for the IoT VLAN, comma-separated.
    /// Only DHCP requests arriving via these giaddrs are classified.
    /// e.g. "10.10.20.1" or "10.10.20.1,10.10.21.1"
    #[arg(long, env = "SYNAPTEX_ROUTER_KEA_IOT_RELAY", value_delimiter = ',')]
    kea_iot_relay: Vec<std::net::Ipv4Addr>,

    /// Kea DHCPv4 subnet-id for managed reservations.
    /// Must match the subnet-id in kea-dhcp4.conf where discovered
    /// devices should receive reserved IPs.
    #[arg(long, env = "SYNAPTEX_ROUTER_KEA_SUBNET_ID", default_value = "0")]
    kea_subnet_id: u32,

    /// First three octets of the managed device subnet, e.g. "10.40.8".
    /// Synaptex allocates addresses within this subnet and pushes them to Kea
    /// as reservations so devices never use the default pool.
    #[arg(long, env = "SYNAPTEX_ROUTER_MANAGED_SUBNET", default_value = "10.40.8")]
    managed_subnet: String,

    /// First host octet synaptex may allocate within the managed subnet.
    #[arg(long, env = "SYNAPTEX_ROUTER_MANAGED_HOST_START", default_value = "21")]
    managed_host_start: u8,

    /// Last host octet synaptex may allocate within the managed subnet (inclusive).
    #[arg(long, env = "SYNAPTEX_ROUTER_MANAGED_HOST_END", default_value = "223")]
    managed_host_end: u8,

    /// L2 interface for enforcing managed-device network policy (not the discovery interface list).
    #[arg(long, env = "SYNAPTEX_ROUTER_MANAGED_INTERFACE")]
    managed_interface: Option<String>,

    /// Router's IPv4 address on the managed-device network (DHCP/DNS/NTP endpoint).
    #[arg(long, env = "SYNAPTEX_ROUTER_MANAGED_ROUTER_ADDRESS")]
    managed_router_address: Option<Ipv4Addr>,

    /// Existing local DNS domain for managed device names, without a trailing dot.
    #[arg(long, env = "SYNAPTEX_ROUTER_LOCAL_DOMAIN")]
    local_domain: Option<String>,

    /// Managed-pool address used externally; repeat or supply comma-separated addresses.
    #[arg(long = "managed-excluded-ip", env = "SYNAPTEX_ROUTER_MANAGED_EXCLUDED_IPS", value_delimiter = ',')]
    managed_excluded_ips: Vec<Ipv4Addr>,

    /// Hosts export for the deployment's existing local DNS resolver.
    #[arg(long, default_value = "/run/synaptex-router/printers.hosts", env = "SYNAPTEX_ROUTER_PRINTER_DNS_HOSTS")]
    printer_dns_hosts: PathBuf,
}

impl Args {
    fn managed_network(&self) -> Result<Option<printer::Config>> {
        match (&self.managed_interface, self.managed_router_address, &self.local_domain) {
            (Some(interface), Some(router), Some(domain)) => {
                let context = printer::Config::network(interface.clone(), router, domain.clone());
                context.validate()?;
                anyhow::ensure!(self.kea_socket.is_some() && self.kea_subnet_id > 0,
                    "managed-device policy requires a Kea socket and subnet ID");
                Ok(Some(context))
            }
            (None, None, _) => Ok(None), // Generic devices do not require policy context.
            _ => anyhow::bail!("set --managed-interface, --managed-router-address and --local-domain together for managed-device policy"),
        }
    }
}

// ─── Entry point ─────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "synaptex_router=info".into()),
        )
        .init();

    info!("synaptex-router starting");

    // ── TLS identity ─────────────────────────────────────────────────────────
    let (cert_pem, key_pem) = tls::load_or_generate(&args.cert, &args.key)
        .context("load/generate TLS certificate")?;

    let identity = Identity::from_pem(&cert_pem, &key_pem);
    let mut tls_config = ServerTlsConfig::new().identity(identity);

    if let Some(ca_path) = &args.client_ca {
        let ca_pem = std::fs::read(ca_path)
            .with_context(|| format!("read client CA cert from {}", ca_path.display()))?;
        tls_config = tls_config.client_ca_root(Certificate::from_pem(ca_pem));
        info!("mTLS enabled — client certificate required");
    } else {
        info!("mTLS disabled — set --client-ca to require client certificates");
    }

    // ── Persistent device database ───────────────────────────────────────────
    let managed_subnet: [u8; 3] = {
        let parts: Vec<u8> = args.managed_subnet
            .split('.')
            .filter_map(|s| s.parse().ok())
            .collect();
        anyhow::ensure!(
            parts.len() == 3,
            "--managed-subnet must be three octets, e.g. '10.40.8' (got '{}')",
            args.managed_subnet,
        );
        [parts[0], parts[1], parts[2]]
    };
    std::fs::create_dir_all(&args.db).context("create router db directory")?;
    let sled_db = sled::open(&args.db).context("open router sled database")?;
    let router_db = Arc::new(
        db::RouterDb::open(&sled_db, managed_subnet, args.managed_host_start, args.managed_host_end)
            .context("open router db trees")?
    );

    let network = args.managed_network()?;
    router_db.configure_pool(&args.managed_excluded_ips, args.managed_router_address)?;
    // Restore state-owned isolation before any reservation is pushed to Kea.
    let printers = if let Some(network) = network {
        Some(Arc::new(printer::Runtime::start(network, &args.printer_dns_hosts, &router_db).await?))
    } else {
        anyhow::ensure!(router_db.printer_settings()?.is_empty() && !router_db.list_all()?.iter().any(|d| matches!(d.kind, db::DeviceKind::Printer3d { .. })),
            "persisted printers require --managed-interface, --managed-router-address and --local-domain; restore shared policy settings before startup");
        None
    };

    // ── Discovery broadcast channel ───────────────────────────────────────────
    // The discovery listener sends DiscoveredDevice events on this channel.
    // Each connected WatchDiscovery RPC stream subscribes to receive them.
    let (discovery_tx, _) = broadcast::channel::<synaptex_router_proto::DiscoveredDevice>(64);
    let discovery_tx = Arc::new(discovery_tx);

    // ── Kea hook socket + cmd channel ─────────────────────────────────────────
    //
    // The hook cmd channel piggybacks on the classification socket: the hook
    // opens a second connection with {"type":"cmd"} and synaptex-router stores
    // it in cmd_state.  KeaClient uses that connection to push reservations.
    let cmd_state = kea::CmdState::default();
    let kea_client: Option<Arc<dhcp::KeaClient>> = if let Some(socket_path) = args.kea_socket {
        if args.kea_iot_relay.is_empty() {
            anyhow::bail!("--kea-iot-relay must be set when --kea-socket is configured");
        }
        info!(
            path   = %socket_path.display(),
            relays = ?args.kea_iot_relay,
            "kea: starting hook listener",
        );
        let cmd_connected = Arc::new(tokio::sync::Notify::new());
        kea::spawn(socket_path, args.kea_iot_relay, router_db.clone(), cmd_state.clone(), cmd_connected.clone());

        if args.kea_subnet_id > 0 {
            info!(subnet_id = args.kea_subnet_id, "dhcp: reservation client configured");
            let client = Arc::new(dhcp::KeaClient::new(cmd_state, args.kea_subnet_id));
            // Defer the startup reservation sync until the hook's cmd channel has
            // connected.  Running it eagerly produced "not connected" failures on
            // every device because the hook needs a few seconds to dial in.
            let client_sync = client.clone();
            let db_sync     = router_db.clone();
            let printers_sync = printers.clone();
            tokio::spawn(async move {
                loop {
                    cmd_connected.notified().await;
                    let _mutation = db_sync.mutations.lock().await;
                    if let Some(printers) = &printers_sync {
                        if let Err(e) = printers.reconcile(&db_sync, Some(&client_sync)).await {
                            warn!("printer reconciliation pending: {e:#}");
                        }
                    }
                    if let Err(e) = client_sync.sync_from_db(&db_sync).await {
                        warn!("dhcp: reservation sync failed: {e}");
                    }
                }
            });
            Some(client)
        } else {
            None
        }
    } else {
        None
    };

    // ── Spawn UDP discovery listener ─────────────────────────────────────────
    let interfaces = args.interfaces
        .as_deref()
        .map(|s| s.split(',').map(str::trim).map(str::to_string).collect::<Vec<_>>());
    discovery::spawn(discovery_tx.clone(), router_db.clone(), interfaces, kea_client.clone());

    // ── gRPC service ──────────────────────────────────────────────────────────
    let service = rpc::RouterServiceImpl { discovery_tx, db: router_db, kea: kea_client, printers };

    info!(listen = %args.listen, "gRPC server listening");

    Server::builder()
        .tls_config(tls_config)
        .context("configure TLS")?
        .add_service(RouterServiceServer::new(service))
        .serve(args.listen)
        .await
        .context("gRPC server error")?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_startup_needs_no_policy_context_or_configuration_file() {
        let args = Args::try_parse_from(["synaptex-router"]).unwrap();
        assert!(args.managed_network().unwrap().is_none());
        let args = Args::try_parse_from(["synaptex-router", "--local-domain", "home.arpa"]).unwrap();
        assert!(args.managed_network().unwrap().is_none());
    }

    #[test]
    fn shared_policy_arguments_validate_dependencies_without_a_file() {
        let args = Args::try_parse_from([
            "synaptex-router", "--managed-interface", "br-iot", "--managed-router-address", "10.40.8.1",
            "--local-domain", "home.arpa", "--kea-socket", "/run/synaptex-router/kea-hook.sock",
            "--kea-subnet-id", "10408", "--managed-excluded-ip", "10.40.8.21,10.40.8.22",
            "--managed-excluded-ip", "10.40.8.23",
        ]).unwrap();
        let context = args.managed_network().unwrap().unwrap();
        assert_eq!(context.iot_interface, "br-iot");
        assert_eq!(context.router_ipv4, Ipv4Addr::new(10, 40, 8, 1));
        assert_eq!(context.local_domain, "home.arpa");
        assert_eq!(args.managed_excluded_ips.len(), 3);
        let args = Args::try_parse_from(["synaptex-router", "--managed-interface", "br-iot"]).unwrap();
        assert!(args.managed_network().is_err());
        let args = Args::try_parse_from([
            "synaptex-router", "--managed-interface", "br-iot", "--managed-router-address", "10.40.8.1", "--local-domain", "home.arpa",
        ]).unwrap();
        assert!(args.managed_network().unwrap_err().to_string().contains("Kea"));
    }
}
