use axum::{extract::State, http::StatusCode, Json};
use serde_json::{json, Value};

use crate::{rest::AppState, router_client::RouterClient};

/// GET /api/v1/router/devices — authoritative router inventory when configured.
/// Historical observations are never treated as proof of current connectivity.
pub async fn list_router_devices(
    State(state): State<AppState>,
) -> Result<Json<Vec<Value>>, (StatusCode, String)> {
    let mut devices = if let Some(cfg) = &state.router_client_cfg {
        let bad_gateway = |e| (StatusCode::BAD_GATEWAY, format!("router inventory unavailable: {e}"));
        let mut client = RouterClient::connect(cfg.clone()).await.map_err(bad_gateway)?;
        client.list_managed_devices().await.map_err(bad_gateway)?.into_iter().map(|d| {
            let cached = state.router_devices.iter().find(|entry| entry.value().mac.eq_ignore_ascii_case(&d.mac));
            json!({
                "device_id": d.device_id, "name": d.name, "kind": d.kind, "mac": d.mac,
                "ip": d.observed_ip, "managed_ip": d.managed_ip,
                "firmware": d.firmware, "capabilities": d.capabilities,
                "reservation_state": d.reservation_state, "firewall_state": d.firewall_state,
                "profile": d.profile,
                "dns_name": d.dns_name, "dns_state": d.dns_state,
                "connectivity": d.connectivity, "isolation_scope": d.isolation_scope,
                "network_policy": d.network_policy,
                "tuya_id": cached.as_ref().filter(|_| d.kind == "tuya").map(|e| e.key().clone()).unwrap_or_default(),
                "version": cached.as_ref().map(|e| e.value().version.clone()).unwrap_or_default(),
            })
        }).collect::<Vec<_>>()
    } else {
        state.router_devices.iter().map(|entry| json!({
            "tuya_id": entry.key(), "ip": entry.value().ip.to_string(),
            "managed_ip": entry.value().managed_ip.map(|ip| ip.to_string()),
            "mac": entry.value().mac, "version": entry.value().version,
            "connectivity": "unknown", "firewall_state": "not assessed",
        })).collect()
    };
    devices.sort_by(|a, b| a["mac"].as_str().cmp(&b["mac"].as_str()));
    Ok(Json(devices))
}
