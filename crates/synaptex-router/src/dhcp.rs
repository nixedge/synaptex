/// Kea reservation client via the hook cmd channel.
///
/// The Kea hook's cmd thread connects to synaptex-router's classification
/// socket with {"type":"cmd"} as the opening message.  synaptex-router stores
/// that connection in `CmdState`; this client sends reservation-add/del
/// commands over it and reads the hook's responses.
///
/// No new sockets, no /run/kea permission changes — the existing
/// /run/synaptex-router/kea-hook.sock is reused.

use anyhow::{Context, Result};
use tracing::{debug, info, warn};

use crate::db::{DeviceKind, RouterDb};
use crate::kea::{CmdConn, CmdState};

use tokio::io::AsyncBufReadExt as _;
use tokio::io::AsyncWriteExt as _;

// ─── Client ───────────────────────────────────────────────────────────────────

pub struct KeaClient {
    cmd:       CmdState,
    subnet_id: u32,
}

impl KeaClient {
    pub fn new(cmd: CmdState, subnet_id: u32) -> Self {
        Self { cmd, subnet_id }
    }

    /// Add or refresh a host reservation (MAC → IP).  No-op if cmd channel not yet connected.
    pub async fn reservation_add(&self, hw_address: &str, ip: &str) -> Result<()> {
        self.reservation_add_named(hw_address, ip, "").await
    }

    pub async fn reservation_add_named(&self, hw_address: &str, ip: &str, hostname: &str) -> Result<()> {
        let mac = hw_address.to_ascii_lowercase();
        let cmd = serde_json::json!({
            "cmd":       "reservation-add",
            "mac":       &mac,
            "ip":        ip,
            "subnet_id": self.subnet_id,
            "hostname": hostname,
        })
        .to_string();

        self.send(&cmd).await.map(|_| {
            debug!(%mac, %ip, "dhcp: reservation added");
        })
    }

    /// Read the actual hook reservation, rather than infer application from the DB.
    pub async fn reservation_matches(&self, mac: &str, ip: &str, hostname: &str) -> bool {
        let cmd = serde_json::json!({"cmd": "reservation-get", "mac": mac.to_ascii_lowercase(), "subnet_id": self.subnet_id}).to_string();
        self.send(&cmd).await.is_ok_and(|r| r["ip"] == ip && r["hostname"] == hostname)
    }

    /// Remove a reservation by MAC address.  Non-fatal if not found.
    pub async fn reservation_del(&self, hw_address: &str) -> Result<()> {
        let mac = hw_address.to_ascii_lowercase();
        let cmd = serde_json::json!({
            "cmd":       "reservation-del",
            "mac":       &mac,
            "subnet_id": self.subnet_id,
        })
        .to_string();

        if let Err(e) = self.send(&cmd).await {
            warn!(%mac, "dhcp: reservation-del: {e}");
        }
        Ok(())
    }

    /// Re-push reservations for every device in the router DB at startup.
    pub async fn sync_from_db(&self, db: &RouterDb) -> Result<()> {
        let devices = db.list_all()?;
        let total   = devices.len();
        let mut pushed = 0usize;
        for d in &devices {
            let kea_ip = match d.managed_ip.as_deref() {
                Some(ip) => ip.to_string(),
                None     => continue,
            };
            if d.mac.is_empty() { continue; }
            let hostname = match &d.kind {
                DeviceKind::Printer3d { name, .. } => name.as_str(),
                _ => "",
            };
            match self.reservation_add_named(&d.mac, &kea_ip, hostname).await {
                Ok(())  => pushed += 1,
                Err(e)  => warn!(mac = %d.mac, ip = kea_ip, "dhcp: sync failed: {e:#}"),
            }
        }
        info!(total, pushed, "dhcp: startup reservation sync complete");
        Ok(())
    }

    // ── Internals ─────────────────────────────────────────────────────────────

    async fn send(&self, cmd: &str) -> Result<serde_json::Value> {
        let mut guard = self.cmd.lock().await;
        let conn: &mut CmdConn = guard
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("kea hook cmd channel not connected"))?;

        let mut line = cmd.to_string();
        line.push('\n');

        if let Err(e) = conn.write.write_all(line.as_bytes()).await {
            *guard = None;  // clear on write error so next connect restores it
            return Err(e).context("dhcp: write to hook cmd channel");
        }

        let mut resp_line = String::new();
        let result = tokio::time::timeout(std::time::Duration::from_secs(5), conn.lines.get_mut().read_line(&mut resp_line)).await;
        match result {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => {
                *guard = None;
                anyhow::bail!("dhcp: hook cmd channel closed");
            }
            _ => {}
        }

        let resp: serde_json::Value =
            serde_json::from_str(resp_line.trim()).context("dhcp: parse hook response")?;

        debug!(result = ?resp["result"], text = ?resp["text"], "dhcp: hook response");

        let result = resp["result"].as_i64().unwrap_or(-1);
        let text   = resp["text"].as_str().unwrap_or("(no text)");

        if result == 0 {
            Ok(resp)
        } else {
            anyhow::bail!("result={result}: {text}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader}, net::UnixStream};

    #[tokio::test]
    async fn hostname_and_reservation_confirmation_cross_the_actual_cmd_channel() {
        let (router, hook) = UnixStream::pair().unwrap();
        let (read, write) = router.into_split();
        let cmd = CmdState::default();
        *cmd.lock().await = Some(CmdConn { write, lines: BufReader::new(read).lines() });
        let kea = KeaClient::new(cmd, 10408);
        let worker = tokio::spawn(async move {
            let (read, mut write) = hook.into_split();
            let mut lines = BufReader::new(read).lines();
            let add: serde_json::Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(add["cmd"], "reservation-add");
            assert_eq!(add["mac"], "70:68:71:9b:56:e0");
            assert_eq!(add["hostname"], "kobra-s1");
            assert_eq!(add["subnet_id"], 10408);
            assert_eq!(add["ip"], "10.40.8.22");
            write.write_all(b"{\"result\":0,\"text\":\"ok\"}\n").await.unwrap();
            let get: serde_json::Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(get["cmd"], "reservation-get");
            write.write_all(b"{\"result\":0,\"ip\":\"10.40.8.22\",\"hostname\":\"kobra-s1\"}\n").await.unwrap();
        });
        kea.reservation_add_named("70:68:71:9B:56:E0", "10.40.8.22", "kobra-s1").await.unwrap();
        assert!(kea.reservation_matches("70:68:71:9b:56:e0", "10.40.8.22", "kobra-s1").await);
        worker.await.unwrap();
        assert!(!kea.reservation_matches("70:68:71:9b:56:e0", "10.40.8.22", "kobra-s1").await);
    }
}
