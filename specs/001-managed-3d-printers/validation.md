# Implementation validation

## File-free router context correction — 2026-12-28

Implemented locally; no push or live deployment performed. `printerConfig`, its daemon option/environment variable, allocation-verification flag and deployment JSON examples are removed. CLI registration remains unchanged. Existing state-owned permissions/addresses are retained; original printer DB records missing permissions migrate with no client grants and can be updated through the CLI. Shared network context and pool exclusions use normal router options.

Passed:

- `nix develop --command cargo test -p synaptex-router -p synaptex-core -p synaptex-cli`: 24 tests (21 router, 1 core, 2 CLI). Additional coverage verifies generic startup without policy context/files, shared daemon argument/dependency validation, rejection of a new printer without allocating/saving when context is missing, DB-only policy restoration, no nft transaction for empty printer state, restrictive migration preserving UUID/address, and allocator exclusions/gateway protection shared by Alexa/Bond/Tuya/printers.
- `nix develop --command cargo check -p synaptex-router -p synaptex-core -p synaptex-cli`.
- `nix eval --impure --json --file tests/router-network.nix`: NixOS reuses the configured interface address and `networking.domain`, emits shared context/exclusion arguments, rejects ambiguous/missing context, allows explicit address overrides, and supplies nftables/NET_ADMIN/AF_NETLINK only with managed policy context. The generic service retains its prior privilege set and no printer-file option exists.
- `git diff --check`. Printer source formatted with Nix-provided rustfmt. No whole-workspace formatting/clippy result is claimed.

The existing unused `RouterDb::release_ip` warning remains. No kernel packet tests, real reservation/allocation, deployed DNS/firewall/AP changes or printing were performed. T014 and the live acceptance matrix remain pending. External DHCP pool overlap still requires deployment inspection; the daemon applies declared shared exclusions but does not discover that inventory automatically.

## Stateful CLI extension — historical verification, 2026-12-28

Implemented locally; no push or live deployment performed. No real DHCP reservation or managed address was created by this work.

Passed:

- `nix develop --command cargo test -p synaptex-router -p synaptex-core -p synaptex-cli`: 19 tests (16 router, 1 core, 2 CLI). New coverage includes actual CLI parsing, REST payload validation/forwarding, persistent Rinkhals profile, idempotent registration, a second printer retaining the first printer's policy, concurrent RPC registrations, generic-to-printer promotion, downgrade protection, explicit IP conflicts and pool exhaustion, disk reopen after successful/pending registration, legacy declaration import/conflicts, and injected firewall/DNS-export/DHCP failures. Tests use a fake policy executor and the real Kea Unix command-channel client; they assert policy and hosts export precede reservation publication.
- `nix develop --command cargo check -p synaptex-router -p synaptex-core -p synaptex-cli`.
- NixOS module evaluation with `examples/printer-network.json`, Kea socket/subnet/relay and nftables enabled: service command includes the printer configuration path; capability set contains NET_RAW/NET_ADMIN and address families include AF_NETLINK.
- `git diff --check`. The printer module was formatted with Nix-provided rustfmt; no whole-workspace formatting/clippy result is claimed.

The existing unused `RouterDb::release_ip` warning remains. The C++ Kea hook is unchanged by this extension; the original hook build result below was not rerun. FR-013–FR-017 are covered by the additive typed registration payload, JSON desired-settings tree, serialized reconciliation and lifecycle tests. Shared network configuration can contain no printer entries; each CLI registration persists its own settings. Legacy entries are imported and cannot overwrite conflicting state. Omitting optional flags during a repeated registration disables those capabilities, so updates specify the complete desired permissions.

No kernel nftables or packet-level integration test, live router/printer access, deployed DHCP renewal, resolver application, firewall lifecycle guard, AP isolation or actual print was tested. The live acceptance matrix/T014 remains pending. In particular an already-live generic reservation remains live if promotion fails before installing isolation; it is not a newly published reservation. Keep the documented deployment guard/disconnection procedure while introducing printer protection. No successful status is returned for failed registration.

## Original implementation — historical verification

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
