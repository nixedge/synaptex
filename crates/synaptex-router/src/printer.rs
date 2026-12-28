//! State-owned managed printers using the router's shared network context.
use std::{collections::HashSet, net::Ipv4Addr, path::Path, process::Stdio};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, process::Command, sync::Mutex};

use crate::db::{DeviceKind, NetPolicy, RouterDb, RouterDevice};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Capabilities {
    pub moonraker: bool,
    pub camera: bool,
    /// Candidate native service pair, gated separately by firmware verification.
    pub anycubic_native: bool,
    pub ssh: bool,
}

impl Capabilities {
    pub fn printing_ports(&self) -> Vec<u16> {
        let mut ports = vec![];
        if self.moonraker {
            ports.extend([80, 7125]);
        }
        if self.camera {
            ports.push(8080);
        }
        if self.anycubic_native {
            ports.extend([9883, 18910]);
        }
        ports
    }

    pub fn names(&self) -> Vec<String> {
        [
            (self.moonraker, "moonraker"),
            (self.camera, "camera"),
            (self.anycubic_native, "anycubic-native"),
            (self.ssh, "ssh"),
        ]
        .into_iter()
        .filter(|(enabled, _)| *enabled)
        .map(|(_, name)| name.to_string())
        .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Printer {
    pub name: String,
    pub mac: String,
    pub firmware: String,
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub printing_clients: Vec<String>,
    #[serde(default)]
    pub administration_clients: Vec<String>,
    /// Must be established against this device/firmware, not inferred from its type.
    #[serde(default)]
    pub native_ports_verified: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredPrinter {
    pub printer: Printer,
    pub managed_ip: Option<String>,
}

impl Printer {
    pub fn from_registration(
        mac: &str,
        r: &synaptex_router_proto::PrinterRegistration,
    ) -> Result<Self> {
        ensure!(
            r.profile == "rinkhals",
            "unsupported printer profile; expected rinkhals"
        );
        ensure!(
            !r.printing_clients.is_empty(),
            "Rinkhals requires explicit printing clients"
        );
        ensure!(
            !r.ssh || !r.administration_clients.is_empty(),
            "SSH requires explicit administration clients"
        );
        Ok(Self {
            name: r.name.clone(),
            mac: mac.to_ascii_lowercase(),
            firmware: r.firmware.clone(),
            profile: r.profile.clone(),
            printing_clients: r.printing_clients.clone(),
            administration_clients: r.administration_clients.clone(),
            native_ports_verified: false,
            capabilities: Capabilities {
                moonraker: true,
                camera: r.camera,
                ssh: r.ssh,
                anycubic_native: false,
            },
        })
    }
}

/// An in-memory policy snapshot, never a deployment configuration file.
#[derive(Debug, Clone)]
pub struct Config {
    pub iot_interface: String,
    pub router_ipv4: Ipv4Addr,
    pub local_domain: String,
    printers: Vec<Printer>,
}

fn dns_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

fn valid_mac(s: &str) -> bool {
    let parts: Vec<_> = s.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && u8::from_str_radix(p, 16).is_ok())
        && u8::from_str_radix(parts[0], 16).is_ok_and(|v| v & 1 == 0)
        && s != "00:00:00:00:00:00"
}

fn valid_client(s: &str) -> bool {
    let Some((ip, prefix)) = s.split_once('/') else {
        return false;
    };
    ip.parse::<Ipv4Addr>().is_ok() && prefix.parse::<u8>().is_ok_and(|n| n > 0 && n <= 32)
}

impl Config {
    pub fn network(iot_interface: String, router_ipv4: Ipv4Addr, local_domain: String) -> Self {
        Self {
            iot_interface,
            router_ipv4,
            local_domain,
            printers: vec![],
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.iot_interface.is_empty()
                && self.iot_interface.len() <= 15
                && self
                    .iot_interface
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)),
            "invalid IoT interface"
        );
        ensure!(
            self.local_domain.len() <= 253 && self.local_domain.split('.').all(dns_label),
            "local_domain must be the existing DNS domain, without a trailing dot"
        );
        let mut names = HashSet::new();
        let mut macs = HashSet::new();
        for p in &self.printers {
            ensure!(
                dns_label(&p.name) && p.name.len() + self.local_domain.len() + 1 <= 253,
                "invalid printer DNS name"
            );
            ensure!(valid_mac(&p.mac), "invalid unicast printer MAC");
            ensure!(
                p.profile.is_empty() || p.profile == "rinkhals",
                "unsupported printer profile"
            );
            ensure!(
                names.insert(p.name.clone()) && macs.insert(p.mac.to_ascii_lowercase()),
                "duplicate printer name or MAC"
            );
            ensure!(
                p.printing_clients
                    .iter()
                    .chain(&p.administration_clients)
                    .all(|s| valid_client(s)),
                "client sources must be non-default IPv4 CIDRs"
            );
            ensure!(
                !p.capabilities.anycubic_native || p.native_ports_verified,
                "native Anycubic ports require firmware-specific verification"
            );
        }
        Ok(())
    }

    pub fn register(&self, db: &RouterDb) -> Result<Vec<RouterDevice>> {
        self.validate()?;
        db.validate_router_address(self.router_ipv4)?;
        // Do not silently erase policy for a previously managed printer.
        for d in db.list_all()? {
            // Also protect legacy records whose allocation index needs backfill.
            if let Some(ip) = &d.managed_ip {
                db.reserve_ip(ip, &d.device_id)?;
            }
            if matches!(d.kind, DeviceKind::Printer3d { .. }) {
                ensure!(self.printers.iter().any(|p| p.mac.eq_ignore_ascii_case(&d.mac)),
                    "printer {} is missing persisted policy settings; restore its state before removing isolation", d.mac);
            }
        }
        let mut devices = vec![];
        for p in &self.printers {
            let existing = db.get_by_mac(&p.mac)?;
            let device_id = existing
                .as_ref()
                .map(|d| d.device_id.clone())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            // Persist identity before allocation so interrupted attempts reuse its owner ID.
            let pending = RouterDevice {
                device_id: device_id.clone(),
                mac: p.mac.to_ascii_uppercase(),
                ip: existing.as_ref().map(|d| d.ip.clone()).unwrap_or_default(),
                managed_ip: existing.as_ref().and_then(|d| d.managed_ip.clone()),
                kind: DeviceKind::Printer3d {
                    name: p.name.clone(),
                    firmware: p.firmware.clone(),
                    capabilities: p.capabilities.clone(),
                },
                net_policy: NetPolicy::Isolated,
            };
            db.upsert(&pending)?;
            db.flush()?;
            let ip = match existing.as_ref().and_then(|d| d.managed_ip.as_ref()) {
                Some(ip) => db.reserve_ip(ip, &device_id)?,
                None => match db
                    .printer_settings()?
                    .iter()
                    .find(|s| s.printer.mac.eq_ignore_ascii_case(&p.mac))
                    .and_then(|s| s.managed_ip.as_deref())
                {
                    Some(ip) => db.reserve_ip(ip, &device_id)?,
                    None => db.allocate_ip(&device_id)?,
                },
            };
            ensure!(
                ip.octets()[..3] == self.router_ipv4.octets()[..3],
                "printer pool and router address differ"
            );
            ensure!(
                ip != self.router_ipv4,
                "router address must be excluded from the allocation pool"
            );
            let d = RouterDevice {
                device_id,
                mac: p.mac.to_ascii_uppercase(),
                managed_ip: Some(ip.to_string()),
                ip: existing.map(|d| d.ip).unwrap_or_default(),
                kind: DeviceKind::Printer3d {
                    name: p.name.clone(),
                    firmware: p.firmware.clone(),
                    capabilities: p.capabilities.clone(),
                },
                net_policy: NetPolicy::Isolated,
            };
            db.upsert(&d)?;
            db.flush()?;
            devices.push(d);
        }
        Ok(devices)
    }

    pub fn hosts(&self, devices: &[RouterDevice]) -> String {
        devices
            .iter()
            .filter_map(|d| {
                if let (DeviceKind::Printer3d { name, .. }, Some(ip)) = (&d.kind, &d.managed_ip) {
                    Some(format!("{ip} {name}.{} {name}\n", self.local_domain))
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn ruleset(&self, devices: &[RouterDevice]) -> String {
        let mut input = String::new();
        let mut forward = String::new();
        let mut output = String::new();
        let mut chains = String::new();
        let mut ingress = String::new();
        let mut egress = String::new();
        for (i, (p, d)) in self.printers.iter().zip(devices).enumerate() {
            let mac = &d.mac;
            let ip = d.managed_ip.as_deref().expect("registered printer address");
            // Match by both MAC and address: changing IPv4 must not evade egress policy.
            input += &format!("ether saddr {mac} jump input_{i}\nip saddr {ip} jump input_{i}\n");
            forward += &format!("ether saddr {mac} jump out_{i}\nip saddr {ip} jump out_{i}\nip daddr {ip} jump in_{i}\n");
            output += &format!("ip daddr {ip} ct direction reply ct state {{ established, related }} accept\nip daddr {ip} udp sport 67 udp dport 68 accept\nip daddr {ip} jump in_{i}\n");
            chains += &format!("chain input_{i} {{\nudp sport 68 udp dport 67 accept\nip saddr {ip} ip daddr {} udp dport {{ 53, 123 }} accept\nip saddr {ip} ip daddr {} tcp dport 53 accept\ndrop\n}}\n", self.router_ipv4, self.router_ipv4);
            let mut incoming = String::new();
            let mut outgoing = String::new();
            let mut grants = vec![(&p.printing_clients, p.capabilities.printing_ports())];
            if p.capabilities.ssh {
                grants.push((&p.administration_clients, vec![22]));
            }
            for (clients, ports) in grants {
                if ports.is_empty() {
                    continue;
                }
                let ports = ports
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                for client in clients {
                    incoming += &format!("ip saddr {client} tcp dport {{ {ports} }} ct state {{ new, established }} accept\n");
                    outgoing += &format!("ip saddr {ip} ct direction reply ct state {{ established, related }} ct original ip saddr {client} ct original ip daddr {ip} ct original protocol tcp ct original proto-dst {{ {ports} }} accept\n");
                }
            }
            chains += &format!(
                "chain in_{i} {{\n{incoming}drop\n}}\nchain out_{i} {{\n{outgoing}drop\n}}\n"
            );
            ingress += &format!("ether saddr {mac} ether type ip6 drop\n");
            egress += &format!("ether daddr {mac} ether type ip6 drop\n");
        }
        // `add` is idempotent, `delete` then replaces owned tables in one transaction.
        // Never flush unrelated router rules. Other base chains may still deny our accepts.
        format!("add table inet synaptex_printers\ndelete table inet synaptex_printers\nadd table netdev synaptex_printers_ipv6\ndelete table netdev synaptex_printers_ipv6\ntable inet synaptex_printers {{\n{chains}chain input {{ type filter hook input priority -20; policy accept;\n{input}}}\nchain forward {{ type filter hook forward priority -20; policy accept;\n{forward}}}\nchain output {{ type filter hook output priority -20; policy accept;\n{output}}}\n}}\ntable netdev synaptex_printers_ipv6 {{\nchain ingress {{ type filter hook ingress device \"{}\" priority -500; policy accept;\n{ingress}}}\nchain egress {{ type filter hook egress device \"{}\" priority 0; policy accept;\n{egress}}}\n}}\n", self.iot_interface, self.iot_interface)
    }
}

pub struct Runtime {
    context: Config,
    pub dns_hosts: std::path::PathBuf,
    state: Mutex<Applied>,
    backend: Box<dyn PolicyBackend>,
}

#[derive(Default)]
struct Applied {
    expected_rules: Vec<serde_json::Value>,
    expected_hosts: String,
    current: bool,
}

#[tonic::async_trait]
trait PolicyBackend: Send + Sync {
    async fn apply(&self, rules: &str) -> Result<Vec<serde_json::Value>>;
    async fn current(&self) -> Result<Vec<serde_json::Value>>;
}

struct Nft;

#[tonic::async_trait]
impl PolicyBackend for Nft {
    async fn apply(&self, rules: &str) -> Result<Vec<serde_json::Value>> {
        let mut child = Command::new("nft")
            .args(["-f", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("start nft; managed printers require nftables and NET_ADMIN")?;
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(rules.as_bytes())
            .await?;
        let out = child.wait_with_output().await?;
        ensure!(
            out.status.success(),
            "printer firewall transaction failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        live_tables().await
    }

    async fn current(&self) -> Result<Vec<serde_json::Value>> {
        live_tables().await
    }
}

async fn live_tables() -> Result<Vec<serde_json::Value>> {
    let mut tables = vec![];
    for (family, table) in [
        ("inet", "synaptex_printers"),
        ("netdev", "synaptex_printers_ipv6"),
    ] {
        let out = Command::new("nft")
            .args(["-j", "list", "table", family, table])
            .output()
            .await?;
        ensure!(out.status.success(), "nft table missing: {family} {table}");
        tables.push(serde_json::from_slice(&out.stdout)?);
    }
    Ok(tables)
}

impl Runtime {
    pub async fn start(context: Config, hosts: &Path, db: &RouterDb) -> Result<Self> {
        Self::initialize(context, hosts, db, Box::new(Nft)).await
    }

    async fn initialize(
        context: Config,
        hosts: &Path,
        db: &RouterDb,
        backend: Box<dyn PolicyBackend>,
    ) -> Result<Self> {
        context.validate()?;
        db.validate_router_address(context.router_ipv4)?;
        ensure!(
            context.printers.is_empty(),
            "network context cannot declare devices; use CLI registration"
        );
        let stored = db.printer_settings()?;
        // Original postcard records did not contain source permissions. Preserve identity
        // and reservation, but restore isolation with no grants until explicitly registered.
        for d in db.list_all()? {
            if let DeviceKind::Printer3d { name, firmware, .. } = &d.kind {
                if stored
                    .iter()
                    .any(|s| s.printer.mac.eq_ignore_ascii_case(&d.mac))
                {
                    continue;
                }
                db.save_printer(&StoredPrinter {
                    printer: Printer {
                        name: name.clone(),
                        mac: d.mac.to_ascii_lowercase(),
                        firmware: firmware.clone(),
                        profile: String::new(),
                        capabilities: Capabilities::default(),
                        printing_clients: vec![],
                        administration_clients: vec![],
                        native_ports_verified: false,
                    },
                    managed_ip: d.managed_ip.clone(),
                })?;
            }
        }
        let runtime = Self {
            context,
            dns_hosts: hosts.to_path_buf(),
            state: Mutex::new(Applied::default()),
            backend,
        };
        runtime.reconcile(db, None).await?;
        Ok(runtime)
    }

    fn desired(&self, db: &RouterDb) -> Result<Config> {
        let mut config = self.context.clone();
        config.printers = db
            .printer_settings()?
            .into_iter()
            .map(|s| s.printer)
            .collect();
        config.validate()?;
        Ok(config)
    }

    /// Caller holds RouterDb::mutations across register/reconcile and DHCP publication.
    pub async fn register(
        &self,
        db: &RouterDb,
        kea: &crate::dhcp::KeaClient,
        request: &synaptex_router_proto::RegisterDeviceRequest,
    ) -> Result<RouterDevice> {
        let settings = request
            .printer
            .as_ref()
            .context("printer settings are required")?;
        let printer = Printer::from_registration(&request.mac, settings)?;
        ensure!(
            request.ip.is_empty() || request.ip.parse::<Ipv4Addr>().is_ok(),
            "invalid observed IPv4 address"
        );
        let mut desired = self.desired(db)?;
        desired
            .printers
            .retain(|p| !p.mac.eq_ignore_ascii_case(&printer.mac));
        desired.printers.push(printer.clone());
        desired.validate()?;
        let existing = db.get_by_mac(&printer.mac)?;
        if !request.managed_ip.is_empty() {
            ensure!(
                request.managed_ip != self.context.router_ipv4.to_string(),
                "router address cannot be allocated to a device"
            );
            if let Some(ip) = existing.as_ref().and_then(|d| d.managed_ip.as_deref()) {
                ensure!(
                    ip == request.managed_ip,
                    "printer already owns a different managed IP"
                );
            }
            // Validate conflicts/range without claiming an address for a new identity.
            db.check_available_ip(
                &request.managed_ip,
                existing.as_ref().map(|d| d.device_id.as_str()),
            )?;
        }
        let previous = db
            .printer_settings()?
            .into_iter()
            .find(|s| s.printer.mac == printer.mac);
        if let Some(previous) = &previous {
            ensure!(
                previous
                    .managed_ip
                    .as_deref()
                    .is_none_or(|ip| request.managed_ip.is_empty() || ip == request.managed_ip),
                "pending printer already requested another IP"
            );
        }
        let managed_ip = if request.managed_ip.is_empty() {
            previous.and_then(|s| s.managed_ip)
        } else {
            Some(request.managed_ip.clone())
        };
        db.save_printer(&StoredPrinter {
            printer,
            managed_ip,
        })?;
        // Invalidate before any fallible work. Old rules remain if the atomic replacement fails.
        self.reconcile(db, Some(kea)).await?;
        let mut device = db
            .get_by_mac(&request.mac)?
            .context("printer identity missing after reconciliation")?;
        if !request.ip.is_empty() {
            device.ip = request.ip.clone();
            db.upsert(&device)?;
            db.flush()?;
        }
        Ok(device)
    }

    pub async fn reconcile(
        &self,
        db: &RouterDb,
        kea: Option<&crate::dhcp::KeaClient>,
    ) -> Result<()> {
        let mut applied = self.state.lock().await;
        applied.current = false;
        let config = self.desired(db)?;
        let devices = config.register(db)?;
        if devices.is_empty() {
            // Generic-only deployments need no nft transaction or kernel policy support.
            atomic_export(&self.dns_hosts, "")?;
            return Ok(());
        }
        let rules = config.ruleset(&devices);
        let expected = self.backend.apply(&rules).await?;
        let hosts = config.hosts(&devices);
        atomic_export(&self.dns_hosts.with_extension("nft"), &rules)?;
        atomic_export(&self.dns_hosts, &hosts)?;
        applied.expected_rules = expected;
        applied.expected_hosts = hosts;
        applied.current = true;
        if let Some(kea) = kea {
            for d in devices {
                let DeviceKind::Printer3d { name, .. } = &d.kind else {
                    unreachable!()
                };
                kea.reservation_add_named(
                    &d.mac,
                    d.managed_ip.as_deref().context("missing printer IP")?,
                    name,
                )
                .await?;
            }
        }
        Ok(())
    }

    pub async fn firewall_current(&self) -> bool {
        let applied = self.state.lock().await;
        applied.current
            && self
                .backend
                .current()
                .await
                .is_ok_and(|tables| tables == applied.expected_rules)
    }

    pub fn fqdn(&self, name: &str) -> String {
        format!("{name}.{}", self.context.local_domain)
    }

    pub async fn dns_export_current(&self) -> bool {
        let applied = self.state.lock().await;
        applied.current
            && std::fs::read_to_string(&self.dns_hosts).is_ok_and(|s| s == applied.expected_hosts)
    }
}

fn atomic_export(path: &Path, contents: &str) -> Result<()> {
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, contents)?;
    std::fs::rename(temporary, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};

    #[derive(Default)]
    struct FakePolicy {
        fail: bool,
        rules: String,
        events: Vec<String>,
    }

    #[derive(Clone, Default)]
    struct FakeNft(Arc<StdMutex<FakePolicy>>);

    #[tonic::async_trait]
    impl PolicyBackend for FakeNft {
        async fn apply(&self, rules: &str) -> Result<Vec<serde_json::Value>> {
            let mut state = self.0.lock().unwrap();
            state.events.push("nft".into());
            ensure!(!state.fail, "injected nft failure");
            state.rules = rules.to_string();
            Ok(vec![serde_json::json!({"rules": rules})])
        }

        async fn current(&self) -> Result<Vec<serde_json::Value>> {
            Ok(vec![
                serde_json::json!({"rules": self.0.lock().unwrap().rules}),
            ])
        }
    }

    struct TestDir(std::path::PathBuf);

    impl TestDir {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("synaptex-printer-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn request(mac: &str, name: &str) -> synaptex_router_proto::RegisterDeviceRequest {
        synaptex_router_proto::RegisterDeviceRequest {
            mac: mac.into(),
            kind: "3d-printer".into(),
            printer: Some(synaptex_router_proto::PrinterRegistration {
                name: name.into(),
                profile: "rinkhals".into(),
                printing_clients: vec!["10.40.33.0/24".into()],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn context() -> Config {
        Config::network(
            "br-iot".into(),
            "10.40.8.1".parse().unwrap(),
            "home.arpa".into(),
        )
    }

    fn database(sled: &sled::Db, end: u8) -> RouterDb {
        let db = RouterDb::open(sled, [10, 40, 8], 21, end).unwrap();
        db.configure_pool(
            &["10.40.8.21".parse().unwrap()],
            Some("10.40.8.1".parse().unwrap()),
        )
        .unwrap();
        db
    }

    async fn hook(
        fake: FakeNft,
        hosts: std::path::PathBuf,
        reject: bool,
    ) -> (crate::dhcp::KeaClient, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (router, hook) = tokio::net::UnixStream::pair().unwrap();
        let (read, write) = router.into_split();
        let cmd = crate::kea::CmdState::default();
        *cmd.lock().await = Some(crate::kea::CmdConn {
            write,
            lines: BufReader::new(read).lines(),
        });
        let worker = tokio::spawn(async move {
            let (read, mut write) = hook.into_split();
            let mut lines = BufReader::new(read).lines();
            while let Some(line) = lines.next_line().await.unwrap() {
                let command: serde_json::Value = serde_json::from_str(&line).unwrap();
                assert_eq!(command["cmd"], "reservation-add");
                let ip = command["ip"].as_str().unwrap();
                let name = command["hostname"].as_str().unwrap();
                {
                    let mut policy = fake.0.lock().unwrap();
                    assert!(policy.rules.contains(ip), "DHCP publication before policy");
                    assert!(
                        std::fs::read_to_string(&hosts)
                            .unwrap()
                            .contains(&format!("{ip} {name}.home.arpa")),
                        "DHCP before DNS export"
                    );
                    policy.events.push(format!("dhcp:{name}:{ip}"));
                }
                let response = if reject {
                    b"{\"result\":1,\"text\":\"injected DHCP failure\"}\n".as_slice()
                } else {
                    b"{\"result\":0}\n".as_slice()
                };
                if write.write_all(response).await.is_err() {
                    break;
                }
            }
        });
        (crate::dhcp::KeaClient::new(cmd, 10408), worker)
    }

    #[tokio::test]
    async fn empty_state_does_not_install_policy_and_invalid_context_does_not_create_state() {
        let directory = TestDir::new();
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = database(&sled, 24);
        let fake = FakeNft::default();
        let hosts = directory.0.join("printers.hosts");
        Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
            .await
            .unwrap();
        assert!(fake.0.lock().unwrap().events.is_empty());
        assert!(db.list_all().unwrap().is_empty());
        let mut invalid = context();
        invalid.router_ipv4 = "10.40.33.1".parse().unwrap();
        assert!(Runtime::initialize(invalid, &hosts, &db, Box::new(fake))
            .await
            .is_err());
        assert!(db.printer_settings().unwrap().is_empty());
        assert!(db.list_all().unwrap().is_empty());
    }

    #[tokio::test]
    async fn registration_retries_restart_and_second_printer_preserve_identity_and_policy() {
        let directory = TestDir::new();
        let fake = FakeNft::default();
        let hosts = directory.0.join("printers.hosts");
        let first;
        {
            let sled = sled::open(directory.0.join("db")).unwrap();
            let db = database(&sled, 24);
            let runtime = Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
                .await
                .unwrap();
            let (kea, worker) = hook(fake.clone(), hosts.clone(), false).await;
            let r = request("70:68:71:9b:56:e0", "kobra-s1");
            first = runtime.register(&db, &kea, &r).await.unwrap();
            assert_eq!(first.managed_ip.as_deref(), Some("10.40.8.22"));
            assert_eq!(runtime.register(&db, &kea, &r).await.unwrap(), first);
            let second = runtime
                .register(&db, &kea, &request("70:68:71:9b:56:e2", "second"))
                .await
                .unwrap();
            assert_eq!(second.managed_ip.as_deref(), Some("10.40.8.23"));
            let rules = &fake.0.lock().unwrap().rules;
            assert!(rules.contains("10.40.8.22") && rules.contains("10.40.8.23"));
            assert!(rules.contains("tcp dport { 80, 7125 }"));
            assert!(
                !rules.contains("8080")
                    && !rules.contains("9883")
                    && !rules.contains("dport { 22 }")
            );
            drop(kea);
            worker.abort();
        }
        let sled = sled::open(directory.0.join("db")).unwrap();
        let db = database(&sled, 24);
        let runtime = Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
            .await
            .unwrap();
        assert_eq!(db.get_by_mac(&first.mac).unwrap().unwrap(), first);
        assert_eq!(
            db.printer_settings().unwrap()[0].printer.profile,
            "rinkhals"
        );
        let (kea, worker) = hook(fake, hosts, false).await;
        runtime.reconcile(&db, Some(&kea)).await.unwrap();
        assert!(runtime.firewall_current().await);
        drop(kea);
        worker.abort();
    }

    #[tokio::test]
    async fn policy_and_export_failures_do_not_publish_and_retry_reuses_pending_address() {
        let directory = TestDir::new();
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = database(&sled, 24);
        let fake = FakeNft::default();
        let hosts = directory.0.join("printers.hosts");
        let runtime = Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
            .await
            .unwrap();
        let disconnected = crate::dhcp::KeaClient::new(Default::default(), 10408);
        fake.0.lock().unwrap().fail = true;
        let r = request("70:68:71:9b:56:e0", "kobra-s1");
        let error = runtime.register(&db, &disconnected, &r).await.unwrap_err();
        assert!(error.to_string().contains("nft failure"));
        let pending = db.get_by_mac(&r.mac).unwrap().unwrap();
        assert!(!runtime.firewall_current().await);
        assert!(fake
            .0
            .lock()
            .unwrap()
            .events
            .iter()
            .all(|e| !e.starts_with("dhcp")));
        fake.0.lock().unwrap().fail = false;
        // Block the atomic hosts rename after nft succeeds.
        std::fs::remove_file(&hosts).unwrap();
        std::fs::create_dir(&hosts).unwrap();
        assert!(runtime.register(&db, &disconnected, &r).await.is_err());
        assert!(!runtime.firewall_current().await);
        std::fs::remove_dir(&hosts).unwrap();
        let (kea, worker) = hook(fake.clone(), hosts.clone(), true).await;
        assert!(runtime
            .register(&db, &kea, &r)
            .await
            .unwrap_err()
            .to_string()
            .contains("injected DHCP failure"));
        assert!(
            runtime.firewall_current().await,
            "DHCP failure must retain isolation"
        );
        drop(kea);
        worker.abort();
        let (kea, worker) = hook(fake.clone(), hosts, false).await;
        assert_eq!(runtime.register(&db, &kea, &r).await.unwrap(), pending);
        let state = fake.0.lock().unwrap();
        let first_dhcp = state
            .events
            .iter()
            .position(|e| e.starts_with("dhcp"))
            .unwrap();
        assert!(state.events[..first_dhcp].iter().all(|e| e == "nft"));
        drop(state);
        worker.abort();
    }

    #[tokio::test]
    async fn promotion_preserves_address_and_invalid_requests_do_not_mutate_settings() {
        let directory = TestDir::new();
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = database(&sled, 24);
        let original = RouterDevice {
            device_id: "existing".into(),
            mac: "70:68:71:9B:56:E0".into(),
            ip: "10.40.8.99".into(),
            managed_ip: Some("10.40.8.24".into()),
            kind: DeviceKind::Other("other".into()),
            net_policy: NetPolicy::Provisioned,
        };
        db.upsert(&original).unwrap();
        let fake = FakeNft::default();
        let hosts = directory.0.join("printers.hosts");
        let runtime = Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
            .await
            .unwrap();
        let (kea, worker) = hook(fake, hosts, false).await;
        let r = request(&original.mac, "kobra-s1");
        let promoted = runtime.register(&db, &kea, &r).await.unwrap();
        assert_eq!(promoted.device_id, original.device_id);
        assert_eq!(promoted.managed_ip, original.managed_ip);
        let settings = db.printer_settings().unwrap();
        let mut invalid = r.clone();
        invalid.managed_ip = "10.40.8.23".into();
        assert!(runtime.register(&db, &kea, &invalid).await.is_err());
        invalid = request("70:68:71:9b:56:e2", "second");
        invalid.managed_ip = "10.40.8.24".into();
        assert!(runtime.register(&db, &kea, &invalid).await.is_err());
        invalid.managed_ip.clear();
        invalid.printer.as_mut().unwrap().name = "kobra-s1".into();
        assert!(runtime.register(&db, &kea, &invalid).await.is_err());
        invalid = r.clone();
        invalid.printer.as_mut().unwrap().ssh = true;
        assert!(runtime.register(&db, &kea, &invalid).await.is_err());
        invalid.printer.as_mut().unwrap().profile = "unknown".into();
        assert!(runtime.register(&db, &kea, &invalid).await.is_err());
        assert_eq!(db.printer_settings().unwrap(), settings);
        worker.abort();
    }

    #[tokio::test]
    async fn concurrent_rpc_registration_and_reconnect_recovery_keep_one_owner_per_address() {
        use synaptex_router_proto::router_service_server::RouterService;
        let directory = TestDir::new();
        let fake = FakeNft::default();
        let hosts = directory.0.join("printers.hosts");
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = Arc::new(database(&sled, 24));
        let runtime = Arc::new(
            Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
                .await
                .unwrap(),
        );
        let (kea, worker) = hook(fake.clone(), hosts.clone(), false).await;
        let (tx, _) = tokio::sync::broadcast::channel(4);
        let service = crate::rpc::RouterServiceImpl {
            db: db.clone(),
            discovery_tx: Arc::new(tx),
            kea: Some(Arc::new(kea)),
            printers: Some(runtime.clone()),
        };
        let first = request("70:68:71:9b:56:e0", "kobra-s1");
        let second = request("70:68:71:9b:56:e2", "second");
        let (a, b, retry) = tokio::join!(
            service.register_device(tonic::Request::new(first.clone())),
            service.register_device(tonic::Request::new(second)),
            service.register_device(tonic::Request::new(first)),
        );
        let a = a.unwrap().into_inner();
        let b = b.unwrap().into_inner();
        assert_eq!(retry.unwrap().into_inner(), a);
        assert_ne!(a.managed_ip, b.managed_ip);
        assert_eq!(db.list_all().unwrap().len(), 2);
        let downgrade = synaptex_router_proto::RegisterDeviceRequest {
            mac: "70:68:71:9b:56:e0".into(),
            kind: "other".into(),
            ..Default::default()
        };
        assert_eq!(
            service
                .register_device(tonic::Request::new(downgrade))
                .await
                .unwrap_err()
                .code(),
            tonic::Code::FailedPrecondition
        );
        // Hook reconnect restores all printer policy before any reservation is pushed.
        fake.0.lock().unwrap().rules.clear();
        assert!(!runtime.firewall_current().await);
        {
            let _guard = db.mutations.lock().await;
            runtime
                .reconcile(&db, service.kea.as_deref())
                .await
                .unwrap();
        }
        assert!(runtime.firewall_current().await);
        assert_eq!(db.printer_settings().unwrap().len(), 2);
        worker.abort();
    }

    #[tokio::test]
    async fn pending_registration_recovers_from_disk_after_policy_failure() {
        let directory = TestDir::new();
        let fake = FakeNft::default();
        let hosts = directory.0.join("printers.hosts");
        let pending;
        {
            let sled = sled::open(directory.0.join("db")).unwrap();
            let db = database(&sled, 24);
            let runtime = Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
                .await
                .unwrap();
            fake.0.lock().unwrap().fail = true;
            let kea = crate::dhcp::KeaClient::new(Default::default(), 10408);
            assert!(runtime
                .register(&db, &kea, &request("70:68:71:9b:56:e0", "kobra-s1"))
                .await
                .is_err());
            pending = db.list_all().unwrap()[0].clone();
        }
        fake.0.lock().unwrap().fail = false;
        let sled = sled::open(directory.0.join("db")).unwrap();
        let db = database(&sled, 24);
        let runtime = Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
            .await
            .unwrap();
        let (kea, worker) = hook(fake, hosts, false).await;
        runtime.reconcile(&db, Some(&kea)).await.unwrap();
        assert_eq!(db.list_all().unwrap(), vec![pending]);
        worker.abort();
    }

    #[tokio::test]
    async fn explicit_address_and_exhausted_pool_keep_existing_allocations() {
        let directory = TestDir::new();
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = database(&sled, 23);
        let fake = FakeNft::default();
        let hosts = directory.0.join("printers.hosts");
        let runtime = Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
            .await
            .unwrap();
        let (kea, worker) = hook(fake.clone(), hosts, false).await;
        let mut pinned = request("70:68:71:9b:56:e0", "pinned");
        pinned.managed_ip = "10.40.8.23".into();
        let original = runtime.register(&db, &kea, &pinned).await.unwrap();
        assert_eq!(original.managed_ip.as_deref(), Some("10.40.8.23"));
        let second = runtime
            .register(&db, &kea, &request("70:68:71:9b:56:e2", "second"))
            .await
            .unwrap();
        assert_eq!(second.managed_ip.as_deref(), Some("10.40.8.22"));
        let publications = fake
            .0
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|e| e.starts_with("dhcp"))
            .count();
        let error = runtime
            .register(&db, &kea, &request("70:68:71:9b:56:e4", "overflow"))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("exhausted"));
        assert_eq!(db.get_by_mac(&original.mac).unwrap().unwrap(), original);
        assert_eq!(db.get_by_mac(&second.mac).unwrap().unwrap(), second);
        assert_eq!(
            fake.0
                .lock()
                .unwrap()
                .events
                .iter()
                .filter(|e| e.starts_with("dhcp"))
                .count(),
            publications
        );
        worker.abort();
    }

    #[tokio::test]
    async fn legacy_record_migrates_without_grants_and_cli_restores_explicit_permissions() {
        let directory = TestDir::new();
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = database(&sled, 24);
        let fake = FakeNft::default();
        let hosts = directory.0.join("printers.hosts");
        let original = config().register(&db).unwrap()[0].clone();
        assert!(db.printer_settings().unwrap().is_empty());
        let runtime = Runtime::initialize(context(), &hosts, &db, Box::new(fake.clone()))
            .await
            .unwrap();
        let migrated = db.get_by_mac(&original.mac).unwrap().unwrap();
        assert_eq!(migrated.device_id, original.device_id);
        assert_eq!(migrated.managed_ip, original.managed_ip);
        assert!(db.printer_settings().unwrap()[0]
            .printer
            .capabilities
            .names()
            .is_empty());
        assert!(runtime.firewall_current().await);
        assert!(!fake
            .0
            .lock()
            .unwrap()
            .rules
            .contains("tcp dport { 80, 7125 }"));
        let (kea, worker) = hook(fake.clone(), hosts.clone(), false).await;
        let registered = runtime
            .register(&db, &kea, &request(&original.mac, "kobra-s1"))
            .await
            .unwrap();
        assert_eq!(registered.device_id, original.device_id);
        assert_eq!(registered.managed_ip, original.managed_ip);
        assert!(fake
            .0
            .lock()
            .unwrap()
            .rules
            .contains("tcp dport { 80, 7125 }"));
        drop(runtime);
        Runtime::initialize(context(), &hosts, &db, Box::new(fake))
            .await
            .unwrap();
        assert_eq!(db.list_all().unwrap(), vec![registered]);
        worker.abort();
    }

    fn config() -> Config {
        let mut config = context();
        config.printers.push(Printer {
            name: "kobra-s1".into(),
            mac: "70:68:71:9b:56:e0".into(),
            firmware: "Anycubic 2.7.2.7 + Rinkhals".into(),
            profile: String::new(),
            capabilities: Capabilities {
                moonraker: true,
                ..Default::default()
            },
            printing_clients: vec!["10.40.33.0/24".into()],
            administration_clients: vec!["10.40.33.10/32".into()],
            native_ports_verified: false,
        });
        config
    }

    #[test]
    fn defaults_expose_no_services_and_native_requires_verification() {
        assert!(Capabilities::default().printing_ports().is_empty());
        assert!(Capabilities::default().names().is_empty());
        let mut c = config();
        c.printers[0].capabilities.anycubic_native = true;
        assert!(c.validate().is_err());
        c.printers[0].native_ports_verified = true;
        assert!(c.validate().is_ok());
        assert_eq!(
            c.printers[0].capabilities.printing_ports(),
            [80, 7125, 9883, 18910]
        );
    }

    #[test]
    fn rejects_duplicate_identity_and_injection() {
        let mut c = config();
        c.printers.push(c.printers[0].clone());
        assert!(c.validate().is_err());
        for bad in [
            "10.40.33.0/24; accept",
            "::/0",
            "0.0.0.0/0",
            "10.40.33.1",
            "1.2.3.4/33",
        ] {
            c = config();
            c.printers[0].printing_clients = vec![bad.into()];
            assert!(c.validate().is_err(), "accepted {bad}");
        }
        c = config();
        c.iot_interface = "br-iot\"; accept".into();
        assert!(c.validate().is_err());
        c = config();
        c.printers[0].mac = "ff:ff:ff:ff:ff:ff".into();
        assert!(c.validate().is_err());
        c = config();
        c.local_domain = "bad\ndomain".into();
        assert!(c.validate().is_err());
    }

    #[test]
    fn identity_and_dns_survive_reopen_and_reservation_conflicts_fail() {
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let c = config();
        let db = database(&sled, 24);
        let first = c.register(&db).unwrap();
        assert_eq!(first[0].managed_ip.as_deref(), Some("10.40.8.22"));
        assert_eq!(c.hosts(&first), "10.40.8.22 kobra-s1.home.arpa kobra-s1\n");
        assert_eq!(db.list_all().unwrap(), first);
        drop(db);
        let db = database(&sled, 24);
        assert_eq!(c.register(&db).unwrap(), first);
        assert!(db.reserve_ip("10.40.8.22", "other").is_err());
        assert!(db
            .configure_pool(&["10.40.8.22".parse().unwrap()], None)
            .is_err());
        let mut removed = c.clone();
        removed.printers[0].mac = "70:68:71:9b:56:e2".into();
        assert!(removed.register(&db).is_err());
    }

    #[test]
    fn capabilities_generate_narrow_client_grants_and_dual_stack_denial() {
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = database(&sled, 24);
        let mut c = config();
        let d = c.register(&db).unwrap();
        let rules = c.ruleset(&d);
        assert!(rules.contains(
            "ip saddr 10.40.33.0/24 tcp dport { 80, 7125 } ct state { new, established } accept"
        ));
        assert!(!rules.contains("dport { 22 }"));
        assert!(!rules.contains("8080"));
        assert!(!rules.contains("9883"));
        assert!(!rules.contains("18910"));
        assert!(rules.contains("ct direction reply ct state { established, related } ct original ip saddr 10.40.33.0/24 ct original ip daddr 10.40.8.22 ct original protocol tcp ct original proto-dst { 80, 7125 } accept"));
        assert!(rules.contains("ether saddr 70:68:71:9B:56:E0 ether type ip6 drop"));
        assert!(rules.contains("ether daddr 70:68:71:9B:56:E0 ether type ip6 drop"));
        assert!(rules.contains("ip saddr 10.40.8.22 jump out_0"));
        assert!(rules.contains("ether saddr 70:68:71:9B:56:E0 jump out_0"));
        assert!(
            rules.contains("ip saddr 10.40.8.22 ip daddr 10.40.8.1 udp dport { 53, 123 } accept")
        );
        assert!(!rules.contains("flush ruleset"));
        c.printers[0].capabilities.ssh = true;
        c.printers[0].capabilities.camera = true;
        let rules = c.ruleset(&d);
        assert!(rules.contains("ip saddr 10.40.33.10/32 tcp dport { 22 }"));
        assert!(!rules.contains("ip saddr 10.40.33.0/24 tcp dport { 22 }"));
        assert!(rules.contains("tcp dport { 80, 7125, 8080 }"));
    }
}
