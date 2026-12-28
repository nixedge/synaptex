# Managed 3D printers

Printers use Synaptex's existing managed allocator and persistent device state, like other managed device types. Register their profile and permissions through the CLI. There is no printer configuration file, deployment printer list or allocation-verification flag.

This feature was implemented in the Synaptex checkout. Deployment lives separately in `/home/sam/home/network`; use [the deployment prompt](../specs/001-managed-3d-printers/deployment-prompt.md). No live router settings or printer firmware were changed here.

## Register through the CLI

Deploy updated router/hook, core and CLI support once, and configure the shared network context, DNS integration and persistent boot/reload protection first. Then register the printer using the existing stateful device workflow:

```bash
synaptex-cli device register \
  --mac 70:68:71:9b:56:e0 \
  --name kobra-s1 \
  --kind 3d-printer \
  --profile rinkhals \
  --printing-client 10.40.33.0/24
```

Leave `--managed-ip` unset to allocate an unused managed address. Identity, profile, permissions and allocation persist in the router database. Repeating registration retains the identity/address. A generic record for this MAC is promoted without reallocating it. New reservations are published only after the complete printer policy and hosts export succeed. Registration errors remain errors; retry the same command, or restore the dependency and restart/reconnect, to recover the saved desired state. A failed change does not erase the previous atomic firewall rules.

The `rinkhals` profile enables web/Moonraker TCP 80/7125; it does not install printer apps. Use repeated `--printing-client` CIDRs for printing permissions. Optional `--camera` enables TCP 8080 for printing clients. Optional `--ssh` requires at least one `--administration-client` CIDR and enables TCP 22 only for those sources. Repeat registration with the complete desired permissions to update them: omitted camera/SSH flags disable those options. `--firmware` optionally records the installed version; the profile never guesses it. Native Anycubic, discovery, compatibility API TCP 71 and alternate frontends 4408/4409 are not enabled by this profile.

Existing state-owned printers retain their settings without a file. Original printer DB records that lack persisted client permissions migrate with no client grants and disabled optional capabilities, preserving UUID/address and isolation. Re-register those printers to supply explicit permissions. Removing required shared router settings while printers remain is refused. There is no automatic decommission/delete operation.

## Shared router settings

The existing `managedSubnet`, `managedHostStart`, `managedHostEnd`, Kea socket/subnet/relay and discovery settings remain in use. Policy enforcement also needs the actual L2 interface and local router/DNS context. Configure those once for the managed network using ordinary router options, for example:

```nix
services.synaptex-router.managedInterface = "br-iot"; # use the actual managed interface
```

`managedRouterAddress` defaults to the sole IPv4 address belonging to `managedSubnet` on that interface in `networking.interfaces`. `localDomain` defaults to `networking.domain`. Set either shared option explicitly when those sources are absent or ambiguous (for example, networkd/dynamic addressing); no gateway or domain is guessed. The discovery `interfaces` list does not identify the enforcement interface. Managed policy requires existing Kea integration and `networking.nftables.enable`; the module supplies nftables, NET_ADMIN and AF_NETLINK permissions. A generic-only deployment needs none of this policy context and installs no printer rules.

`managedExcludedIPs` applies to every managed device type, not just printers. Populate it with individual managed-range addresses used by external reservations or overlapping dynamic pools. Existing DB assignments are backfilled before allocating, and exclusions cannot take an assigned address. A configured router address inside the pool is also excluded automatically. Exclusions persist conservatively; removing an address from this option does not automatically free its previously reserved allocator entry. Verify the external pool inventory when deploying; Synaptex does not discover Kea pool overlaps automatically.

Direct daemon equivalents are `--managed-interface`, `--managed-router-address`, `--local-domain`, and repeated/comma-separated `--managed-excluded-ip`. Existing stored printers require the shared policy context on restart; a new printer request without it fails before saving settings or allocating an address.

## Configuration and identity

- Reuse the existing IoT network, `10.40.8.x`; do not use the historical LAN address `10.40.33.197` as the reservation.
- Confirm the actual router IPv4, managed pool, interface and Kea subnet ID. List every address inside the managed range occupied by external reservations or dynamic pools in `managedExcludedIPs`. The entire overlapping dynamic pool must be excluded, not just active leases. Synaptex's persisted managed allocations are preserved/backfilled automatically.
- Use the existing local DNS domain, without a trailing dot; reuse `networking.domain` where available.
- Define printers by unique name and unicast MAC. A UUID and the first free managed IPv4 are retained by MAC. The reservation, hostname, firewall and status derive from that record. `3d-printer` is a separate device type, with general `Isolated` policy; capabilities do not grant egress.
- `printing_clients` and `administration_clients` accept explicit IPv4 CIDRs. The owner designated LAN `10.40.33.0/24`; settings stay separate so administration can be narrowed later. Empty lists deny access. No IPv6 clients/AAAA records are offered while printer IPv6 is disabled.
- Removing required shared network settings while printers remain is refused. Old protections remain on a normal daemon exit. Decommission with the printer disconnected; reconcile DB identity/allocation/settings, Kea, DNS, and owned rules deliberately. There is no automatic delete/release API for isolated printers.

## Effective policy

| Capability | Allowed client traffic | Default |
|---|---|---|
| General isolation | No initiated forwarding; router DHCP, DNS TCP/UDP 53, NTP UDP 123 only | Always |
| `moonraker` | Printing clients → TCP 80 and 7125 | Enabled by explicit `rinkhals` profile |
| `camera` | Printing clients → TCP 8080 | Off |
| `anycubic_native` | Printing clients → candidate TCP 9883 and 18910, requiring `native_ports_verified` | Off pending actual firmware verification |
| `ssh` | Administration clients → TCP 22 | Off |

Printer replies are accepted only for the original permitted TCP client/service tuples. Unrestricted `ct state established,related accept` in printer forwarding would preserve existing cloud sessions, so the printer's rule explicitly checks reply direction, original source, original destination, protocol and destination port. The router's DNS/NTP/DHCP replies are allowed separately. Existing connections do not grant internet initiation.

The owned inet table filters printer input/forward/output traffic by reserved IP and source MAC. Its input defaults deny router management services. A netdev table drops printer IPv6 in both directions by MAC, covering unknown/SLAAC/temporary IPv6 addresses. These policies require the actual L2 interface and printer MAC to be visible to the router. Linux 5.16+ and nftables with egress-hook support are required.

No WAN forwards, UPnP mappings, multicast reflectors, discovery relays, alternate frontends (4408/4409), VNC, ADB, installer SSH, additional camera ports, or native video ports are enabled. Optional services must also be enabled deliberately on the printer itself.

The complete nft batch replaces only `inet synaptex_printers` and `netdev synaptex_printers_ipv6` atomically. Other router chains still run and may deny allowed traffic: the deployment must reconcile its existing forward/input policy without weakening printer drops. Runtime setup runs before pushing printer reservations. Missing capabilities/nft/kernel/interface support abort restoration of persisted printers, or fail a new registration, rather than reporting success. With no stored printers no empty nft tables are installed. Keep the printer disconnected until boot/reload enforcement is integrated and verified.

### Same-subnet limitation and reload ownership

No AP/switch isolation is configured by this repository. Frames exchanged entirely inside an external AP or switch bypass these router hooks, including IPv6. Verify wireless client isolation, wired-peer isolation, communication between APs, and whether multicast/broadcast and router reachability remain possible. Router-visible filtering does not establish same-subnet isolation. If the AP cannot enforce the requested peer isolation, report that limitation and obtain a topology decision; do not silently create another VLAN.

The daemon installs its tables at startup and reports a missing/changed table in status; it is not a persistent nftables configuration manager. The deployment must preserve/reload these tables atomically with its main firewall, including boot, service failures and NixOS switches. Do not flush the tables and rely on a later daemon restart to restore them: that creates an unfiltered interval. Own the generated policy in the deployment's firewall lifecycle or keep a MAC-based deny guard active during every transition. `/run/synaptex-router/printers.nft` exports the installed batch for this integration; `/run` alone is not a persistent boot policy.

## DHCP, DNS and status

Kea receives each reservation with the printer hostname. All managed reservations resynchronize when its hook command channel reconnects; printer resync first reconciles saved policy and exports successfully, under the same mutation lock as registration. The hook's new `reservation-get` command lets status confirm the actual in-memory reservation, rather than equating a DB row with successful application. This confirms a reservation, not a lease or current connectivity.

The daemon atomically exports `/run/synaptex-router/printers.hosts` as:

```text
<allocated-ip> kobra-s1.<existing-local-domain> kobra-s1
```

Configure the existing router resolver to consume this identity-derived file, or translate it through that resolver's supported local-record mechanism, and reload after changes. An exported file is not a verified DNS answer. No DNS resolver is enabled or replaced by this feature. Advertise router DNS and NTP via DHCP and configure Rinkhals to use them; upstream notes that stock firmware may otherwise use hardcoded public DNS, which remains blocked.

The existing `GET /api/v1/router/devices` and `synaptex-cli router devices` show observed versus reserved IP, name/type, firmware, enabled capabilities, reservation confirmation, live table comparison, DNS export state, general policy and isolation scope. Connectivity is explicitly unknown without fresh reachability evidence. Do not treat a historical discovery IP or a DHCP reservation as online status. RPC failures return an error rather than presenting an empty healthy inventory.

## Client setup and native verification

Use direct reserved IP or local DNS. In Orca configure a Klipper/Moonraker host at `http://kobra-s1.<domain>:7125`; use `http://kobra-s1.<domain>/` for Mainsail. Test file upload and a deliberate print after confirming the printer is in LAN mode. Enable the MJPEG app/camera capability only if needed. Camera capture can be owned either by Rinkhals MJPEG or Anycubic's native stack; upstream documents that the two cannot use it simultaneously.

Native Anycubic access remains gated because upstream public source/docs consulted here do not establish the exhaustive S1 2.7.2.7 port list. Deployment must inspect the installed firmware/Rinkhals listeners and test manual LAN connection. Investigate TCP 9883 (MQTT TLS) and TCP 18910 (identity/control/upload) first; record an evidence-based service matrix. Validate identity, pairing, upload, status, and print execution with WAN blocked. Port openness alone does not verify a complete workflow. If extra ports are required, amend the native capability and tests from that evidence; do not open ranges or mix optional video/discovery into general printer policy.

Try manual connection before investigating discovery. Keep discovery forwarding off. If manual connection cannot work, capture the slicer's discovery traffic and design a narrowly scoped mechanism separately. Do not enable broad multicast forwarding.

## Offline updates

There is no implemented automatically expiring access-grant facility; `NetPolicy::FirmwareUpdate` is only an enum. No internet override is provided. Download an appropriate full offline update SWU on a trusted client and follow the upstream procedure for this model/firmware. For Rinkhals use the matching complete `update-*.swu`, renamed `update.swu` in `aGVscF9zb3Nf` on a FAT32/MBR USB drive; the installer that downloads firmware online cannot work under this policy. Verify firmware compatibility and the current upstream installation instructions before updating. No cloud bridges, tunnels, remote apps, or OTA downloads are needed for local printing.

Sources: [network activity](https://github.com/rinkhals-community/Rinkhals/blob/master/docs/docs/about/network-activity.md), [FAQ](https://github.com/rinkhals-community/Rinkhals/blob/master/docs/docs/faq.md), [installation](https://github.com/rinkhals-community/Rinkhals/blob/master/docs/docs/about/installation-and-firmware-updates.md), [Moonraker integration](https://github.com/rinkhals-community/Rinkhals/blob/master/files/4-apps/home/rinkhals/apps/40-moonraker/kobra.py).
