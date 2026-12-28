# Tasks: Managed 3D printers

Prerequisites: spec.md, plan.md, research.md, data-model.md.

Revision status (2026-12-28): T001–T014 cover the original implementation. Execute the stateful extension sequentially after reviewing the revised spec/plan/data model.

## Stateful registration extension

Follow-up correction:

- [x] T020 Remove printer-file startup/deployment options; add typed shared router interface/address/domain options and NixOS defaults.
- [x] T021 Initialize shared allocator exclusions for every device; restore printer settings directly from DB and migrate legacy records without granting missing permissions.
- [x] T022 Validate file-free CLI/startup, generic compatibility, shared exclusions, restrictive migration and existing lifecycle tests through Nix; evaluate NixOS service defaults and permissions.
- [x] T023 Replace obsolete JSON examples/handoff instructions, reconcile feature artifacts and record checks/remaining live acceptance work.

- [x] T015 Add additive typed printer registration/inventory contract; thread CLI profile/source/capability flags through core REST while preserving generic callers.
- [x] T016 Add durable desired printer settings and stable pending identities, collision/address validation and legacy configuration import; allow shared-context-only configuration.
- [x] T017 Implement serialized whole-printer reconciliation with policy-before-DHCP publication, restart/reconnect recovery, generic downgrade guards and discovery coordination.
- [x] T018 Add meaningful lifecycle, policy, compatibility, CLI/API validation and failure-order tests; run affected checks through Nix.
- [x] T019 Update quickstart, examples, deployment handoff and status documentation; record actual checks and remaining live acceptance work.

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
- [x] T008 Wire original config/startup and NixOS permissions/executable/dependencies in `main.rs` and `flake/nixosModules/synaptex-router.nix`; the original JSON example was retired by T020–T023.

## US3 — Status and deployment handoff

- [x] T009 Add inventory/status RPC in `router.proto` and `rpc/mod.rs`; reject unconfigured printer registration.
- [x] T010 Surface inventory through existing REST router view and CLI in `synaptex-core` and `synaptex-cli`.
- [x] T011 Document effective policy, same-subnet limitations, USB updates, native verification, and a concrete separate deployment prompt in `docs/managed-printers.md` and `deployment-prompt.md`.

## Validation

- [x] T012 Add meaningful policy/identity/allocation/serialization tests alongside router modules; run focused tests and affected-crate builds through Nix.
- [x] T013 Validate Nix syntax/config integration and review requirement-to-code coverage; record exact limits and live acceptance checklist.
- [ ] T014 Deployment owner: verify actual AP isolation, DNS/reservation application, native firmware ports, full IPv4/IPv6 matrix, reload persistence, and printing. This external task is intentionally not executed here.

Dependencies: T003 before T004; T004/T007 before T005/T006; T005/T006 before T008; T004/T008 before T009/T010; T011/T012/T013 before deployment T014. No delegated agents requested; execute sequentially.
