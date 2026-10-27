# Synaptex

Use the installed `speckit` skill for feature specification, plan, and tasks before implementation. Reuse `.specify` and `specs/`; follow `.specify/memory/constitution.md`.

- Work in a sibling worktree; preserve `master` and local state.
- Develop through `nix develop --command ...`. Rust workspace; router integration is in `crates/synaptex-router`, its protobuf contract in `crates/synaptex-router-proto`, and NixOS service configuration in `flake/nixosModules`.
- Preserve postcard enum discriminants and existing database records. Keep network identity, reservations, and policy associated.
- Validate affected crates and security boundaries. Distinguish configured policy from observed connectivity and enforced policy.
- Never claim live deployment or same-subnet isolation without checking the deployed router/AP configuration.

## Active Technologies
- Rust 2021 + Tokio, tonic/prost, serde, sled/postcard, nftables (001-managed-3d-printers)
- sled/postcard (001-managed-3d-printers)

## Recent Changes
- 001-managed-3d-printers: Added Rust 2021 + Tokio, tonic/prost, serde, sled/postcard, nftables
