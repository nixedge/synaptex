# Implementation validation

Date: 2026-10-27. Worktree: `001-managed-3d-printers`. No push or live deployment performed.

## Passed

- `nix develop --command cargo test -p synaptex-router`: 9 tests. Coverage includes byte-compatible existing postcard records, concurrent allocator claims/exhaustion, stable registration after reopening, external reservation conflicts, disabled default capabilities/native verification gate, configuration injection/duplicate checks, narrow port/source policy generation, both IPv6 MAC directions, actual named-reservation command-channel round trip, assigned-versus-historical address reporting, and printer identity/reservation protection against generic RPCs.
- `nix develop --command cargo check -p synaptex-core -p synaptex-cli -p synaptex-router`.
- `nix build .#kea-hook --no-link`: compiled C++ hook against locked Kea 3.0.3.
- `nix-instantiate --parse flake/nixosModules/synaptex-router.nix`.
- NixOS module evaluated with `printerConfig`, Kea socket/subnet/relay and nftables enabled: NET_ADMIN/NET_RAW, AF_NETLINK, nft in service PATH, printer-config command argument, and no failed router assertions. A test expression originally tried to inspect all lazy NixOS assertion messages, triggering an upstream filesystem assertion-message error; the corrected expression first filters failed assertions and passes. No service implementation change was needed.
- `git diff --check`.

Rust emits the existing unused `RouterDb::release_ip` warning. No full-workspace formatting/clippy pass is claimed. The new printer module was formatted with the project's Nix-provided rustfmt.

## Requirement coverage and external boundaries

| Requirements | Implementation / evidence |
|---|---|
| FR-001, FR-005 | Appended Printer3d type and Isolated policy; independently configured Moonraker/camera/native/SSH and printing/admin sources; default/gating tests |
| FR-002 | Stable MAC→UUID, allocator CAS claims/backfill/external exclusions, named Kea reservations, identity-derived DNS hosts export, immutable generic printer RPCs |
| FR-003, FR-004, FR-006 | Real atomic nft backend; source MAC and reserved IP denial, narrow router services, allowed original reply tuples; IPv6 blocked by netdev ingress/egress MAC |
| FR-007 | Upstream research recorded; candidate native pair supported behind explicit verification gate; exact S1 native workflow remains for deployment owner to verify |
| FR-008 | AP/switch isolation is not implemented or proven here; explicit cross-AP/wired/wireless tests and routing/MAC preconditions in handoff |
| FR-009, FR-010 | No WAN/UPnP/multicast additions or internet grants; USB update instructions |
| FR-011 | Additive authoritative inventory RPC, existing REST/CLI view; actual Kea confirmation, live nft table comparison, DNS export comparison, connectivity explicitly unknown |
| FR-012 | Validated config, dependency/verification gates and owned-table atomic replacement; deployment owns persistent boot/reload guard integration |

## Not performed here

No nftables transaction was loaded into a kernel, no packet-level namespace/VM test was run, and no router/AP/printer was accessed. Thus generated rules and their kernel/interface compatibility still require the live deployment checks. No real address was allocated, reservation installed, DNS answer registered, native port list verified, DHCP lease renewed, print started or AP isolation confirmed. The example's allocation verification flag remains false and its domain/interface are placeholders. T014 is the explicit external deployment task requested by the owner.

See `deployment-prompt.md` for the actionable integration work and complete IPv4/IPv6, state, reload and printing acceptance matrix. Keep the printer disconnected until those controls are installed. A file export, enum or passing unit test must not be presented as live enforcement.
