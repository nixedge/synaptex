# Data model and contracts

## Stateful extension (2026-12-28; supersedes configuration-only registration below)

`printer_settings` is an additive sled tree keyed by lowercase MAC, storing JSON printer settings and optional requested managed IP. Its values own the profile (`rinkhals` for CLI registrations; legacy declarations preserve their capabilities), name, firmware, capabilities and printing/admin CIDRs. Existing RouterDevice/Printer3d postcard layouts remain unchanged. Desired settings and the stable device record are durable before any address is published to Kea. A failed application is pending state, recovered by startup, reconnect or repeated registration.

RegisterDeviceRequest adds an optional typed printer settings message. Old requests remain valid. The existing device name is forwarded as printer name; optional profile and source/capability fields accompany it. Explicit printer requests require shared verified network context; unconfigured or generic requests cannot remove an existing printer policy. Inventory adds profile independently of firmware. Deployment JSON supplies shared context and may have an empty printers list; legacy entries are imported into state with conflict checks.

`DeviceKind::Printer3d { name, firmware, capabilities }` is appended after Other, preserving old postcard discriminants. Capabilities are independent booleans, default false. RouterDevice retains its original wire/storage shape. UUID is stable by MAC; managed_ip is authoritative; ip is observed/informational.

Printer configuration JSON contains IoT interface, router IPv4, existing local domain, excluded managed IPv4 addresses (all external static reservations and dynamic-pool addresses), and printer entries. Printing/admin IPv4 CIDR lists remain distinct. Optional native Anycubic candidate capability is explicitly gated on deployment verification. Invalid or duplicate identity, names, network membership, or unsafe syntax is rejected before application.

Additive `ListManagedDevices(Empty)` gRPC returns identity, name/type, observed and reserved addresses, firmware/capabilities, reservation state, firewall state, DNS export/name, connectivity evidence, and isolation scope. Existing discovery protocol remains unchanged. Existing `RegisterDevice` recognizes the type but only returns an already-configured printer: isolated configuration must precede a successful registration. REST `/api/v1/router/devices` obtains this inventory when router integration exists; legacy cache remains a fallback only when no router is configured, not when its RPC fails.

DNS export uses `reserved-ip name.domain name` records. Deployment consumes this through its existing DNS provider. A successful export is not proof of resolver loading. Firewall applied state is verified from owned live table presence, not the generic stub or NetPolicy enum. Kea named reservation synchronization and errors are logged; status must label unconfirmed reservation application accurately.
