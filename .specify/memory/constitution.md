# Synaptex Constitution

## Core principles

1. Specify features before implementation: specification, plan, tasks, then code.
2. Preserve the router/controller boundary. The router owns DHCP, network inventory, and network access policy; device plugins belong to the controller.
3. Fail closed for managed isolation. IPv6 must not bypass IPv4 restrictions; optional capabilities and internet access default to disabled. Do not report a logged or desired rule as enforced.
4. Preserve persisted data and wire compatibility. Existing postcard discriminants and records must remain readable. Additive contracts must work for existing callers.
5. Validate integration boundaries: reservation allocation, policy application, DNS integration, restart recovery, and status semantics. Use Nix tooling and Rust for maintained logic.

## Workflow and verification

Follow applicable personal/project agreements. Do not mutate deployed networks merely to test generated configuration. Record live acceptance checks that require unavailable infrastructure. When an approach or test fails, explain it and ask before implementing a different approach.

## Governance

This initial constitution records current project architecture and explicit user requirements. Amend it deliberately with changes to affected plans and tests. User instructions take precedence.

Version: 1.0.0 | Ratified: 2026-10-27 | Last amended: 2026-10-27
