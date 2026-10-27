# Quickstart and validation

1. Read `docs/managed-printers.md`; use `deployment-prompt.md` for the separate network repository. Do not activate the placeholder example.
2. In this worktree run `nix develop --command cargo test -p synaptex-router` and `nix develop --command cargo check -p synaptex-core -p synaptex-cli -p synaptex-router`.
3. Build the hook with `nix build .#kea-hook --no-link`; deploy the hook and daemon together so reservation-get/hostname support matches.
4. Configure the existing NixOS module's `printerConfig`, Kea and nftables integration using actual deployment inputs. Preserve firewall isolation during boot/reloads before enabling the printer. Resolve DNS using the existing provider.
5. After deployment, `synaptex-cli router devices` shows the reserved address and application states. Then complete the live acceptance matrix in the deployment prompt.
