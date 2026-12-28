# Quickstart and validation

1. Read `docs/managed-printers.md`; use `deployment-prompt.md` for the separate network repository. Do not activate the placeholder example.
2. In this worktree run `nix develop --command cargo test -p synaptex-router` and `nix develop --command cargo check -p synaptex-core -p synaptex-cli -p synaptex-router`.
3. Build the hook with `nix build .#kea-hook --no-link`; deploy the hook and daemon together so reservation-get/hostname support matches.
4. Configure the existing NixOS module's `printerConfig`, Kea and nftables integration using actual deployment inputs. Use `examples/printer-network.json` with an empty `printers` list; verify pools/exclusions/interface/domain before enabling allocation. Preserve firewall isolation during boot/reloads before enabling the printer. Resolve DNS using the existing provider. Deploy router/hook, core and CLI support together.
5. Register statefully with `synaptex-cli device register --mac 70:68:71:9b:56:e0 --name kobra-s1 --kind 3d-printer --profile rinkhals --printing-client 10.40.33.0/24`. Omit `--managed-ip` to allocate a free managed address. No per-printer deployment edit is required. Camera/SSH default off; see `docs/managed-printers.md` for explicit flags and update semantics.
6. `synaptex-cli router devices` shows the profile, reserved address and application states. Then complete the live acceptance matrix in the deployment prompt. A CLI error means registration is incomplete even if its desired identity/address has already been saved; fix the dependency and retry without choosing a different IP.
