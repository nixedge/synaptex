# Data model and contracts

## File-free shared context correction (2026-12-28; supersedes deployment JSON/import)

Network context comes from shared router arguments/NixOS options. `managedInterface` identifies the enforcement interface; `managedRouterAddress` defaults from its sole matching NixOS IPv4 address; `localDomain` defaults from `networking.domain`. Existing subnet/start/end settings and shared `managedExcludedIPs` initialize RouterDb for all registrations/discovery. There is no allocation-verification flag, deployment printer list or printer file. Runtime snapshots combine this context with existing `printer_settings` values. Original Printer3d records with no settings are backfilled with empty client lists/disabled capabilities while preserving UUID/address. State-owned records retain their exact permissions. Old JSON configuration descriptions below are historical.

## Stateful extension (2026-12-28; supersedes configuration-only registration below)

`printer_settings` is an additive sled tree keyed by lowercase MAC, storing JSON printer settings and optional requested managed IP. Its values own the profile (`rinkhals` for CLI registrations), name, firmware, capabilities and printing/admin CIDRs. Existing RouterDevice/Printer3d postcard layouts remain unchanged. Desired settings and the stable device record are durable before any address is published to Kea. A failed application is pending state, recovered by startup, reconnect or repeated registration.

RegisterDeviceRequest adds an optional typed printer settings message. Old requests remain valid. The existing device name is forwarded as printer name; optional profile and source/capability fields accompany it. Explicit printer requests require shared network context; unconfigured or generic requests cannot remove an existing printer policy. Inventory adds profile independently of firmware. No deployment-side device declarations are consumed.

`DeviceKind::Printer3d { name, firmware, capabilities }` is appended after Other, preserving old postcard discriminants. Capabilities are independent booleans, default false. RouterDevice retains its original wire/storage shape. UUID is stable by MAC; managed_ip is authoritative; ip is observed/informational.

Printing/admin IPv4 CIDR lists remain distinct in persisted settings. Optional native Anycubic candidate capability in existing state is explicitly gated on deployment verification; the CLI profile exposes no native toggle. Invalid or duplicate identity, names, network membership, or unsafe syntax is rejected before application.

Additive `ListManagedDevices(Empty)` gRPC returns identity, name/type, observed and reserved addresses, firmware/profile/capabilities, reservation state, firewall state, DNS export/name, connectivity evidence, and isolation scope. Existing discovery protocol remains unchanged. `RegisterDevice` creates or updates a printer from its typed settings; isolated policy application must precede successful reservation publication/registration. REST `/api/v1/router/devices` obtains this inventory when router integration exists; legacy cache remains a fallback only when no router is configured, not when its RPC fails.

DNS export uses `reserved-ip name.domain name` records. Deployment consumes this through its existing DNS provider. A successful export is not proof of resolver loading. Firewall applied state is verified from owned live table presence, not the generic stub or NetPolicy enum. Kea named reservation synchronization and errors are logged; status must label unconfirmed reservation application accurately.
