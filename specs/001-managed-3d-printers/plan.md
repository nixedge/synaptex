# Implementation Plan: Managed 3D printers

Branch: `001-managed-3d-printers` | Updated: 2026-12-28 | Spec: [spec.md](spec.md)

This plan describes the stateful CLI workflow with shared router settings. No printer configuration file is required.

## Shared router context correction (2026-12-28; supersedes JSON configuration)

Remove `printerConfig`, its daemon argument/environment variable, JSON network examples and deployment-side printer import. Keep existing JSON `printer_settings` sled values and unchanged postcard records; per-printer policy remains state owned. Replace the file entry point with a typed runtime snapshot built from shared `managedInterface`, `managedRouterAddress` and `localDomain` router options/daemon arguments. `managedInterface` is explicit because discovery's interface list does not identify the enforcement interface. Default `managedRouterAddress` only from one matching IPv4 address on that configured NixOS interface, and `localDomain` from `networking.domain`. Do not infer a gateway from a relay or subnet suffix.

Use `managedExcludedIPs`/`--managed-excluded-ip` in the existing RouterDb allocator setup for all device types, before discovery or RPC registration starts. Backfill existing assignments, reject overlapping exclusions and reserve the router address if it lies in the managed pool. No per-printer verified-allocation checkbox. Externally managed pools still require deployment inspection; no runtime automatic pool discovery is claimed.

Generic-only startup needs no network context or nft transaction. With shared context but no printers, runtime remains ready for registration without installing empty tables. Printer registration validates full context and dependencies before persisting anything; persisted printers require valid context and restore isolation before DHCP publication. Migrate original Printer3d records lacking desired settings into state with empty printing/admin sources and disabled capabilities, preserving identity/address; never infer lost permissions. Existing settings are not overwritten.

Retain serialized policy-before-DHCP application and restart/reconnect recovery. Validate router CLI parsing, shared pool exclusions with generic device allocation, missing/malformed context, DB-only restart and restrictive legacy migration, plus existing lifecycle tests. Evaluate NixOS defaults, generated service arguments, capabilities and the existing generic service without shared settings. Update operational documentation to show shared options and CLI registration only. Constitution recheck: PASS; no storage/wire changes or live deployment are required.

## Stateful CLI registration extension (2026-12-28)

Extend `device register` with `--profile rinkhals`, repeated `--printing-client`/`--administration-client`, and opt-in `--camera`/`--ssh`. Forward a typed optional printer payload through the existing REST and RegisterDevice RPC. Generic callers omit it. Selecting printer kind without a profile creates no implicit grants; the CLI requires the explicit supported profile. Validate at the authoritative router as well as the client/API boundary. No native capability toggle is added without firmware evidence.

Persist printer desired settings (including profile, permissions and any requested address) in an additive JSON sled tree. Keep the existing postcard enums and records unchanged. Runtime reads settings directly from the DB at startup. Printer metadata/policy intent must be flushed before applying rules; persist the stable device ID before allocating to make retry/restart retain ownership. Preserve an existing generic identity/address on promotion. Reject address changes for existing assignments.

Serialize RPC registration, reservation mutation and discovery writes with a shared router mutation mutex; serialize printer desired-state reconciliation, whole-table nft replacement, exports and DHCP publication with a runtime mutex. Rebuild policy for every printer on each change. Exclude printers from generic DHCP resync; reconcile their full rules before pushing their named reservations on hook reconnect. On failure keep desired state pending, retain prior atomic rules, report an error and never publish a new printer reservation before enforcement. Restart/reconnect/retry recovers pending state. Existing live reservations cannot be retroactively withdrawn as an atomic part of nft/DB transactions; deployment must keep the documented boot/reload deny guard.

Retain actual Kea confirmation, DNS-export versus resolver status, and firewall comparison; show the persisted profile in inventory. Test filesystem restart, restrictive legacy-record migration, idempotent/concurrent allocation, promotion/downgrade, explicit conflicts, validation, whole-printer rules and injected nft/DHCP/export failure sequencing. Use a test policy executor with recorded calls rather than mutating the host firewall. Run affected Rust tests/checks through Nix and the NixOS module integration assertions in `tests/router-network.nix`. The C++ hook is unchanged by the stateful/file-free extensions. No deployed network changes.

Constitution recheck: PASS — router retains policy ownership; contracts/storage are additive; operations fail before reservation publication; deployment acceptance remains explicit.

## Summary

Add a first-class state-owned printer device to the existing Rust router daemon. Reuse its UUID/MAC inventory, managed IPv4 allocator, Kea hook, gRPC service, REST router view, and CLI. Append a printer variant to DeviceKind without changing RouterDevice's postcard layout. Printer metadata carries its name, firmware, and independent capabilities. Allocate from the existing IoT managed pool, excluding shared deployment-declared static/dynamic allocations. Keep the historical observed IP out of enforced address selection.

Printer enforcement uses an owned nftables inet table with input/forward/output restrictions and a netdev ingress/egress table to deny IPv6 by device MAC on the IoT interface. Install the complete ruleset as an atomic batch through stdin; no shell interpolation. Printer-initiated IPv4 traffic is matched by MAC plus reserved source IP so address changes do not remove restrictions. Only replies to the explicit client/port matrix are accepted; old outbound conntrack sessions do not inherit internet access. The deployed topology must expose the original printer MAC at that interface; the handoff requires verifying this and same-subnet AP isolation before attachment.

Export identity-derived DNS hosts records into the runtime directory for the deployment's existing resolver. Do not invent a DNS domain/provider or advertise DNS as applied merely because a file was written. Kea receives the hostname with the reservation and is resynchronized on reconnection. Show configured, exported, and applied states separately using an additive inventory RPC surfaced through the existing router REST/CLI path. Connectivity remains unknown without actual fresh evidence.

The user explicitly assigned deployment changes to a separate agent/person. Provide a concrete prompt for `/home/sam/home/network` covering DNS consumption/reload, DHCP pool exclusions, real interface/MAC visibility, firewall ownership/reloads, AP isolation, NTP/DNS DHCP options, native protocol verification, and acceptance tests. No live deployment in this repository.

## Technical context

**Language/Version**: Rust 2021
**Primary Dependencies**: Tokio, tonic/prost, serde, sled/postcard, nftables
**Storage**: sled/postcard
**Project Type**: Rust router daemon with NixOS deployment module

Rust 2021, Tokio, tonic/prost, serde, sled/postcard; Linux nftables; NixOS flake module and Nix dev shell. No new language or framework. Existing router firewall RPCs are stubs; implement an independent real printer policy backend while leaving unrelated generic behavior outside this feature. Netdev egress requires Linux 5.16+ and nftables support. IPv6 is intentionally unavailable to printers rather than bound to unstable addresses. Scale is a home IoT /24.

## Constitution check

Before design: PASS — stages precede code, network policy stays in router, schema evolution is additive, no deployment facts invented.
After design: PASS — isolated appended enum payload, state-owned policy with shared network context, atomic nft transaction, restricted capabilities and conservative IPv6, explicit external DNS/AP deployment boundary. No exceptions.

## Source structure

- `crates/synaptex-router/src/printer.rs`: network/settings validation, identity/allocator integration, policy generation/application, DNS export, status.
- `crates/synaptex-router/src/{db,dhcp,main}.rs`: stable device type, safe pool claims, named reservations, startup/reconnect integration.
- `crates/synaptex-router/src/rpc/mod.rs`, `crates/synaptex-router-proto/proto/router.proto`: additive managed inventory/status and registration handling.
- `src/kea-hook/src/synaptex_hook.cc`: forward reservation hostname into Kea Host.
- `crates/synaptex-core/src/{router_client,rest/handlers/router}.rs`, `crates/synaptex-cli/src/commands/router.rs`: existing status surfaces.
- `flake/nixosModules/synaptex-router.nix`: shared network options/defaults, nft executable, NET_ADMIN when policy context is configured, dependency ordering.
- `tests/router-network.nix`: NixOS defaults, generic compatibility, ambiguous/missing context and service permission checks.
- `docs/managed-printers.md`, `specs/001-managed-3d-printers/deployment-prompt.md`: CLI registration and deployment instructions.

## Verification

Run focused Rust tests covering malformed configs/injection, default capability ports, pool exclusions/collisions, restart/idempotency, postcard compatibility, connection-state restrictions, IPv6/MAC rules, and DNS/reservation identity. Build affected Rust crates through Nix and validate Nix module syntax/evaluation. Live network/printing/DNS/AP acceptance is explicitly owned by the deployment handoff; do not label these passed here. If a test/build fails, report it and seek guidance before changing implementation approach.
