# Implementation Plan: Managed 3D printers

Branch: `001-managed-3d-printers` | Date: 2026-10-27 | Spec: [spec.md](spec.md)

Planning status (2026-12-28): implement stateful registration as the extension below. The original design sections describe the reusable policy backend and deployment boundary.

## Stateful CLI registration extension (2026-12-28)

Extend `device register` with `--profile rinkhals`, repeated `--printing-client`/`--administration-client`, and opt-in `--camera`/`--ssh`. Forward a typed optional printer payload through the existing REST and RegisterDevice RPC. Generic callers omit it. Selecting printer kind without a profile creates no implicit grants; the CLI requires the explicit supported profile. Validate at the authoritative router as well as the client/API boundary. No native capability toggle is added without firmware evidence.

Persist printer desired settings (including profile, permissions and any requested address) in an additive JSON sled tree. Keep the existing postcard enums and records unchanged. Runtime reads these settings at startup and merges legacy configuration entries only when identical; conflicting declarations fail before changing policy. Allow an empty deployment `printers` list so the JSON provides shared network context alone. A declaration migrated into state remains protected if omitted later. Printer metadata/policy intent must be flushed before applying rules; persist the stable device ID before allocating to make retry/restart retain ownership. Preserve an existing generic identity/address on promotion. Reject address changes for existing assignments.

Serialize RPC registration, reservation mutation and discovery writes with a shared router mutation mutex; serialize printer desired-state reconciliation, whole-table nft replacement, exports and DHCP publication with a runtime mutex. Rebuild policy for every printer on each change. Exclude printers from generic DHCP resync; reconcile their full rules before pushing their named reservations on hook reconnect. On failure keep desired state pending, retain prior atomic rules, report an error and never publish a new printer reservation before enforcement. Restart/reconnect/retry recovers pending state. Existing live reservations cannot be retroactively withdrawn as an atomic part of nft/DB transactions; deployment must keep the documented boot/reload deny guard.

Retain actual Kea confirmation, DNS-export versus resolver status, and firewall comparison; show the persisted profile in inventory. Test filesystem restart, legacy import conflicts, idempotent/concurrent allocation, promotion/downgrade, explicit conflicts, validation, whole-printer rules and injected nft/DHCP/export failure sequencing. Use a test policy executor with recorded calls rather than mutating the host firewall. Run affected Rust tests/checks through Nix; evaluate/parse the service module and build the unchanged hook as appropriate. No deployed network changes.

Constitution recheck: PASS — router retains policy ownership; contracts/storage are additive; operations fail before reservation publication; deployment acceptance remains explicit.

## Summary

Add a declarative managed-printer configuration to the existing Rust router daemon. Reuse its UUID/MAC inventory, managed IPv4 allocator, Kea hook, gRPC service, REST router view, and CLI. Append a printer variant to DeviceKind without changing RouterDevice's postcard layout. Printer metadata carries its name, firmware, and independent capabilities. Allocate from the existing IoT managed pool, excluding deployment-declared static/dynamic allocations. Keep the historical observed IP out of enforced address selection.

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
After design: PASS — isolated appended enum payload, independent config, atomic nft transaction, restricted capabilities and conservative IPv6, explicit external DNS/AP deployment boundary. No exceptions.

## Source structure

- `crates/synaptex-router/src/printer.rs`: config validation, identity/allocator integration, policy generation/application, DNS export, status.
- `crates/synaptex-router/src/{db,dhcp,main}.rs`: stable device type, safe pool claims, named reservations, startup/reconnect integration.
- `crates/synaptex-router/src/rpc/mod.rs`, `crates/synaptex-router-proto/proto/router.proto`: additive managed inventory/status and registration handling.
- `src/kea-hook/src/synaptex_hook.cc`: forward reservation hostname into Kea Host.
- `crates/synaptex-core/src/{router_client,rest/handlers/router}.rs`, `crates/synaptex-cli/src/commands/router.rs`: existing status surfaces.
- `flake/nixosModules/synaptex-router.nix`: optional printer config path, nft executable, NET_ADMIN when enabled, dependency ordering.
- `examples/kobra-s1.json`, `docs/managed-printers.md`, `specs/001-managed-3d-printers/deployment-prompt.md`: device configuration and deployment instructions.

## Verification

Run focused Rust tests covering malformed configs/injection, default capability ports, pool exclusions/collisions, restart/idempotency, postcard compatibility, connection-state restrictions, IPv6/MAC rules, and DNS/reservation identity. Build affected Rust crates through Nix and validate Nix module syntax/evaluation. Live network/printing/DNS/AP acceptance is explicitly owned by the deployment handoff; do not label these passed here. If a test/build fails, report it and seek guidance before changing implementation approach.
