# Feature Specification: Managed 3D printers

Feature Branch: `001-managed-3d-printers` | Created: 2026-10-27 | Status: Specified

Revision: 2026-12-28 — stateful CLI registration and a Rinkhals printing profile implemented locally. This revision supersedes the original configuration-only registration design; see the updated plan/data-model extension and validation record. Live deployment remains pending.

Further clarification implemented (2026-12-28): no `printerConfig` file, deployment printer list, or printer-only allocation verification flag is required. Printers use the existing managed allocator/state. Shared router options supply enforcement context; pool exclusions apply equally to all managed device types. Stored identities, allocations and permissions from the earlier local commits are preserved.

## User scenarios and testing

### US1 — Register an isolated printer (P1)

The owner registers `kobra-s1`, MAC `70:68:71:9b:56:e0`, type `3d-printer`, Anycubic 2.7.2.7 with Rinkhals, through the existing device CLI workflow. Registration persists identity, firmware profile, capabilities and client permissions in Synaptex state. Deployment provides shared network context; registering each printer does not require editing a deployment JSON file or redeploying. Its historical observed address `10.40.33.197` is informational; an available address must be reserved on the existing IoT network and registered in the router's existing local DNS domain.

Independent test: register twice and restart; identity and reservation remain stable and other managed devices retain their records.

Acceptance:
1. Given existing reservations, when the printer is registered, then allocation excludes occupied/reserved and dynamic-pool addresses.
2. Given the registered MAC, when DHCP renews, then the printer receives its reserved IoT address and local DNS resolves its name there.
3. Given no enabled capabilities, when the printer sends traffic, then new internet, trusted-network, peer-IoT, and router-management connections are denied in both address families.
4. Given permitted client traffic, when the printer responds, then established/related return traffic succeeds.
5. Given the default deny, when DHCP or router DNS/NTP is requested, then only those infrastructure services are reachable.
6. Given deployed printer support and verified network context, when the owner registers a Rinkhals printer through the CLI without specifying an address, then Synaptex claims an unused managed IoT address, persists the printer profile and applies its policy before publishing the reservation. No per-printer deployment change is required.
7. Given concurrent registrations or a retry after partial failure, when allocation occurs, then one address has one owner; retries retain the same identity/address and report pending/error state honestly.
8. Given an existing generic registration for this MAC, when it becomes a printer, then its identity and assigned address are retained and printer isolation is required before reporting success. Generic registration cannot subsequently remove printer protection.

### US2 — Print locally with explicit capabilities (P1)

The owner permits the designated LAN (`10.40.33.0/24`) to access printing services. Administration has a separate source list and capability, even where the same LAN is designated.

Independent test: enable one capability at a time; only its documented ports become accessible.

Acceptance:
1. Moonraker/Mainsail permits TCP 80 and 7125 only from printing clients.
2. Optional camera permits TCP 8080 only when enabled.
3. SSH permits TCP 22 only when enabled and from administration clients.
4. Native Anycubic LAN access is an independent capability; research verifies firmware-specific service requirements, including candidate TCP 9883/18910. Unverified optional discovery/video services remain closed.
5. Direct IP/local DNS works across subnets; no broad multicast forwarding, UPnP mappings, or WAN forwarding is created.
6. The explicit `rinkhals` profile selects web/Moonraker printing on TCP 80/7125 from the designated printing clients. Camera, SSH, native Anycubic, discovery and alternate web services remain disabled unless independently requested and supported. Merely choosing the generic printer type grants no optional service access.

### US3 — Inspect and maintain the device (P2)

The existing router status surfaces identity, reservation/assigned address, connectivity evidence, capabilities, and effective policy without treating an informational observation as current connectivity.

Independent test: compare status before successful application, after application, after a dependency failure, and after restart.

Acceptance:
1. Errors applying DHCP/DNS/firewall state appear as pending/error, not enforced or online.
2. Router/AP same-subnet filtering limitations and actual isolation evidence are documented.
3. If an existing automatically expiring internet grant facility exists, deliberate updates can use it; otherwise internet stays blocked and USB updating is documented.

## Functional requirements

- FR-001: Reusable type `3d-printer`; separate isolation, Moonraker/web, camera, native Anycubic, and SSH capabilities. Non-printers retain their existing behavior and data.
- FR-002: Stable name/MAC/identity owns allocation, DHCP reservation, DNS name, policy, and inventory. Registration is idempotent and collision-safe.
- FR-003: Printer-initiated forwarding and input default to deny, independent of destination network or address family. Established/related replies to permitted flows work.
- FR-004: Only DHCP, router-provided DNS (TCP/UDP 53), and NTP (UDP 123) are infrastructure exceptions. Router management remains denied.
- FR-005: Permit designated printing/admin sources and enabled destination ports only. Optional features default disabled.
- FR-006: New IPv6 addresses and address changes cannot bypass isolation. IPv6 may be disabled for printers if no safe address binding exists; do not publish unusable AAAA records.
- FR-007: Verify Anycubic S1 2.7.2.7 LAN protocol requirements from upstream implementation/docs and, where available, actual device evidence. Separate optional native video/discovery.
- FR-008: Check deployed AP/switch isolation; explicitly document traffic that never crosses the router. Do not promise router enforcement of such traffic.
- FR-009: No new broad discovery relays, WAN forwards, or UPnP mappings.
- FR-010: Reuse a genuinely expiring update grant mechanism only if present; an enum named FirmwareUpdate alone is insufficient. Otherwise document offline USB updates.
- FR-011: Existing router status conventions expose assigned versus observed address, reservation state, connectivity evidence, and effective capabilities/policy.
- FR-012: Validate security-sensitive configuration and apply firewall updates atomically. Missing dependencies or invalid configuration must not silently grant access.
- FR-013: Extend the existing stateful CLI/API registration flow to create a first-class printer with an explicit firmware/service profile. Persist per-printer capabilities and independent printing/admin source permissions, restoring policy and reservations after restart without requiring a per-printer deployment declaration. Shared network context and verified address exclusions remain deployment responsibilities.
- FR-014: Omitted managed IP requests automatic allocation from the configured managed range. Exclude existing Synaptex allocations and deployment-verified external reservations/dynamic pools. Repeated registration preserves an existing assignment; a conflicting explicit address fails without altering the other device.
- FR-015: The `rinkhals` profile enables TCP 80/7125 for printing; optional camera TCP 8080 and administration SSH TCP 22 require independent explicit enablement. Profile selection does not install or enable printer-side apps. Extra Rinkhals services, including compatibility API TCP 71 and alternate frontends TCP 4408/4409, remain closed in this profile.
- FR-016: Failed firewall application must not publish a newly usable printer reservation or return successful enforced status. Persisted pending operations must recover safely after restart. DHCP/DNS failures must remain visible without removing isolation. Concurrent changes must not lose another printer's rules.
- FR-017: Existing Alexa/Tuya/Bond registration and stored records retain their behavior. A previously protected printer cannot be downgraded through generic registration or direct reservation APIs. Existing printer identities retain their UUID/address when adopting state ownership; missing permissions receive no inferred grants.
- FR-018: Register and restore printers without any printer configuration file or deployment-side device declaration. Use the existing managed subnet/range and database; generic registration and discovery respect the same shared exclusions. Shared interface/router-address/domain options provide only network context, never printer identities or capabilities. Reuse NixOS domain and an unambiguous configured interface address instead of requiring duplicate values. Missing enforcement context must reject printer registration before saving/allocating/publishing it, while an unchanged generic-only deployment continues to work. Persisted printers must never silently start without protection.
- FR-019: Existing state-owned printers retain their settings without a file. Older printer DB records lacking source permissions migrate with no client grants, retaining UUID/address and isolation; the CLI can then supply explicit permissions. No permission may be guessed from missing data.

## Key entities

Managed printer identity; IoT network context (subnet, interface/relay, DHCP pool, router services, local DNS domain); capabilities; designated client sets; reservation; applied-state/connectivity evidence.

## Edge cases

Pool exhaustion; conflicting static reservations; simultaneous registrations; stale observed IP on trusted LAN; spoofed/changed printer IP; unknown IPv6 address; DHCP unavailable; firewall reload/reboot; retained existing conntrack sessions; AP-local traffic; DNS update failure; malformed input; duplicate name/MAC; disabled camera or SSH; native discovery crossing VLAN boundaries.

Additional CLI cases: retry after allocation but before policy/reservation completion; concurrent printer policy changes; promotion of an already registered generic device; legacy records missing client permissions; unsupported firmware profile; missing shared network context; existing protection during a failed update.

## Success criteria

- SC-001: Idempotent registration and restart retain one identity/address; unrelated device records remain readable.
- SC-002: Allowed/denied service matrix passes for both address families (or IPv6 is demonstrably disabled), including unsolicited inbound and printer-initiated outbound traffic.
- SC-003: A printer can upload/print via Orca/Moonraker, load Mainsail, and use native Anycubic LAN mode without internet.
- SC-004: Reservation and local DNS agree with inventory; errors are visible and connectivity claims have evidence.
- SC-005: The deployment record states whether AP/client isolation was verified and what same-subnet traffic bypasses router filtering.
- SC-006: Once shared printer support is deployed, one CLI registration creates a persistent Rinkhals printer and an unused managed address without a host configuration edit. Repeating the operation and restarting retain that identity, address and service policy.

## Clarifications and dependencies

- User designated all LAN `10.40.33.0/24` in response to the printing/admin source question. Keep the two capability/source settings independent.
- The current checkout supplies a managed network default `10.40.8`, but no deployed network/AP/DNS definitions. Actual IoT context must be verified before live allocation/deployment.
- No automatic expiry implementation exists in this checkout; use USB updates unless deployed configuration reveals one.
- Live device/network access is not assumed. Record unperformed acceptance checks accurately.
- Owner clarification (2026-12-28): use the established stateful managed-device registration model, as with Alexa/Tuya/Bond, and define a printer-specific policy before registering the Kobra. Do not register this device as generic `other` as part of this work.
- CLI: `synaptex-cli device register --mac 70:68:71:9b:56:e0 --name kobra-s1 --kind 3d-printer --profile rinkhals --printing-client 10.40.33.0/24`. Leave `--managed-ip` unset for automatic allocation; `--camera`/`--ssh` opt into those services and SSH requires `--administration-client` sources.
- Profile service reference checked 2026-12-28: [Rinkhals network activity](https://github.com/rinkhals-community/Rinkhals/blob/master/docs/docs/about/network-activity.md). Upstream lists HTTP 80, Moonraker 7125, camera 8080+, SSH 22, compatibility API 71 and alternate frontends 4408/4409. Installed apps/version and actual listening ports still require deployment verification; upstream's list does not establish native Anycubic workflow completeness.
