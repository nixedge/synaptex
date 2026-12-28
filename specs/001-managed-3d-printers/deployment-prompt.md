# Deployment handoff prompt

Update `/home/sam/home/network` to deploy Synaptex managed 3D-printer support from `/home/sam/work/nixedge/synaptex/001-managed-3d-printers` (branch `001-managed-3d-printers`). Follow that deployment repository's AGENTS.md and Spec Kit workflow. The Synaptex branch is local; do not assume it is available from a remote flake revision. Resolve its commit with `git rev-parse HEAD` in that worktree and prepare a concrete reviewed deployment/pin change through the owner's normal source workflow. No live deployment was performed by the implementation agent.

Read `docs/managed-printers.md` and `specs/001-managed-3d-printers/{spec,plan,research,data-model,tasks}.md` in the Synaptex worktree first. Stateful CLI registration uses the existing allocator and shared router settings; there is no printer configuration file or deployment printer list. Deploy the reviewed revision containing the file-free correction; the earlier feature commits alone do not include it.

Device and owner decisions:

- `kobra-s1`, managed type `3d-printer`, Wi-Fi MAC `70:68:71:9b:56:e0`.
- Anycubic Kobra S1, stock firmware 2.7.2.7 with Rinkhals; record the installed Rinkhals version.
- Already moved to existing IoT network `10.40.8.x`. Historical `10.40.33.197` predates this move and must not be pinned.
- Designated clients: entire trusted LAN `10.40.33.0/24`. Keep printing and administration settings independent. SSH and camera default off; enable only if needed.
- Applications: Mainsail, OrcaSlicer and Anycubic Slicer Next in native LAN mode. Default deny printer internet, including IPv6, and printer-initiated trusted/peer-IoT access. No WAN/UPnP or broad discovery relay.
- No real automatically expiring grant implementation was found in Synaptex. Keep updates USB-only unless the deployment has a genuine existing automatic expiry facility. Never treat a FirmwareUpdate enum as a timed grant.

Perform the following work:

1. Inspect the deployed router's IoT VLAN/interface, gateway, Kea subnet ID/classes/relay, all static reservations and dynamic pools, managed allocation DB, existing resolver/domain and DNS/NTP services, nftables chain ordering/reload lifecycle, and actual AP/switch isolation. Do not guess values from examples. Confirm the original printer MAC is visible on the configured interface; if another router hides it, enforce there or stop for a topology decision.
2. Back up current relevant router data/configuration. Allocate through Synaptex's existing persistent managed pool; list all addresses inside that range used by external static reservations or overlapping dynamic pools in shared `services.synaptex-router.managedExcludedIPs`. This exclusion applies to every device type. Preserve existing allocations and ensure no collision with the gateway/other printers; configured router addresses inside the pool are excluded automatically. Do not hardcode the historical IP. Record the allocated address once the daemon registers the MAC. No allocation-verification checkbox or separate printer pool is used.
3. Set shared `services.synaptex-router.managedInterface` to the actual IoT enforcement interface. The module reuses the sole matching NixOS interface IPv4 address for `managedRouterAddress`, and `networking.domain` for `localDomain`; set those shared options explicitly when not available or ambiguous. Retain the existing managed subnet/start/end and Kea socket/subnet/relay configuration. Ensure nftables, Linux 5.16+ egress hooks, NET_ADMIN and AF_NETLINK settings are valid through the provided NixOS module. Remove obsolete `printerConfig` options; state-owned printer settings remain in the DB. Older printer records lacking persisted source permissions restore with no grants until explicitly registered, preserving UUID/address. Deploy updated core and CLI alongside router/hook so the typed registration payload reaches the router. After boot/reload and resolver integration is ready, run `synaptex-cli device register --mac 70:68:71:9b:56:e0 --name kobra-s1 --kind 3d-printer --profile rinkhals --printing-client 10.40.33.0/24`. This enables web/Moonraker, saves settings and auto-allocates the address; camera/SSH/native stay off. Record actual firmware versions with `--firmware` when known. Subsequent printer registration needs no deployment edit.
4. Before attaching/re-enabling the printer, integrate persistent isolation with the deployment's firewall lifecycle. Synaptex atomically installs two owned tables and exports `/run/synaptex-router/printers.nft`; runtime files alone are not a boot policy. Ensure boot, nftables reloads, NixOS switches, daemon crashes/restarts and failed updates never flush its isolation without an active fallback MAC deny guard. Preserve unrelated router rules. Other base chains may deny accepted print traffic: add narrowly matching accepts through the existing abstractions while retaining printer default denies. Do not open general router management or broad LAN→IoT access.
5. Load `/run/synaptex-router/printers.hosts` through the existing local DNS resolver's supported mechanism (or a faithful provider-specific translation), with proper reload/restart integration. Keep hostname/DHCP/DNS/inventory tied to the one identity. Advertise router DNS/NTP in DHCP and confirm Rinkhals uses those services. Do not permit public DNS/NTP as a workaround. Confirm an A record, no usable printer AAAA record, reservation confirmation and actual DHCP renewal onto the assigned address.
6. Verify same-subnet isolation on wireless clients, wired peers and between APs. Router nftables cannot see frames switched entirely outside it, so neither its IPv4 nor IPv6 rules cover that traffic. Document the exact deployed AP/switch settings and test results. If the existing IoT infrastructure cannot enforce peer isolation, state the residual risk and seek a decision; do not silently invent a new VLAN or claim complete isolation.
7. Verify native Anycubic Slicer Next access for this exact firmware/Rinkhals installation only as a separate optional capability investigation. Candidate TCP 9883/18910 is not an assumed complete list. Inspect listeners and a sanitized manual-LAN session; test `/info`/pairing, upload, status, controls and a deliberate print with WAN blocked. Native optional camera/video and discovery are separate; keep unneeded services closed. The stateful CLI Rinkhals profile intentionally exposes no native toggle; evidence must precede a reviewed profile/API extension with tests. Do not expose internal localhost MQTT 2883, open arbitrary ranges, or grant cloud access.
8. Prefer reserved IP/local DNS across VLANs. Test Mainsail HTTP/WebSockets and Orca/Moonraker upload/print. Enable TCP 8080 camera only if desired and its service is enabled. Enable SSH TCP 22 only if needed; restrict it to designated administration_clients. If manual Anycubic connection is insufficient, investigate discovery separately from data access and keep broad multicast forwarding disabled.
9. Use `synaptex-cli router devices` / `GET /api/v1/router/devices` to inspect reservation confirmation, reserved/observed address, DNS export/name, policy, firewall drift, capabilities and connectivity state. The status deliberately reports connectivity as unknown without fresh evidence; do not relabel a DB reservation as online. Check the actual resolver and connectivity independently.
10. Run and record the matrix below. Report the reservation/FQDN, exact firewall/DNS/AP changes, native port evidence, commands/tests run, unperformed checks, and rollback procedure. Leave internet blocked, including online Anycubic OTA and Rinkhals downloads. Provide the verified model-specific USB update procedure.

Required live acceptance matrix:

| Scenario | Required outcome |
|---|---|
| Trusted LAN → printer TCP 80/7125 | Allowed; HTTP and WebSockets, upload and deliberate print work |
| Camera/SSH/native capability disabled | Their destination ports denied |
| Enabled SSH from printing-only source | Denied unless independently in administration_clients |
| Untrusted/WAN → printer | Denied; no WAN forwards/UPnP |
| Printer → trusted/other IoT/router management/WAN/public DNS/NTP | Denied, including pre-existing outbound sessions |
| Printer → router DHCP/DNS/NTP | Allowed only for those services |
| Printer IPv6, including newly generated addresses | Denied both ways; cannot bypass via SLAAC/link-local or peers |
| Permitted TCP session replies / related errors | Work without granting general established outbound access |
| Printer readdressing (same MAC) | Does not evade policy; managed address remains authoritative |
| Kea hook reconnect/router restart | Named reservation restored; address stays stable |
| DNS resolver reload/router restart | FQDN still resolves to reservation; no stale historical IP/AAAA |
| Firewall reload/NixOS switch/failed daemon startup | Isolation persists with no unfiltered interval |
| Same-subnet wireless/wired/cross-AP peer traffic | Isolation verified, or exact unavoidable bypass documented and escalated |
| Native Anycubic LAN workflow | Verified core ports only; pairing/upload/status/print works with internet denied |

Do not silently relax the policy to make a test pass. Follow the owner's agreement: explain a failed approach/test and ask before implementing a different approach. This handoff authorizes deployment preparation; follow the deployment repository and owner's existing rules for actually applying it.
