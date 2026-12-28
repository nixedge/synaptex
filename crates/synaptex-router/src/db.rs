use std::net::Ipv4Addr;

use anyhow::Result;
use serde::{Deserialize, Serialize};


// ─── Device kind ──────────────────────────────────────────────────────────────

/// Protocol-specific device identity and metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DeviceKind {
    Tuya   { tuya_id: String, version: String },
    Matter { node_id: u64 },
    Bond   { bond_id: String, bond_token: String },
    Alexa,
    Sense,
    Mysa,
    Roku,
    Wled,
    Dvr,
    Other(String),
    // Append variants: postcard persists the discriminant.
    Printer3d {
        name: String,
        firmware: String,
        capabilities: crate::printer::Capabilities,
    },
}

impl DeviceKind {
    /// Returns the protocol-native ID used as the `native_to_id` index key.
    pub fn native_id(&self) -> Option<String> {
        match self {
            DeviceKind::Tuya   { tuya_id, .. } => Some(tuya_id.clone()),
            DeviceKind::Bond   { bond_id, .. }  => Some(bond_id.clone()),
            DeviceKind::Matter { node_id }     => Some(node_id.to_string()),
            DeviceKind::Alexa | DeviceKind::Sense | DeviceKind::Mysa | DeviceKind::Roku | DeviceKind::Wled | DeviceKind::Dvr | DeviceKind::Other(_) | DeviceKind::Printer3d { .. } => None,
        }
    }
}

// ─── Network policy ───────────────────────────────────────────────────────────

/// Governs what nftables rules are generated for a device.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum NetPolicy {
    /// Pairing mode — temporary internet access to reach cloud APIs.
    Provisioning,
    /// Fully provisioned — only the controller may initiate connections.
    Provisioned,
    /// Firmware update in progress — short-term internet access.
    FirmwareUpdate,
    /// Inherently cloud-dependent (e.g. Alexa, Google Home).
    CloudDependent,
    /// Local-only isolation; access comes solely from explicit capabilities.
    Isolated,
}

impl Default for NetPolicy {
    fn default() -> Self {
        NetPolicy::Provisioning
    }
}

// ─── Router device ────────────────────────────────────────────────────────────

/// A network-layer device record persisted by synaptex-router.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouterDevice {
    /// UUID v4 — stable primary key, protocol-agnostic.
    pub device_id:  String,
    /// Current IP observed from UDP broadcast or DHCP.  May differ from
    /// `managed_ip` until the device renews its DHCP lease.
    pub ip:         String,
    /// MAC address (uppercase colon-separated).
    pub mac:        String,
    /// Synaptex-allocated IP in the managed range (.20–.223).
    /// `None` if not yet allocated (allocation failure or pre-migration device).
    /// This is the IP pushed to Kea as a reservation.
    pub managed_ip: Option<String>,
    /// Protocol-specific identity and metadata.
    pub kind:       DeviceKind,
    /// Governs nftables access policy for this device.
    pub net_policy: NetPolicy,
}

// ─── Database ─────────────────────────────────────────────────────────────────

/// Persistent store for router-managed devices.
///
/// Persistent sled trees:
/// - `devices`       — device_id (UUID) → postcard RouterDevice  (primary)
/// - `mac_to_id`     — lowercase MAC → device_id                 (O(1) Kea hook lookup)
/// - `native_to_id`  — protocol-native ID → device_id            (discovery dedup)
/// - `allocated_ips` — host octet (u8) → device_id               (IP allocator state)
/// - `printer_settings` — lowercase MAC → JSON printer settings (desired policy)
pub struct RouterDb {
    devices:           sled::Tree,
    mac_to_id:         sled::Tree,
    native_to_id:      sled::Tree,
    allocated_ips:     sled::Tree,
    printer_settings:  sled::Tree,
    /// Serializes inventory/allocator mutations and their DHCP publication.
    pub mutations: tokio::sync::Mutex<()>,
    managed_subnet:    [u8; 3],
    managed_host_start: u8,
    managed_host_end:   u8,
}

impl RouterDb {
    pub fn open(
        db:                &sled::Db,
        managed_subnet:    [u8; 3],
        managed_host_start: u8,
        managed_host_end:   u8,
    ) -> Result<Self> {
        anyhow::ensure!(
            managed_host_start > 0 && managed_host_end < 255 && managed_host_start <= managed_host_end,
            "managed host range must be ordered and within 1..254 (got {managed_host_start}..{managed_host_end})",
        );
        Ok(Self {
            devices:            db.open_tree("devices")?,
            mac_to_id:          db.open_tree("mac_to_id")?,
            native_to_id:       db.open_tree("native_to_id")?,
            allocated_ips:      db.open_tree("allocated_ips")?,
            printer_settings:   db.open_tree("printer_settings")?,
            mutations:          tokio::sync::Mutex::new(()),
            managed_subnet,
            managed_host_start,
            managed_host_end,
        })
    }

    /// Upsert a device.  Returns `true` if the record was new or any field changed.
    pub fn upsert(&self, device: &RouterDevice) -> Result<bool> {
        let new_bytes = postcard::to_allocvec(device)?;
        let changed = match self.devices.get(device.device_id.as_bytes())? {
            Some(existing) => existing.as_ref() != new_bytes.as_slice(),
            None           => true,
        };
        if changed {
            self.devices.insert(device.device_id.as_bytes(), new_bytes)?;
            if !device.mac.is_empty() {
                let mac_key = device.mac.to_ascii_lowercase();
                self.mac_to_id.insert(mac_key.as_bytes(), device.device_id.as_bytes())?;
            }
            if let Some(native_id) = device.kind.native_id() {
                self.native_to_id.insert(native_id.as_bytes(), device.device_id.as_bytes())?;
            }
        }
        Ok(changed)
    }

    /// Look up a device by MAC address (case-insensitive).
    pub fn get_by_mac(&self, mac: &str) -> Result<Option<RouterDevice>> {
        let mac_key = mac.to_ascii_lowercase();
        let Some(id_ivec) = self.mac_to_id.get(mac_key.as_bytes())? else {
            return Ok(None);
        };
        let device_id = std::str::from_utf8(&id_ivec).unwrap_or_default();
        match self.devices.get(device_id.as_bytes())? {
            Some(bytes) => Ok(postcard::from_bytes(&bytes).ok()),
            None        => Ok(None),
        }
    }

    /// Look up a device by protocol-native ID (Tuya gwId, Bond device ID, etc.).
    pub fn get_by_native_id(&self, native_id: &str) -> Result<Option<RouterDevice>> {
        let Some(id_ivec) = self.native_to_id.get(native_id.as_bytes())? else {
            return Ok(None);
        };
        let device_id = std::str::from_utf8(&id_ivec).unwrap_or_default();
        match self.devices.get(device_id.as_bytes())? {
            Some(bytes) => Ok(postcard::from_bytes(&bytes).ok()),
            None        => Ok(None),
        }
    }

    pub fn list_all(&self) -> Result<Vec<RouterDevice>> {
        let mut out = Vec::new();
        for item in self.devices.iter() {
            let (_, v) = item?;
            if let Ok(dev) = postcard::from_bytes(&v) {
                out.push(dev);
            }
        }
        Ok(out)
    }

    // ── IP allocator ──────────────────────────────────────────────────────────

    /// Initialize the common managed pool before starting any device writers.
    /// Existing allocations win over configuration changes; exclusions never steal them.
    pub fn configure_pool(&self, exclusions: &[Ipv4Addr], router: Option<Ipv4Addr>) -> Result<()> {
        for device in self.list_all()? {
            if let Some(ip) = &device.managed_ip {
                self.reserve_ip(ip, &device.device_id)?;
            }
        }
        let mut excluded = exclusions.to_vec();
        if let Some(router) = router {
            self.validate_router_address(router)?;
            if (self.managed_host_start..=self.managed_host_end).contains(&router.octets()[3]) {
                excluded.push(router);
            }
        }
        for ip in &excluded {
            self.check_available_ip(&ip.to_string(), Some("external-reservation"))?;
        }
        for ip in excluded {
            self.reserve_ip(&ip.to_string(), "external-reservation")?;
        }
        self.flush()
    }

    pub fn validate_router_address(&self, router: Ipv4Addr) -> Result<()> {
        anyhow::ensure!(router.octets()[..3] == self.managed_subnet,
            "managed router address must belong to the configured managed subnet");
        anyhow::ensure!(![0, 255].contains(&router.octets()[3]),
            "managed router address must be a host address");
        Ok(())
    }

    pub fn printer_settings(&self) -> Result<Vec<crate::printer::StoredPrinter>> {
        self.printer_settings.iter().map(|entry| {
            let (_, value) = entry?;
            Ok(serde_json::from_slice(&value)?)
        }).collect()
    }

    pub fn save_printer(&self, settings: &crate::printer::StoredPrinter) -> Result<()> {
        self.printer_settings.insert(settings.printer.mac.to_ascii_lowercase(), serde_json::to_vec(settings)?)?;
        self.printer_settings.flush()?;
        Ok(())
    }

    pub fn has_printer(&self, mac: &str) -> Result<bool> {
        Ok(self.printer_settings.contains_key(mac.to_ascii_lowercase())?
            || self.get_by_mac(mac)?.is_some_and(|d| matches!(d.kind, DeviceKind::Printer3d { .. })))
    }

    pub fn flush(&self) -> Result<()> {
        self.devices.flush()?;
        self.mac_to_id.flush()?;
        self.allocated_ips.flush()?;
        Ok(())
    }

    /// Allocate the next free managed IP for `device_id`.
    ///
    /// Scans host octets `managed_host_start`–`managed_host_end` sequentially
    /// and claims the first that is not already in `allocated_ips`.
    ///
    /// Returns an error if the range is exhausted.  This should be treated as
    /// a hard operational limit (~204 devices on a /24).
    pub fn allocate_ip(&self, device_id: &str) -> Result<Ipv4Addr> {
        for host in self.managed_host_start..=self.managed_host_end {
            if self.allocated_ips.get([host])?.as_deref() == Some(device_id.as_bytes()) {
                let [a, b, c] = self.managed_subnet;
                return Ok(Ipv4Addr::new(a, b, c, host));
            }
        }
        for host in self.managed_host_start..=self.managed_host_end {
            let key = [host];
            if self.allocated_ips.compare_and_swap(key, None as Option<&[u8]>, Some(device_id.as_bytes()))?.is_ok() {
                let [a, b, c] = self.managed_subnet;
                return Ok(Ipv4Addr::new(a, b, c, host));
            }
        }
        let [a, b, c] = self.managed_subnet;
        let s = self.managed_host_start;
        let e = self.managed_host_end;
        anyhow::bail!("managed IP range {a}.{b}.{c}.{s}–{a}.{b}.{c}.{e} exhausted")
    }

    /// Validate range and ownership without claiming an address.
    pub fn check_available_ip(&self, ip: &str, device_id: Option<&str>) -> Result<Ipv4Addr> {
        let addr: Ipv4Addr = ip.parse()
            .map_err(|_| anyhow::anyhow!("invalid IP address: {ip}"))?;
        let [a, b, c, host] = addr.octets();
        anyhow::ensure!(
            [a, b, c] == self.managed_subnet,
            "IP {ip} is not in the managed subnet",
        );
        anyhow::ensure!(
            (self.managed_host_start..=self.managed_host_end).contains(&host),
            "IP {ip} is outside the managed host range ({}.{}.{}.{}–{}.{}.{}.{})",
            a, b, c, self.managed_host_start,
            a, b, c, self.managed_host_end,
        );
        if let Some(owner) = self.allocated_ips.get([host])? {
            anyhow::ensure!(Some(owner.as_ref()) == device_id.map(str::as_bytes), "IP {ip} is already allocated");
        }
        Ok(addr)
    }

    /// Claim an address in the managed range; re-claiming by the same owner is idempotent.
    pub fn reserve_ip(&self, ip: &str, device_id: &str) -> Result<Ipv4Addr> {
        let addr = self.check_available_ip(ip, Some(device_id))?;
        let key = [addr.octets()[3]];
        match self.allocated_ips.compare_and_swap(key, None as Option<&[u8]>, Some(device_id.as_bytes()))? {
            Err(conflict) if conflict.current.as_deref() != Some(device_id.as_bytes()) => {
                let owner = conflict.current.as_deref().and_then(|v| std::str::from_utf8(v).ok()).unwrap_or("?");
                anyhow::bail!("IP {ip} is already allocated to device {owner}");
            }
            _ => Ok(addr),
        }
    }

    /// Release a previously allocated managed IP back to the free pool.
    ///
    /// No-op if the IP is outside the managed range or was never allocated.
    pub fn release_ip(&self, ip: &str) -> Result<()> {
        if let Ok(addr) = ip.parse::<Ipv4Addr>() {
            let host = addr.octets()[3];
            if (self.managed_host_start..=self.managed_host_end).contains(&host) {
                self.allocated_ips.remove([host])?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_pool_exclusions_protect_generic_devices_and_persist_after_reopen() {
        let sled = sled::Config::new().temporary(true).open().unwrap();
        {
            let db = RouterDb::open(&sled, [10,40,8], 21,25).unwrap();
            db.configure_pool(&["10.40.8.22".parse().unwrap()], Some("10.40.8.21".parse().unwrap())).unwrap();
            assert_eq!(db.allocate_ip("alexa-id").unwrap(), Ipv4Addr::new(10,40,8,23));
            assert!(db.reserve_ip("10.40.8.22", "bond-id").is_err());
            assert!(db.reserve_ip("10.40.8.21", "tuya-id").is_err());
            assert!(db.configure_pool(&["10.40.8.23".parse().unwrap()], None).is_err());
            assert_eq!(db.allocate_ip("alexa-id").unwrap(), Ipv4Addr::new(10,40,8,23));
            assert!(db.configure_pool(&["10.40.33.22".parse().unwrap()], None).is_err());
            assert!(db.configure_pool(&[], Some("10.40.33.1".parse().unwrap())).is_err());
            db.flush().unwrap();
        }
        let db = RouterDb::open(&sled, [10,40,8], 21,25).unwrap();
        db.configure_pool(&[], None).unwrap();
        assert_eq!(db.allocate_ip("bond-id").unwrap(), Ipv4Addr::new(10,40,8,24));
    }

    #[test]
    fn existing_postcard_variant_and_record_still_decode() {
        // Original Other discriminant is 9. Do not insert printer before it.
        assert_eq!(postcard::to_allocvec(&DeviceKind::Other("x".into())).unwrap(), [9, 1, b'x']);
        let original = RouterDevice {
            device_id: "legacy".into(), ip: "10.40.8.90".into(), mac: "AA:BB:CC:DD:EE:02".into(),
            managed_ip: Some("10.40.8.21".into()), kind: DeviceKind::Other("x".into()), net_policy: NetPolicy::Provisioned,
        };
        let expected: Vec<u8> = [b"\x06legacy\x0a10.40.8.90\x11AA:BB:CC:DD:EE:02\x01\x0a10.40.8.21\x09\x01x\x01".as_slice()].concat();
        assert_eq!(postcard::to_allocvec(&original).unwrap(), expected);
        assert_eq!(postcard::from_bytes::<RouterDevice>(&expected).unwrap(), original);
    }

    #[test]
    fn concurrent_claims_are_unique_and_exhaustion_is_reported() {
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = std::sync::Arc::new(RouterDb::open(&sled, [10,40,8], 21, 24).unwrap());
        let workers: Vec<_> = (0..4).map(|n| {
            let db = db.clone();
            std::thread::spawn(move || db.allocate_ip(&format!("device-{n}")).unwrap())
        }).collect();
        let addresses: std::collections::HashSet<_> = workers.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(addresses.len(), 4);
        assert!(db.allocate_ip("overflow").is_err());
        assert_eq!(db.allocate_ip("device-0").unwrap(), db.allocate_ip("device-0").unwrap());
    }
}
