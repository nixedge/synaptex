use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use synaptex_types::device::{DeviceId, DeviceInfo};
use synaptex_tuya::{plugin::TuyaConfig, TuyaPlugin};

use crate::{
    db::{self, PluginConfig},
    rest::{
        dto::{CommandDto, DeviceDto, RegisterBody, device_dto},
        error::{ApiError, ApiResult},
        AppState,
    },
    router_client::RouterClient,
    tuya_cloud::TuyaCloudClient,
};

/// Build per-member `DeviceDto`s from cache for a group.
fn member_dtos(member_ids: &[synaptex_types::device::DeviceId], state: &AppState) -> Vec<DeviceDto> {
    member_ids.iter().filter_map(|mid| {
        let mut info: DeviceInfo = db::get(&state.trees.registry, mid).ok()??;
        let st  = state.cache.get(mid);
        let cfg = db::load_plugin_config(&state.trees, mid).ok().flatten();
        let (ip, ver) = cfg.as_ref()
            .map(|cfg| match cfg {
                PluginConfig::Tuya(t) => (Some(t.ip.to_string()), t.protocol_version.clone()),
                PluginConfig::Bond(b) => (Some(b.hub_ip.clone()), None),
                PluginConfig::Group(_) | PluginConfig::Mysa(_) => (None, None),
            })
            .unwrap_or_else(|| {
                // Managed device (no plugin config): look up current IP from router cache.
                let ip = state.router_devices
                    .get(&mid.to_string())
                    .map(|e| e.ip.to_string());
                (ip, None)
            });
        if let Some(PluginConfig::Tuya(ref t)) = cfg {
            info.capabilities = t.dp_map().capabilities();
        }
        Some(device_dto(&info, st, ip, ver))
    }).collect()
}

pub async fn list_devices(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<DeviceDto>>> {
    let infos = db::list_all_devices(&state.trees)
        .map_err(|e| ApiError::internal(e.to_string()))?;

    let dtos = infos.iter().map(|info| {
        let st  = state.cache.get(&info.id);
        let cfg = db::load_plugin_config(&state.trees, &info.id).ok().flatten();
        let (ip, tuya_version) = cfg.as_ref()
            .map(|cfg| match cfg {
                PluginConfig::Tuya(t) => (Some(t.ip.to_string()), t.protocol_version.clone()),
                PluginConfig::Bond(b) => (Some(b.hub_ip.clone()), None),
                PluginConfig::Group(_) | PluginConfig::Mysa(_) => (None, None),
            })
            .unwrap_or_else(|| {
                let ip = state.router_devices
                    .get(&info.id.to_string())
                    .map(|e| e.ip.to_string());
                (ip, None)
            });
        let mut info = info.clone();
        if let Some(PluginConfig::Tuya(ref t)) = cfg {
            info.capabilities = t.dp_map().capabilities();
        }
        device_dto(&info, st, ip, tuya_version)
    }).collect();

    Ok(Json(dtos))
}

pub async fn get_device(
    State(state): State<AppState>,
    Path(mac):    Path<String>,
) -> ApiResult<Json<DeviceDto>> {
    let id = DeviceId::from_mac_str(&mac)
        .map_err(|e| ApiError::bad_request(e))?;

    let mut info: DeviceInfo = db::get(&state.trees.registry, &id)
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("device {mac} not found")))?;

    // Try live poll; fall back to cache if offline or not registered.
    let st = match state.registry.poll_device(&id).await {
        Ok(s)  => Some(s),
        Err(_) => state.cache.get(&id),
    };

    let cfg = db::load_plugin_config(&state.trees, &id)
        .ok()
        .flatten();

    let (ip, tuya_version) = cfg.as_ref()
        .map(|cfg| match cfg {
            PluginConfig::Tuya(t) => (Some(t.ip.to_string()), t.protocol_version.clone()),
            PluginConfig::Bond(b) => (Some(b.hub_ip.clone()), None),
            PluginConfig::Group(_) | PluginConfig::Mysa(_) => (None, None),
        })
        .unwrap_or_else(|| {
            let ip = state.router_devices
                .get(&id.to_string())
                .map(|e| e.ip.to_string());
            (ip, None)
        });

    let members = match &cfg {
        Some(PluginConfig::Group(g)) => Some(member_dtos(&g.member_ids, &state)),
        _ => None,
    };

    if let Some(PluginConfig::Tuya(ref t)) = cfg {
        info.capabilities = t.dp_map().capabilities();
    }
    let mut dto = device_dto(&info, st, ip, tuya_version);
    dto.members = members;
    Ok(Json(dto))
}

pub async fn register_device(
    State(state): State<AppState>,
    Json(body):   Json<RegisterBody>,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    let id = DeviceId::from_mac_str(&body.mac)
        .map_err(|e| ApiError::bad_request(e))?;

    let ip: std::net::IpAddr = body.ip.parse()
        .map_err(|_| ApiError::bad_request("invalid IP address"))?;

    let dp_profile = body.dp_profile.unwrap_or_else(|| "bulb_b".into());

    let tuya_cfg = synaptex_tuya::TuyaDeviceConfig {
        device_id:     id,
        ip,
        port:          body.port.unwrap_or(6668),
        tuya_id:       body.tuya_id.clone(),
        local_key:     body.local_key.clone(),
        dp_profile,
        dp_map:        None,
        protocol_version: None,
    };

    let info = DeviceInfo {
        id,
        name:         body.name.clone(),
        model:        body.model.clone().unwrap_or_default(),
        protocol:     "tuya_local".into(),
        capabilities: tuya_cfg.dp_map().capabilities(),
    };

    db::register_device(&state.trees, &info)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    db::save_plugin_config(&state.trees, &id, &PluginConfig::Tuya(tuya_cfg.clone()))
        .map_err(|e| ApiError::internal(e.to_string()))?;

    let dp_map   = tuya_cfg.dp_map();
    let plugin = TuyaPlugin::new(
        info,
        TuyaConfig {
            ip:            tuya_cfg.ip,
            port:          tuya_cfg.port,
            tuya_id:       tuya_cfg.tuya_id,
            local_key:     tuya_cfg.local_key,
            dp_map,
            protocol_version: None,
        },
        state.bus_tx.clone(),
        state.version_hints.clone(),
    );
    state.registry.register(Arc::new(plugin));

    Ok((StatusCode::CREATED, Json(serde_json::json!({ "mac": body.mac }))))
}

#[derive(Deserialize)]
pub struct PatchDeviceBody {
    pub dp_profile:    Option<String>,
    pub protocol_version: Option<String>,
}

pub async fn patch_device(
    State(state): State<AppState>,
    Path(mac):    Path<String>,
    Json(body):   Json<PatchDeviceBody>,
) -> ApiResult<StatusCode> {
    let id = DeviceId::from_mac_str(&mac)
        .map_err(|e| ApiError::bad_request(e))?;

    if body.dp_profile.is_none() && body.protocol_version.is_none() {
        return Ok(StatusCode::NO_CONTENT);
    }

    let mut tuya_cfg = match db::load_plugin_config(&state.trees, &id)
        .map_err(|e| ApiError::internal(e.to_string()))?
    {
        Some(PluginConfig::Tuya(cfg)) => cfg,
        _ => return Err(ApiError::bad_request("device has no Tuya config")),
    };

    if let Some(dp_profile) = body.dp_profile {
        tuya_cfg.dp_profile = dp_profile;
        tuya_cfg.dp_map     = None;  // clear any override so profile takes effect
    }
    if let Some(hint) = body.protocol_version {
        tuya_cfg.protocol_version = if hint.is_empty() { None } else { Some(hint) };
    }

    let dp_map = tuya_cfg.dp_map();

    // Update capabilities in stored DeviceInfo.
    let mut info: DeviceInfo = db::get(&state.trees.registry, &id)
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("device {mac} not found")))?;
    info.capabilities = dp_map.capabilities();

    db::register_device(&state.trees, &info)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    db::save_plugin_config(&state.trees, &id, &PluginConfig::Tuya(tuya_cfg.clone()))
        .map_err(|e| ApiError::internal(e.to_string()))?;

    // Reload the live plugin with the updated config.
    state.registry.deregister(&id).await;
    let plugin = TuyaPlugin::new(
        info,
        TuyaConfig {
            ip:            tuya_cfg.ip,
            port:          tuya_cfg.port,
            tuya_id:       tuya_cfg.tuya_id,
            local_key:     tuya_cfg.local_key,
            dp_map,
            protocol_version: tuya_cfg.protocol_version,
        },
        state.bus_tx.clone(),
        state.version_hints.clone(),
    );
    state.registry.register(Arc::new(plugin));

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct UnregisterQuery {
    #[serde(default)]
    factory_reset: bool,
}

pub async fn unregister_device(
    State(state): State<AppState>,
    Path(mac):    Path<String>,
    Query(q):     Query<UnregisterQuery>,
) -> ApiResult<StatusCode> {
    let id = DeviceId::from_mac_str(&mac)
        .map_err(|e| ApiError::bad_request(e))?;

    if q.factory_reset {
        // Look up the tuya_id from the stored plugin config.
        let tuya_id = match db::load_plugin_config(&state.trees, &id)
            .map_err(|e| ApiError::internal(e.to_string()))?
        {
            Some(PluginConfig::Tuya(cfg)) => cfg.tuya_id,
            _ => return Err(ApiError::bad_request("device has no Tuya config")),
        };

        let cloud_cfg = db::get_tuya_cloud_config(&state.trees)
            .map_err(|e| ApiError::internal(e.to_string()))?
            .ok_or_else(ApiError::no_tuya_config)?;

        TuyaCloudClient::new(&cloud_cfg)
            .factory_reset(&tuya_id)
            .await
            .map_err(|e| ApiError::internal(format!("Tuya Cloud factory reset failed: {e}")))?;
    }

    state.registry.deregister(&id).await;
    db::remove_device(&state.trees, &id)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    db::remove_plugin_config(&state.trees, &id)
        .map_err(|e| ApiError::internal(e.to_string()))?;

    Ok(StatusCode::NO_CONTENT)
}

/// Returns raw Tuya credentials for the device. Only available in dev mode (no API key set).
pub async fn device_debug_config(
    State(state): State<AppState>,
    Path(mac):    Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    // Refuse if an API key is configured.
    if db::get_api_key(&state.trees)
        .map_err(|e| ApiError::internal(e.to_string()))?
        .is_some()
    {
        return Err(ApiError { code: "forbidden", message: "debug-config is only available in dev mode (no API key set)".into() });
    }

    let id = DeviceId::from_mac_str(&mac)
        .map_err(|e| ApiError::bad_request(e))?;

    let cfg = db::load_plugin_config(&state.trees, &id)
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("no config for device {mac}")))?;

    let out = match cfg {
        PluginConfig::Tuya(t) => serde_json::json!({
            "mac":           mac,
            "tuya_id":       t.tuya_id,
            "local_key":     t.local_key,
            "ip":            t.ip.to_string(),
            "port":          t.port,
            "dp_profile":    t.dp_profile,
            "protocol":      "tuya_local",
            "protocol_version": t.protocol_version,
        }),
        PluginConfig::Group(g) => serde_json::json!({ "members": g.member_ids.iter().map(|id| id.to_string()).collect::<Vec<_>>() }),
        PluginConfig::Bond(b) => serde_json::json!({
            "hub_mac":        b.hub_mac,
            "hub_ip":         b.hub_ip,
            "bond_device_id": b.bond_device_id,
            "device_type":    b.device_type,
            "name":           b.name,
            "actions":        b.actions,
            "protocol":       "bond_local",
        }),
        PluginConfig::Mysa(m) => serde_json::json!({
            "mysa_id":      m.mysa_id,
            "name":         m.name,
            "model":        m.model,
            "min_setpoint": m.min_setpoint,
            "max_setpoint": m.max_setpoint,
            "protocol":     "mysa_cloud",
        }),
    };

    Ok(Json(out))
}

// ─── Register managed (cloud / observe-only) device ──────────────────────────

#[derive(Deserialize)]
pub struct RegisterManagedBody {
    /// MAC address "AA:BB:CC:DD:EE:FF".
    pub mac:  String,
    /// Human-readable name, e.g. "Bedroom Thermostat".
    pub name: String,
    /// Device kind: "mysa" | "roku" | "sense" | ...
    pub kind: String,
    /// Currently observed IP (optional).
    #[serde(default)]
    pub ip:         String,
    /// Pin to a specific managed IP instead of auto-allocating (optional).
    #[serde(default)]
    pub managed_ip: String,
    #[serde(default)]
    pub printer: Option<PrinterRegistrationBody>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrinterRegistrationBody {
    pub profile: String,
    #[serde(default)]
    pub firmware: String,
    #[serde(default)]
    pub printing_clients: Vec<String>,
    #[serde(default)]
    pub administration_clients: Vec<String>,
    #[serde(default)]
    pub camera: bool,
    #[serde(default)]
    pub ssh: bool,
}

impl RegisterManagedBody {
    fn printer_request(&self) -> Result<Option<synaptex_router_proto::PrinterRegistration>, String> {
        match (&self.printer, self.kind.as_str()) {
            (None, "3d-printer") => Err("3d-printer requires explicit printer settings".into()),
            (Some(_), kind) if kind != "3d-printer" => Err("printer settings require kind 3d-printer".into()),
            (Some(p), _) => {
                if p.profile != "rinkhals" || p.printing_clients.is_empty() || (p.ssh && p.administration_clients.is_empty()) {
                    return Err("rinkhals requires printing clients; SSH also requires administration clients".into());
                }
                Ok(Some(synaptex_router_proto::PrinterRegistration {
                    name: self.name.clone(), profile: p.profile.clone(), firmware: p.firmware.clone(),
                    printing_clients: p.printing_clients.clone(), administration_clients: p.administration_clients.clone(),
                    camera: p.camera, ssh: p.ssh,
                }))
            }
            _ => Ok(None),
        }
    }
}

#[cfg(test)]
mod printer_registration_tests {
    use super::*;

    #[test]
    fn rest_payload_forwards_printer_settings_and_preserves_legacy_callers() {
        let mut body: serde_json::Value = serde_json::json!({
            "mac": "70:68:71:9b:56:e0", "name": "kobra-s1", "kind": "3d-printer",
            "printer": { "profile": "rinkhals", "printing_clients": ["10.40.33.0/24"] }
        });
        let parsed: RegisterManagedBody = serde_json::from_value(body.clone()).unwrap();
        let request = parsed.printer_request().unwrap().unwrap();
        assert_eq!(request.name, "kobra-s1");
        assert_eq!(request.profile, "rinkhals");
        assert!(!request.camera && !request.ssh);
        body["printer"]["ssh"] = true.into();
        assert!(serde_json::from_value::<RegisterManagedBody>(body.clone()).unwrap().printer_request().is_err());
        body["kind"] = "other".into();
        assert!(serde_json::from_value::<RegisterManagedBody>(body.clone()).unwrap().printer_request().is_err());
        body.as_object_mut().unwrap().remove("printer");
        assert!(serde_json::from_value::<RegisterManagedBody>(body).unwrap().printer_request().unwrap().is_none());
    }
}

#[derive(Serialize)]
pub struct RegisterManagedResponse {
    mac:        String,
    managed_ip: String,
}

/// Register a device that has no local protocol support (cloud-controlled or
/// observe-only).  Core writes a `DeviceInfo` to the registry so the device
/// appears in `GET /api/v1/devices`, and the router allocates a managed IP.
pub async fn register_managed_device(
    State(state): State<AppState>,
    Json(body):   Json<RegisterManagedBody>,
) -> ApiResult<(StatusCode, Json<RegisterManagedResponse>)> {
    let printer = body.printer_request().map_err(ApiError::bad_request)?;
    let id = DeviceId::from_mac_str(&body.mac)
        .map_err(|e| ApiError::bad_request(e))?;

    let cfg = state.router_client_cfg.as_ref().ok_or_else(|| {
        ApiError::unavailable("router integration not configured (--router-url / --router-cert)")
    })?;

    let mut client = RouterClient::connect(cfg.clone()).await
        .map_err(|e| ApiError::internal(format!("router connection failed: {e}")))?;

    let resp = client.register_device(synaptex_router_proto::RegisterDeviceRequest {
        mac:        body.mac.clone(),
        ip:         body.ip.clone(),
        kind:       body.kind.clone(),
        bond_id:    String::new(),
        bond_token: String::new(),
        managed_ip: body.managed_ip.clone(),
        printer,
    }).await.map_err(|e| ApiError::internal(format!("register_device RPC failed: {e}")))?;

    // Write DeviceInfo to the registry tree — no PluginConfig, so no plugin is
    // loaded at startup.  Device appears in listings with state: null until a
    // cloud plugin is added.
    let info = DeviceInfo {
        id,
        name:         body.name.clone(),
        model:        String::new(),
        protocol:     body.kind.clone(),
        capabilities: vec![],
    };
    db::register_device(&state.trees, &info)
        .map_err(|e| ApiError::internal(e.to_string()))?;

    tracing::info!(mac = %body.mac, kind = %body.kind, managed_ip = %resp.managed_ip,
        "managed device registered");

    Ok((StatusCode::CREATED, Json(RegisterManagedResponse {
        mac:        body.mac,
        managed_ip: resp.managed_ip,
    })))
}

pub async fn device_command(
    State(state): State<AppState>,
    Path(mac):    Path<String>,
    Json(dto):    Json<CommandDto>,
) -> ApiResult<axum::response::Response> {
    let id = DeviceId::from_mac_str(&mac)
        .map_err(|e| ApiError::bad_request(e))?;

    use synaptex_types::capability::DeviceCommand;
    let cmd = DeviceCommand::try_from(dto)
        .map_err(ApiError::bad_request)?;

    state.registry.execute_command(&id, cmd).await
        .map_err(ApiError::from)?;

    // For groups return per-member state so callers can see each device's result.
    let cfg = db::load_plugin_config(&state.trees, &id).ok().flatten();
    if let Some(PluginConfig::Group(g)) = cfg {
        let info: DeviceInfo = db::get(&state.trees.registry, &id)
            .map_err(|e| ApiError::internal(e.to_string()))?
            .ok_or_else(|| ApiError::not_found(format!("device {mac} not found")))?;
        let st = state.cache.get(&id);
        let mut dto = device_dto(&info, st, None, None);
        dto.members = Some(member_dtos(&g.member_ids, &state));
        return Ok((StatusCode::OK, Json(dto)).into_response());
    }

    Ok(StatusCode::NO_CONTENT.into_response())
}

// ─── Assign physical MAC ──────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct AssignMacBody {
    /// Physical MAC address seen by DHCP (e.g. "A4:CF:12:19:25:A0").
    pub physical_mac: String,
}

/// `POST /devices/:mac/assign-mac`
///
/// Links a cloud-discovered Mysa device to its physical hardware MAC address.
/// The cloud-derived DeviceId stays unchanged (so sync keeps working); the
/// physical MAC is stored in the config and registered with the router so it
/// receives a stable managed IP via DHCP.  Any existing router-discovered stub
/// at that physical MAC is removed.
pub async fn assign_mac(
    State(state): State<AppState>,
    Path(mac):    Path<String>,
    Json(body):   Json<AssignMacBody>,
) -> ApiResult<StatusCode> {
    let device_id  = DeviceId::from_mac_str(&mac)
        .map_err(|e| ApiError::bad_request(e))?;
    let hw_id = DeviceId::from_mac_str(&body.physical_mac)
        .map_err(|e| ApiError::bad_request(e))?;

    // Load and verify this is a Mysa device.
    let plugin_cfg = db::load_plugin_config(&state.trees, &device_id)
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("no plugin config for {mac}")))?;

    let mut mysa_cfg = match plugin_cfg {
        PluginConfig::Mysa(m) => m,
        _ => return Err(ApiError::bad_request("assign-mac is only supported for Mysa cloud devices")),
    };

    // Register the physical MAC with the router to get a stable managed IP.
    let managed_ip = if let Some(cfg) = &state.router_client_cfg {
        let mut client = RouterClient::connect(cfg.clone()).await
            .map_err(|e| ApiError::internal(format!("router connection failed: {e}")))?;
        let resp = client.register_device(synaptex_router_proto::RegisterDeviceRequest {
            mac:        body.physical_mac.clone(),
            ip:         String::new(),
            kind:       "mysa".to_string(),
            printer:    None,
            bond_id:    String::new(),
            bond_token: String::new(),
            managed_ip: String::new(),
        }).await.map_err(|e| ApiError::internal(format!("register_device RPC failed: {e}")))?;
        Some(resp.managed_ip)
    } else {
        None
    };

    // Remove any router-discovered stub at the physical MAC.
    let _ = state.trees.registry.remove(hw_id.0)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let _ = state.trees.configs.remove(hw_id.0)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    state.cache.remove(&hw_id);
    state.registry.deregister(&hw_id).await;

    // Persist the hardware MAC and managed IP into the Mysa config.
    mysa_cfg.hardware_mac = Some(hw_id);
    mysa_cfg.managed_ip   = managed_ip;
    db::save_plugin_config(&state.trees, &device_id, &PluginConfig::Mysa(mysa_cfg))
        .map_err(|e| ApiError::internal(e.to_string()))?;

    tracing::info!(
        device   = %device_id,
        hw_mac   = %hw_id,
        "mysa: physical MAC assigned"
    );
    Ok(StatusCode::NO_CONTENT)
}
