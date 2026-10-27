# Tasks: Managed 3D printers

Prerequisites: spec.md, plan.md, research.md, data-model.md.

## Setup

- [x] T001 Inspect existing router/device/DHCP/firewall/status abstractions and bootstrap `.specify`, constitution, and project `AGENTS.md`.
- [x] T002 Specify requirements and research native ports, IPv6, DNS/AP limits, and update grants in `specs/001-managed-3d-printers/`.

## US1 — Isolated identity and reservation

- [x] T003 Append printer type in `crates/synaptex-router/src/db.rs`; make pool claiming collision-safe and support external exclusions.
- [x] T004 Add validated config and idempotent printer registration in `crates/synaptex-router/src/printer.rs`.
- [x] T005 Implement atomic printer IPv4 firewall and IPv6 ingress/egress denial in `printer.rs`.
- [x] T006 Export identity-derived DNS hosts and pass hostnames through `dhcp.rs` and `src/kea-hook/src/synaptex_hook.cc`; resync on reconnect in `main.rs`.

## US2 — Capability access

- [x] T007 Implement separate printing/admin sources and explicit Moonraker, camera, native Anycubic, and SSH port sets in `printer.rs`.
- [x] T008 Wire config/startup and NixOS permissions/executable/dependencies in `main.rs` and `flake/nixosModules/synaptex-router.nix`; add `examples/kobra-s1.json`.

## US3 — Status and deployment handoff

- [x] T009 Add inventory/status RPC in `router.proto` and `rpc/mod.rs`; reject unconfigured printer registration.
- [x] T010 Surface inventory through existing REST router view and CLI in `synaptex-core` and `synaptex-cli`.
- [x] T011 Document effective policy, same-subnet limitations, USB updates, native verification, and a concrete separate deployment prompt in `docs/managed-printers.md` and `deployment-prompt.md`.

## Validation

- [x] T012 Add meaningful policy/identity/allocation/serialization tests alongside router modules; run focused tests and affected-crate builds through Nix.
- [x] T013 Validate Nix syntax/config integration and review requirement-to-code coverage; record exact limits and live acceptance checklist.
- [ ] T014 Deployment owner: verify actual AP isolation, DNS/reservation application, native firmware ports, full IPv4/IPv6 matrix, reload persistence, and printing. This external task is intentionally not executed here.

Dependencies: T003 before T004; T004/T007 before T005/T006; T005/T006 before T008; T004/T008 before T009/T010; T011/T012/T013 before deployment T014. No delegated agents requested; execute sequentially.
