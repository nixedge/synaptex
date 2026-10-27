# Feature Specification: Managed 3D printers

Feature Branch: `001-managed-3d-printers` | Created: 2026-10-27 | Status: Specified

## User scenarios and testing

### US1 — Register an isolated printer (P1)

The owner registers `kobra-s1`, MAC `70:68:71:9b:56:e0`, type `3d-printer`, Anycubic 2.7.2.7 with Rinkhals. Its observed address `10.40.33.197` is informational; an available address must be reserved on the existing IoT network and registered in the router's existing local DNS domain.

Independent test: register twice and restart; identity and reservation remain stable and other managed devices retain their records.

Acceptance:
1. Given existing reservations, when the printer is registered, then allocation excludes occupied/reserved and dynamic-pool addresses.
2. Given the registered MAC, when DHCP renews, then the printer receives its reserved IoT address and local DNS resolves its name there.
3. Given no enabled capabilities, when the printer sends traffic, then new internet, trusted-network, peer-IoT, and router-management connections are denied in both address families.
4. Given permitted client traffic, when the printer responds, then established/related return traffic succeeds.
5. Given the default deny, when DHCP or router DNS/NTP is requested, then only those infrastructure services are reachable.

### US2 — Print locally with explicit capabilities (P1)

The owner permits the designated LAN (`10.40.33.0/24`) to access printing services. Administration has a separate source list and capability, even where the same LAN is designated.

Independent test: enable one capability at a time; only its documented ports become accessible.

Acceptance:
1. Moonraker/Mainsail permits TCP 80 and 7125 only from printing clients.
2. Optional camera permits TCP 8080 only when enabled.
3. SSH permits TCP 22 only when enabled and from administration clients.
4. Native Anycubic LAN access is an independent capability; research verifies firmware-specific service requirements, including candidate TCP 9883/18910. Unverified optional discovery/video services remain closed.
5. Direct IP/local DNS works across subnets; no broad multicast forwarding, UPnP mappings, or WAN forwarding is created.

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

## Key entities

Managed printer identity; IoT network context (subnet, interface/relay, DHCP pool, router services, local DNS domain); capabilities; designated client sets; reservation; applied-state/connectivity evidence.

## Edge cases

Pool exhaustion; conflicting static reservations; simultaneous registrations; stale observed IP on trusted LAN; spoofed/changed printer IP; unknown IPv6 address; DHCP unavailable; firewall reload/reboot; retained existing conntrack sessions; AP-local traffic; DNS update failure; malformed input; duplicate name/MAC; disabled camera or SSH; native discovery crossing VLAN boundaries.

## Success criteria

- SC-001: Idempotent registration and restart retain one identity/address; unrelated device records remain readable.
- SC-002: Allowed/denied service matrix passes for both address families (or IPv6 is demonstrably disabled), including unsolicited inbound and printer-initiated outbound traffic.
- SC-003: A printer can upload/print via Orca/Moonraker, load Mainsail, and use native Anycubic LAN mode without internet.
- SC-004: Reservation and local DNS agree with inventory; errors are visible and connectivity claims have evidence.
- SC-005: The deployment record states whether AP/client isolation was verified and what same-subnet traffic bypasses router filtering.

## Clarifications and dependencies

- User designated all LAN `10.40.33.0/24` in response to the printing/admin source question. Keep the two capability/source settings independent.
- The current checkout supplies a managed network default `10.40.8`, but no deployed network/AP/DNS definitions. Actual IoT context must be verified before live allocation/deployment.
- No automatic expiry implementation exists in this checkout; use USB updates unless deployed configuration reveals one.
- Live device/network access is not assumed. Record unperformed acceptance checks accurately.
