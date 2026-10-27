//! Declarative managed printers. Policy is independent of controller plugins.
use std::{collections::HashSet, net::Ipv4Addr, path::Path, process::Stdio};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, process::Command};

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

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Printer {
    pub name: String,
    pub mac: String,
    pub firmware: String,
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

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub iot_interface: String,
    pub router_ipv4: Ipv4Addr,
    pub local_domain: String,
    /// All addresses in the managed range used outside RouterDb, including pools.
    pub excluded_ips: Vec<Ipv4Addr>,
    /// Explicit operator confirmation that the pool was checked against deployment.
    pub allocation_inventory_verified: bool,
    pub printers: Vec<Printer>,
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
        ensure!(
            self.allocation_inventory_verified,
            "verify external reservations and dynamic pools before allocation"
        );
        ensure!(
            !self.printers.is_empty(),
            "printer configuration must not be empty; removal needs an explicit decommission plan"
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
        // Do not silently erase policy for a previously managed printer.
        for d in db.list_all()? {
            // Also protect legacy records whose allocation index needs backfill.
            if let Some(ip) = &d.managed_ip {
                db.reserve_ip(ip, &d.device_id)?;
            }
            if matches!(d.kind, DeviceKind::Printer3d { .. }) {
                ensure!(self.printers.iter().any(|p| p.mac.eq_ignore_ascii_case(&d.mac)),
                    "printer {} removed from config; decommission it explicitly before removing isolation", d.mac);
            }
        }
        for ip in &self.excluded_ips {
            db.reserve_ip(&ip.to_string(), "external-reservation")?;
        }
        let mut devices = vec![];
        for p in &self.printers {
            let existing = db.get_by_mac(&p.mac)?;
            let device_id = existing
                .as_ref()
                .map(|d| d.device_id.clone())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let ip = match existing.as_ref().and_then(|d| d.managed_ip.as_ref()) {
                Some(ip) => db.reserve_ip(ip, &device_id)?,
                None => db.allocate_ip(&device_id)?,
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
    pub config: Config,
    pub dns_hosts: std::path::PathBuf,
    expected_rules: Vec<serde_json::Value>,
    expected_hosts: String,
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
    pub async fn start(path: &Path, hosts: &Path, db: &RouterDb) -> Result<Self> {
        let config: Config = serde_json::from_slice(&std::fs::read(path)?)
            .context("parse managed printer configuration")?;
        let devices = config.register(db)?;
        let rules = config.ruleset(&devices);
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
        let expected_rules = live_tables().await?;
        let temporary = hosts.with_extension("hosts.tmp");
        let expected_hosts = config.hosts(&devices);
        std::fs::write(&temporary, &expected_hosts)?;
        std::fs::rename(&temporary, hosts)?;
        // Also export the exact applied rules for deployment reload ownership.
        std::fs::write(hosts.with_extension("nft"), rules)?;
        Ok(Self {
            config,
            dns_hosts: hosts.to_path_buf(),
            expected_rules,
            expected_hosts,
        })
    }

    pub async fn firewall_current(&self) -> bool {
        live_tables()
            .await
            .is_ok_and(|tables| tables == self.expected_rules)
    }

    pub fn fqdn(&self, name: &str) -> String {
        format!("{name}.{}", self.config.local_domain)
    }

    pub fn dns_export_current(&self) -> bool {
        std::fs::read_to_string(&self.dns_hosts).is_ok_and(|s| s == self.expected_hosts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        serde_json::from_str(r#"{
          "iot_interface":"br-iot", "router_ipv4":"10.40.8.1", "local_domain":"home.arpa",
          "excluded_ips":["10.40.8.21"], "allocation_inventory_verified":true,
          "printers":[{"name":"kobra-s1","mac":"70:68:71:9b:56:e0","firmware":"Anycubic 2.7.2.7 + Rinkhals",
          "capabilities":{"moonraker":true}, "printing_clients":["10.40.33.0/24"], "administration_clients":["10.40.33.10/32"]}]
        }"#).unwrap()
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
    fn rejects_unverified_pool_duplicate_identity_and_injection() {
        let mut c = config();
        c.allocation_inventory_verified = false;
        assert!(c.validate().is_err());
        c = config();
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
        let db = RouterDb::open(&sled, [10, 40, 8], 21, 24).unwrap();
        let first = c.register(&db).unwrap();
        assert_eq!(first[0].managed_ip.as_deref(), Some("10.40.8.22"));
        assert_eq!(c.hosts(&first), "10.40.8.22 kobra-s1.home.arpa kobra-s1\n");
        assert_eq!(db.list_all().unwrap(), first);
        drop(db);
        let db = RouterDb::open(&sled, [10, 40, 8], 21, 24).unwrap();
        assert_eq!(c.register(&db).unwrap(), first);
        assert!(db.reserve_ip("10.40.8.22", "other").is_err());
        let mut conflict = c.clone();
        conflict.excluded_ips.push("10.40.8.22".parse().unwrap());
        assert!(conflict.register(&db).is_err());
        let mut removed = c.clone();
        removed.printers[0].mac = "70:68:71:9b:56:e2".into();
        assert!(removed.register(&db).is_err());
    }

    #[test]
    fn capabilities_generate_narrow_client_grants_and_dual_stack_denial() {
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = RouterDb::open(&sled, [10, 40, 8], 21, 24).unwrap();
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
