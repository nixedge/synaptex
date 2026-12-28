use std::{pin::Pin, sync::Arc};

use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, StreamExt};
use tonic::{Request, Response, Status};

use synaptex_router_proto::{
    router_service_server::RouterService,
    Ack, DhcpReservation, DhcpReservationList, DiscoveredDevice, DiscoveryRequest,
    Empty, FirewallRule, FirewallRuleList, MacAddress, RegisterDeviceRequest,
    RegisterDeviceResponse, RuleId, StatusRequest, StatusResponse, ManagedDevice, ManagedDeviceList,
};

use crate::{db::{DeviceKind, NetPolicy, RouterDb, RouterDevice}, dhcp::KeaClient, firewall};

fn build_kind(r: &RegisterDeviceRequest) -> DeviceKind {
    match r.kind.as_str() {
        "bond" => DeviceKind::Bond {
            bond_id:    r.bond_id.clone(),
            bond_token: r.bond_token.clone(),
        },
        "matter" => DeviceKind::Matter { node_id: 0 },
        "mysa"   => DeviceKind::Mysa,
        "sense"  => DeviceKind::Sense,
        "roku"   => DeviceKind::Roku,
        "wled"   => DeviceKind::Wled,
        "alexa"  => DeviceKind::Alexa,
        "dvr"    => DeviceKind::Dvr,
        other    => DeviceKind::Other(other.to_string()),
    }
}

// ─── Service implementation ───────────────────────────────────────────────────

pub struct RouterServiceImpl {
    pub discovery_tx: Arc<broadcast::Sender<DiscoveredDevice>>,
    pub db:           Arc<RouterDb>,
    /// Kea control client — None when --kea-ctrl-socket is not configured.
    pub kea:          Option<Arc<KeaClient>>,
    pub printers:     Option<Arc<crate::printer::Runtime>>,
}

type BoxStream<T> = Pin<Box<dyn futures_core::Stream<Item = Result<T, Status>> + Send + 'static>>;

#[tonic::async_trait]
impl RouterService for RouterServiceImpl {
    async fn list_managed_devices(&self, _req: Request<Empty>) -> Result<Response<ManagedDeviceList>, Status> {
        let _mutation = self.db.mutations.lock().await;
        let devices = self.db.list_all().map_err(|e| Status::internal(e.to_string()))?;
        let printer_settings = self.db.printer_settings().map_err(|e| Status::internal(e.to_string()))?;
        let firewall_current = match &self.printers {
            Some(runtime) => runtime.firewall_current().await,
            None => false,
        };
        let mut inventory = vec![];
        for d in devices {
            let mut item = ManagedDevice {
                device_id: d.device_id.clone(), mac: d.mac.clone(), observed_ip: d.ip.clone(),
                managed_ip: d.managed_ip.clone().unwrap_or_default(),
                connectivity: "unknown (no fresh reachability evidence)".into(),
                reservation_state: "unconfirmed".into(),
                firewall_state: "not assessed".into(),
                ..Default::default()
            };
            if let DeviceKind::Printer3d { name, firmware, capabilities } = &d.kind {
                item.kind = "3d-printer".into();
                item.network_policy = "isolated-local-only; internet blocked; updates via USB".into();
                item.name = name.clone();
                item.firmware = firmware.clone();
                item.capabilities = capabilities.names();
                item.isolation_scope = "router-visible traffic; verify AP/switch peer isolation separately; IPv6 disabled".into();
                item.firewall_state = if firewall_current { "installed (other router chains may deny allowed flows)" } else { "missing or changed: isolation not confirmed" }.into();
                if let Some(runtime) = &self.printers {
                    item.dns_name = runtime.fqdn(name);
                    item.dns_state = if runtime.dns_export_current().await { "hosts exported; resolver application unconfirmed" } else { "hosts export missing or changed" }.into();
                }
                item.profile = printer_settings.iter().find(|s| s.printer.mac.eq_ignore_ascii_case(&d.mac)).map(|s| s.printer.profile.clone()).unwrap_or_default();
                if let Some(kea) = &self.kea {
                    if kea.reservation_matches(&d.mac, &item.managed_ip, name).await {
                        item.reservation_state = "confirmed in Kea hook".into();
                    }
                }
            } else {
                item.kind = match d.kind {
                    DeviceKind::Tuya { .. } => "tuya", DeviceKind::Bond { .. } => "bond",
                    DeviceKind::Matter { .. } => "matter", DeviceKind::Alexa => "alexa",
                    DeviceKind::Sense => "sense", DeviceKind::Mysa => "mysa", DeviceKind::Roku => "roku",
                    DeviceKind::Wled => "wled", DeviceKind::Dvr => "dvr", _ => "other",
                }.into();
            }
            inventory.push(item);
        }
        inventory.sort_by(|a, b| a.mac.cmp(&b.mac));
        Ok(Response::new(ManagedDeviceList { devices: inventory }))
    }
    // ── Status ────────────────────────────────────────────────────────────────

    async fn get_status(
        &self,
        _req: Request<StatusRequest>,
    ) -> Result<Response<StatusResponse>, Status> {
        Ok(Response::new(StatusResponse {
            discovery_active:         true,
            devices_seen_last_minute: 0,
            version:                  env!("CARGO_PKG_VERSION").to_string(),
        }))
    }

    // ── Discovery ─────────────────────────────────────────────────────────────

    type WatchDiscoveryStream = BoxStream<DiscoveredDevice>;

    async fn watch_discovery(
        &self,
        _req: Request<DiscoveryRequest>,
    ) -> Result<Response<Self::WatchDiscoveryStream>, Status> {
        let rx = self.discovery_tx.subscribe();

        let known = self.db.list_all()
            .map_err(|e| Status::internal(e.to_string()))?
            .into_iter()
            .map(|d| {
                let (tuya_id, version) = match &d.kind {
                    DeviceKind::Tuya { tuya_id, version } => (tuya_id.clone(), version.clone()),
                    _ => (String::new(), String::new()),
                };
                Ok(DiscoveredDevice {
                    tuya_id,
                    ip:         d.ip,
                    mac:        d.mac,
                    version,
                    managed_ip: d.managed_ip.unwrap_or_default(),
                })
            });

        let initial = tokio_stream::iter(known);
        let changes = BroadcastStream::new(rx)
            .filter_map(|item| item.ok())
            .map(Ok);

        Ok(Response::new(Box::pin(initial.chain(changes))))
    }

    // ── DHCP ──────────────────────────────────────────────────────────────────

    async fn add_dhcp_reservation(
        &self,
        req: Request<DhcpReservation>,
    ) -> Result<Response<Ack>, Status> {
        let r = req.get_ref();
        let _mutation = self.db.mutations.lock().await;
        if self.db.list_all().map_err(|e| Status::internal(e.to_string()))?.iter().any(|d| {
            matches!(d.kind, DeviceKind::Printer3d { .. }) && d.managed_ip.as_deref() == Some(r.ip.as_str())
        }) {
            return Err(Status::failed_precondition("address belongs to a managed printer"));
        }
        if self.db.has_printer(&r.mac).map_err(|e| Status::internal(e.to_string()))? {
            return Err(Status::failed_precondition("printer reservations are managed by printer registration"));
        }
        let Some(ref kea) = self.kea else {
            return Ok(Response::new(Ack {
                ok:    false,
                error: "kea control socket not configured".into(),
            }));
        };
        kea.reservation_add_named(&r.mac, &r.ip, &r.hostname)
            .await
            .map(|_| Response::new(Ack { ok: true, error: String::new() }))
            .map_err(|e| Status::internal(e.to_string()))
    }

    async fn remove_dhcp_reservation(
        &self,
        req: Request<MacAddress>,
    ) -> Result<Response<Ack>, Status> {
        let _mutation = self.db.mutations.lock().await;
        if self.db.has_printer(&req.get_ref().mac).map_err(|e| Status::internal(e.to_string()))? {
            return Err(Status::failed_precondition("decommission the managed printer explicitly before removing its reservation"));
        }
        let Some(ref kea) = self.kea else {
            return Ok(Response::new(Ack {
                ok:    false,
                error: "kea control socket not configured".into(),
            }));
        };
        kea.reservation_del(&req.get_ref().mac)
            .await
            .map(|_| Response::new(Ack { ok: true, error: String::new() }))
            .map_err(|e| Status::internal(e.to_string()))
    }

    async fn list_dhcp_reservations(
        &self,
        _req: Request<Empty>,
    ) -> Result<Response<DhcpReservationList>, Status> {
        // List from the router DB — these are the devices whose reservations
        // we have pushed to Kea (or will push on next sync).
        let reservations = self.db.list_all()
            .map_err(|e| Status::internal(e.to_string()))?
            .into_iter()
            .filter(|d| !d.mac.is_empty() && d.managed_ip.is_some())
            .map(|d| {
                let hostname = match &d.kind {
                    DeviceKind::Tuya { tuya_id, .. } => tuya_id.clone(),
                    DeviceKind::Printer3d { name, .. } => name.clone(),
                    _ => d.device_id.clone(),
                };
                DhcpReservation { mac: d.mac, ip: d.managed_ip.unwrap_or_default(), hostname }
            })
            .collect();
        Ok(Response::new(DhcpReservationList { reservations }))
    }

    // ── Device registration ───────────────────────────────────────────────────

    async fn register_device(
        &self,
        req: Request<RegisterDeviceRequest>,
    ) -> Result<Response<RegisterDeviceResponse>, Status> {
        let r = req.get_ref();
        let _mutation = self.db.mutations.lock().await;

        if r.mac.is_empty() {
            return Err(Status::invalid_argument("mac is required"));
        }
        if r.kind == "3d-printer" || self.db.has_printer(&r.mac).map_err(|e| Status::internal(e.to_string()))? {
            if r.kind != "3d-printer" {
                return Err(Status::failed_precondition("managed printers cannot be downgraded through generic registration"));
            }
            let runtime = self.printers.as_ref().ok_or_else(|| Status::failed_precondition("printer policy requires shared router settings: managedInterface, managedRouterAddress and localDomain"))?;
            let kea = self.kea.as_ref().ok_or_else(|| Status::failed_precondition("printer reservations require Kea"))?;
            let d = runtime.register(&self.db, kea, r).await
                .map_err(|e| Status::failed_precondition(format!("printer registration incomplete: {e:#}")))?;
            return Ok(Response::new(RegisterDeviceResponse { device_id: d.device_id, managed_ip: d.managed_ip.unwrap_or_default() }));
        }
        if r.printer.is_some() {
            return Err(Status::invalid_argument("printer settings require kind 3d-printer"));
        }
        if !matches!(r.kind.as_str(), "bond" | "matter" | "mysa" | "sense" | "roku" | "wled" | "alexa" | "dvr" | "other") {
            return Err(Status::invalid_argument("kind must be bond, matter, mysa, sense, roku, wled, alexa, dvr, or other"));
        }

        let ie = |e: anyhow::Error| Status::internal(e.to_string());

        // Reuse an existing record (matched by MAC) or create a new one.
        let device = match self.db.get_by_mac(&r.mac).map_err(ie)? {
            Some(mut existing) => {
                if !r.ip.is_empty() {
                    existing.ip = r.ip.clone();
                }
                // Refresh kind fields (token rotation, bond_id correction).
                existing.kind = build_kind(r);
                // Backfill managed_ip if the record predates IP allocation.
                if existing.managed_ip.is_none() {
                    let alloc = if r.managed_ip.is_empty() {
                        self.db.allocate_ip(&existing.device_id)
                    } else {
                        self.db.reserve_ip(&r.managed_ip, &existing.device_id)
                    };
                    existing.managed_ip = alloc.ok().map(|a| a.to_string());
                }
                existing
            }
            None => {
                let device_id = uuid::Uuid::new_v4().to_string();
                let managed_ip = if r.managed_ip.is_empty() {
                    self.db.allocate_ip(&device_id).map_err(ie)?
                } else {
                    self.db.reserve_ip(&r.managed_ip, &device_id).map_err(ie)?
                }.to_string();
                RouterDevice {
                    device_id,
                    ip:         r.ip.clone(),
                    mac:        r.mac.clone(),
                    managed_ip: Some(managed_ip),
                    kind:       build_kind(r),
                    net_policy: NetPolicy::Provisioned,
                }
            }
        };

        self.db.upsert(&device).map_err(ie)?;

        // Push Kea reservation so the device migrates on next DHCP renewal.
        if let (Some(ref kea), Some(ref managed_ip)) = (&self.kea, &device.managed_ip) {
            if let Err(e) = kea.reservation_add(&device.mac, managed_ip).await {
                tracing::warn!(mac = %device.mac, %managed_ip,
                    "register_device: kea reservation: {e:#}");
            }
        }

        tracing::info!(
            mac        = %device.mac,
            managed_ip = ?device.managed_ip,
            kind       = %r.kind,
            "router: device registered",
        );

        Ok(Response::new(RegisterDeviceResponse {
            device_id:  device.device_id,
            managed_ip: device.managed_ip.unwrap_or_default(),
        }))
    }

    // ── Firewall ──────────────────────────────────────────────────────────────

    async fn upsert_firewall_rule(
        &self,
        req: Request<FirewallRule>,
    ) -> Result<Response<Ack>, Status> {
        firewall::upsert(req.get_ref()).await
            .map(|_| Response::new(Ack { ok: true, error: String::new() }))
            .map_err(|e| Status::internal(e.to_string()))
    }

    async fn remove_firewall_rule(
        &self,
        req: Request<RuleId>,
    ) -> Result<Response<Ack>, Status> {
        firewall::remove(&req.get_ref().id).await
            .map(|_| Response::new(Ack { ok: true, error: String::new() }))
            .map_err(|e| Status::internal(e.to_string()))
    }

    async fn list_firewall_rules(
        &self,
        _req: Request<Empty>,
    ) -> Result<Response<FirewallRuleList>, Status> {
        firewall::list().await
            .map(|rules| Response::new(FirewallRuleList { rules }))
            .map_err(|e| Status::internal(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service() -> RouterServiceImpl {
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = Arc::new(RouterDb::open(&sled, [10, 40, 8], 21, 24).unwrap());
        let (tx, _) = broadcast::channel(4);
        let d = RouterDevice {
            device_id: "printer-id".into(), ip: "10.40.33.197".into(),
            managed_ip: Some("10.40.8.22".into()), mac: "70:68:71:9B:56:E0".into(),
            kind: DeviceKind::Printer3d { name: "kobra-s1".into(), firmware: "2.7.2.7".into(), capabilities: Default::default() },
            net_policy: NetPolicy::Isolated,
        };
        db.upsert(&d).unwrap();
        RouterServiceImpl { db, discovery_tx: Arc::new(tx), kea: None, printers: None }
    }

    #[tokio::test]
    async fn missing_shared_context_rejects_printer_before_allocating_or_saving() {
        let sled = sled::Config::new().temporary(true).open().unwrap();
        let db = Arc::new(RouterDb::open(&sled, [10, 40, 8], 21, 24).unwrap());
        let (tx, _) = broadcast::channel(4);
        let service = RouterServiceImpl { db: db.clone(), discovery_tx: Arc::new(tx), kea: None, printers: None };
        let error = service.register_device(Request::new(RegisterDeviceRequest {
            mac: "70:68:71:9b:56:e0".into(), kind: "3d-printer".into(),
            printer: Some(synaptex_router_proto::PrinterRegistration {
                name: "kobra-s1".into(), profile: "rinkhals".into(),
                printing_clients: vec!["10.40.33.0/24".into()], ..Default::default()
            }), ..Default::default()
        })).await.unwrap_err();
        assert_eq!(error.code(), tonic::Code::FailedPrecondition);
        assert!(error.message().contains("shared router settings"));
        assert!(db.list_all().unwrap().is_empty());
        assert!(db.printer_settings().unwrap().is_empty());
        assert_eq!(db.allocate_ip("unrelated-device").unwrap().to_string(), "10.40.8.21");
    }

    #[tokio::test]
    async fn reservation_lists_assigned_address_instead_of_historical_observation() {
        let s = service();
        let list = s.list_dhcp_reservations(Request::new(Empty {})).await.unwrap().into_inner();
        assert_eq!(list.reservations.len(), 1);
        assert_eq!(list.reservations[0].ip, "10.40.8.22");
        assert_eq!(list.reservations[0].hostname, "kobra-s1");
        let list = s.list_managed_devices(Request::new(Empty {})).await.unwrap().into_inner();
        assert_eq!(list.devices[0].observed_ip, "10.40.33.197");
        assert_eq!(list.devices[0].managed_ip, "10.40.8.22");
        assert!(list.devices[0].connectivity.starts_with("unknown"));
        assert_eq!(list.devices[0].reservation_state, "unconfirmed");
        assert!(list.devices[0].firewall_state.starts_with("missing"));
    }

    #[tokio::test]
    async fn isolated_identity_and_address_cannot_be_mutated_through_generic_rpcs() {
        let s = service();
        let result = s.add_dhcp_reservation(Request::new(DhcpReservation {
            mac: "70:68:71:9b:56:e2".into(), ip: "10.40.8.22".into(), hostname: "other".into(),
        })).await;
        assert_eq!(result.unwrap_err().code(), tonic::Code::FailedPrecondition);
        let result = s.remove_dhcp_reservation(Request::new(MacAddress { mac: "70:68:71:9b:56:e0".into() })).await;
        assert_eq!(result.unwrap_err().code(), tonic::Code::FailedPrecondition);
        let result = s.register_device(Request::new(RegisterDeviceRequest {
            mac: "70:68:71:9b:56:e0".into(), kind: "other".into(), ..Default::default()
        })).await;
        assert_eq!(result.unwrap_err().code(), tonic::Code::FailedPrecondition);
        let result = s.register_device(Request::new(RegisterDeviceRequest {
            mac: "70:68:71:9b:56:e2".into(), kind: "3d-printer".into(), ..Default::default()
        })).await;
        assert_eq!(result.unwrap_err().code(), tonic::Code::FailedPrecondition);
    }
}
