# Research and decisions

## Existing abstractions (checkout c869779)

- RouterDb: UUID primary key, MAC secondary index, three-octet managed subnet plus host allocator. Postcard DeviceKind order is persisted; append new variants. RouterDevice cannot gain trailing fields safely without migration.
- Kea: custom in-memory Host source receives reservation-add over the hook command channel. Current protocol omits hostname, suppresses reservation push errors during registration, and startup sync waits for one connection only.
- Firewall: generic upsert/remove/list are logging stubs, not enforcement. NetPolicy::FirmwareUpdate has no expiry or enforcement implementation. Thus no update override is offered.
- DNS/VLAN/AP: no deployed resolver, VLAN, AP, switch isolation, or local-domain definitions in this repository. Indexed deployment source could not be retrieved. User confirms IoT 10.40.8.x, trusted LAN 10.40.33.0/24 and requests a separate deployment prompt.
- Status: WatchDiscovery seeds all router records; core caches non-Tuya devices by MAC. Existing REST/CLI shows observed versus managed address but no effective policy or connectivity proof.

## Upstream evidence (consulted 2026-10-27)

- [Rinkhals network activity](https://github.com/rinkhals-community/Rinkhals/blob/master/docs/docs/about/network-activity.md): SSH 22, frontend 80, Moonraker 7125, optional MJPEG 8080+, internal MQTT 9883. Firmware can use hardcoded external DNS; advertise router DNS/NTP and configure Rinkhals accordingly rather than opening internet DNS. Deny egress by destination universally, not a cloud hostname blocklist.
- [Rinkhals FAQ](https://github.com/rinkhals-community/Rinkhals/blob/master/docs/docs/faq.md): full update SWUs support offline installation; Anycubic video and MJPEG camera access cannot use the camera simultaneously.
- [Rinkhals kobra component](https://github.com/rinkhals-community/Rinkhals/blob/master/files/4-apps/home/rinkhals/apps/40-moonraker/kobra.py): Moonraker LAN print integration uses printer-local MQTT 127.0.0.1:2883. This is not a client-facing port and must stay closed across VLANs.
- [Rinkhals releases](https://github.com/rinkhals-community/Rinkhals/releases): firmware S1 2.7.2.7 is supported. Installed Rinkhals version still needs recording at deployment.
- [Anycubic upstream slicer](https://github.com/ANYCUBIC-3D/AnycubicSlicerNext): public main DeviceManager source delegates LAN networking; retrieved source does not establish an exhaustive S1 firmware port list. Independent LAN integrations identify MQTT TLS 9883 and HTTP identity/upload 18910, but these are not sufficient proof for this exact firmware. Capability can express the candidate native pair but stays disabled until the deployment agent verifies listeners, /info, manual connection, upload, status, and an actual print. Camera/discovery remain separate and closed.

## Isolation decisions

Deny IPv6 on both ingress and egress at the actual IoT network device using printer MAC; permit IPv4 only on the managed address. Forward replies are restricted to explicitly allowed original client sources and TCP destination ports, avoiding the common established-state exception that preserves printer-initiated cloud sessions. DHCP, DNS, and NTP router input are narrow exceptions. Same-subnet frames switched inside an AP or external switch never hit router hooks; only verified AP/switch port isolation can cover these. MAC identity presumes the deployment exposes the printer's MAC; downstream L3 routing requires enforcement at the downstream router.

## Remaining deployment evidence

Exact local DNS domain/provider, real interface, external occupied addresses/pool exclusions, DNS/NTP service availability, MAC visibility, reload persistence/ownership of nftables, AP isolation, native firmware ports and end-to-end printing. These are inputs/checks in the separate deployment handoff, not guessed implementation defaults.
